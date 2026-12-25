use super::Candidate;
use crate::{
    account_state::active_local_user_sql,
    config::Config,
    views::{POST_SELECT_COLS, PostRow, row_to_post, visibility::VISIBLE_AUTHOR},
    xrpc::pagination::{sql_limit, sql_usize},
};
use chrono::{DateTime, TimeDelta, Utc};
use rusqlite::{Connection, named_params};
use std::sync::LazyLock;

pub(super) const RECENT_LOCAL: TimeDelta = TimeDelta::hours(72);
const RECENT_ORIGINAL: TimeDelta = TimeDelta::days(7);
const RECENT_SYNC: TimeDelta = TimeDelta::hours(48);
const MAX_EXTERNAL_ENGAGEMENT: i64 = 30;

fn eligible_sql() -> String {
    let active_author = active_local_user_sql("author");
    format!(
        "p.reply_parent_uri IS NULL
        AND NOT EXISTS (SELECT 1 FROM moderation_inbox_removed_posts WHERE uri = p.uri)
        AND (
            (p.source = 'local' AND p.external_id IS NULL AND {active_author})
            OR (:include_synced AND p.source IN ('dlxy', 'xym') AND (
                (p.source_key IS NOT NULL AND s.enabled = 1 AND s.driver = p.source
                    AND s.school_id = CASE p.source WHEN 'dlxy' THEN :dlxy ELSE :xym END
                    AND (p.school_id IS NULL OR p.school_id = s.school_id))
                OR (p.source_key IS NULL
                    AND p.school_id = CASE p.source WHEN 'dlxy' THEN :dlxy ELSE :xym END
                    AND COALESCE((SELECT max(legacy.enabled) FROM sync_sources legacy
                        WHERE legacy.driver = p.source AND legacy.school_id = p.school_id), 1) = 1)
            ))
        )"
    )
}

const SOURCE_JOINS: &str = "JOIN users author ON author.did = p.author_did
    LEFT JOIN sync_sources s ON s.source_key = p.source_key";

const HAS_MEDIA: &str = "CASE WHEN json_valid(p.images_json)
    THEN json_array_length(p.images_json) > 0 ELSE 0 END
    OR CASE WHEN json_valid(p.embed_json)
        THEN COALESCE(json_extract(p.embed_json, '$.\"$type\"') = 'app.bsky.embed.video', 0)
        ELSE 0 END";

static CANDIDATES_SQL: LazyLock<String> = LazyLock::new(|| {
    let eligible = eligible_sql();
    let active_u = active_local_user_sql("u");
    format!(
        "WITH candidates AS MATERIALIZED (
            SELECT p.uri, p.author_did, p.created_at, p.source, p.text, p.facets_json,
                ({HAS_MEDIA}) AS has_media, p.external_like_count
            FROM posts p {SOURCE_JOINS}
            WHERE p.created_at >= :coarse_since AND {eligible} AND {VISIBLE_AUTHOR}
                AND julianday(p.created_at) BETWEEN
                    julianday(CASE WHEN p.source = 'local' THEN :older_since ELSE :sync_since END)
                    AND julianday(:anchor)
         ),
         actions(post_uri, did, weight) AS (
            SELECT c.uri, l.user_did, 1 FROM candidates c JOIN likes l ON l.post_uri = c.uri
            WHERE julianday(l.created_at) <= julianday(:anchor)
            UNION ALL
            SELECT c.uri, r.user_did, 2 FROM candidates c JOIN reposts r ON r.post_uri = c.uri
            WHERE julianday(r.created_at) <= julianday(:anchor)
            UNION ALL
            SELECT c.uri, r.author_did, 3 FROM candidates c JOIN posts r
                ON r.reply_root_uri = c.uri
                OR (r.reply_root_uri IS NULL AND r.reply_parent_uri = c.uri)
            WHERE r.source = 'local' AND r.external_id IS NULL
                AND julianday(r.created_at) <= julianday(:anchor)
                AND NOT EXISTS (SELECT 1 FROM moderation_inbox_removed_posts WHERE uri = r.uri)
         ),
         by_actor AS (
            SELECT actions.post_uri, u.did, max(actions.weight) AS weight
            FROM actions JOIN candidates c ON c.uri = actions.post_uri
                JOIN users u ON u.did = actions.did
            WHERE {active_u}
                AND u.did != c.author_did
            GROUP BY actions.post_uri, u.did
         ),
         scores AS (
             SELECT post_uri, min(12, sum(weight)) AS engagement FROM by_actor GROUP BY post_uri
         ),
         ext_replies AS (
             SELECT c.uri AS post_uri, count(*) AS cnt
             FROM candidates c JOIN posts r
                 ON r.reply_root_uri = c.uri
                 OR (r.reply_root_uri IS NULL AND r.reply_parent_uri = c.uri)
             WHERE c.source != 'local' AND r.source != 'local'
                 AND julianday(r.created_at) <= julianday(:anchor)
                 AND NOT EXISTS (SELECT 1 FROM moderation_inbox_removed_posts WHERE uri = r.uri)
             GROUP BY c.uri
         )
         SELECT c.uri, c.author_did, c.created_at, c.source, c.text, c.facets_json, c.has_media,
                COALESCE(scores.engagement, 0),
                CASE WHEN c.source = 'local' THEN 0
                     ELSE min({MAX_EXTERNAL_ENGAGEMENT}, max(0, c.external_like_count) + 2 * COALESCE(ext_replies.cnt, 0))
                END
         FROM candidates c
         LEFT JOIN scores ON scores.post_uri = c.uri
         LEFT JOIN ext_replies ON ext_replies.post_uri = c.uri"
    )
});

