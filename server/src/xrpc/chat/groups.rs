mod links;

pub(super) use links::{link_preview, outgoing_view};

use super::{
    Allow, ConvoId, Membership, Viewer, active_actor, declaration, event, follows, get_view,
    invalid_convo, membership, messages, next_cursor, page_result, profile,
};
use crate::{
    config::Config,
    state::AppState,
    xrpc::{
        XrpcError, XrpcResult,
        notification::{ChatEventKind, queue_chat_event},
        pagination::{Page, sql_limit, sql_usize},
        record_uri,
    },
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post},
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use unicode_segmentation::UnicodeSegmentation;

pub(super) const MEMBER_LIMIT: usize = 100;

pub(super) fn routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/xrpc/chat.bsky.group.createGroup", post(create))
        .route("/xrpc/chat.bsky.group.editGroup", post(edit))
        .route("/xrpc/chat.bsky.group.addMembers", post(add_members))
        .route("/xrpc/chat.bsky.group.removeMembers", post(remove_members))
        .route("/xrpc/chat.bsky.convo.lockConvo", post(lock))
        .route("/xrpc/chat.bsky.convo.unlockConvo", post(unlock))
        .merge(links::writes())
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_write,
        ))
        .route("/xrpc/chat.bsky.group.listMutualGroups", get(mutual))
        .merge(links::reads())
}

struct Group {
    owner: String,
    name: String,
    created_at: String,
    locked: bool,
    owner_exists: bool,
    owner_active: bool,
}

fn group(conn: &Connection, id: &str) -> XrpcResult<Group> {
    conn.query_row(
        "SELECT c.owner_did, c.name, c.created_at, c.locked,
                u.did IS NOT NULL AND m.did IS NOT NULL,
                COALESCE(u.lifecycle_state = 'active', 0)
         FROM chat_conversations c
         LEFT JOIN users u ON u.did = c.owner_did
         LEFT JOIN chat_members m ON m.convo_id = c.id AND m.did = c.owner_did AND m.status = 'accepted'
         WHERE c.id = ?1 AND c.owner_did IS NOT NULL",
        [id],
        |row| {
            Ok(Group {
                owner: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
                locked: row.get(3)?,
                owner_exists: row.get(4)?,
                owner_active: row.get(5)?,
            })
        },
    )
    .optional()?
    .ok_or_else(invalid_convo)
}

fn owned(conn: &Connection, id: &str, viewer: &str) -> XrpcResult<Group> {
    membership(conn, id, viewer)?;
    let group = group(conn, id)?;
    if group.owner != viewer {
        return Err(XrpcError::bad_request_with_code(
            "InsufficientRole",
            "Only the group owner may do this",
        ));
    }
    Ok(group)
}

fn reject_locked(group: &Group) -> XrpcResult<()> {
    if group.locked || !group.owner_active || !group.owner_exists {
        return Err(XrpcError::bad_request_with_code(
            "ConvoLocked",
            "Conversation is locked",
        ));
    }
    Ok(())
}

pub(super) fn can_send(conn: &Connection, member: &Membership) -> XrpcResult<()> {
    reject_locked(&group(conn, &member.id)?)?;
    if member.status != "accepted" {
        return Err(XrpcError::bad_request_with_code(
            "InvalidConvo",
            "Accept the group invitation first",
        ));
    }
    Ok(())
}

fn member_count(conn: &Connection, id: &str) -> rusqlite::Result<usize> {
    let count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM chat_members WHERE convo_id = ?1 AND status IN ('accepted', 'request')",
        [id], |row| row.get(0),
    )?;
    sql_usize(count, 0)
}

pub(super) fn view(conn: &Connection, id: &str, viewer: &str) -> XrpcResult<Value> {
    let group = group(conn, id)?;
    let mut value = json!({
        "$type": "chat.bsky.convo.defs#groupConvo",
        "name": group.name,
        "createdAt": group.created_at,
        "lockStatus": if !group.owner_exists { "locked-permanently" }
                      else if group.locked || !group.owner_active { "locked" }
                      else { "unlocked" },
        "lockStatusModerationOverride": !group.owner_active,
        "memberCount": member_count(conn, id)?,
        "memberLimit": MEMBER_LIMIT,
    });
    if let Some(link) = links::get(conn, id)? {
        value["joinLink"] = link.view();
    }
    if group.owner == viewer {
        let (total, unread): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), COUNT(*) FILTER (WHERE is_read = 0) FROM chat_join_requests WHERE convo_id = ?1",
            [id], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        value["joinRequestCount"] = json!(total.min(21));
        value["unreadJoinRequestCount"] = json!(unread);
    }
    Ok(value)
}

