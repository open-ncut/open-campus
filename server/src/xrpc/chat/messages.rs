use super::{
    ConvoPage, EventDetail, Membership, Viewer, convo_view, direct_peer, eligible, event, follows,
    groups, invalid_convo, membership, page_result, revision, sequence,
};
use crate::{
    config::Config,
    state::AppState,
    views::{
        get_post_by_uri, try_build_post_view,
        visibility::{actors_blocked, blocked_post},
    },
    xrpc::{
        XrpcError, XrpcResult,
        notification::{ChatEventKind, queue_chat_event},
        pagination::{Page, next_cursor, sql_limit},
        record_uri,
    },
};
use axum::{
    Json,
    extract::{Query, State},
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SendInput {
    convo_id: String,
    message: MessageInput,
}

#[derive(Deserialize, Serialize)]
struct RecordRef {
    uri: String,
    cid: String,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "$type")]
enum Embed {
    #[serde(rename = "app.bsky.embed.record")]
    Record { record: RecordRef },
    #[serde(rename = "chat.bsky.embed.joinLink")]
    JoinLink { code: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReplyRef {
    message_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MessageInput {
    text: String,
    facets: Option<Vec<Value>>,
    embed: Option<Embed>,
    reply_to: Option<ReplyRef>,
}

#[derive(Deserialize, Serialize)]
struct Body {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    facets: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    embed: Option<Embed>,
}

pub(super) fn decode_json<T: DeserializeOwned>(json: &str) -> XrpcResult<T> {
    serde_json::from_str(json).map_err(|error| {
        tracing::error!(%error, "stored chat JSON is invalid");
        XrpcError::internal("Stored chat data is invalid")
    })
}

pub(super) fn latest(conn: &Connection, id: &str) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM chat_messages WHERE convo_id = ?1",
        [id],
        |row| row.get(0),
    )
}

pub(super) fn exists(conn: &Connection, member: &Membership, seq: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM chat_messages WHERE convo_id = ?1 AND seq = ?2 AND seq > ?3)",
        params![member.id, seq, member.visible_after],
        |row| row.get(0),
    )
}

fn embed_view(conn: &Connection, cfg: &Config, viewer: &str, embed: Embed) -> XrpcResult<Value> {
    let record = match embed {
        Embed::Record { record } => record,
        Embed::JoinLink { code } => {
            return Ok(json!({
                "$type": "chat.bsky.embed.joinLink#view",
                "joinLinkPreview": groups::link_preview(conn, cfg, Some(viewer), &code, false)?,
            }));
        }
    };
    let uri = &record.uri;
    let view = match get_post_by_uri(conn, uri)?.filter(|p| p.cid == record.cid) {
        Some(post) if blocked_post(conn, cfg, Some(viewer), &post)?.is_some() => {
            json!({ "$type": "app.bsky.embed.record#viewBlocked", "uri": uri, "blocked": true })
        }
        Some(post) => {
            let full = try_build_post_view(conn, cfg, &post, Some(viewer))?;
            let embeds: Vec<_> = full.get("embed").into_iter().collect();
            json!({
                "$type": "app.bsky.embed.record#viewRecord", "uri": post.uri, "cid": post.cid,
                "author": full["author"], "value": full["record"], "labels": full["labels"],
                "replyCount": full["replyCount"], "repostCount": full["repostCount"],
                "likeCount": full["likeCount"], "quoteCount": full["quoteCount"],
                "indexedAt": full["indexedAt"], "embeds": embeds,
            })
        }
        None => {
            json!({ "$type": "app.bsky.embed.record#viewNotFound", "uri": uri, "notFound": true })
        }
    };
    Ok(json!({ "$type": "app.bsky.embed.record#view", "record": view }))
}

