use super::{
    ConvoId, Membership, Status, Viewer, convo_view, get_view, groups, invalid_convo, membership,
    messages, optional_membership, profile, revision, sequence,
};
use crate::{
    state::AppState,
    xrpc::{
        XrpcError, XrpcResult,
        pagination::{Page, next_cursor, page_result, sql_limit},
    },
};
use axum::{
    Json,
    extract::{Query, State},
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const UNREAD: &str = "EXISTS (SELECT 1 FROM chat_messages um WHERE um.convo_id = cm.convo_id
    AND um.seq > cm.read_through AND um.sender_did != cm.did
    AND (um.body IS NOT NULL OR (
        json_extract(um.system_json, '$.member.did') = cm.did
        AND json_extract(um.system_json, '$.addedBy.did') IS NOT NULL))
    AND NOT EXISTS (SELECT 1 FROM chat_hidden_messages h WHERE h.message_seq = um.seq AND h.viewer_did = cm.did))";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListQuery {
    limit: Option<usize>,
    cursor: Option<String>,
    status: Option<Status>,
    kind: Option<String>,
    read_state: Option<String>,
    lock_status: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListCursor {
    activity: i64,
    id: String,
}

pub(super) async fn list(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(q): Query<ListQuery>,
) -> XrpcResult<Json<Value>> {
    list_page(state, viewer, q, "convos").await
}

pub(super) async fn list_requests(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(page): Query<Page>,
) -> XrpcResult<Json<Value>> {
    list_page(
        state,
        viewer,
        ListQuery {
            limit: page.limit,
            cursor: page.cursor,
            status: Some(Status::Request),
            kind: None,
            read_state: None,
            lock_status: None,
        },
        "requests",
    )
    .await
}

