use super::{XrpcError, XrpcResult, auxiliary, poll, record_uri};
use crate::{
    config::Config,
    views::{
        PostRow, get_post_by_uri, try_resolve_at_uri,
        visibility::{blocked_post, visible_to_viewer},
    },
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

const POST: &str = "app.bsky.feed.post";

pub(super) struct PostWrite<'a> {
    pub uri: &'a str,
    pub cid: &'a str,
    pub author: &'a str,
    pub created_at: &'a str,
    pub record: &'a Value,
}

impl PostWrite<'_> {
    pub fn validate(
        &self,
        conn: &Connection,
        root: Option<&str>,
        parent: Option<&str>,
        same_parent: bool,
    ) -> XrpcResult<()> {
        if let Some(parent) = parent
            && let Some(post) = get_post_by_uri(conn, parent)?
        {
            if let Some(root) = root
                && root != post.reply_root_uri.as_deref().unwrap_or(&post.uri)
            {
                return Err(XrpcError::bad_request(
                    "The reply root must match the parent's thread",
                ));
            }
            if !same_parent && reply_disabled(conn, &post, Some(self.author))? {
                return Err(XrpcError::bad_request_with_code(
                    "ReplyNotAllowed",
                    "This thread restricts replies",
                ));
            }
        }

        if let Some((uri, _)) = quote_ref(self.record)
            && record_uri::collection(uri)? == POST
            && let Some(quoted) = get_post_by_uri(conn, uri)?
            && quoted.author_did != self.author
            && embedding_disabled(conn, &quoted)?
        {
            let old_uri: Option<String> = conn
                .query_row(
                    "SELECT quote_uri FROM post_records WHERE uri = ?1",
                    [self.uri],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            if old_uri.as_deref() != Some(&quoted.uri) {
                return Err(XrpcError::bad_request_with_code(
                    "EmbeddingDisabled",
                    "This post restricts quote posts",
                ));
            }
        }
        Ok(())
    }

    pub fn store(&self, conn: &Connection, parent: Option<&str>, new: bool) -> XrpcResult<()> {
        let mut record = self.record.clone();
        if !record.is_object() {
            return Err(XrpcError::bad_request("Expected a post record"));
        }
        record["$type"] = json!(POST);
        if record["createdAt"].is_null() {
            record["createdAt"] = json!(self.created_at);
        }
        let quote = quote_ref(&record);
        let quote_uri = quote
            .map(|(uri, _)| try_resolve_at_uri(conn, uri))
            .transpose()?;
        let quote_cid = quote.map(|(_, cid)| cid);
        let stored = record.to_string();
        conn.execute(
            "INSERT INTO post_records(uri, record_json, quote_uri, quote_cid) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(uri) DO UPDATE SET record_json = excluded.record_json,
                    quote_uri = excluded.quote_uri, quote_cid = excluded.quote_cid",
            params![self.uri, stored, quote_uri, quote_cid],
        )?;
        if new {
            let mentions = json!(mentioned_actors(&record).collect::<Vec<_>>()).to_string();
            conn.execute(
                "INSERT INTO notifications(recipient_did, author_did, reason, reason_subject,
                                           record_uri, record_cid, record_json, created_at)
                 SELECT recipient, ?1, reason, subject, ?2, ?3, ?4, ?5 FROM (
                     SELECT author_did AS recipient, 'reply' AS reason, uri AS subject FROM posts WHERE uri = ?6
                     UNION ALL SELECT author_did, 'quote', uri FROM posts WHERE uri = ?7
                     UNION ALL SELECT did, 'mention', ?6 FROM users WHERE did IN (SELECT value FROM json_each(?8))
                     UNION ALL
                     SELECT s.user_did, 'subscribed-post', ?6 FROM activity_subscriptions s
                     WHERE s.subject_did = ?1 AND CASE WHEN ?6 IS NULL THEN s.post ELSE s.reply END
                       AND EXISTS (SELECT 1 FROM follows WHERE follower_did = s.user_did AND followee_did = ?1)
                       AND CASE (SELECT json_extract(record_json, '$.allowSubscriptions') FROM aux_records
                                 WHERE author_did = ?1 AND collection = 'app.bsky.notification.declaration' AND rkey = 'self')
                           WHEN 'none' THEN 0
                           WHEN 'mutuals' THEN EXISTS (SELECT 1 FROM follows
                                                       WHERE follower_did = ?1 AND followee_did = s.user_did)
                           ELSE 1 END
                 ) WHERE recipient <> ?1",
                params![self.author, self.uri, self.cid, stored, self.created_at, parent, quote_uri, mentions],
            )?;
        }
        Ok(())
    }
}

