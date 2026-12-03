use super::{
    ConvoId, Group, MEMBER_LIMIT, can_add, group, join, member_count, owned, reject_locked,
    system_message,
};
use crate::{
    auth::require_primary_session_did,
    config::Config,
    state::AppState,
    xrpc::{
        XrpcError, XrpcResult,
        chat::{
            ConvoPage, EventDetail, Viewer, convo_view, event, follows, get_view, next_cursor,
            optional_membership, page_json, profile,
        },
        notification::{ChatEventKind, queue_chat_event},
        pagination::{Page, sql_limit},
    },
};
use axum::{
    Json, Router,
    extract::{Query, RawQuery, State},
    http::{HeaderMap, StatusCode},
    routing::{get as query, post},
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) fn writes() -> Router<AppState> {
    Router::new()
        .route("/xrpc/chat.bsky.group.createJoinLink", post(create))
        .route("/xrpc/chat.bsky.group.editJoinLink", post(edit))
        .route("/xrpc/chat.bsky.group.disableJoinLink", post(disable))
        .route("/xrpc/chat.bsky.group.enableJoinLink", post(enable))
        .route("/xrpc/chat.bsky.group.requestJoin", post(request))
        .route("/xrpc/chat.bsky.group.approveJoinRequest", post(approve))
        .route("/xrpc/chat.bsky.group.rejectJoinRequest", post(reject))
        .route("/xrpc/chat.bsky.group.withdrawJoinRequest", post(withdraw))
        .route(
            "/xrpc/chat.bsky.group.updateJoinRequestsRead",
            post(mark_read),
        )
}

pub(super) fn reads() -> Router<AppState> {
    Router::new()
        .route("/xrpc/chat.bsky.group.getJoinLinkPreviews", query(previews))
        .route("/xrpc/chat.bsky.group.listJoinRequests", query(list))
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Rule {
    Anyone,
    FollowedByOwner,
}
impl Rule {
    fn as_str(self) -> &'static str {
        match self {
            Self::Anyone => "anyone",
            Self::FollowedByOwner => "followedByOwner",
        }
    }
}

pub(super) struct Link {
    code: String,
    created_at: String,
    rule: String,
    approval: bool,
    enabled: bool,
}

impl Link {
    pub(super) fn view(&self) -> Value {
        json!({
            "code": self.code,
            "createdAt": self.created_at,
            "joinRule": self.rule,
            "enabledStatus": if self.enabled { "enabled" } else { "disabled" },
            "requireApproval": self.approval,
        })
    }
}

pub(super) fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<Link>> {
    conn.query_row(
        "SELECT code, created_at, join_rule, require_approval, enabled FROM chat_join_links WHERE convo_id = ?1",
        [id],
        |row| Ok(Link { code: row.get(0)?, created_at: row.get(1)?, rule: row.get(2)?, approval: row.get(3)?, enabled: row.get(4)? }),
    ).optional()
}

fn id_for_code(conn: &Connection, code: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT convo_id FROM chat_join_links WHERE code = ?1",
        [code],
        |row| row.get(0),
    )
    .optional()
}

pub(super) fn close_group(conn: &Connection, id: &str) -> XrpcResult<()> {
    conn.execute(
        "UPDATE chat_join_links SET enabled = 0 WHERE convo_id = ?1",
        [id],
    )?;
    let mut stmt =
        conn.prepare("DELETE FROM chat_join_requests WHERE convo_id = ?1 RETURNING did")?;
    let dids = stmt
        .query_map([id], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for did in dids {
        event(
            conn,
            id,
            "logWithdrawOutgoingJoinRequest",
            None,
            None,
            Some(&did),
        )?;
    }
    Ok(())
}

fn no_link() -> XrpcError {
    XrpcError::bad_request_with_code("NoJoinLink", "Group has no join link")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Create {
    convo_id: String,
    join_rule: Rule,
    #[serde(default)]
    require_approval: bool,
}

async fn create(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<Create>,
) -> XrpcResult<Json<Value>> {
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        owned(&tx, &input.convo_id, &viewer)?;
        if get(&tx, &input.convo_id)?.is_some_and(|link| link.enabled) {
            return Err(XrpcError::bad_request_with_code("EnabledJoinLinkAlreadyExists", "Group already has an enabled link"));
        }
        let code = crate::cid::encode_base32_lower(uuid::Uuid::new_v4().as_bytes())[..10].to_owned();
        tx.execute(
            "INSERT INTO chat_join_links(convo_id, code, created_at, join_rule, require_approval)
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(convo_id) DO UPDATE SET
             code = excluded.code, created_at = excluded.created_at, join_rule = excluded.join_rule,
             require_approval = excluded.require_approval, enabled = 1",
            params![input.convo_id, code, Utc::now().to_rfc3339(), input.join_rule.as_str(), input.require_approval],
        )?;
        system_message(&tx, &input.convo_id, &viewer, "CreateJoinLink", json!({}))?;
        let value = get(&tx, &input.convo_id)?.ok_or_else(no_link)?.view();
        tx.commit()?;
        Ok(Json(json!({ "joinLink": value })))
    }).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Edit {
    convo_id: String,
    join_rule: Option<Rule>,
    require_approval: Option<bool>,
}

async fn edit(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<Edit>,
) -> XrpcResult<Json<Value>> {
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        owned(&tx, &input.convo_id, &viewer)?;
        let previous = get(&tx, &input.convo_id)?.ok_or_else(no_link)?;
        let rule = input.join_rule.map(Rule::as_str).unwrap_or(&previous.rule);
        let approval = input.require_approval.unwrap_or(previous.approval);
        if rule != previous.rule || approval != previous.approval {
            tx.execute(
                "UPDATE chat_join_links SET join_rule = ?2, require_approval = ?3 WHERE convo_id = ?1",
                params![input.convo_id, rule, approval],
            )?;
            system_message(&tx, &input.convo_id, &viewer, "EditJoinLink", json!({}))?;
        }
        let value = get(&tx, &input.convo_id)?.ok_or_else(no_link)?.view();
        tx.commit()?;
        Ok(Json(json!({ "joinLink": value })))
    }).await
}