pub(super) fn load(
    conn: &Connection,
    cfg: &Config,
    viewer: Option<&str>,
    now: DateTime<Utc>,
) -> rusqlite::Result<Vec<Candidate>> {
    let recent = now - RECENT_LOCAL;
    let older_since = now - RECENT_ORIGINAL;
    let sync_since = now - RECENT_SYNC;
    let mut statement = conn.prepare_cached(&CANDIDATES_SQL)?;
    let mut rows = statement.query(named_params! {
        ":viewer": viewer,
        ":dlxy": cfg.dlxy_school_id as i64,
        ":xym": cfg.xym_school_id as i64,
        ":include_synced": cfg.discover_include_synced,
        ":anchor": now.to_rfc3339(),
        ":coarse_since": (older_since - TimeDelta::days(1)).format("%Y-%m-%d").to_string(),
        ":older_since": older_since.to_rfc3339(),
        ":sync_since": sync_since.to_rfc3339(),
    })?;
    let mut candidates = Vec::new();
    while let Some(row) = rows.next()? {
        let Some(created_at) = DateTime::parse_from_rfc3339(row.get_ref(2)?.as_str()?)
            .ok()
            .map(|time| time.to_utc())
        else {
            continue;
        };
        let local = row.get_ref(3)?.as_str()? == "local";
        let text = row.get_ref(4)?.as_str()?;
        let original = local
            && (row.get::<_, bool>(6)?
                || has_body(text, row.get::<_, Option<String>>(5)?.as_deref()));
        let since = if original {
            older_since
        } else if local {
            recent
        } else {
            sync_since
        };
        if (since..=now).contains(&created_at) {
            candidates.push(Candidate {
                uri: row.get(0)?,
                author: row.get(1)?,
                created_at,
                original,
                engagement: row.get(7)?,
                external_engagement: row.get(8)?,
                low_value: !local && is_low_value_synced(text),
            });
        }
    }
    Ok(candidates)
}

const LOW_VALUE_KEYWORDS: &[&str] = &[
    "代课",
    "代写",
    "d写",
    "d课",
    "刷课",
    "跑腿",
    "代取",
    "清灰",
    "包作业",
    "收门票",
    "出门票",
    "交换人生",
];

fn is_low_value_synced(text: &str) -> bool {
    let lower = text.to_lowercase();
    LOW_VALUE_KEYWORDS.iter().any(|kw| lower.contains(kw))
        || contains_standalone_ascii_token(&lower, "dk")
}