pub(super) fn members(
    conn: &Connection,
    cfg: &Config,
    id: &str,
    viewer: &str,
) -> rusqlite::Result<Vec<Value>> {
    let mut stmt = conn.prepare(
        "SELECT m.did, c.owner_did = m.did, m.added_by FROM chat_members m
         JOIN chat_conversations c ON c.id = m.convo_id
         WHERE m.convo_id = ?1 AND m.status IN ('accepted', 'request') ORDER BY m.did",
    )?;
    stmt.query_map([id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, bool>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?
    .map(|row| {
        let (did, owner, added_by) = row?;
        let mut member = profile(conn, cfg, &did, Some(viewer))?;
        member["kind"] = json!({
            "$type": "chat.bsky.actor.defs#groupConvoMember",
            "role": if owner { "owner" } else { "member" }
        });
        if let Some(added_by) = added_by {
            let mut added_by = profile(conn, cfg, &added_by, Some(viewer))?;
            added_by.as_object_mut().unwrap().remove("kind");
            member["kind"]["addedBy"] = added_by;
        }
        Ok(member)
    })
    .collect()
}

pub(super) fn related_profiles(
    conn: &Connection,
    cfg: &Config,
    id: &str,
    viewer: &str,
    data: &Value,
) -> rusqlite::Result<Vec<Value>> {
    let users = [
        "member",
        "addedBy",
        "approvedBy",
        "removedBy",
        "lockedBy",
        "unlockedBy",
    ]
    .into_iter()
    .filter_map(|field| data[field]["did"].as_str())
    .collect::<BTreeSet<_>>();
    users
        .into_iter()
        .map(|did| past_or_member(conn, cfg, id, viewer, did))
        .collect()
}

pub(super) fn past_or_member(
    conn: &Connection,
    cfg: &Config,
    id: &str,
    viewer: &str,
    did: &str,
) -> rusqlite::Result<Value> {
    let role: Option<bool> = conn.query_row(
        "SELECT c.owner_did = m.did FROM chat_members m JOIN chat_conversations c ON c.id = m.convo_id
         WHERE m.convo_id = ?1 AND m.did = ?2 AND m.status IN ('accepted', 'request')",
        params![id, did], |row| row.get(0),
    ).optional()?;
    let mut value = profile(conn, cfg, did, Some(viewer))?;
    value["kind"] = match role {
        Some(owner) => json!({
            "$type": "chat.bsky.actor.defs#groupConvoMember",
            "role": if owner { "owner" } else { "member" }
        }),
        None => json!({ "$type": "chat.bsky.actor.defs#pastGroupConvoMember" }),
    };
    Ok(value)
}

fn name(value: &str) -> XrpcResult<&str> {
    let name = value.trim();
    if name.is_empty() || name.len() > 500 || name.graphemes(true).take(51).count() > 50 {
        return Err(XrpcError::bad_request(
            "Group name must contain 1–50 graphemes and at most 500 bytes",
        ));
    }
    Ok(name)
}

fn blocked(
    conn: &Connection,
    viewer: &str,
    subject: &str,
) -> rusqlite::Result<Option<&'static str>> {
    use crate::views::visibility::actor_blocking;

    if actor_blocking(conn, subject, viewer)? {
        return Ok(Some("BlockedActor"));
    }
    if actor_blocking(conn, viewer, subject)? {
        return Ok(Some("BlockedSubject"));
    }
    Ok(None)
}

fn invitability(conn: &Connection, viewer: &str, candidate: &str) -> XrpcResult<()> {
    if !record_uri::valid_did(candidate) || !active_actor(conn, candidate)? {
        return Err(XrpcError::bad_request_with_code(
            "RecipientNotFound",
            "Recipient is unavailable",
        ));
    }
    if let Some(code) = blocked(conn, viewer, candidate)? {
        return Err(XrpcError::bad_request_with_code(
            code,
            "A block prevents invitations",
        ));
    }
    let settings = declaration(conn, candidate)?;
    match settings
        .allow_group_invites
        .unwrap_or(settings.allow_incoming)
    {
        Allow::None => Err(XrpcError::bad_request_with_code(
            "UserForbidsGroups",
            "Recipient does not allow invitations",
        )),
        Allow::Following if !follows(conn, candidate, viewer)? => {
            Err(XrpcError::bad_request_with_code(
                "NotFollowedBySender",
                "Recipient only accepts invitations from followed accounts",
            ))
        }
        _ => Ok(()),
    }
}

fn can_add(conn: &Connection, id: &str) -> XrpcResult<()> {
    if member_count(conn, id)? >= MEMBER_LIMIT {
        return Err(XrpcError::bad_request_with_code(
            "MemberLimitReached",
            "Group member limit reached",
        ));
    }
    Ok(())
}

fn join(
    conn: &Connection,
    id: &str,
    did: &str,
    by: Option<&str>,
    status: &str,
) -> XrpcResult<bool> {
    if super::optional_membership(conn, id, did)?.is_some() {
        return Ok(false);
    }
    can_add(conn, id)?;
    let latest = messages::latest(conn, id)?;
    conn.execute(
        "INSERT INTO chat_members(convo_id, did, status, visible_after, read_through, added_by)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5) ON CONFLICT(convo_id, did) DO UPDATE SET
            status = excluded.status, visible_after = excluded.visible_after,
            read_through = excluded.read_through, added_by = excluded.added_by",
        params![id, did, status, latest, by],
    )?;
    conn.execute(
        "DELETE FROM chat_join_requests WHERE convo_id = ?1 AND did = ?2",
        params![id, did],
    )?;
    event(conn, id, "logBeginConvo", None, None, Some(did))?;
    Ok(true)
}

fn invite(conn: &Connection, id: &str, viewer: &str, did: &str) -> XrpcResult<bool> {
    if did == viewer || super::optional_membership(conn, id, did)?.is_some() {
        return Ok(false);
    }
    invitability(conn, viewer, did)?;
    join(conn, id, did, Some(viewer), "request")?;
    conn.execute(
        "DELETE FROM chat_kicked_members WHERE convo_id = ?1 AND did = ?2",
        params![id, did],
    )?;
    let rev = system_message(
        conn,
        id,
        viewer,
        "AddMember",
        json!({
            "role": "member", "member": { "did": did }, "addedBy": { "did": viewer }
        }),
    )?;
    queue_chat_event(conn, rev, viewer, did, ChatEventKind::Added)?;
    Ok(true)
}

fn system_message(
    conn: &Connection,
    id: &str,
    actor: &str,
    event_name: &str,
    mut data: Value,
) -> XrpcResult<i64> {
    data["$type"] = json!(format!(
        "chat.bsky.convo.defs#systemMessageData{event_name}"
    ));
    let seq: i64 = conn.query_row(
        "INSERT INTO chat_messages(convo_id, sender_did, sent_at, system_json)
         VALUES (?1, ?2, ?3, ?4) RETURNING seq",
        params![id, actor, Utc::now().to_rfc3339(), data.to_string()],
        |row| row.get(0),
    )?;
    let rev = event(conn, id, &format!("log{event_name}"), Some(seq), None, None)?;
    conn.execute(
        "UPDATE chat_messages SET rev = ?2 WHERE seq = ?1",
        params![seq, rev],
    )?;
    Ok(rev)
}

#[derive(Deserialize)]
struct Create {
    name: String,
    members: BTreeSet<String>,
}

async fn create(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<Create>,
) -> XrpcResult<Json<Value>> {
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let name = name(&input.name)?;
        let id = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO chat_conversations(id, name, owner_did, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, viewer, Utc::now().to_rfc3339()],
        )?;
        join(&tx, &id, &viewer, None, "accepted")?;
        for did in input.members {
            invite(&tx, &id, &viewer, &did)?;
        }
        let value = get_view(&tx, &state.config, &viewer, &id)?;
        tx.commit()?;
        Ok(Json(value))
    }).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Edit {
    convo_id: String,
    name: String,
}

