mod groups;
mod messages;
mod settings;

use settings::declaration;
pub(crate) use settings::profile_declaration;
pub(super) use settings::{delete_user_chat, validate_declaration};

use super::{
    XrpcError, XrpcResult,
    pagination::{Page, next_cursor, sql_limit},
};
use crate::{
    auth::require_primary_session_did,
    config::Config,
    state::AppState,
    views::{build_profile_basic, get_user_by_actor},
};
use axum::{
    Json, Router,
    extract::{FromRequestParts, Query, RawQuery, State},
    http::request::Parts,
    routing::{get, post},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) fn routes(state: &AppState) -> Router<AppState> {
    let writes = Router::new()
        .route(
            "/xrpc/chat.bsky.convo.getConvoForMembers",
            get(get_for_members),
        )
        .route("/xrpc/chat.bsky.convo.sendMessage", post(messages::send))
        .route(
            "/xrpc/chat.bsky.convo.sendMessageBatch",
            post(messages::send_batch),
        )
        .route(
            "/xrpc/chat.bsky.convo.addReaction",
            post(messages::add_reaction),
        )
        .route(
            "/xrpc/chat.bsky.convo.removeReaction",
            post(messages::remove_reaction),
        )
        .route(
            "/xrpc/chat.bsky.convo.deleteMessageForSelf",
            post(messages::delete_for_self),
        )
        .route("/xrpc/chat.bsky.convo.acceptConvo", post(accept))
        .route("/xrpc/chat.bsky.convo.leaveConvo", post(leave))
        .route("/xrpc/chat.bsky.convo.muteConvo", post(mute))
        .route("/xrpc/chat.bsky.convo.unmuteConvo", post(unmute))
        .route("/xrpc/chat.bsky.convo.updateRead", post(update_read))
        .route("/xrpc/chat.bsky.convo.updateAllRead", post(update_all_read))
        .route(
            "/xrpc/chat.bsky.notification.putPreferences",
            post(settings::put_preferences),
        )
        .route(
            "/xrpc/chat.bsky.actor.deleteAccount",
            post(settings::request_deletion),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_write,
        ));
    writes
        .merge(groups::routes(state))
        .route("/xrpc/chat.bsky.actor.getStatus", get(settings::get_status))
        .route(
            "/xrpc/chat.bsky.actor.exportAccountData",
            get(settings::export),
        )
        .route("/xrpc/chat.bsky.convo.getConvo", get(get_convo))
        .route(
            "/xrpc/chat.bsky.convo.getConvoAvailability",
            get(availability),
        )
        .route("/xrpc/chat.bsky.convo.getConvoMembers", get(get_members))
        .route("/xrpc/chat.bsky.convo.getMessages", get(messages::get))
        .route("/xrpc/chat.bsky.convo.getUnreadCounts", get(counts))
        .route("/xrpc/chat.bsky.convo.listConvos", get(list))
        .route(
            "/xrpc/chat.bsky.convo.listConvoRequests",
            get(list_requests),
        )
        .route("/xrpc/chat.bsky.convo.getLog", get(log))
        .route(
            "/xrpc/chat.bsky.notification.getPreferences",
            get(settings::get_preferences),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConvoId {
    convo_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConvoPage {
    convo_id: String,
    limit: Option<usize>,
    cursor: Option<String>,
}

pub(crate) struct Viewer(pub(crate) String);

impl FromRequestParts<AppState> for Viewer {
    type Rejection = XrpcError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let did = require_primary_session_did(&parts.headers, &state.config.jwt_secret)
            .map_err(XrpcError::unauthorized)?;
        state
            .db
            .read(move |conn| {
                if !active_actor(conn, &did)? {
                    return Err(XrpcError::bad_request_with_code(
                        "AccountSuspended",
                        "Chat requires an active account",
                    ));
                }
                Ok(Self(did))
            })
            .await
    }
}

fn active_actor(conn: &Connection, did: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE did = ?1 AND account_type = 'active'
         AND lifecycle_state = 'active')",
        [did],
        |row| row.get(0),
    )
}

fn invalid_convo() -> XrpcError {
    XrpcError::bad_request_with_code("InvalidConvo", "Conversation is unavailable")
}

fn sequence(value: &str) -> XrpcResult<i64> {
    value
        .parse::<i64>()
        .ok()
        .filter(|n| *n >= 0)
        .ok_or_else(|| XrpcError::bad_request("Invalid chat cursor or message ID"))
}