fn contains_standalone_ascii_token(haystack: &str, token: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(rel) = haystack[start..].find(token) {
        let idx = start + rel;
        let end = idx + token.len();
        let left_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphabetic();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphabetic();
        if left_ok && right_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

pub(super) struct HistoryKey {
    created_at: String,
    uri: String,
}

impl HistoryKey {
    pub(super) fn start(now: DateTime<Utc>) -> Self {
        // Include an overlap with the first week's candidates for legacy offsets.
        Self {
            created_at: (now - RECENT_ORIGINAL + TimeDelta::days(1)).to_rfc3339(),
            uri: String::new(),
        }
    }
}

static HISTORY_SQL: LazyLock<String> = LazyLock::new(|| {
    let eligible = eligible_sql();
    format!(
        "SELECT p.uri, p.created_at, p.text, p.facets_json, ({HAS_MEDIA})
         FROM posts p {SOURCE_JOINS}
         WHERE p.source = 'local' AND {eligible} AND {VISIBLE_AUTHOR}
            AND (p.created_at, p.uri) < (:created_at, :uri)
         ORDER BY p.created_at DESC, p.uri DESC LIMIT :limit"
    )
});

pub(super) fn history(
    conn: &Connection,
    cfg: &Config,
    viewer: Option<&str>,
    before: &HistoryKey,
    limit: usize,
) -> rusqlite::Result<(Vec<String>, Option<HistoryKey>)> {
    let mut stmt = conn.prepare_cached(&HISTORY_SQL)?;
    let mut rows = stmt.query(named_params! {
        ":viewer": viewer,
        ":dlxy": cfg.dlxy_school_id as i64,
        ":xym": cfg.xym_school_id as i64,
        ":include_synced": cfg.discover_include_synced,
        ":created_at": before.created_at,
        ":uri": before.uri,
        ":limit": sql_limit(limit),
    })?;
    let mut originals = Vec::new();
    let mut next = None;
    for index in 1..=limit {
        let Some(row) = rows.next()? else {
            break;
        };
        let uri: String = row.get(0)?;
        if index == limit {
            next = Some(HistoryKey {
                created_at: row.get(1)?,
                uri: uri.clone(),
            });
        }
        if row.get::<_, bool>(4)?
            || has_body(
                row.get_ref(2)?.as_str()?,
                row.get::<_, Option<String>>(3)?.as_deref(),
            )
        {
            originals.push(uri);
        }
    }
    Ok((originals, next))
}

fn has_body(text: &str, facets: Option<&str>) -> bool {
    let mut link_ranges = Vec::new();
    if let Some(facets) =
        facets.and_then(|json| serde_json::from_str::<Vec<serde_json::Value>>(json).ok())
    {
        for facet in facets {
            let is_link = facet["features"].as_array().is_some_and(|features| {
                features
                    .iter()
                    .any(|feature| feature["$type"] == "app.bsky.richtext.facet#link")
            });
            let range = &facet["index"];
            if is_link
                && let (Some(start), Some(end)) =
                    (range["byteStart"].as_u64(), range["byteEnd"].as_u64())
                && let (Ok(start), Ok(end)) = (usize::try_from(start), usize::try_from(end))
                && start < end
                && text.is_char_boundary(start)
                && text.is_char_boundary(end)
            {
                link_ranges.push((start, end));
            }
        }
    }
    link_ranges.sort_unstable();
    let mut position = 0;
    for (start, end) in link_ranges {
        if start > position && has_unlinked_words(&text[position..start]) {
            return true;
        }
        position = position.max(end);
    }
    has_unlinked_words(&text[position..])
}

fn has_unlinked_words(text: &str) -> bool {
    text.split_whitespace().any(|word| {
        let word = word.trim_matches(|ch: char| {
            ch.is_ascii_punctuation() || "「」『』（）《》，。！？：；".contains(ch)
        });
        !word.is_empty()
            && !word.to_ascii_lowercase().starts_with("www.")
            && !url::Url::parse(word)
                .is_ok_and(|uri| matches!(uri.scheme(), "http" | "https" | "at") && uri.has_host())
    })
}

static VISIBLE_PAGE_SQL: LazyLock<String> = LazyLock::new(|| {
    let eligible = eligible_sql();
    format!(
        "WITH page AS (
            SELECT p.uri, ordered.key AS position
            FROM json_each(:uris) ordered
            JOIN posts p ON p.uri = ordered.value
            {SOURCE_JOINS}
            WHERE {eligible} AND {VISIBLE_AUTHOR}
                AND (p.source = 'local' OR julianday(p.created_at) >= julianday(:sync_since))
            ORDER BY ordered.key LIMIT :limit
         )
         SELECT {POST_SELECT_COLS}, page.position
         FROM page JOIN posts p ON p.uri = page.uri
         ORDER BY page.position"
    )
});

pub(super) fn visible_page(
    conn: &Connection,
    cfg: &Config,
    viewer: Option<&str>,
    uris: &[String],
    now: DateTime<Utc>,
    limit: usize,
) -> rusqlite::Result<Vec<(usize, PostRow)>> {
    conn.prepare_cached(&VISIBLE_PAGE_SQL)?
        .query_map(
            named_params! {
                ":viewer": viewer,
                ":dlxy": cfg.dlxy_school_id as i64,
                ":xym": cfg.xym_school_id as i64,
                ":include_synced": cfg.discover_include_synced,
                ":uris": serde_json::to_string(uris).expect("string arrays are serializable"),
                ":sync_since": (now - RECENT_SYNC).to_rfc3339(),
                ":limit": sql_limit(limit),
            },
            |row| {
                let position: i64 = row.get("position")?;
                Ok((sql_usize(position, 0)?, row_to_post(row)?))
            },
        )?
        .collect()
}