async fn list_page(
    state: AppState,
    viewer: String,
    q: ListQuery,
    name: &'static str,
) -> XrpcResult<Json<Value>> {
    let limit = Page::checked_limit(q.limit)?;
    let after = q
        .cursor
        .as_deref()
        .map(|raw| {
            let (activity, id) = raw
                .split_once('|')
                .ok_or_else(|| XrpcError::bad_request("Invalid conversation cursor"))?;
            Ok::<_, XrpcError>(ListCursor {
                activity: sequence(activity)?,
                id: id.to_owned(),
            })
        })
        .transpose()?;
    state.db.read(move |conn| {
        let mut stmt = conn.prepare(&format!(
            "WITH conversations AS (
                SELECT cm.convo_id, 0 AS outgoing, COALESCE(
                    (SELECT MAX(m.rev) FROM chat_messages m WHERE m.convo_id = cm.convo_id
                     AND m.seq > cm.visible_after),
                    CASE WHEN c.owner_did IS NOT NULL THEN (
                        SELECT MAX(e.seq) FROM chat_events e JOIN chat_event_receipts r ON r.event_seq = e.seq
                        WHERE e.convo_id = cm.convo_id AND r.viewer_did = cm.did
                    ) END
                ) AS activity
                FROM chat_members cm JOIN chat_conversations c ON c.id = cm.convo_id
                WHERE cm.did = ?1 AND cm.status IN ('request', 'accepted')
                  AND (?2 IS NULL OR cm.status = ?2) AND (?3 != 'unread' OR {UNREAD})
                  AND (?7 IS NULL OR ?7 = 'all' OR ?7 = CASE WHEN c.owner_did IS NULL THEN 'direct' ELSE 'group' END)
                  AND (?8 IS NULL OR ?8 = CASE
                      WHEN c.owner_did IS NOT NULL AND NOT EXISTS (
                          SELECT 1 FROM chat_members m JOIN users u ON u.did = m.did
                          WHERE m.convo_id = c.id AND m.did = c.owner_did AND m.status = 'accepted'
                      ) THEN 'locked-permanently'
                      WHEN c.locked OR EXISTS (SELECT 1 FROM users u WHERE u.did = c.owner_did AND u.lifecycle_state != 'active')
                           THEN 'locked' ELSE 'unlocked' END)
                UNION ALL
                SELECT j.convo_id, 1, COALESCE(
                  (SELECT MAX(e.seq) FROM chat_events e JOIN chat_event_receipts r ON r.event_seq = e.seq
                   WHERE e.convo_id = j.convo_id AND r.viewer_did = j.did AND e.kind = 'logOutgoingJoinRequest'), 0
                ) FROM chat_join_requests j WHERE ?9 AND j.did = ?1
            )
            SELECT convo_id, activity, outgoing FROM conversations WHERE activity IS NOT NULL
              AND (?4 IS NULL OR (activity, convo_id) < (?4, ?5))
            ORDER BY activity DESC, convo_id DESC LIMIT ?6"
        ))?;
        let mut rows = stmt.query_map(params![
            viewer, q.status.map(Status::as_str), q.read_state.unwrap_or_default(),
            after.as_ref().map(|c| c.activity), after.as_ref().map(|c| &c.id), sql_limit(limit + 1),
            q.kind, q.lock_status, name == "requests",
        ], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, bool>(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let cursor = next_cursor(&mut rows, limit, |(id, activity, _)| format!("{activity}|{id}"));
        let values = rows.into_iter().map(|(id, _, outgoing)| {
            if outgoing {
                groups::outgoing_view(conn, &state.config, &id, &viewer)
            } else {
                convo_view(conn, &state.config, &viewer, &membership(conn, &id, &viewer)?)
            }
        }).collect::<XrpcResult<Vec<_>>>()?;
        Ok(Json(page_result(name, values, cursor)))
    }).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CountsQuery {
    include_group_chats: Option<bool>,
}

pub(super) async fn counts(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(q): Query<CountsQuery>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .read(move |conn| {
            let (request, accepted): (i64, i64) = conn.query_row(
                &format!(
                    "SELECT
               COUNT(*) FILTER (WHERE cm.status = 'request'),
               COUNT(*) FILTER (WHERE cm.status = 'accepted')
               FROM chat_members cm JOIN chat_conversations c ON c.id = cm.convo_id
               WHERE cm.did = ?1 AND (?2 OR c.owner_did IS NULL) AND {UNREAD}"
                ),
                params![viewer, q.include_group_chats.unwrap_or(true)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            Ok(Json(
                json!({ "unreadRequestConvos": request, "unreadAcceptedConvos": accepted }),
            ))
        })
        .await
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum EventDetail {
    Reaction(Value),
    Member(String),
}

pub(super) fn event(
    conn: &Connection,
    id: &str,
    kind: &str,
    message: Option<i64>,
    detail: Option<EventDetail>,
    recipient: Option<&str>,
) -> rusqlite::Result<i64> {
    let seq = conn.query_row(
        "INSERT INTO chat_events(convo_id, kind, message_seq, detail) VALUES (?1, ?2, ?3, ?4) RETURNING seq",
        params![id, kind, message, detail.map(|detail| json!(detail).to_string())],
        |row| row.get::<_, i64>(0),
    )?;
    match recipient {
        Some(did) => conn.execute("INSERT INTO chat_event_receipts(viewer_did, event_seq) VALUES (?1, ?2)", params![did, seq])?,
        None => conn.execute(
            "INSERT INTO chat_event_receipts(viewer_did, event_seq)
             SELECT did, ?2 FROM chat_members WHERE convo_id = ?1 AND status IN ('accepted', 'request')",
            params![id, seq],
        )?,
    };
    Ok(seq)
}

#[derive(Deserialize)]
pub(super) struct LogQuery {
    cursor: Option<String>,
}

pub(super) async fn log(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(q): Query<LogQuery>,
) -> XrpcResult<Json<Value>> {
    state.db.read(move |conn| {
        let Some(cursor) = q.cursor else {
            let head: i64 = conn.query_row("SELECT COALESCE(MAX(event_seq), 0) FROM chat_event_receipts WHERE viewer_did = ?1",
                [&viewer], |row| row.get(0))?;
            return Ok(Json(json!({ "logs": [], "cursor": revision(head) })));
        };
        let after = sequence(&cursor)?;
        let mut stmt = conn.prepare(
            "SELECT e.seq, e.convo_id, e.kind, e.message_seq, e.detail
             FROM chat_event_receipts r JOIN chat_events e ON e.seq = r.event_seq
             WHERE r.viewer_did = ?1 AND r.event_seq > ?2 ORDER BY r.event_seq LIMIT 100",
        )?;
        let events = stmt.query_map(params![viewer, after], |row| Ok((
            row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?,
            row.get::<_, Option<i64>>(3)?, row.get::<_, Option<String>>(4)?,
        )))?;
        let mut last = after;
        let mut logs = Vec::new();
        for row in events {
            let (seq, id, kind, message, detail) = row?;
            last = seq;
            let mut value = json!({ "$type": format!("chat.bsky.convo.defs#{kind}"), "convoId": id, "rev": revision(seq) });
            if let Some(message) = message {
                let Some(member) = optional_membership(conn, &id, &viewer)? else { continue };
                if message <= member.visible_after {
                    continue;
                }
                value["message"] = messages::view(conn, &state.config, &viewer, &member, message, true)?;
                if let Some(data) = value["message"].get("data") {
                    let profiles = groups::related_profiles(conn, &state.config, &id, &viewer, data)?;
                    value["relatedProfiles"] = json!(profiles);
                }
            }
            if let Some(detail) = detail {
                match messages::decode_json(&detail)? {
                    EventDetail::Reaction(reaction) => value["reaction"] = reaction,
                    EventDetail::Member(did) => {
                        value["member"] = profile(conn, &state.config, &did, Some(&viewer))?;
                    }
                }
            }
            logs.push(value);
        }
        Ok(Json(json!({ "logs": logs, "cursor": revision(last) })))
    }).await
}

pub(super) async fn accept(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let member = membership(&tx, &input.convo_id, &viewer)?;
            let mut value = json!({});
            if member.status == "request" {
                tx.execute(
                    "UPDATE chat_members SET status = 'accepted' WHERE convo_id = ?1 AND did = ?2",
                    params![member.id, viewer],
                )?;
                value["rev"] = json!(revision(event(
                    &tx,
                    &member.id,
                    "logAcceptConvo",
                    None,
                    None,
                    Some(&viewer)
                )?));
            }
            tx.commit()?;
            Ok(Json(value))
        })
        .await
}

pub(super) async fn leave(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let Some(member) = optional_membership(&tx, &input.convo_id, &viewer)? else {
            let already_left: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM chat_events e JOIN chat_event_receipts r ON r.event_seq = e.seq
                 WHERE e.convo_id = ?1 AND r.viewer_did = ?2 AND e.kind = 'logLeaveConvo')",
                params![input.convo_id, viewer], |row| row.get(0),
            )?;
            return Err(if already_left {
                XrpcError::bad_request_with_code("AlreadyLeftConvo", "Conversation already left")
            } else {
                invalid_convo()
            });
        };
        if member.group {
            let rev = groups::leave(&tx, &member.id, &viewer)?;
            tx.commit()?;
            return Ok(Json(json!({ "convoId": member.id, "rev": revision(rev) })));
        }
        let latest = messages::latest(&tx, &member.id)?;
        tx.execute("UPDATE chat_members SET status = 'left', muted = 0, read_through = ?3, visible_after = ?3
            WHERE convo_id = ?1 AND did = ?2", params![member.id, viewer, latest])?;
        let rev = event(&tx, &member.id, "logLeaveConvo", None, None, Some(&viewer))?;
        tx.commit()?;
        Ok(Json(json!({ "convoId": member.id, "rev": revision(rev) })))
    }).await
}

