use crate::auth::{
    SCOPE_REFRESH, decode_any_token, extract_bearer, hash_password, issue_tokens,
    issue_tokens_with_flags, normalize_handle, require_primary_session_did, require_viewer_did,
    revoke_session, try_revoke_jti, validate_handle, verify_password, verify_token,
};
use crate::plc::{
    append_plc_handle_update, build_service_did_doc, create_plc_identity, resolve_plc_audit_log,
    resolve_plc_did_doc,
};
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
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

pub async fn serve_well_known_did(State(state): State<AppState>) -> Json<Value> {
    Json(build_service_did_doc(&state.config))
}

pub async fn serve_well_known_atproto_did(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Response> {
    let raw_host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if raw_host.is_empty() {
        return Err(XrpcError::not_found("Missing Host header"));
    }
    let did: Option<String> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT did FROM users WHERE lower(handle) = ?1",
            params![raw_host],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
        .or_else(|| {
            conn.query_row(
                "SELECT did FROM handle_aliases WHERE lower(old_handle) = ?1",
                params![raw_host],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
        })
    });
    let Some(did) = did else {
        return Err(XrpcError::not_found("Handle not found"));
    };
    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        did,
    )
        .into_response())
}

pub async fn serve_plc_did_doc(
    State(state): State<AppState>,
    Path(did): Path<String>,
) -> XrpcResult<Json<Value>> {
    if !did.starts_with("did:plc:") {
        return Err(XrpcError::bad_request(
            "Only did:plc identifiers are served here",
        ));
    }
    let doc = state
        .db
        .with_conn(|conn| resolve_plc_did_doc(conn, &state.config, &did));
    match doc {
        Some(d) => Ok(Json(d)),
        None => Err(XrpcError::not_found(
            "DID not found in campus PLC directory",
        )),
    }
}

