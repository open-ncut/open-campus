use super::pagination::{Page, next_cursor, time_key};
use crate::auth::{optional_viewer_did, require_viewer_did};
use crate::state::AppState;
use crate::views::{build_profile_basic, get_user_by_actor, row_to_user};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
pub struct GraphQuery {
    pub actor: String,
    pub limit: Option<usize>,
}

pub async fn get_follows(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GraphQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(50).min(100) as i64;

    let res = state.db.with_conn(|conn| {
        let user = get_user_by_actor(conn, &q.actor).ok()??;
        let subject = build_profile_basic(conn, &state.config, &user, viewer.as_deref());
        let mut stmt = conn
            .prepare(
                "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url, u.banner_url, u.created_at
                 FROM follows f JOIN users u ON u.did = f.followee_did
                 WHERE f.follower_did = ?1
                 ORDER BY f.created_at DESC
                 LIMIT ?2",
            )
            .ok()?;
        let follows: Vec<Value> = stmt
            .query_map(params![user.did, limit], row_to_user)
            .ok()?
            .filter_map(Result::ok)
            .map(|u| build_profile_basic(conn, &state.config, &u, viewer.as_deref()))
            .collect();
        Some(json!({ "subject": subject, "follows": follows }))
    });

    match res {
        Some(v) => Ok(Json(v)),
        None => Err(XrpcError::not_found("Actor not found")),
    }
}

pub async fn get_followers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GraphQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(50).min(100) as i64;

    let res = state.db.with_conn(|conn| {
        let user = get_user_by_actor(conn, &q.actor).ok()??;
        let subject = build_profile_basic(conn, &state.config, &user, viewer.as_deref());
        let mut stmt = conn
            .prepare(
                "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url, u.banner_url, u.created_at
                 FROM follows f JOIN users u ON u.did = f.follower_did
                 WHERE f.followee_did = ?1
                 ORDER BY f.created_at DESC
                 LIMIT ?2",
            )
            .ok()?;
        let followers: Vec<Value> = stmt
            .query_map(params![user.did, limit], row_to_user)
            .ok()?
            .filter_map(Result::ok)
            .map(|u| build_profile_basic(conn, &state.config, &u, viewer.as_deref()))
            .collect();
        Some(json!({ "subject": subject, "followers": followers }))
    });

    match res {
        Some(v) => Ok(Json(v)),
        None => Err(XrpcError::not_found("Actor not found")),
    }
}

pub async fn empty_lists() -> Json<Value> {
    Json(json!({ "lists": [] }))
}

pub async fn empty_suggestions() -> Json<Value> {
    Json(json!({ "suggestions": [] }))
}

pub async fn empty_starter_packs() -> Json<Value> {
    Json(json!({ "starterPacks": [] }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MuteInput {
    actor: String,
    #[serde(default)]
    only_reposts: bool,
    #[serde(default)]
    only_quoteposts: bool,
}

pub(super) async fn mute_actor(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<MuteInput>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    state.db.with_conn(|conn| -> XrpcResult<_> {
        let subject = get_user_by_actor(conn, &input.actor)?
            .ok_or_else(|| XrpcError::not_found("Actor not found"))?;
        if subject.did == viewer {
            return Err(XrpcError::bad_request("Cannot mute yourself"));
        }
        conn.execute(
            "INSERT INTO mutes(user_did, subject_did, only_reposts, only_quoteposts, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(user_did, subject_did) DO UPDATE SET
            only_reposts = excluded.only_reposts, only_quoteposts = excluded.only_quoteposts",
            params![
                viewer,
                subject.did,
                input.only_reposts,
                input.only_quoteposts,
                chrono::Utc::now().to_rfc3339()
            ],
        )?;
        Ok(Json(json!({})))
    })
}

#[derive(Deserialize)]
pub(super) struct ActorInput {
    actor: String,
}

pub(super) async fn unmute_actor(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ActorInput>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    state.db.with_conn(|conn| -> XrpcResult<_> {
        if let Some(subject) = get_user_by_actor(conn, &input.actor)? {
            conn.execute(
                "DELETE FROM mutes WHERE user_did = ?1 AND subject_did = ?2",
                params![viewer, subject.did],
            )?;
        }
        Ok(Json(json!({})))
    })
}

enum RelationList {
    Mutes,
    Blocks,
}

fn relation_page(
    state: &AppState,
    headers: HeaderMap,
    page: Page,
    list: RelationList,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let limit = Page::checked_limit(page.limit)?;
    let after = page
        .cursor
        .as_deref()
        .map(|key| {
            key.split_once('|')
                .filter(|(ts, did)| {
                    chrono::DateTime::parse_from_rfc3339(ts).is_ok()
                        && super::record_uri::valid_did(did)
                })
                .ok_or_else(|| XrpcError::bad_request("Invalid graph cursor"))
        })
        .transpose()?;
    let (name, subject, owner, scope) = match list {
        RelationList::Mutes => (
            "mutes",
            "subject_did",
            "user_did",
            "AND r.only_reposts = 0 AND r.only_quoteposts = 0",
        ),
        RelationList::Blocks => ("blocks", "blocked_did", "blocker_did", ""),
    };
    state.db.with_conn(|conn| {
        let seek = if after.is_some() {
            format!("AND (r.created_at, r.{subject}) < (?3, ?4)")
        } else {
            String::new()
        };
        let sql = format!(
            "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url,
                    u.banner_url, u.created_at, r.created_at
             FROM {name} r JOIN users u ON u.did = r.{subject}
             WHERE r.{owner} = ?1 {scope} {seek}
             ORDER BY r.created_at DESC, r.{subject} DESC LIMIT ?2"
        );
        let mut stmt = conn.prepare(&sql)?;
        let read = |r: &rusqlite::Row| Ok((row_to_user(r)?, r.get::<_, String>(8)?));
        let rows = match after {
            Some((ts, did)) => stmt.query_map(params![viewer, limit + 1, ts, did], read)?,
            None => stmt.query_map(params![viewer, limit + 1], read)?,
        };
        let mut rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        let cursor = next_cursor(&mut rows, limit, |(user, ts)| time_key(ts, &user.did));
        let profiles: Vec<_> = rows
            .iter()
            .map(|(user, _)| build_profile_basic(conn, &state.config, user, Some(&viewer)))
            .collect();
        let mut result = json!({name: profiles});
        if let Some(cursor) = cursor {
            result["cursor"] = json!(cursor);
        }
        Ok(Json(result))
    })
}

pub(super) async fn get_mutes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> XrpcResult<Json<Value>> {
    relation_page(&state, headers, page, RelationList::Mutes)
}

pub(super) async fn get_blocks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> XrpcResult<Json<Value>> {
    relation_page(&state, headers, page, RelationList::Blocks)
}