async fn enable(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    set_enabled(state, viewer, input.convo_id, true).await
}

async fn disable(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    set_enabled(state, viewer, input.convo_id, false).await
}

async fn set_enabled(
    state: AppState,
    viewer: String,
    id: String,
    enabled: bool,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            owned(&tx, &id, &viewer)?;
            let mut link = get(&tx, &id)?.ok_or_else(no_link)?;
            if enabled && link.enabled {
                return Err(XrpcError::bad_request_with_code(
                    "LinkAlreadyEnabled",
                    "Link is already enabled",
                ));
            }
            if link.enabled != enabled {
                tx.execute(
                    "UPDATE chat_join_links SET enabled = ?2 WHERE convo_id = ?1",
                    params![id, enabled],
                )?;
                let event = if enabled {
                    "EnableJoinLink"
                } else {
                    "DisableJoinLink"
                };
                system_message(&tx, &id, &viewer, event, json!({}))?;
                link.enabled = enabled;
            }
            tx.commit()?;
            Ok(Json(json!({ "joinLink": link.view() })))
        })
        .await
}

fn requested_at(conn: &Connection, id: &str, viewer: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT requested_at FROM chat_join_requests WHERE convo_id = ?1 AND did = ?2",
        params![id, viewer],
        |row| row.get(0),
    )
    .optional()
}

fn public_group_view(
    conn: &Connection,
    cfg: &Config,
    id: &str,
    group: Group,
    viewer: Option<&str>,
) -> XrpcResult<Value> {
    let mut value = json!({
        "convoId": id,
        "name": group.name,
        "owner": profile(conn, cfg, &group.owner, viewer)?,
        "memberCount": member_count(conn, id)?,
        "memberLimit": MEMBER_LIMIT,
    });
    if let Some(viewer) = viewer
        && let Some(at) = requested_at(conn, id, viewer)?
    {
        value["viewer"] = json!({ "requestedAt": at });
    }
    Ok(value)
}

pub(in crate::xrpc::chat) fn outgoing_view(
    conn: &Connection,
    cfg: &Config,
    id: &str,
    viewer: &str,
) -> XrpcResult<Value> {
    let mut value = public_group_view(conn, cfg, id, group(conn, id)?, Some(viewer))?;
    value["$type"] = json!("chat.bsky.group.defs#joinRequestConvoView");
    Ok(value)
}

pub(in crate::xrpc::chat) fn link_preview(
    conn: &Connection,
    cfg: &Config,
    viewer: Option<&str>,
    code: &str,
    include_convo: bool,
) -> XrpcResult<Value> {
    let invalid =
        || json!({ "$type": "chat.bsky.group.defs#invalidJoinLinkPreviewView", "code": code });
    let Some(id) = id_for_code(conn, code)? else {
        return Ok(invalid());
    };
    let Some(link) = get(conn, &id)? else {
        return Ok(invalid());
    };
    if !link.enabled {
        return Ok(
            json!({ "$type": "chat.bsky.group.defs#disabledJoinLinkPreviewView", "code": code }),
        );
    }
    let group = group(conn, &id)?;
    if let Some(viewer) = viewer
        && super::blocked(conn, viewer, &group.owner)?.is_some()
    {
        return Ok(invalid());
    }
    let mut value = public_group_view(conn, cfg, &id, group, viewer)?;
    value["$type"] = json!("chat.bsky.group.defs#joinLinkPreviewView");
    value["code"] = json!(code);
    value["joinRule"] = json!(link.rule);
    value["requireApproval"] = json!(link.approval);
    if include_convo
        && let Some(viewer) = viewer
        && let Some(member) = optional_membership(conn, &id, viewer)?
    {
        value["convo"] = convo_view(conn, cfg, viewer, &member)?;
    }
    Ok(value)
}