async fn edit(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<Edit>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let group = owned(&tx, &input.convo_id, &viewer)?;
            reject_locked(&group)?;
            let name = name(&input.name)?;
            if group.name != name {
                tx.execute(
                    "UPDATE chat_conversations SET name = ?2 WHERE id = ?1",
                    params![input.convo_id, name],
                )?;
                system_message(
                    &tx,
                    &input.convo_id,
                    &viewer,
                    "EditGroup",
                    json!({ "newName": name, "oldName": group.name }),
                )?;
            }
            let value = get_view(&tx, &state.config, &viewer, &input.convo_id)?;
            tx.commit()?;
            Ok(Json(value))
        })
        .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MembersInput {
    convo_id: String,
    members: BTreeSet<String>,
}

async fn add_members(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<MembersInput>,
) -> XrpcResult<Json<Value>> {
    if input.members.is_empty() || input.members.len() >= MEMBER_LIMIT {
        return Err(XrpcError::bad_request("Provide 1–99 members"));
    }
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            reject_locked(&owned(&tx, &input.convo_id, &viewer)?)?;
            let mut added = Vec::new();
            for did in input.members {
                if invite(&tx, &input.convo_id, &viewer, &did)? {
                    added.push(past_or_member(
                        &tx,
                        &state.config,
                        &input.convo_id,
                        &viewer,
                        &did,
                    )?);
                }
            }
            let mut value = get_view(&tx, &state.config, &viewer, &input.convo_id)?;
            value["addedMembers"] = json!(added);
            tx.commit()?;
            Ok(Json(value))
        })
        .await
}