pub(super) fn revision(seq: i64) -> String {
    format!("{seq:020}")
}

fn page_json(name: &str, rows: Vec<Value>, cursor: Option<String>) -> Value {
    let mut value = json!({ (name): rows });
    if let Some(cursor) = cursor {
        value["cursor"] = json!(cursor);
    }
    value
}

#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Status {
    Request,
    Accepted,
}
impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Request => "request",
            Self::Accepted => "accepted",
        }
    }
}

#[derive(Default, Deserialize, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Allow {
    All,
    None,
    #[default]
    Following,
}

fn subjects(raw: Option<&str>, viewer: &str) -> XrpcResult<String> {
    let mut members = Vec::new();
    for pair in raw.unwrap_or_default().split('&') {
        if let Some(("members", value)) = pair.split_once('=') {
            let did = urlencoding::decode(value)
                .map_err(|_| XrpcError::bad_request("Invalid member DID"))?;
            if !super::record_uri::valid_did(&did) {
                return Err(XrpcError::bad_request("Invalid member DID"));
            }
            members.push(did.into_owned());
        }
    }
    if !(1..=2).contains(&members.len()) {
        return Err(XrpcError::bad_request("Expected one other member"));
    }
    members.retain(|did| did != viewer);
    match members.as_slice() {
        [subject] => Ok(subject.clone()),
        _ => Err(XrpcError::bad_request("Expected one other member")),
    }
}

fn direct_id(conn: &Connection, viewer: &str, subject: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT id FROM chat_conversations WHERE direct_key = ?1",
        [direct_key(viewer, subject)],
        |row| row.get(0),
    )
    .optional()
}

fn direct_key(viewer: &str, subject: &str) -> String {
    let [first, second] = if viewer < subject {
        [viewer, subject]
    } else {
        [subject, viewer]
    };
    format!("{first}\n{second}")
}

fn follows(conn: &Connection, follower: &str, followee: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM follows WHERE follower_did = ?1 AND followee_did = ?2)",
        params![follower, followee],
        |row| row.get(0),
    )
}

fn eligible(
    conn: &Connection,
    viewer: &str,
    subject: &str,
    existing: bool,
) -> XrpcResult<Option<(&'static str, &'static str)>> {
    if !active_actor(conn, subject)? {
        return Ok(Some(("RecipientNotFound", "Recipient is unavailable")));
    }
    if crate::views::visibility::actor_blocking(conn, subject, viewer)? {
        return Ok(Some(("BlockedActor", "A block prevents messaging")));
    }
    if crate::views::visibility::actor_blocking(conn, viewer, subject)? {
        return Ok(Some(("BlockedSubject", "A block prevents messaging")));
    }
    Ok(match declaration(conn, subject)?.allow_incoming {
        Allow::None => Some(("MessagesDisabled", "Recipient does not accept messages")),
        Allow::Following if !existing && !follows(conn, subject, viewer)? => Some((
            "NotFollowedBySender",
            "Recipient only accepts messages from accounts they follow",
        )),
        _ => None,
    })
}

async fn availability(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let subject = subjects(raw.as_deref(), &viewer)?;
    state
        .db
        .read(move |conn| {
            let id = direct_id(conn, &viewer, &subject)?;
            let existing = id
                .as_ref()
                .map(|id| optional_membership(conn, id, &viewer))
                .transpose()?
                .flatten();
            let accepted = existing
                .as_ref()
                .is_some_and(|member| member.status == "accepted");
            let can_chat = eligible(conn, &viewer, &subject, accepted)?.is_none();
            let mut value = json!({ "canChat": can_chat });
            if let Some(member) = existing {
                value["convo"] = convo_view(conn, &state.config, &viewer, &member)?;
            }
            Ok(Json(value))
        })
        .await
}