pub(super) async fn mute(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    set_muted(state, viewer, input.convo_id, true).await
}

pub(super) async fn unmute(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    set_muted(state, viewer, input.convo_id, false).await
}

async fn set_muted(
    state: AppState,
    viewer: String,
    id: String,
    muted: bool,
) -> XrpcResult<Json<Value>> {
    let cfg = state.config;
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let member = membership(&tx, &id, &viewer)?;
            if member.muted != muted {
                tx.execute(
                    "UPDATE chat_members SET muted = ?3 WHERE convo_id = ?1 AND did = ?2",
                    params![id, viewer, muted],
                )?;
                event(
                    &tx,
                    &id,
                    if muted {
                        "logMuteConvo"
                    } else {
                        "logUnmuteConvo"
                    },
                    None,
                    None,
                    Some(&viewer),
                )?;
            }
            let view = get_view(&tx, &cfg, &viewer, &id)?;
            tx.commit()?;
            Ok(Json(view))
        })
        .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReadInput {
    convo_id: String,
    message_id: Option<String>,
}

fn mark_read(
    conn: &Connection,
    viewer: &str,
    member: &Membership,
    message: i64,
) -> XrpcResult<bool> {
    if message <= member.read_through {
        return Ok(false);
    }
    conn.execute(
        "UPDATE chat_members SET read_through = ?3 WHERE convo_id = ?1 AND did = ?2",
        params![member.id, viewer, message],
    )?;
    event(
        conn,
        &member.id,
        "logReadConvo",
        Some(message),
        None,
        Some(viewer),
    )?;
    Ok(true)
}

pub(super) async fn update_read(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ReadInput>,
) -> XrpcResult<Json<Value>> {
    let cfg = state.config;
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let member = membership(&tx, &input.convo_id, &viewer)?;
            let message = match input.message_id {
                Some(raw) => {
                    let message = sequence(&raw)?;
                    if !messages::exists(&tx, &member, message)? {
                        return Err(invalid_convo());
                    }
                    message
                }
                None => messages::latest(&tx, &member.id)?,
            };
            mark_read(&tx, &viewer, &member, message)?;
            let view = get_view(&tx, &cfg, &viewer, &member.id)?;
            tx.commit()?;
            Ok(Json(view))
        })
        .await
}

#[derive(Deserialize)]
pub(super) struct ReadAllInput {
    status: Option<Status>,
}

pub(super) async fn update_all_read(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ReadAllInput>,
) -> XrpcResult<Json<Value>> {
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let rows = {
            let mut stmt = tx.prepare(&format!(
                "SELECT convo_id FROM chat_members cm WHERE did = ?1 AND status IN ('request', 'accepted')
                 AND (?2 IS NULL OR status = ?2) AND {UNREAD}"
            ))?;
            stmt.query_map(params![viewer, input.status.map(Status::as_str)], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut updated = 0;
        for id in rows {
            let member = membership(&tx, &id, &viewer)?;
            updated += usize::from(mark_read(&tx, &viewer, &member, messages::latest(&tx, &id)?)?);
        }
        tx.commit()?;
        Ok(Json(json!({ "updatedCount": updated })))
    }).await
}