pub(super) fn object_array<'a>(value: &'a Value, field: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(field)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn mentioned_actors(record: &Value) -> impl Iterator<Item = &str> {
    object_array(record, "facets")
        .flat_map(|facet| object_array(facet, "features"))
        .filter(|feature| feature["$type"] == "app.bsky.richtext.facet#mention")
        .filter_map(|feature| feature["did"].as_str())
}

pub(super) fn quote_ref(record: &Value) -> Option<(&str, &str)> {
    let embed = record.get("embed")?;
    let strong_ref = match embed["$type"].as_str()? {
        "app.bsky.embed.record" => &embed["record"],
        "app.bsky.embed.recordWithMedia" => &embed["record"]["record"],
        _ => return None,
    };
    Some((strong_ref["uri"].as_str()?, strong_ref["cid"].as_str()?))
}

pub(crate) fn stored_record(conn: &Connection, uri: &str) -> rusqlite::Result<Option<Value>> {
    conn.query_row(
        "SELECT record_json FROM post_records WHERE uri = ?1",
        [uri],
        |r| auxiliary::parse_record(r.get_ref(0)?.as_str()?),
    )
    .optional()
}

pub(super) fn threadgate_view(
    conn: &Connection,
    post: &PostRow,
) -> rusqlite::Result<Option<Value>> {
    let root = post.reply_root_uri.as_deref().unwrap_or(&post.uri);
    let Some(root_post) = get_post_by_uri(conn, root)? else {
        return Ok(None);
    };
    auxiliary::find(conn, &root_post.author_did, auxiliary::THREADGATE, &root_post.rkey)
        .map(|gate| gate.map(|(cid, record)| json!({
            "uri": format!("at://{}/{}/{}", root_post.author_did, auxiliary::THREADGATE, root_post.rkey),
            "cid": cid, "record": record,
        })))
}

pub(crate) fn reply_disabled(
    conn: &Connection,
    post: &PostRow,
    viewer: Option<&str>,
) -> rusqlite::Result<bool> {
    let Some((owner, rkey)) = post
        .reply_root_uri
        .as_deref()
        .unwrap_or(&post.uri)
        .strip_prefix("at://")
        .and_then(|uri| uri.split_once("/app.bsky.feed.post/"))
    else {
        return Ok(false);
    };
    if viewer == Some(owner) {
        return Ok(false);
    };
    let Some((_, gate)) = auxiliary::find(conn, owner, auxiliary::THREADGATE, rkey)? else {
        return Ok(false);
    };
    let Some(rules) = gate.get("allow").and_then(Value::as_array) else {
        return Ok(false);
    };
    let Some(viewer) = viewer else {
        return Ok(true);
    };
    let root = post.reply_root_uri.as_deref().unwrap_or(&post.uri);
    for rule in rules {
        let allowed = match rule["$type"].as_str() {
            Some("app.bsky.feed.threadgate#followingRule") => follows(conn, owner, viewer)?,
            Some("app.bsky.feed.threadgate#followerRule") => follows(conn, viewer, owner)?,
            Some("app.bsky.feed.threadgate#mentionRule") => get_post_by_uri(conn, root)?
                .and_then(|post| post.facets_json)
                .and_then(|facets| auxiliary::parse_record(&facets).ok())
                .is_some_and(|facets| {
                    mentioned_actors(&json!({"facets": facets})).any(|did| did == viewer)
                }),
            Some("app.bsky.feed.threadgate#listRule") if let Some(list) = rule["list"].as_str() => {
                let uri = try_resolve_at_uri(conn, list)?;
                conn.query_row(
                    "SELECT EXISTS (SELECT 1 FROM list_items i JOIN actor_lists l ON l.uri = i.list_uri
                     WHERE i.list_uri = ?1 AND i.subject_did = ?2 AND l.owner_did = ?3)",
                    params![uri, viewer, owner], |r| r.get(0),
                )?
            }
            _ => false,
        };
        if allowed {
            return Ok(false);
        }
    }
    Ok(true)
}

fn follows(conn: &Connection, follower: &str, followee: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM follows WHERE follower_did = ?1 AND followee_did = ?2)",
        params![follower, followee],
        |r| r.get(0),
    )
}

pub(crate) fn embedding_disabled(conn: &Connection, post: &PostRow) -> rusqlite::Result<bool> {
    Ok(
        auxiliary::find(conn, &post.author_did, auxiliary::POSTGATE, &post.rkey)?.is_some_and(
            |(_, gate)| {
                object_array(&gate, "embeddingRules")
                    .any(|rule| rule["$type"] == "app.bsky.feed.postgate#disableRule")
            },
        ),
    )
}

pub(crate) fn quote_count(conn: &Connection, post: &PostRow) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT count(*) FROM post_records WHERE quote_uri = ?1",
        [&post.uri],
        |row| row.get(0),
    )
}

