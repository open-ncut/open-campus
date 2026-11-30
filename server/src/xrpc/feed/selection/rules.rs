use crate::config::{FeedSort, FeedSpec};
use crate::views::{POST_SELECT_COLS, PostRow, row_to_post, visibility::VISIBLE_AUTHOR};
use crate::xrpc::{
    XrpcError, XrpcResult,
    pagination::{DATE_COLUMNS, next_cursor, parse_time_key, time_key, timestamp_parts},
    tags::post_tags,
};
use chrono::{DateTime, FixedOffset, Utc};
use rusqlite::{Connection, named_params};

pub(super) fn page(
    conn: &Connection,
    rule: &FeedSpec,
    viewer: Option<&str>,
    cursor: Option<&str>,
    limit: usize,
) -> XrpcResult<(Vec<PostRow>, Option<String>)> {
    let cursor = cursor
        .map(|raw| RuleCursor::decode(raw, rule))
        .transpose()?;
    let anchor = cursor
        .as_ref()
        .map_or_else(Utc::now, |cursor| cursor.anchor);
    let (anchor_second, anchor_fraction) = timestamp_parts(anchor);
    let since = rule
        .hours
        .map(|hours| anchor_second - i64::from(hours.get()) * 3600);
    let seek = cursor.as_ref().map(|cursor| timestamp_parts(cursor.time));
    let (order, seek_op) = match rule.sort {
        FeedSort::Newest => ("DESC", "<"),
        FeedSort::Oldest => ("ASC", ">"),
    };
    let sql = format!(
        "WITH candidates AS (
            SELECT {POST_SELECT_COLS}{DATE_COLUMNS} FROM posts p
            WHERE p.reply_parent_uri IS NULL AND {VISIBLE_AUTHOR}
              AND (:source IS NULL OR p.source = :source)
              AND ((:dlxy IS NULL AND :xym IS NULL)
                   OR (p.source = 'dlxy' AND p.school_id = :dlxy)
                   OR (p.source = 'xym' AND p.school_id = :xym))
         )
         SELECT * FROM candidates
         WHERE (utc_second, fraction) <= (:anchor, :fraction)
           AND (:since IS NULL OR (utc_second, fraction) >= (:since, :fraction))
           AND (:seek IS NULL OR (utc_second, fraction, uri) {seek_op} (:seek, :seek_fraction, :uri))
         ORDER BY utc_second {order}, fraction {order}, uri {order}
         LIMIT :limit"
    );
    // With a tag, fetch until there is a full page of exact matches.
    let fetch_limit = if rule.tag.is_some() {
        -1
    } else {
        limit as i64 + 1
    };
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(named_params! {
        ":viewer": viewer,
        ":source": rule.source.map(|source| source.as_str()),
        ":dlxy": rule.school.as_ref().and_then(|school| school.dlxy),
        ":xym": rule.school.as_ref().and_then(|school| school.xym),
        ":anchor": anchor_second,
        ":fraction": anchor_fraction,
        ":since": since,
        ":seek": seek.map(|(second, _)| second),
        ":seek_fraction": seek.map(|(_, fraction)| fraction),
        ":uri": cursor.as_ref().map(|cursor| cursor.uri),
        ":limit": fetch_limit,
    })?;

    let mut posts = Vec::new();
    while let Some(row) = rows.next()? {
        let post = row_to_post(row)?;
        if rule
            .tag
            .as_ref()
            .is_none_or(|tag| post_tags(&post.text, post.facets_json.as_deref()).contains_key(tag))
        {
            posts.push(post);
            if posts.len() > limit {
                break;
            }
        }
    }
    let next = next_cursor(&mut posts, limit, |post| {
        let key = time_key(&post.created_at, &post.uri);
        format!("{}|{}|{key}", rule.version, anchor.to_rfc3339())
    });
    Ok((posts, next))
}

struct RuleCursor<'a> {
    anchor: DateTime<Utc>,
    time: DateTime<FixedOffset>,
    uri: &'a str,
}

impl<'a> RuleCursor<'a> {
    fn decode(raw: &'a str, rule: &FeedSpec) -> XrpcResult<Self> {
        let invalid = || XrpcError::bad_request("Invalid feed rule cursor");
        let (version, tail) = raw.split_once('|').ok_or_else(invalid)?;
        if version != rule.version {
            return Err(XrpcError::bad_request(
                "Feed rule changed. Reload the feed.",
            ));
        }
        let (anchor, key) = tail.split_once('|').ok_or_else(invalid)?;
        let (time, uri) = parse_time_key(key).ok_or_else(invalid)?;
        Ok(Self {
            anchor: DateTime::parse_from_rfc3339(anchor)
                .map_err(|_| invalid())?
                .to_utc(),
            time: DateTime::parse_from_rfc3339(time).map_err(|_| invalid())?,
            uri,
        })
    }
}