async fn previews(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let viewer = require_primary_session_did(&headers, &state.config.jwt_secret).ok();
    let codes: Vec<_> = raw
        .as_deref()
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| match pair.split_once('=') {
            Some(("codes", code)) => Some(urlencoding::decode(code).map(|s| s.into_owned())),
            _ => None,
        })
        .collect::<Result<_, _>>()
        .map_err(|_| XrpcError::bad_request("Invalid join link code"))?;
    if !(1..=50).contains(&codes.len()) {
        return Err(XrpcError::bad_request("Provide 1–50 join link codes"));
    }
    state
        .db
        .read(move |conn| {
            let viewer = match viewer {
                Some(did) if super::active_actor(conn, &did)? => Some(did),
                _ => None,
            };
            let views = codes
                .iter()
                .map(|code| link_preview(conn, &state.config, viewer.as_deref(), code, true))
                .collect::<XrpcResult<Vec<_>>>()?;
            Ok(Json(json!({ "joinLinkPreviews": views })))
        })
        .await
}

#[derive(Deserialize)]
struct Request {
    code: String,
}

fn member_event(
    conn: &Connection,
    id: &str,
    kind: &str,
    member: &str,
    recipient: &str,
) -> XrpcResult<()> {
    event(
        conn,
        id,
        kind,
        None,
        Some(EventDetail::Member(member.to_owned())),
        Some(recipient),
    )?;
    Ok(())
}

async fn request(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<Request>,
) -> XrpcResult<Json<Value>> {
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let id = id_for_code(&tx, &input.code)?
            .ok_or_else(|| XrpcError::bad_request_with_code("InvalidCode", "Join link was not found"))?;
        let link = get(&tx, &id)?.ok_or_else(no_link)?;
        if !link.enabled {
            return Err(XrpcError::bad_request_with_code("LinkDisabled", "Join link is disabled"));
        }
        let group = group(&tx, &id)?;
        reject_locked(&group)?;
        if super::blocked(&tx, &viewer, &group.owner)?.is_some()
            || tx.query_row("SELECT EXISTS(SELECT 1 FROM chat_kicked_members WHERE convo_id = ?1 AND did = ?2)",
                params![id, viewer], |row| row.get::<_, bool>(0))?
        {
            return Err(XrpcError::bad_request_with_code("UserKicked", "Group cannot be joined"));
        }
        let member = optional_membership(&tx, &id, &viewer)?;
        if member.is_none() && link.rule == Rule::FollowedByOwner.as_str() && !follows(&tx, &group.owner, &viewer)? {
            return Err(XrpcError::bad_request_with_code("FollowRequired", "Group owner must follow the requester"));
        }
        let value = if let Some(member) = member {
            if member.status == "request" {
                tx.execute(
                    "UPDATE chat_members SET status = 'accepted' WHERE convo_id = ?1 AND did = ?2",
                    params![id, viewer],
                )?;
                event(&tx, &id, "logAcceptConvo", None, None, Some(&viewer))?;
            }
            json!({ "status": "joined", "convo": get_view(&tx, &state.config, &viewer, &id)?["convo"] })
        } else if link.approval {
            can_add(&tx, &id)?;
            if tx.execute(
                "INSERT INTO chat_join_requests(convo_id, did, requested_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO NOTHING",
                params![id, viewer, Utc::now().to_rfc3339()],
            )? > 0 {
                member_event(&tx, &id, "logIncomingJoinRequest", &viewer, &group.owner)?;
                event(&tx, &id, "logOutgoingJoinRequest", None, None, Some(&viewer))?;
            }
            json!({ "status": "pending" })
        } else {
            join(&tx, &id, &viewer, None, "accepted")?;
            system_message(&tx, &id, &viewer, "MemberJoin", json!({
                "role": "member", "member": { "did": viewer }
            }))?;
            json!({ "status": "joined", "convo": get_view(&tx, &state.config, &viewer, &id)?["convo"] })
        };
        tx.commit()?;
        Ok(Json(value))
    }).await
}