pub(super) fn view(
    conn: &Connection,
    cfg: &Config,
    viewer: &str,
    member: &Membership,
    seq: i64,
    include_reply: bool,
) -> XrpcResult<Value> {
    let (sender, body, sent_at, reply, rev, system): (_, Option<String>, _, Option<i64>, i64, Option<String>) = conn.query_row(
        "SELECT m.sender_did, CASE WHEN h.rev IS NULL THEN m.body END, m.sent_at, m.reply_to,
                COALESCE(h.rev, m.rev), m.system_json
         FROM chat_messages m LEFT JOIN chat_hidden_messages h ON h.message_seq = m.seq AND h.viewer_did = ?3
         WHERE m.convo_id = ?1 AND m.seq = ?2 AND m.seq > ?4",
        params![member.id, seq, viewer, member.visible_after],
        |row| Ok((row.get::<_, String>(0)?, row.get(1)?, row.get::<_, String>(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
    ).optional()?.ok_or_else(invalid_convo)?;
    if let Some(system) = system {
        return Ok(json!({
            "$type": "chat.bsky.convo.defs#systemMessageView", "id": revision(seq),
            "rev": revision(rev), "sentAt": sent_at, "data": decode_json::<Value>(&system)?,
        }));
    }
    let mut value = json!({
        "$type": "chat.bsky.convo.defs#deletedMessageView",
        "id": revision(seq),
        "rev": revision(rev),
        "sender": { "did": sender },
        "sentAt": sent_at,
    });
    let Some(body) = body else { return Ok(value) };
    let body: Body = decode_json(&body)?;
    value["$type"] = json!("chat.bsky.convo.defs#messageView");
    value["text"] = json!(body.text);
    if let Some(facets) = body.facets {
        value["facets"] = json!(facets);
    }
    if let Some(embed) = body.embed {
        value["embed"] = embed_view(conn, cfg, viewer, embed)?;
    }
    if let Some(reply) = reply.filter(|_| include_reply) {
        value["replyTo"] = if reply > member.visible_after {
            view(conn, cfg, viewer, member, reply, false)?
        } else {
            json!({ "$type": "chat.bsky.convo.defs#messageBeforeUserJoinedGroupView" })
        };
    }
    let mut stmt = conn.prepare(
        "SELECT sender_did, value, created_at FROM chat_reactions WHERE message_seq = ?1 ORDER BY created_at, sender_did, value",
    )?;
    let reactions = stmt
        .query_map([seq], |row| {
            Ok(reaction(
                row.get_ref(0)?.as_str()?,
                row.get_ref(1)?.as_str()?,
                row.get_ref(2)?.as_str()?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !reactions.is_empty() {
        value["reactions"] = json!(reactions);
    }
    Ok(value)
}

fn reaction(did: &str, value: &str, timestamp: &str) -> Value {
    json!({ "sender": { "did": did }, "value": value, "createdAt": timestamp })
}

pub(super) fn latest_reaction(
    conn: &Connection,
    cfg: &Config,
    viewer: &str,
    member: &Membership,
) -> XrpcResult<Option<Value>> {
    let latest = conn.query_row(
        "SELECT m.seq, r.sender_did, r.value, r.created_at FROM chat_reactions r
         JOIN chat_messages m ON m.seq = r.message_seq
         WHERE m.convo_id = ?1 AND m.seq > ?2 AND m.body IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM chat_hidden_messages h WHERE h.message_seq = m.seq AND h.viewer_did = ?3)
         ORDER BY r.created_at DESC, m.seq DESC, r.sender_did DESC, r.value DESC LIMIT 1",
        params![member.id, member.visible_after, viewer],
        |row| Ok((row.get::<_, i64>(0)?, reaction(
            row.get_ref(1)?.as_str()?, row.get_ref(2)?.as_str()?, row.get_ref(3)?.as_str()?,
        ))),
    ).optional()?;
    latest
        .map(|(seq, emoji)| {
            Ok(json!({
                "$type": "chat.bsky.convo.defs#messageAndReactionView",
                "message": view(conn, cfg, viewer, member, seq, true)?,
                "reaction": emoji,
            }))
        })
        .transpose()
}

pub(super) async fn get(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(q): Query<ConvoPage>,
) -> XrpcResult<Json<Value>> {
    let limit = Page::checked_limit(q.limit)?;
    let after = q.cursor.as_deref().map(sequence).transpose()?;
    state.db.read(move |conn| {
        let member = membership(conn, &q.convo_id, &viewer)?;
        let mut stmt = conn.prepare(
            "SELECT seq FROM chat_messages WHERE convo_id = ?1 AND seq > ?2 AND (?3 IS NULL OR seq < ?3)
             ORDER BY seq DESC LIMIT ?4",
        )?;
        let mut ids = stmt.query_map(params![member.id, member.visible_after, after, sql_limit(limit + 1)], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        let cursor = next_cursor(&mut ids, limit, |seq| revision(*seq));
        let rows = ids.into_iter().map(|seq| view(conn, &state.config, &viewer, &member, seq, true))
            .collect::<XrpcResult<Vec<_>>>()?;
        let related = if member.group {
            related_profiles(conn, &state.config, &viewer, &member.id, &rows)?
        } else {
            Vec::new()
        };
        let mut result = page_result("messages", rows, cursor);
        if !related.is_empty() {
            result["relatedProfiles"] = json!(related);
        }
        Ok(Json(result))
    }).await
}

fn related_profiles(
    conn: &Connection,
    cfg: &Config,
    viewer: &str,
    id: &str,
    messages: &[Value],
) -> rusqlite::Result<Vec<Value>> {
    let mut profiles = BTreeMap::new();
    for message in messages {
        if let Some(data) = message.get("data") {
            for profile in groups::related_profiles(conn, cfg, id, viewer, data)? {
                let did = profile["did"].as_str().unwrap_or_default().to_owned();
                profiles.insert(did, profile);
            }
        }
        for message in [message, &message["replyTo"]] {
            if let Some(did) = message["sender"]["did"].as_str()
                && !profiles.contains_key(did)
            {
                profiles.insert(
                    did.to_owned(),
                    groups::past_or_member(conn, cfg, id, viewer, did)?,
                );
            }
        }
    }
    Ok(profiles.into_values().collect())
}

fn send_one(conn: &Connection, cfg: &Config, viewer: &str, input: SendInput) -> XrpcResult<Value> {
    let member = membership(conn, &input.convo_id, viewer)?;
    if member.group {
        groups::can_send(conn, &member)?;
    } else {
        permit_direct_send(conn, viewer, &member)?;
    }
    let MessageInput {
        text,
        facets,
        embed,
        reply_to,
    } = input.message;
    if text.len() > 10_000 || text.graphemes(true).take(1001).count() > 1000 {
        return Err(XrpcError::bad_request(
            "Message exceeds 1000 graphemes or 10000 bytes",
        ));
    }
    if text.trim().is_empty() && embed.is_none() {
        return Err(XrpcError::bad_request(
            "Message must contain text or a shared post",
        ));
    }
    if let Some(Embed::Record { record }) = &embed {
        if record_uri::collection(&record.uri)? != "app.bsky.feed.post" {
            return Err(XrpcError::bad_request(
                "Only local posts can be shared in a message",
            ));
        }
        let post = get_post_by_uri(conn, &record.uri)?
            .filter(|post| post.cid == record.cid)
            .ok_or_else(|| XrpcError::not_found("Shared post not found"))?;
        if blocked_post(conn, cfg, Some(viewer), &post)?.is_some() {
            return Err(XrpcError::not_found("Shared post not found"));
        }
    }
    let reply = reply_to
        .map(|reply| {
            let seq = sequence(&reply.message_id)?;
            let can_reply = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_messages WHERE seq = ?1 AND convo_id = ?2
                 AND seq > ?3 AND system_json IS NULL)",
                params![seq, member.id, member.visible_after],
                |row| row.get::<_, bool>(0),
            )?;
            if !can_reply {
                return Err(XrpcError::bad_request_with_code(
                    "ReplyTargetNotFound",
                    "Message to reply to was not found",
                ));
            }
            Ok(seq)
        })
        .transpose()?;
    let body = json!(Body {
        text,
        facets,
        embed
    })
    .to_string();
    let seq = conn.query_row(
        "INSERT INTO chat_messages(convo_id, sender_did, body, sent_at, reply_to)
         VALUES (?1, ?2, ?3, ?4, ?5) RETURNING seq",
        params![member.id, viewer, body, Utc::now().to_rfc3339(), reply],
        |row| row.get(0),
    )?;
    let rev = event(conn, &member.id, "logCreateMessage", Some(seq), None, None)?;
    conn.execute(
        "UPDATE chat_messages SET rev = ?2 WHERE seq = ?1",
        params![seq, rev],
    )?;
    view(conn, cfg, viewer, &member, seq, true)
}

fn permit_direct_send(conn: &Connection, viewer: &str, member: &Membership) -> XrpcResult<()> {
    let peer = direct_peer(conn, &member.id, viewer)?;
    let peer_member = super::optional_membership(conn, &member.id, &peer)?;
    let established = peer_member.as_ref().is_some_and(|p| p.status == "accepted");
    if let Some((code, message)) = eligible(conn, viewer, &peer, established)? {
        return Err(XrpcError::bad_request_with_code(code, message));
    }
    if peer_member.is_none() {
        let status = if follows(conn, &peer, viewer)? {
            "accepted"
        } else {
            "request"
        };
        conn.execute(
            "UPDATE chat_members SET status = ?3 WHERE convo_id = ?1 AND did = ?2",
            params![member.id, peer, status],
        )?;
        event(conn, &member.id, "logBeginConvo", None, None, Some(&peer))?;
    }
    Ok(())
}

pub(super) async fn send(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<SendInput>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let message = send_one(&tx, &state.config, &viewer, input)?;
            tx.commit()?;
            Ok(Json(message))
        })
        .await
}

#[derive(Deserialize)]
pub(super) struct BatchInput {
    items: Vec<SendInput>,
}

pub(super) async fn send_batch(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<BatchInput>,
) -> XrpcResult<Json<Value>> {
    if input.items.len() > 100 {
        return Err(XrpcError::bad_request("At most 100 messages per batch"));
    }
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let items = input
                .items
                .into_iter()
                .map(|item| send_one(&tx, &state.config, &viewer, item))
                .collect::<XrpcResult<Vec<_>>>()?;
            tx.commit()?;
            Ok(Json(json!({ "items": items })))
        })
        .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MessageKey {
    convo_id: String,
    message_id: String,
}

pub(super) async fn delete_for_self(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(key): Json<MessageKey>,
) -> XrpcResult<Json<Value>> {
    let seq = sequence(&key.message_id)?;
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let member = membership(&tx, &key.convo_id, &viewer)?;
        let current = view(&tx, &state.config, &viewer, &member, seq, false)?;
        if current["$type"] == "chat.bsky.convo.defs#deletedMessageView" {
            return Ok(Json(current));
        }
        if current["$type"] == "chat.bsky.convo.defs#systemMessageView" {
            return Err(XrpcError::bad_request_with_code("MessageDeleteNotAllowed", "System messages cannot be deleted"));
        }
        let rev = event(&tx, &member.id, "logDeleteMessage", Some(seq), None, Some(&viewer))?;
        tx.execute("INSERT INTO chat_hidden_messages(message_seq, viewer_did, rev) VALUES (?1, ?2, ?3)",
            params![seq, viewer, rev])?;
        let message = view(&tx, &state.config, &viewer, &member, seq, false)?;
        tx.commit()?;
        Ok(Json(message))
    }).await
}

