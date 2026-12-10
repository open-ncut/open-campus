//! Thin XRPC HTTP adapter over [`crate::invite`].

use crate::{
    auth::require_primary_session_did,
    invite::{
        CreateInviteResponse, InviteStatusResponse, ValidateInviteResponse, create_user_invite,
        get_user_status, require_active_local_user, revoke_user_invite, validate_code,
    },
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::HeaderMap,
    routing::{get, post},
};
use chrono::Utc;
use rusqlite::TransactionBehavior;
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) fn read_routes() -> Router<AppState> {
    Router::new().route("/xrpc/app.openncut.invite.getStatus", get(get_status))
}

pub(crate) fn authenticated_write_routes() -> Router<AppState> {
    Router::new()
        .route("/xrpc/app.openncut.invite.create", post(create_invite))
        .route("/xrpc/app.openncut.invite.revoke", post(revoke_invite))
}

pub(crate) fn probe_routes() -> Router<AppState> {
    Router::new().route("/xrpc/app.openncut.invite.validate", post(validate_invite))
}

#[derive(Debug, Default, Deserialize)]
pub struct GetStatusQuery {
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

pub async fn get_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<GetStatusQuery>,
) -> XrpcResult<Json<InviteStatusResponse>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    let now = Utc::now();

    let response = state
        .db
        .read(move |conn| -> XrpcResult<InviteStatusResponse> {
            let actor = require_active_local_user(conn, &viewer_did)?;
            get_user_status(conn, &actor, now, query.limit, query.cursor.as_deref())
        })
        .await?;

    Ok(Json(response))
}

pub async fn create_invite(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<CreateInviteResponse>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    let config = state.config.clone();
    let now = Utc::now();

    let response = state
        .db
        .write(move |conn| -> XrpcResult<CreateInviteResponse> {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let actor = require_active_local_user(&tx, &viewer_did)?;
            let created = create_user_invite(&tx, &config, &actor, now)?;
            tx.commit()?;
            Ok(created)
        })
        .await?;

    Ok(Json(response))
}

#[derive(Debug, Deserialize)]
pub struct RevokeInviteInput {
    pub id: String,
}

pub async fn revoke_invite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RevokeInviteInput>,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    let id = body.id.trim().to_owned();
    if id.is_empty() {
        return Err(XrpcError::bad_request("Invite code id is required"));
    }
    let now = Utc::now();

    state
        .db
        .write(move |conn| -> XrpcResult<()> {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let actor = require_active_local_user(&tx, &viewer_did)?;
            revoke_user_invite(&tx, &actor, &id, now)?;
            tx.commit()?;
            Ok(())
        })
        .await?;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
pub struct ValidateInviteInput {
    pub code: String,
}

pub async fn validate_invite(
    State(state): State<AppState>,
    Json(body): Json<ValidateInviteInput>,
) -> XrpcResult<Json<ValidateInviteResponse>> {
    let config = state.config.clone();
    let raw_code = body.code;
    let now = Utc::now();

    let response = state
        .db
        .read(move |conn| validate_code(conn, &config, &raw_code, now))
        .await?;

    Ok(Json(response))
}