async fn get_for_members(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let subject = subjects(raw.as_deref(), &viewer)?;
    let cfg = state.config;
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let found = direct_id(&tx, &viewer, &subject)?;
        let existing = found.as_ref().map(|id| optional_membership(&tx, id, &viewer)).transpose()?.flatten();
        let accepted = existing.as_ref().is_some_and(|member| member.status == "accepted");
        if let Some((code, message)) = eligible(&tx, &viewer, &subject, accepted)? {
            return Err(XrpcError::bad_request_with_code(code, message));
        }
        let id = match found {
            Some(id) => id,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                tx.execute("INSERT INTO chat_conversations(id, direct_key, created_at) VALUES (?1, ?2, ?3)",
                    params![id, direct_key(&viewer, &subject), chrono::Utc::now().to_rfc3339()])?;
                tx.execute("INSERT INTO chat_members(convo_id, did, status) VALUES (?1, ?2, 'unstarted'), (?1, ?3, 'unstarted')", params![id, viewer, subject])?;
                id
            }
        };
        if tx.execute("UPDATE chat_members SET status = 'accepted' WHERE convo_id = ?1 AND did = ?2 AND status IN ('unstarted', 'left')", params![id, viewer])? > 0 {
            event(&tx, &id, "logBeginConvo", None, None, Some(&viewer))?;
        }
        let view = get_view(&tx, &cfg, &viewer, &id)?;
        tx.commit()?;
        Ok(Json(view))
    }).await
}

struct Membership {
    id: String,
    status: String,
    muted: bool,
    read_through: i64,
    visible_after: i64,
    group: bool,
}

fn optional_membership(
    conn: &Connection,
    id: &str,
    viewer: &str,
) -> rusqlite::Result<Option<Membership>> {
    conn.query_row(
        "SELECT m.status, m.muted, m.read_through, m.visible_after, c.owner_did IS NOT NULL
         FROM chat_members m JOIN chat_conversations c ON c.id = m.convo_id
         WHERE m.convo_id = ?1 AND m.did = ?2 AND m.status IN ('accepted', 'request')",
        params![id, viewer],
        |row| {
            Ok(Membership {
                id: id.to_owned(),
                status: row.get(0)?,
                muted: row.get(1)?,
                read_through: row.get(2)?,
                visible_after: row.get(3)?,
                group: row.get(4)?,
            })
        },
    )
    .optional()
}

fn membership(conn: &Connection, id: &str, viewer: &str) -> XrpcResult<Membership> {
    optional_membership(conn, id, viewer)?.ok_or_else(invalid_convo)
}

pub(super) fn validate_report_subject(
    conn: &Connection,
    viewer: &str,
    convo_id: &str,
    reported_did: &str,
    message_id: Option<&str>,
) -> XrpcResult<()> {
    let member = membership(conn, convo_id, viewer)?;
    let visible = if let Some(message_id) = message_id {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_messages m WHERE m.convo_id = ?1
               AND m.seq = ?2 AND m.sender_did = ?3 AND m.seq > ?4 AND m.body IS NOT NULL
               AND NOT EXISTS (SELECT 1 FROM chat_hidden_messages h
                   WHERE h.message_seq = m.seq AND h.viewer_did = ?5))",
            params![
                convo_id,
                sequence(message_id)?,
                reported_did,
                member.visible_after,
                viewer
            ],
            |row| row.get::<_, bool>(0),
        )?
    } else {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM chat_members m WHERE m.convo_id = ?1 AND m.did = ?2)",
            params![convo_id, reported_did],
            |row| row.get::<_, bool>(0),
        )?
    };
    if !visible {
        return Err(invalid_convo());
    }
    Ok(())
}

fn direct_peer(conn: &Connection, id: &str, viewer: &str) -> rusqlite::Result<String> {
    conn.query_row(
        "SELECT did FROM chat_members WHERE convo_id = ?1 AND did != ?2",
        params![id, viewer],
        |row| row.get(0),
    )
}

fn profile(
    conn: &Connection,
    cfg: &Config,
    did: &str,
    viewer: Option<&str>,
) -> rusqlite::Result<Value> {
    let mut profile = match get_user_by_actor(conn, did)? {
        Some(user) => json!(build_profile_basic(conn, cfg, &user, viewer)),
        None => json!({ "did": did, "handle": "handle.invalid", "chatDisabled": true }),
    };
    profile["$type"] = json!("chat.bsky.actor.defs#profileViewBasic");
    profile["kind"] = json!({ "$type": "chat.bsky.actor.defs#directConvoMember" });
    Ok(profile)
}

fn members(
    conn: &Connection,
    cfg: &Config,
    id: &str,
    viewer: &str,
    group: bool,
) -> rusqlite::Result<Vec<Value>> {
    if group {
        return groups::members(conn, cfg, id, viewer);
    }
    let mut stmt = conn.prepare("SELECT did FROM chat_members WHERE convo_id = ?1 ORDER BY did")?;
    stmt.query_map([id], |row| row.get::<_, String>(0))?
        .map(|did| profile(conn, cfg, &did?, Some(viewer)))
        .collect()
}