#[derive(Deserialize)]
pub(super) struct ReactionInput {
    #[serde(flatten)]
    key: MessageKey,
    value: String,
}

pub(super) async fn add_reaction(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ReactionInput>,
) -> XrpcResult<Json<Value>> {
    change_reaction(state, viewer, input, true).await
}

pub(super) async fn remove_reaction(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ReactionInput>,
) -> XrpcResult<Json<Value>> {
    change_reaction(state, viewer, input, false).await
}

async fn change_reaction(
    state: AppState,
    viewer: String,
    input: ReactionInput,
    add: bool,
) -> XrpcResult<Json<Value>> {
    if input.value.len() > 64
        || input.value.trim().is_empty()
        || input.value.graphemes(true).count() != 1
    {
        return Err(XrpcError::bad_request_with_code(
            "ReactionInvalidValue",
            "Reaction must be a single grapheme",
        ));
    }
    let seq = sequence(&input.key.message_id)?;
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let member = membership(&tx, &input.key.convo_id, &viewer)?;
        let current = view(&tx, &state.config, &viewer, &member, seq, false)?;
        let sender = current["sender"]["did"].as_str();
        let blocked = match sender {
            Some(sender) => actors_blocked(&tx, Some(&viewer), sender)?,
            None => true,
        };
        if blocked {
            return Err(XrpcError::bad_request_with_code("ReactionNotAllowed", "Message cannot be reacted to"));
        }
        if member.group {
            groups::can_send(&tx, &member)?;
        } else if actors_blocked(&tx, Some(&viewer), &direct_peer(&tx, &member.id, &viewer)?)? {
            return Err(XrpcError::bad_request_with_code("ReactionNotAllowed", "A block prevents reacting"));
        }
        if current["$type"] == "chat.bsky.convo.defs#deletedMessageView" {
            return Err(XrpcError::bad_request_with_code("ReactionMessageDeleted", "Message was deleted"));
        }
        let prior: Option<String> = tx.query_row(
            "SELECT created_at FROM chat_reactions WHERE message_seq = ?1 AND sender_did = ?2 AND value = ?3",
            params![seq, viewer, input.value], |row| row.get(0),
        ).optional()?;
        let changed = match (add, prior) {
            (true, None) => {
                let count: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM chat_reactions WHERE message_seq = ?1 AND sender_did = ?2",
                    params![seq, viewer], |row| row.get(0),
                )?;
                if count >= 5 {
                    return Err(XrpcError::bad_request_with_code("ReactionLimitReached", "At most five reactions per message"));
                }
                let at = Utc::now().to_rfc3339();
                tx.execute("INSERT INTO chat_reactions(message_seq, sender_did, value, created_at) VALUES (?1, ?2, ?3, ?4)",
                    params![seq, viewer, input.value, at])?;
                Some(("logAddReaction", at))
            }
            (false, Some(at)) => {
                tx.execute("DELETE FROM chat_reactions WHERE message_seq = ?1 AND sender_did = ?2 AND value = ?3",
                    params![seq, viewer, input.value])?;
                Some(("logRemoveReaction", at))
            }
            _ => None,
        };
        if let Some((kind, at)) = changed {
            let emoji = reaction(&viewer, &input.value, &at);
            let rev = event(&tx, &member.id, kind, Some(seq), Some(EventDetail::Reaction(emoji)), None)?;
            tx.execute("UPDATE chat_messages SET rev = ?2 WHERE seq = ?1", params![seq, rev])?;
            if add && let Some(recipient) = sender {
                queue_chat_event(&tx, rev, &viewer, recipient, ChatEventKind::Reaction)?;
            }
        }
        let message = view(&tx, &state.config, &viewer, &member, seq, true)?;
        tx.commit()?;
        Ok(Json(json!({ "message": message })))
    }).await
}

pub(super) fn export_convo(
    conn: &Connection,
    cfg: &Config,
    viewer: &str,
    member: &Membership,
    output: &mut String,
) -> XrpcResult<()> {
    use std::fmt::Write as _;

    writeln!(output, "{}", convo_view(conn, cfg, viewer, member)?)
        .map_err(|e| XrpcError::internal(e.to_string()))?;
    let mut stmt = conn
        .prepare("SELECT seq FROM chat_messages WHERE convo_id = ?1 AND seq > ?2 ORDER BY seq")?;
    for seq in stmt.query_map(params![member.id, member.visible_after], |row| row.get(0))? {
        let message = view(conn, cfg, viewer, member, seq?, false)?;
        writeln!(
            output,
            "{}",
            json!({ "convoId": member.id, "message": message })
        )
        .map_err(|e| XrpcError::internal(e.to_string()))?;
    }
    Ok(())
}