pub async fn serve_plc_log(
    State(state): State<AppState>,
    Path(did): Path<String>,
) -> XrpcResult<Json<Value>> {
    if !did.starts_with("did:plc:") {
        return Err(XrpcError::bad_request(
            "Only did:plc identifiers are served here",
        ));
    }
    let log = state.db.with_conn(|conn| resolve_plc_audit_log(conn, &did));
    if log.is_empty() {
        return Err(XrpcError::not_found("DID audit log not found"));
    }
    Ok(Json(json!(log)))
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
    validate_handle(&handle, &state.config.domain).map_err(XrpcError::bad_request)?;
    let password = body
        .password
        .as_deref()
        .filter(|p| p.len() >= 8)
        .ok_or_else(|| XrpcError::bad_request("Password must be at least 8 characters"))?;
    let email = body
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_lowercase);

    let password_owned = password.to_string();
    let password_hash = {
        let _permit = state
            .password_semaphore
            .acquire()
            .await
            .map_err(|_| XrpcError::internal("Password hashing unavailable"))?;
        tokio::task::spawn_blocking(move || hash_password(&password_owned))
            .await
            .map_err(|e| XrpcError::internal(format!("password hash task failed: {e}")))?
            .map_err(XrpcError::internal)?
    };
    let display_name = handle.split('.').next().unwrap_or(&handle).to_string();
    let now = Utc::now().to_rfc3339();

    let created = state
        .db
        .with_conn_mut(|conn| -> XrpcResult<(String, Value)> {
            let tx = conn
                .transaction()
                .map_err(|e| XrpcError::internal(format!("begin transaction failed: {e}")))?;

            // Prevent squatting a previously-used / reserved alias handle.
            let alias_taken: bool = tx
                .query_row(
                    "SELECT 1 FROM handle_aliases WHERE lower(old_handle) = lower(?1)",
                    params![handle],
                    |_| Ok(true),
                )
                .optional()
                .unwrap_or(None)
                .unwrap_or(false);
            if alias_taken {
                return Err(XrpcError::bad_request("Handle is reserved or already used"));
            }

            let plc =
                create_plc_identity(&tx, &state.config, &handle).map_err(XrpcError::internal)?;

            let insert_res = tx.execute(
                "INSERT INTO users (
                    did, handle, email, password_hash, display_name,
                    is_external, account_type, lifecycle_state,
                    signing_key_enc, rotation_key_enc, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 0, 'active', 'active', ?6, ?7, ?8)",
                params![
                    plc.did,
                    handle,
                    email,
                    password_hash,
                    display_name,
                    plc.signing_key_enc,
                    plc.rotation_key_enc,
                    now,
                ],
            );

            if let Err(err) = insert_res {
                let is_constraint = matches!(
                    err,
                    rusqlite::Error::SqliteFailure(ref f, _)
                        if f.code == rusqlite::ErrorCode::ConstraintViolation
                );
                if is_constraint {
                    return Err(XrpcError::bad_request("Handle or email already exists"));
                }
                tracing::error!("create_account insert failed: {err}");
                return Err(XrpcError::internal("Failed to create account"));
            }

            tx.commit()
                .map_err(|e| XrpcError::internal(format!("commit account failed: {e}")))?;
            Ok((plc.did, plc.did_doc))
        })?;

    let (did, did_doc) = created;
    let (access_jwt, refresh_jwt) =
        issue_tokens(&did, &state.config.jwt_secret).map_err(XrpcError::internal)?;

    Ok(Json(json!({
        "accessJwt": access_jwt,
        "refreshJwt": refresh_jwt,
        "handle": handle,
        "did": did,
        "didDoc": did_doc,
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

    type SessionUserRow = (String, String, Option<String>, Option<String>, String);
    let user: Option<SessionUserRow> = state.db.with_conn(|conn| {
        let direct = conn
            .query_row(
                "SELECT did, handle, email, password_hash, lifecycle_state FROM users
                 WHERE lifecycle_state IN ('active', 'deactivated')
                   AND password_hash IS NOT NULL
                   AND (lower(handle) = ?1 OR lower(handle) = ?2 OR lower(email) = ?1 OR did = ?1)",
                params![ident_raw, ident_normalized],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .ok()
            .flatten();
        if direct.is_some() {
            return direct;
        }
        // Fallback: allow login via an old handle alias of an active account.
        let alias_did: Option<String> = conn
            .query_row(
                "SELECT did FROM handle_aliases WHERE lower(old_handle) = ?1 OR lower(old_handle) = ?2",
                params![ident_raw, ident_normalized],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        let alias_did = alias_did?;
        conn.query_row(
            "SELECT did, handle, email, password_hash, lifecycle_state FROM users
             WHERE did = ?1 AND lifecycle_state IN ('active', 'deactivated') AND password_hash IS NOT NULL",
            params![alias_did],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .ok()
        .flatten()
    });

    let Some((did, handle, email, Some(hash), lifecycle_state)) = user else {
        return Err(XrpcError::unauthorized("Invalid identifier or password"));
    };

    // Fetch active app passwords for fallback check.
    let app_passwords: Vec<(String, bool)> = state.db.with_conn(|conn| {
        let mut stmt = match conn.prepare(
            "SELECT password_hash, privileged FROM app_passwords
             WHERE user_did = ?1 AND revoked_at IS NULL",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map(params![did], |r| {
            let h: String = r.get(0)?;
            let priv_flag: i64 = r.get(1)?;
            Ok((h, priv_flag != 0))
        })
        .ok()
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default()
    });

    let password_owned = body.password.clone();
    let hash_owned = hash.clone();
    let auth_match: Option<(bool, bool)> = {
        let _permit = state
            .password_semaphore
            .acquire()
            .await
            .map_err(|_| XrpcError::internal("Password verification unavailable"))?;
        tokio::task::spawn_blocking(move || {
            if verify_password(&password_owned, &hash_owned) {
                return Some((false, true));
            }
            for (ap_hash, privileged) in app_passwords {
                if verify_password(&password_owned, &ap_hash) {
                    return Some((true, privileged));
                }
            }
            None
        })
        .await
        .map_err(|e| XrpcError::internal(format!("password verify task failed: {e}")))?
    };

    let Some((is_app_password, privileged)) = auth_match else {
        return Err(XrpcError::unauthorized("Invalid identifier or password"));
    };

    let (access_jwt, refresh_jwt) =
        issue_tokens_with_flags(&did, &state.config.jwt_secret, is_app_password, privileged)
            .map_err(XrpcError::internal)?;
    let did_doc = state
        .db
        .with_conn(|conn| resolve_plc_did_doc(conn, &state.config, &did));
    let active = lifecycle_state == "active";

    let mut resp = json!({
        "accessJwt": access_jwt,
        "refreshJwt": refresh_jwt,
        "handle": handle,
        "did": did,
        "email": email,
        "emailConfirmed": true,
        "active": active
    });
    if let Some(doc) = did_doc {
        resp["didDoc"] = doc;
    }
    if !active {
        resp["status"] = json!(lifecycle_state);
    }
    Ok(Json(resp))
}

pub async fn get_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;

    let row: Option<(String, Option<String>, String, Option<Value>)> = state.db.with_conn(|conn| {
        let (handle, email, lifecycle_state): (String, Option<String>, String) = conn
            .query_row(
                "SELECT handle, email, lifecycle_state FROM users WHERE did = ?1",
                params![did],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .ok()
            .flatten()?;
        let did_doc = resolve_plc_did_doc(conn, &state.config, &did);
        Some((handle, email, lifecycle_state, did_doc))
    });

    let Some((handle, email, lifecycle_state, did_doc)) = row else {
        return Err(XrpcError::unauthorized("Session user not found"));
    };

    let active = lifecycle_state == "active";
    let mut resp = json!({
        "handle": handle,
        "did": did,
        "email": email,
        "emailConfirmed": true,
        "active": active
    });
    if let Some(doc) = did_doc {
        resp["didDoc"] = doc;
    }
    if !active {
        resp["status"] = json!(lifecycle_state);
    }
    Ok(Json(resp))
}

pub async fn refresh_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let token =
        extract_bearer(&headers).ok_or_else(|| XrpcError::unauthorized("Missing refresh token"))?;
    let claims = verify_token(token, &state.config.jwt_secret, SCOPE_REFRESH)
        .ok_or_else(|| XrpcError::unauthorized("Invalid or expired refresh token"))?;

    let row: Option<(String, String, Option<Value>)> = state.db.with_conn(|conn| {
        let (handle, lifecycle_state): (String, String) = conn
            .query_row(
                "SELECT handle, lifecycle_state FROM users WHERE did = ?1",
                params![claims.sub],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten()?;
        let did_doc = resolve_plc_did_doc(conn, &state.config, &claims.sub);
        Some((handle, lifecycle_state, did_doc))
    });
    let Some((handle, lifecycle_state, did_doc)) = row else {
        return Err(XrpcError::unauthorized("User not found"));
    };

    if !try_revoke_jti(&state.db, &claims) {
        return Err(XrpcError::unauthorized("Refresh token already used"));
    }

    let (access_jwt, refresh_jwt) = issue_tokens_with_flags(
        &claims.sub,
        &state.config.jwt_secret,
        claims.app_password,
        claims.privileged,
    )
    .map_err(XrpcError::internal)?;

    let active = lifecycle_state == "active";
    let mut resp = json!({
        "accessJwt": access_jwt,
        "refreshJwt": refresh_jwt,
        "handle": handle,
        "did": claims.sub,
        "active": active
    });
    if let Some(doc) = did_doc {
        resp["didDoc"] = doc;
    }
    Ok(Json(resp))
}

pub async fn delete_session(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    if let Some(token) = extract_bearer(&headers)
        && let Some(claims) = decode_any_token(token, &state.config.jwt_secret)
    {
        revoke_session(&state.db, &claims);
    }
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
            "SELECT did, merged_into_did FROM users
             WHERE lower(handle) = lower(?1) OR lower(handle) = lower(?2)",
            params![q.handle, normalized],
            |r| {
                let d: String = r.get(0)?;
                let m: Option<String> = r.get(1)?;
                Ok(m.unwrap_or(d))
            },
        )
        .optional()
        .ok()
        .flatten()
        .or_else(|| {
            conn.query_row(
                "SELECT did FROM handle_aliases
                 WHERE lower(old_handle) = lower(?1) OR lower(old_handle) = lower(?2)",
                params![q.handle, normalized],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
        })
    });
    match did {
        Some(d) => Ok(Json(json!({ "did": d }))),
        None => Err(XrpcError::bad_request("Unable to resolve handle")),
    }
}

#[derive(Debug, Deserialize)]
pub struct UpdateHandleInput {
    pub handle: String,
}

pub async fn update_handle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UpdateHandleInput>,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    let new_handle = normalize_handle(&body.handle, &state.config.domain);
    validate_handle(&new_handle, &state.config.domain).map_err(XrpcError::bad_request)?;

    state.db.with_conn_mut(|conn| -> XrpcResult<()> {
        let tx = conn
            .transaction()
            .map_err(|e| XrpcError::internal(format!("begin tx failed: {e}")))?;

        let old_handle: String = tx
            .query_row(
                "SELECT handle FROM users WHERE did = ?1 AND lifecycle_state = 'active'",
                params![viewer_did],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| XrpcError::internal(e.to_string()))?
            .ok_or_else(|| XrpcError::not_found("Active account not found"))?;

        if old_handle.eq_ignore_ascii_case(&new_handle) {
            return Ok(());
        }

        // Check handle not owned by another user or reserved as another user's alias.
        let taken_by_user: Option<String> = tx
            .query_row(
                "SELECT did FROM users WHERE lower(handle) = lower(?1) AND did != ?2",
                params![new_handle, viewer_did],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| XrpcError::internal(e.to_string()))?;
        if taken_by_user.is_some() {
            return Err(XrpcError::bad_request("Handle is already taken"));
        }

        let taken_by_alias: Option<String> = tx
            .query_row(
                "SELECT did FROM handle_aliases WHERE lower(old_handle) = lower(?1) AND did != ?2",
                params![new_handle, viewer_did],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| XrpcError::internal(e.to_string()))?;
        if taken_by_alias.is_some() {
            return Err(XrpcError::bad_request("Handle is reserved"));
        }

        let now = Utc::now().to_rfc3339();
        tx.execute(
            "DELETE FROM handle_aliases WHERE lower(old_handle) = lower(?1) AND did = ?2",
            params![new_handle, viewer_did],
        )
        .map_err(|e| XrpcError::internal(e.to_string()))?;
        tx.execute(
            "UPDATE users SET handle = ?1 WHERE did = ?2",
            params![new_handle, viewer_did],
        )
        .map_err(|e| XrpcError::internal(e.to_string()))?;
        tx.execute(
            "INSERT OR REPLACE INTO handle_aliases (old_handle, did, reserved_until, created_at)
             VALUES (?1, ?2, NULL, ?3)",
            params![old_handle, viewer_did, now],
        )
        .map_err(|e| XrpcError::internal(e.to_string()))?;

        append_plc_handle_update(&tx, &state.config, &viewer_did, &new_handle)
            .map_err(XrpcError::internal)?;

        tx.commit()
            .map_err(|e| XrpcError::internal(format!("commit updateHandle failed: {e}")))?;
        Ok(())
    })?;

    Ok(Json(json!({})))
}

pub async fn check_account_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;

    let (activated, repo_records, expected_blobs) = state.db.with_conn(|conn| {
        let state_str: String = conn
            .query_row(
                "SELECT lifecycle_state FROM users WHERE did = ?1",
                params![viewer_did],
                |r| r.get(0),
            )
            .unwrap_or_else(|_| "active".into());
        let posts: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM posts WHERE author_did = ?1",
                params![viewer_did],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let blobs: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM blobs WHERE uploader_did = ?1",
                params![viewer_did],
                |r| r.get(0),
            )
            .unwrap_or(0);
        (state_str == "active", posts, blobs)
    });

    let repo_commit = crate::cid::cid_from_bytes(
        format!("repo:{viewer_did}:{repo_records}:{expected_blobs}").as_bytes(),
    );
    Ok(Json(json!({
        "activated": activated,
        "validDid": viewer_did.starts_with("did:plc:") || viewer_did.starts_with("did:web:"),
        "repoCommit": repo_commit,
        "repoRev": "2222222222222",
        "repoBlocks": repo_records,
        "indexedRecords": repo_records,
        "privateStateValues": 0,
        "expectedBlobs": expected_blobs,
        "importedBlobs": expected_blobs
    })))
}

