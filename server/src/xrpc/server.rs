use crate::auth::{
    SCOPE_REFRESH, extract_bearer, hash_password, issue_tokens, normalize_handle,
    require_viewer_did, verify_password, verify_token,
};
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

pub async fn describe_server(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "did": state.config.service_did,
        "availableUserDomains": [format!(".{}", state.config.domain)],
        "inviteCodeRequired": false,
        "phoneVerificationRequired": false,
        "links": {}
    }))
}

#[derive(Debug, Deserialize)]
pub struct CreateAccountInput {
    pub handle: String,
    pub email: Option<String>,
    pub password: Option<String>,
}

pub async fn create_account(
    State(state): State<AppState>,
    Json(body): Json<CreateAccountInput>,
) -> XrpcResult<Json<Value>> {
    let handle = normalize_handle(&body.handle, &state.config.domain);
    if handle.len() < 3 {
        return Err(XrpcError::bad_request("Handle is too short"));
    }
    let password = body
        .password
        .as_deref()
        .filter(|p| p.len() >= 4)
        .ok_or_else(|| XrpcError::bad_request("Password must be at least 4 characters"))?;
    let email = body
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_lowercase);

    let password_hash = hash_password(password).map_err(XrpcError::internal)?;
    let did = format!(
        "did:plc:{}",
        Uuid::new_v4().simple().to_string()[..24].to_lowercase()
    );
    let display_name = handle.split('.').next().unwrap_or(&handle).to_string();
    let now = Utc::now().to_rfc3339();

    let insert_res = state.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO users (did, handle, email, password_hash, display_name, is_external, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
            params![did, handle, email, password_hash, display_name, now],
        )
    });

    if let Err(err) = insert_res {
        return Err(XrpcError::bad_request(format!(
            "Account already exists or invalid input: {err}"
        )));
    }

    let (access_jwt, refresh_jwt) =
        issue_tokens(&did, &state.config.jwt_secret).map_err(XrpcError::internal)?;

    Ok(Json(json!({
        "accessJwt": access_jwt,
        "refreshJwt": refresh_jwt,
        "handle": handle,
        "did": did,
        "active": true
    })))
}

#[derive(Debug, Deserialize)]
pub struct CreateSessionInput {
    pub identifier: String,
    pub password: String,
}

pub async fn create_session(
    State(state): State<AppState>,
    Json(body): Json<CreateSessionInput>,
) -> XrpcResult<Json<Value>> {
    let ident_raw = body
        .identifier
        .trim()
        .trim_start_matches('@')
        .to_lowercase();
    let ident_normalized = normalize_handle(&ident_raw, &state.config.domain);

    let user: Option<(String, String, Option<String>, Option<String>)> =
        state.db.with_conn(|conn| {
            conn.query_row(
                "SELECT did, handle, email, password_hash FROM users
             WHERE is_external = 0
               AND (lower(handle) = ?1 OR lower(handle) = ?2 OR lower(email) = ?1 OR did = ?1)",
                params![ident_raw, ident_normalized],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .ok()
            .flatten()
        });

    let Some((did, handle, email, Some(hash))) = user else {
        return Err(XrpcError::unauthorized("Invalid identifier or password"));
    };

    if !verify_password(&body.password, &hash) {
        return Err(XrpcError::unauthorized("Invalid identifier or password"));
    }

    let (access_jwt, refresh_jwt) =
        issue_tokens(&did, &state.config.jwt_secret).map_err(XrpcError::internal)?;

    Ok(Json(json!({
        "accessJwt": access_jwt,
        "refreshJwt": refresh_jwt,
        "handle": handle,
        "did": did,
        "email": email,
        "emailConfirmed": true,
        "active": true
    })))
}

pub async fn get_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;

    let row: Option<(String, Option<String>)> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT handle, email FROM users WHERE did = ?1",
            params![did],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten()
    });

    let Some((handle, email)) = row else {
        return Err(XrpcError::unauthorized("Session user not found"));
    };

    Ok(Json(json!({
        "handle": handle,
        "did": did,
        "email": email,
        "emailConfirmed": true,
        "active": true
    })))
}

pub async fn refresh_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let token =
        extract_bearer(&headers).ok_or_else(|| XrpcError::unauthorized("Missing refresh token"))?;
    let claims = verify_token(token, &state.config.jwt_secret, SCOPE_REFRESH)
        .ok_or_else(|| XrpcError::unauthorized("Invalid or expired refresh token"))?;

    let handle: Option<String> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT handle FROM users WHERE did = ?1",
            params![claims.sub],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    });
    let Some(handle) = handle else {
        return Err(XrpcError::unauthorized("User not found"));
    };

    let (access_jwt, refresh_jwt) =
        issue_tokens(&claims.sub, &state.config.jwt_secret).map_err(XrpcError::internal)?;

    Ok(Json(json!({
        "accessJwt": access_jwt,
        "refreshJwt": refresh_jwt,
        "handle": handle,
        "did": claims.sub,
        "active": true
    })))
}

pub async fn delete_session() -> Json<Value> {
    Json(json!({}))
}

#[derive(Debug, Deserialize)]
pub struct ResolveHandleQuery {
    pub handle: String,
}

pub async fn resolve_handle(
    State(state): State<AppState>,
    Query(q): Query<ResolveHandleQuery>,
) -> XrpcResult<Json<Value>> {
    let normalized = normalize_handle(&q.handle, &state.config.domain);
    let did: Option<String> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT did FROM users WHERE lower(handle) = lower(?1) OR lower(handle) = lower(?2)",
            params![q.handle, normalized],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    });
    match did {
        Some(d) => Ok(Json(json!({ "did": d }))),
        None => Err(XrpcError::bad_request("Unable to resolve handle")),
    }
}