async fn list(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Query(q): Query<ConvoPage>,
) -> XrpcResult<Json<Value>> {
    let limit = Page::checked_limit(q.limit)?;
    state
        .db
        .read(move |conn| {
            owned(conn, &q.convo_id, &viewer)?;
            let mut stmt = conn.prepare(
                "SELECT did, requested_at FROM chat_join_requests
             WHERE convo_id = ?1 AND (?2 IS NULL OR did > ?2) ORDER BY did LIMIT ?3",
            )?;
            let mut rows = stmt
                .query_map(params![q.convo_id, q.cursor, sql_limit(limit + 1)], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let cursor = next_cursor(&mut rows, limit, |(did, _)| did.clone());
            let items = rows
                .into_iter()
                .map(|(did, at)| {
                    Ok(json!({
                        "convoId": q.convo_id,
                        "requestedAt": at,
                        "requestedBy": profile(conn, &state.config, &did, Some(&viewer))?,
                    }))
                })
                .collect::<XrpcResult<Vec<Value>>>()?;
            Ok(Json(page_json("requests", items, cursor)))
        })
        .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Decision {
    convo_id: String,
    member: String,
}

async fn approve(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<Decision>,
) -> XrpcResult<Json<Value>> {
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        reject_locked(&owned(&tx, &input.convo_id, &viewer)?)?;
        if requested_at(&tx, &input.convo_id, &input.member)?.is_none() {
            return Err(XrpcError::bad_request("Join request was not found"));
        }
        if !super::active_actor(&tx, &input.member)?
            || super::blocked(&tx, &viewer, &input.member)?.is_some()
        {
            return Err(XrpcError::bad_request("Requester is unavailable"));
        }
        join(&tx, &input.convo_id, &input.member, None, "accepted")?;
        let rev = system_message(&tx, &input.convo_id, &viewer, "MemberJoin", json!({
            "role": "member", "member": { "did": input.member }, "approvedBy": { "did": viewer }
        }))?;
        queue_chat_event(&tx, rev, &viewer, &input.member, ChatEventKind::Added)?;
        member_event(&tx, &input.convo_id, "logApproveJoinRequest", &input.member, &viewer)?;
        let value = get_view(&tx, &state.config, &viewer, &input.convo_id)?;
        tx.commit()?;
        Ok(Json(value))
    }).await
}

async fn reject(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<Decision>,
) -> XrpcResult<StatusCode> {
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            owned(&tx, &input.convo_id, &viewer)?;
            if remove_request(&tx, &input.convo_id, &input.member)? {
                member_event(
                    &tx,
                    &input.convo_id,
                    "logRejectJoinRequest",
                    &input.member,
                    &viewer,
                )?;
                let rev = event(
                    &tx,
                    &input.convo_id,
                    "logWithdrawOutgoingJoinRequest",
                    None,
                    None,
                    Some(&input.member),
                )?;
                queue_chat_event(
                    &tx,
                    rev,
                    &viewer,
                    &input.member,
                    ChatEventKind::JoinRequestRejected,
                )?;
            }
            tx.commit()?;
            Ok(StatusCode::NO_CONTENT)
        })
        .await
}

async fn withdraw(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let group = group(&tx, &input.convo_id)?;
            if !remove_request(&tx, &input.convo_id, &viewer)? {
                return Err(XrpcError::bad_request_with_code(
                    "InvalidJoinRequest",
                    "Join request was not found",
                ));
            }
            member_event(
                &tx,
                &input.convo_id,
                "logWithdrawIncomingJoinRequest",
                &viewer,
                &group.owner,
            )?;
            event(
                &tx,
                &input.convo_id,
                "logWithdrawOutgoingJoinRequest",
                None,
                None,
                Some(&viewer),
            )?;
            tx.commit()?;
            Ok(Json(json!({})))
        })
        .await
}

fn remove_request(conn: &Connection, id: &str, did: &str) -> rusqlite::Result<bool> {
    conn.execute(
        "DELETE FROM chat_join_requests WHERE convo_id = ?1 AND did = ?2",
        params![id, did],
    )
    .map(|rows| rows > 0)
}

async fn mark_read(
    State(state): State<AppState>,
    Viewer(viewer): Viewer,
    Json(input): Json<ConvoId>,
) -> XrpcResult<StatusCode> {
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            owned(&tx, &input.convo_id, &viewer)?;
            if tx.execute(
                "UPDATE chat_join_requests SET is_read = 1 WHERE convo_id = ?1 AND is_read = 0",
                [&input.convo_id],
            )? > 0
            {
                event(
                    &tx,
                    &input.convo_id,
                    "logReadJoinRequests",
                    None,
                    None,
                    Some(&viewer),
                )?;
            }
            tx.commit()?;
            Ok(StatusCode::NO_CONTENT)
        })
        .await
}