pub async fn deactivate_account(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    state.db.with_conn(|conn| {
        let _ = conn.execute(
            "UPDATE users SET lifecycle_state = 'deactivated' WHERE did = ?1 AND lifecycle_state = 'active'",
            params![viewer_did],
        );
    });
    Ok(Json(json!({})))
}

pub async fn activate_account(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    state.db.with_conn(|conn| {
        let _ = conn.execute(
            "UPDATE users SET lifecycle_state = 'active' WHERE did = ?1 AND lifecycle_state = 'deactivated'",
            params![viewer_did],
        );
    });
    Ok(Json(json!({})))
}

#[derive(Debug, Deserialize)]
pub struct CreateAppPasswordInput {
    pub name: String,
    #[serde(default)]
    pub privileged: bool,
}

fn generate_app_password() -> String {
    let raw = Uuid::new_v4().simple().to_string();
    format!(
        "{}-{}-{}-{}",
        &raw[0..4],
        &raw[4..8],
        &raw[8..12],
        &raw[12..16]
    )
}

pub async fn create_app_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateAppPasswordInput>,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    let name = body.name.trim();
    if name.is_empty() || name.len() > 64 {
        return Err(XrpcError::bad_request(
            "App password name must be between 1 and 64 characters",
        ));
    }

    let raw_password = generate_app_password();
    let pwd_clone = raw_password.clone();
    let password_hash = {
        let _permit = state
            .password_semaphore
            .acquire()
            .await
            .map_err(|_| XrpcError::internal("Password hashing unavailable"))?;
        tokio::task::spawn_blocking(move || hash_password(&pwd_clone))
            .await
            .map_err(|e| XrpcError::internal(format!("hash task failed: {e}")))?
            .map_err(XrpcError::internal)?
    };
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let privileged = body.privileged;

    state.db.with_conn(|conn| -> XrpcResult<()> {
        let res = conn.execute(
            "INSERT INTO app_passwords (id, user_did, name, password_hash, privileged, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                id,
                viewer_did,
                name,
                password_hash,
                i64::from(privileged),
                now
            ],
        );
        if let Err(err) = res {
            let is_constraint = matches!(
                err,
                rusqlite::Error::SqliteFailure(ref f, _)
                    if f.code == rusqlite::ErrorCode::ConstraintViolation
            );
            if is_constraint {
                return Err(XrpcError::bad_request(
                    "An app password with that name already exists",
                ));
            }
            return Err(XrpcError::internal(format!(
                "create_app_password failed: {err}"
            )));
        }
        Ok(())
    })?;

    Ok(Json(json!({
        "name": name,
        "password": raw_password,
        "createdAt": now,
        "privileged": privileged
    })))
}

pub async fn list_app_passwords(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    let passwords: Vec<Value> = state.db.with_conn(|conn| {
        let mut stmt = match conn.prepare(
            "SELECT name, created_at, privileged FROM app_passwords
             WHERE user_did = ?1 AND revoked_at IS NULL
             ORDER BY created_at DESC",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map(params![viewer_did], |r| {
            let name: String = r.get(0)?;
            let created_at: String = r.get(1)?;
            let privileged: i64 = r.get(2)?;
            Ok(json!({
                "name": name,
                "createdAt": created_at,
                "privileged": privileged != 0
            }))
        })
        .ok()
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default()
    });
    Ok(Json(json!({ "passwords": passwords })))
}

#[derive(Debug, Deserialize)]
pub struct RevokeAppPasswordInput {
    pub name: String,
}

pub async fn revoke_app_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RevokeAppPasswordInput>,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    let now = Utc::now().to_rfc3339();
    state.db.with_conn(|conn| {
        let _ = conn.execute(
            "UPDATE app_passwords SET revoked_at = ?1
             WHERE user_did = ?2 AND name = ?3 AND revoked_at IS NULL",
            params![now, viewer_did, body.name.trim()],
        );
    });
    Ok(Json(json!({})))
}
