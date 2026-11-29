use crate::auth::optional_viewer_did;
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

pub async fn empty_mutes() -> Json<Value> {
    Json(json!({ "mutes": [] }))
}

pub async fn empty_blocks() -> Json<Value> {
    Json(json!({ "blocks": [] }))
}

pub async fn empty_suggestions() -> Json<Value> {
    Json(json!({ "suggestions": [] }))
}

pub async fn empty_starter_packs() -> Json<Value> {
    Json(json!({ "starterPacks": [] }))
}