pub(crate) fn external_view(
    conn: &Connection,
    cfg: &Config,
    embed: &Value,
) -> rusqlite::Result<Option<Value>> {
    let external = &embed["external"];
    let (Some(uri), Some(title), Some(description)) = (
        external["uri"].as_str(),
        external["title"].as_str(),
        external["description"].as_str(),
    ) else {
        return Ok(None);
    };
    if !(uri.starts_with("https://") || uri.starts_with("http://")) {
        return Ok(None);
    }
    let mut payload = json!({"uri": uri, "title": title, "description": description});
    if let Some(url) = local_image(conn, cfg, external.pointer("/thumb/ref/$link"))? {
        payload["thumb"] = json!(url);
    }
    Ok(Some(
        json!({"$type": "app.bsky.embed.external#view", "external": payload}),
    ))
}

pub(crate) fn embed_view(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    viewer: Option<&str>,
    record: &Value,
    images: Option<Value>,
    include_quote: bool,
) -> rusqlite::Result<Option<Value>> {
    let embed = &record["embed"];
    if embed["$type"].as_str() == Some(poll::EMBED_TYPE) {
        return poll::view(conn, cfg, post, viewer, embed);
    }
    let media = if embed["$type"] == "app.bsky.embed.recordWithMedia" {
        &embed["media"]
    } else {
        embed
    };
    let media_view = if media["$type"] == "app.bsky.embed.external" {
        external_view(conn, cfg, media)?
    } else if media["$type"] == "app.bsky.embed.video" {
        super::video::embed_view(conn, cfg, media)?
    } else {
        images
    };
    let Some((uri, _)) = quote_ref(record).filter(|_| include_quote) else {
        return Ok(media_view);
    };
    let quoted = quote_view(conn, cfg, viewer, &post.uri, uri)?;
    let quote = json!({"$type": "app.bsky.embed.record#view", "record": quoted});
    Ok(Some(match media_view {
        Some(media) => {
            json!({"$type": "app.bsky.embed.recordWithMedia#view", "record": quote, "media": media})
        }
        None => quote,
    }))
}

fn quote_view(
    conn: &Connection,
    cfg: &Config,
    viewer: Option<&str>,
    source: &str,
    uri: &str,
) -> rusqlite::Result<Value> {
    let uri = try_resolve_at_uri(conn, uri)?;
    let Some(post) = get_post_by_uri(conn, &uri)? else {
        let embedded = match record_uri::collection(&uri).ok() {
            Some("app.bsky.graph.list") => super::graph::list_view(conn, cfg, &uri, viewer)?,
            Some("app.bsky.graph.starterpack") => {
                super::graph::starter_pack_view_basic(conn, cfg, &uri, viewer)?
            }
            Some("app.bsky.feed.generator") => {
                super::feed::extras::generator_views(conn, cfg, viewer)?
                    .into_iter()
                    .find(|feed| feed["uri"] == uri)
            }
            _ => None,
        };
        if let Some(view) = embedded {
            return Ok(view);
        }
        return Ok(
            json!({"$type": "app.bsky.embed.record#viewNotFound", "uri": uri, "notFound": true}),
        );
    };
    if !visible_to_viewer(viewer, &post) {
        return Ok(
            json!({"$type": "app.bsky.embed.record#viewNotFound", "uri": uri, "notFound": true}),
        );
    }
    if let Some(blocked) = blocked_post(conn, cfg, viewer, &post)? {
        let mut view = json!(blocked);
        view["$type"] = json!("app.bsky.embed.record#viewBlocked");
        return Ok(view);
    }
    let gate = auxiliary::find(conn, &post.author_did, auxiliary::POSTGATE, &post.rkey)?;
    if gate.is_some_and(|(_, gate)| {
        object_array(&gate, "detachedEmbeddingUris").any(|uri| uri == source)
    }) {
        return Ok(
            json!({"$type": "app.bsky.embed.record#viewDetached", "uri": uri, "detached": true}),
        );
    }
    let mut view = json!(crate::views::post_view(conn, cfg, &post, viewer, false)?);
    view["$type"] = json!("app.bsky.embed.record#viewRecord");
    let view = view.as_object_mut().expect("post views are objects");
    let record = view
        .remove("record")
        .expect("post view contains its record");
    view.insert("value".into(), record);
    view.remove("viewer");
    if let Some(embed) = view.remove("embed") {
        view.insert("embeds".into(), json!([embed]));
    }
    Ok(json!(view))
}

pub(super) fn local_image(
    conn: &Connection,
    cfg: &Config,
    link: Option<&Value>,
) -> rusqlite::Result<Option<String>> {
    let Some(cid) = link.and_then(Value::as_str) else {
        return Ok(None);
    };
    let exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM blobs WHERE cid = ?1 AND mime_type LIKE 'image/%')",
        [cid],
        |r| r.get(0),
    )?;
    Ok(if exists {
        cfg.local_asset_url(cid)
    } else {
        None
    })
}
