use super::{Allow, Viewer, active_actor, membership, messages};
use crate::{
    auth::require_primary_session_did,
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header},
    response::IntoResponse,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChatDeclaration {
    pub(super) allow_incoming: Allow,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) allow_group_invites: Option<Allow>,
}

impl Default for ChatDeclaration {
    fn default() -> Self {
        // Only absent records use these defaults. Saved DM-only records still
        // inherit their group invitation policy from allow_incoming.
        Self {
            allow_incoming: Allow::All,
            allow_group_invites: Some(Allow::Following),
        }
    }
}

pub(crate) fn declaration(conn: &Connection, did: &str) -> rusqlite::Result<ChatDeclaration> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT record_json FROM aux_records
         WHERE author_did = ?1 AND collection = 'chat.bsky.actor.declaration' AND rkey = 'self'",
            [did],
            |row| row.get(0),
        )
        .optional()?;
    raw.map(|raw| {
        serde_json::from_str(&raw).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })
    })
    .transpose()
    .map(Option::unwrap_or_default)
}

pub(in crate::xrpc) fn validate_declaration(rkey: &str, record: &Value) -> XrpcResult<()> {
    if rkey != "self" {
        return Err(XrpcError::bad_request(
            "Chat declaration requires record key self",
        ));
    }
    serde_json::from_value::<ChatDeclaration>(record.clone())
        .map_err(|e| XrpcError::bad_request(format!("Invalid chat declaration: {e}")))?;
    Ok(())
}

pub(super) async fn get_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    state
        .db
        .read(move |conn| {
            let active = active_actor(conn, &did)?;
            Ok(Json(json!({
                "chatDisabled": !active,
                "canCreateGroups": active,
                "groupMemberLimit": super::groups::MEMBER_LIMIT,
            })))
        })
        .await
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Include {
    All,
    Follows,
}

#[derive(Deserialize, Serialize)]
struct Channel {
    push: bool,
    include: Include,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            push: true,
            include: Include::All,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Preferences {
    chat: Channel,
    chat_request: Channel,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PreferencesPatch {
    chat: Option<Channel>,
    chat_request: Option<Channel>,
}

fn preferences(conn: &Connection, did: &str) -> XrpcResult<Preferences> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM chat_notification_preferences WHERE did = ?1",
            [did],
            |row| row.get(0),
        )
        .optional()?;
    raw.map(|raw| messages::decode_json(&raw))
        .transpose()
        .map(Option::unwrap_or_default)
}

pub(super) async fn get_preferences(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .read(move |conn| Ok(Json(json!({ "preferences": preferences(conn, &viewer)? }))))
        .await
}

pub(super) async fn put_preferences(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(patch): Json<PreferencesPatch>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .write(move |conn| {
            let old = preferences(conn, &viewer)?;
            let updated = json!(Preferences {
                chat: patch.chat.unwrap_or(old.chat),
                chat_request: patch.chat_request.unwrap_or(old.chat_request),
            });
            conn.execute(
                "INSERT INTO chat_notification_preferences(did, value) VALUES (?1, ?2)
                      ON CONFLICT(did) DO UPDATE SET value = excluded.value",
                params![viewer, updated.to_string()],
            )?;
            Ok(Json(json!({ "preferences": updated })))
        })
        .await
}

pub(super) async fn export(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
) -> XrpcResult<impl IntoResponse> {
    let cfg = state.config;
    let output = state.db.read(move |conn| {
        let mut stmt = conn.prepare("SELECT convo_id FROM chat_members WHERE did = ?1 AND status IN ('accepted', 'request') ORDER BY convo_id")?;
        let mut output = String::new();
        for id in stmt.query_map([&viewer], |row| row.get::<_, String>(0))? {
            let member = membership(conn, &id?, &viewer)?;
            messages::export_convo(conn, &cfg, &viewer, &member, &mut output)?;
        }
        Ok(output)
    }).await?;
    Ok(([(header::CONTENT_TYPE, "application/jsonl")], output))
}

pub(super) async fn request_deletion(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .write(move |conn| {
            conn.execute(
                "INSERT INTO chat_deletion_requests(did) VALUES (?1) ON CONFLICT DO NOTHING",
                [viewer],
            )?;
            Ok(Json(json!({})))
        })
        .await
}

/// Called inside the local `server::account::delete_account` transaction.
pub(in crate::xrpc) fn delete_user_chat(conn: &Connection, did: &str) -> XrpcResult<()> {
    conn.execute(
        "UPDATE chat_messages SET body = NULL WHERE sender_did = ?1",
        [did],
    )?;
    conn.execute(
        "UPDATE chat_members SET status = 'left' WHERE did = ?1",
        [did],
    )?;
    conn.execute(
        "UPDATE chat_join_links SET enabled = 0 WHERE convo_id IN
         (SELECT id FROM chat_conversations WHERE owner_did = ?1)",
        [did],
    )?;
    conn.execute(
        "DELETE FROM chat_events WHERE json_extract(detail, '$.reaction.sender.did') = ?1",
        [did],
    )?;
    conn.execute(
        "DELETE FROM chat_conversations WHERE EXISTS (
            SELECT 1 FROM chat_members m WHERE m.convo_id = chat_conversations.id AND m.did = ?1
         ) AND NOT EXISTS (
            SELECT 1 FROM chat_members m JOIN users u ON u.did = m.did
            WHERE m.convo_id = chat_conversations.id AND m.did != ?1
         )",
        [did],
    )?;
    Ok(())
}

pub(crate) fn profile_declaration(
    conn: &Connection,
    did: &str,
) -> rusqlite::Result<ChatDeclaration> {
    if active_actor(conn, did)? {
        declaration(conn, did)
    } else {
        Ok(ChatDeclaration {
            allow_incoming: Allow::None,
            allow_group_invites: Some(Allow::None),
        })
    }
}
