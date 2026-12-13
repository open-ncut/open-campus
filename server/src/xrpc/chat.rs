mod actions;
mod groups;
mod messages;
mod settings;

use actions::{
    EventDetail, accept, counts, event, leave, list, list_requests, log, mute, unmute,
    update_all_read, update_read,
};
use settings::declaration;
pub(crate) use settings::profile_declaration;
pub(super) use settings::{delete_user_chat, validate_declaration};

use super::{
    XrpcError, XrpcResult,
    pagination::{Page, next_cursor, page_result},
};
pub(super) use crate::account_state::is_active_local_user as active_actor;
use crate::{
    auth::require_primary_session_did,
    config::Config,
    state::AppState,
    views::{build_profile_basic, get_user_by_actor, visibility::follows},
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
    let mut members = super::actor::parse_multi_param(raw, "members");
    if members.iter().any(|did| !super::record_uri::valid_did(did)) {
        return Err(XrpcError::bad_request("Invalid member DID"));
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
            Ok(Json(page_result("members", profiles, cursor)))
        })
        .await
}