fn convo_view(
    conn: &Connection,
    cfg: &Config,
    viewer: &str,
    member: &Membership,
) -> XrpcResult<Value> {
    let id = &member.id;
    let rev: i64 = conn.query_row(
        "SELECT COALESCE(MAX(e.seq), 0) FROM chat_events e JOIN chat_event_receipts r ON r.event_seq = e.seq
         WHERE e.convo_id = ?1 AND r.viewer_did = ?2",
        params![id, viewer], |row| row.get(0),
    )?;
    let unread: i64 = conn.query_row(
        "SELECT COUNT(*) FROM chat_messages m WHERE m.convo_id = ?1 AND m.seq > ?2 AND m.sender_did != ?3
         AND (m.body IS NOT NULL OR (
            json_extract(m.system_json, '$.member.did') = ?3
            AND json_extract(m.system_json, '$.addedBy.did') IS NOT NULL))
         AND NOT EXISTS(SELECT 1 FROM chat_hidden_messages h
         WHERE h.message_seq = m.seq AND h.viewer_did = ?3)",
        params![id, member.read_through, viewer], |row| row.get(0),
    )?;
    let mut value = json!({
        "$type": "chat.bsky.convo.defs#convoView",
        "id": id,
        "rev": revision(rev),
        "kind": if member.group { groups::view(conn, id, viewer)? }
                else { json!({ "$type": "chat.bsky.convo.defs#directConvo" }) },
        "status": member.status,
        "muted": member.muted,
        "members": members(conn, cfg, id, viewer, member.group)?,
        "unreadCount": unread,
    });
    let latest = messages::latest(conn, id)?;
    if latest > member.visible_after {
        value["lastMessage"] = messages::view(conn, cfg, viewer, member, latest, true)?;
    }
    if let Some(reaction) = messages::latest_reaction(conn, cfg, viewer, member)? {
        value["lastReaction"] = reaction;
    }
    Ok(value)
}

fn get_view(conn: &Connection, cfg: &Config, viewer: &str, id: &str) -> XrpcResult<Value> {
    Ok(json!({ "convo": convo_view(conn, cfg, viewer, &membership(conn, id, viewer)?)? }))
}

async fn get_convo(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(q): Query<ConvoId>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .read(move |conn| get_view(conn, &state.config, &viewer, &q.convo_id).map(Json))
        .await
}

async fn get_members(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(q): Query<ConvoPage>,
) -> XrpcResult<Json<Value>> {
    let limit = Page::checked_limit(q.limit)?;
    state
        .db
        .read(move |conn| {
            let member = membership(conn, &q.convo_id, &viewer)?;
            let profiles = members(conn, &state.config, &q.convo_id, &viewer, member.group)?;
            let mut profiles: Vec<_> = profiles
                .into_iter()
                .filter(|profile| {
                    q.cursor
                        .as_ref()
                        .is_none_or(|cursor| profile["did"].as_str() > Some(cursor.as_str()))
                })
                .collect();
            let cursor = next_cursor(&mut profiles, limit, |profile| {
                profile["did"].as_str().unwrap_or_default().to_owned()
            });
            Ok(Json(page_json("members", profiles, cursor)))
        })
        .await
}

const UNREAD: &str = "EXISTS (SELECT 1 FROM chat_messages um WHERE um.convo_id = cm.convo_id
    AND um.seq > cm.read_through AND um.sender_did != cm.did
    AND (um.body IS NOT NULL OR (
        json_extract(um.system_json, '$.member.did') = cm.did
        AND json_extract(um.system_json, '$.addedBy.did') IS NOT NULL))
    AND NOT EXISTS (SELECT 1 FROM chat_hidden_messages h WHERE h.message_seq = um.seq AND h.viewer_did = cm.did))";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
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

async fn list(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(q): Query<ListQuery>,
) -> XrpcResult<Json<Value>> {
    list_page(state, viewer, q, "convos").await
}

async fn list_requests(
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
        Ok(Json(page_json(name, values, cursor)))
    }).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CountsQuery {
    include_group_chats: Option<bool>,
}

async fn counts(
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
enum EventDetail {
    Reaction(Value),
    Member(String),
}

fn event(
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
struct LogQuery {
    cursor: Option<String>,
}

async fn log(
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

async fn accept(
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

async fn leave(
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

async fn mute(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    set_muted(state, viewer, input.convo_id, true).await
}

async fn unmute(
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
struct ReadInput {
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

async fn update_read(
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
struct ReadAllInput {
    status: Option<Status>,
}

async fn update_all_read(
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