fn remove(conn: &Connection, id: &str, did: &str) -> XrpcResult<i64> {
    conn.execute(
        "DELETE FROM chat_members WHERE convo_id = ?1 AND did = ?2",
        params![id, did],
    )?;
    Ok(event(conn, id, "logLeaveConvo", None, None, Some(did))?)
}

pub(super) fn leave(conn: &Connection, id: &str, viewer: &str) -> XrpcResult<i64> {
    let group = group(conn, id)?;
    if group.owner != viewer {
        let rev = remove(conn, id, viewer)?;
        system_message(
            conn,
            id,
            viewer,
            "MemberLeave",
            json!({ "member": { "did": viewer } }),
        )?;
        return Ok(rev);
    }
    if !group.locked {
        return Err(XrpcError::bad_request_with_code(
            "OwnerCannotLeave",
            "Lock the group before leaving",
        ));
    }
    let rev = remove(conn, id, viewer)?;
    links::close_group(conn, id)?;
    system_message(
        conn,
        id,
        viewer,
        "LockConvoPermanently",
        json!({ "lockedBy": { "did": viewer } }),
    )?;
    Ok(rev)
}

async fn remove_members(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<MembersInput>,
) -> XrpcResult<Json<Value>> {
    if input.members.is_empty() || input.members.contains(&viewer) {
        return Err(XrpcError::bad_request(
            "Provide members other than the owner",
        ));
    }
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        owned(&tx, &input.convo_id, &viewer)?;
        for did in input.members {
            if let Some(member) = super::optional_membership(&tx, &input.convo_id, &did)? {
                let rev = remove(&tx, &input.convo_id, &did)?;
                tx.execute(
                    "INSERT INTO chat_kicked_members(convo_id, did) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
                    params![input.convo_id, did],
                )?;
                system_message(&tx, &input.convo_id, &viewer, "RemoveMember",
                    json!({ "member": { "did": did }, "removedBy": { "did": viewer } }))?;
                if !member.muted {
                    queue_chat_event(&tx, rev, &viewer, &did, ChatEventKind::Removed {
                        was_request: member.status == "request",
                    })?;
                }
            }
        }
        let value = get_view(&tx, &state.config, &viewer, &input.convo_id)?;
        tx.commit()?;
        Ok(Json(value))
    }).await
}

async fn lock(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    set_lock(state, viewer, input.convo_id, true).await
}

async fn unlock(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    set_lock(state, viewer, input.convo_id, false).await
}

async fn set_lock(
    state: AppState,
    viewer: String,
    id: String,
    locked: bool,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let group = owned(&tx, &id, &viewer)?;
            if group.locked != locked {
                tx.execute(
                    "UPDATE chat_conversations SET locked = ?2 WHERE id = ?1",
                    params![id, locked],
                )?;
                let (name, field) = if locked {
                    ("LockConvo", "lockedBy")
                } else {
                    ("UnlockConvo", "unlockedBy")
                };
                system_message(
                    &tx,
                    &id,
                    &viewer,
                    name,
                    json!({ (field): { "did": viewer } }),
                )?;
            }
            let value = get_view(&tx, &state.config, &viewer, &id)?;
            tx.commit()?;
            Ok(Json(value))
        })
        .await
}

#[derive(Deserialize)]
struct Mutual {
    subject: String,
    limit: Option<usize>,
    cursor: Option<String>,
}

async fn mutual(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(q): Query<Mutual>,
) -> XrpcResult<Json<Value>> {
    let limit = Page::checked_limit(q.limit)?;
    state
        .db
        .read(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT c.id FROM chat_conversations c
             JOIN chat_members a ON a.convo_id = c.id JOIN chat_members b ON b.convo_id = c.id
             WHERE c.owner_did IS NOT NULL AND a.did = ?1 AND b.did = ?2
               AND a.status = 'accepted' AND b.status = 'accepted' AND (?3 IS NULL OR c.id > ?3)
             ORDER BY c.id LIMIT ?4",
            )?;
            let mut ids = stmt
                .query_map(
                    params![viewer, q.subject, q.cursor, sql_limit(limit + 1)],
                    |row| row.get::<_, String>(0),
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let cursor = next_cursor(&mut ids, limit, Clone::clone);
            let convos = ids
                .into_iter()
                .map(|id| {
                    super::convo_view(
                        conn,
                        &state.config,
                        &viewer,
                        &membership(conn, &id, &viewer)?,
                    )
                })
                .collect::<XrpcResult<Vec<_>>>()?;
            Ok(Json(page_result("convos", convos, cursor)))
        })
        .await
}
