mod account;
mod identity;
mod sessions;

pub use identity::{ResolveHandleQuery, resolve_handle};
pub(super) use identity::{local_did_doc, verified_handle};
pub use sessions::{
    CreateSessionInput, create_session, delete_session, get_session, refresh_session,
};

use crate::auth::{
    blob_set_cookie_header, hash_password, issue_tokens, normalize_handle,
    require_primary_session_did, require_viewer_did, validate_handle,
};
use crate::plc::{
    append_plc_handle_update, build_service_did_doc, create_plc_identity, resolve_plc_audit_log,
    resolve_plc_did_doc,
};
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult, invite};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::Utc;
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

pub(super) fn account_routes(state: &AppState) -> Router<AppState> {
    account::routes(state).merge(identity::routes())
}

pub(in crate::xrpc) struct TempFile(pub(in crate::xrpc) std::path::PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(in crate::xrpc) fn is_constraint_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation
    )
}

pub(in crate::xrpc) async fn password_task<T>(
    state: &AppState,
    task: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> XrpcResult<T>
where
    T: Send + 'static,
{
    let permit = state
        .password_semaphore
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| XrpcError::internal("Password processing unavailable"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        task()
    })
    .await
    .map_err(|e| XrpcError::internal(format!("Password worker failed: {e}")))?
    .map_err(XrpcError::internal)
}

pub async fn describe_server(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "did": state.config.service_did,
        "availableUserDomains": [format!(".{}", state.config.domain)],
        "inviteCodeRequired": state.config.invite_required,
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
    if !raw_host.contains('.') {
        return Err(XrpcError::not_found(
            "Host does not identify an account handle",
        ));
    }
    let did = state
        .db
        .read(move |conn| {
            identity::handle_did(conn, &state.config, &raw_host)?
                .ok_or_else(|| XrpcError::not_found("Handle not found"))
        })
        .await?;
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
    let config = state.config.clone();
    let doc = state
        .db
        .read(move |conn| Ok(resolve_plc_did_doc(conn, &config, &did)))
        .await?;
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
    let log = state
        .db
        .read(move |conn| Ok(resolve_plc_audit_log(conn, &did)))
        .await?;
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
    #[serde(default, rename = "inviteCode")]
    pub invite_code: Option<String>,
    #[serde(default, rename = "shareCardId")]
    pub share_card_id: Option<String>,
}

pub async fn create_account(
    State(state): State<AppState>,
    Json(body): Json<CreateAccountInput>,
) -> XrpcResult<Response> {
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
        .ok_or_else(|| {
            XrpcError::bad_request_with_code("InvalidEmail", "An email address is required")
        })?;
    let email = account::normalize_email(email)?;

    let raw_invite = body
        .invite_code
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty());
    let invite_hash = match raw_invite {
        Some(raw) => {
            if invite::normalize_code(raw).is_empty() {
                return Err(invite::invalid_invite_code());
            }
            Some(invite::hash_code(&state.config, raw))
        }
        None if state.config.invite_required => return Err(invite::invalid_invite_code()),
        None => None,
    };

    let password_owned = password.to_string();
    let password_hash = password_task(&state, move || hash_password(&password_owned)).await?;
    let display_name = handle.split('.').next().unwrap_or(&handle).to_string();
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let share_card_id = body
        .share_card_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.len() <= 64 && !id.chars().any(char::is_whitespace))
        .map(ToOwned::to_owned);

    let config = state.config.clone();
    let handle_for_db = handle.clone();
    let email_for_db = email.clone();
    let created = state
        .db
        .write(move |conn| -> XrpcResult<(String, Value)> {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|e| XrpcError::internal(format!("begin transaction failed: {e}")))?;

            let validated_invite = match invite_hash.as_deref() {
                Some(code_hash) => Some(invite::lookup_valid_invite(&tx, code_hash, now_dt)?),
                None if config.invite_required => return Err(invite::invalid_invite_code()),
                None => None,
            };

            if identity::handle_taken(&tx, &handle_for_db, None)? {
                return Err(XrpcError::bad_request("Handle is reserved or already used"));
            }

            let plc =
                create_plc_identity(&tx, &config, &handle_for_db).map_err(XrpcError::internal)?;
            let invited_by_did = validated_invite
                .as_ref()
                .and_then(|inv| inv.inviter_did.as_deref());

            let insert_res = tx.execute(
                "INSERT INTO users (
                    did, handle, email, password_hash, display_name,
                    is_external, account_type, lifecycle_state,
                    signing_key_enc, rotation_key_enc, created_at, invited_by_did
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 0, 'active', 'active', ?6, ?7, ?8, ?9)",
                params![
                    plc.did,
                    handle_for_db,
                    email_for_db,
                    password_hash,
                    display_name,
                    plc.signing_key_enc,
                    plc.rotation_key_enc,
                    now,
                    invited_by_did,
                ],
            );

            if let Err(err) = insert_res {
                if is_constraint_violation(&err) {
                    return Err(XrpcError::bad_request("Handle or email already exists"));
                }
                tracing::error!("create_account insert failed: {err}");
                return Err(XrpcError::internal("Failed to create account"));
            }

            if let Some(ref inv) = validated_invite {
                invite::redeem_invite(&tx, &inv.id, &plc.did, &now)?;
            }

            if let Some(card_id) = share_card_id.as_deref() {
                // Attribute only known cards; a missing/invalid id must never
                // roll back account creation.
                tx.execute(
                    "INSERT OR IGNORE INTO share_conversions (card_id, user_did, created_at)
                     SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM share_cards WHERE id = ?1)",
                    params![card_id, plc.did, now],
                )?;
            }

            tx.commit()
                .map_err(|e| XrpcError::internal(format!("commit account failed: {e}")))?;
            Ok((plc.did, plc.did_doc))
        })
        .await?;

    let (did, did_doc) = created;
    let (access_jwt, refresh_jwt) =
        issue_tokens(&did, &state.config.jwt_secret).map_err(XrpcError::internal)?;
    let cookie = blob_set_cookie_header(&state.config, &access_jwt).map_err(XrpcError::internal)?;

    let response = json!({
        "accessJwt": access_jwt,
        "refreshJwt": refresh_jwt,
        "handle": handle,
        "did": did,
        "didDoc": did_doc,
        "active": true,
        "email": email,
        "emailConfirmed": false,
        "emailAuthFactor": false
    });
    Ok(([(header::SET_COOKIE, cookie)], Json(response)).into_response())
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

    let config = state.config.clone();
    state
        .db
        .write(move |conn| -> XrpcResult<()> {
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

            if identity::handle_taken(&tx, &new_handle, Some(&viewer_did))? {
                return Err(XrpcError::bad_request("Handle is reserved or already used"));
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

            append_plc_handle_update(&tx, &config, &viewer_did, &new_handle)
                .map_err(XrpcError::internal)?;

            tx.commit()
                .map_err(|e| XrpcError::internal(format!("commit updateHandle failed: {e}")))?;
            Ok(())
        })
        .await?;

    Ok(Json(json!({})))
}

pub async fn check_account_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;

    let viewer = viewer_did.clone();
    let (activated, repo_records, expected_blobs) = state
        .db
        .read(move |conn| {
            let state_str: String = conn
                .query_row(
                    "SELECT lifecycle_state FROM users WHERE did = ?1",
                    params![viewer],
                    |r| r.get(0),
                )
                .unwrap_or_else(|_| "active".into());
            let posts: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM posts WHERE author_did = ?1",
                    params![viewer],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let blobs: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM blobs WHERE uploader_did = ?1",
                    params![viewer],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            Ok((state_str == "active", posts, blobs))
        })
        .await?;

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
    set_account_active(&state, &headers, false).await
}

pub async fn activate_account(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    set_account_active(&state, &headers, true).await
}

async fn set_account_active(
    state: &AppState,
    headers: &HeaderMap,
    active: bool,
) -> XrpcResult<Json<Value>> {
    let did = account::primary_account(headers, &state.config)?;
    let (current, next) = if active {
        ("deactivated", "active")
    } else {
        ("active", "deactivated")
    };
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let changed = tx.execute(
                "UPDATE users SET lifecycle_state = ?2 WHERE did = ?1 AND lifecycle_state = ?3",
                params![did, next, current],
            )?;
            if changed == 0 {
                return Err(XrpcError::bad_request(
                    "Account is not in the required state",
                ));
            }
            if !active {
                account::invalidate_sessions(&tx, &did)?;
            }
            tx.commit()?;
            Ok(Json(json!({})))
        })
        .await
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
    let name = body.name.trim().to_owned();
    if name.is_empty() || name.len() > 64 {
        return Err(XrpcError::bad_request(
            "App password name must be between 1 and 64 characters",
        ));
    }

    let raw_password = generate_app_password();
    let pwd_clone = raw_password.clone();
    let password_hash = password_task(&state, move || hash_password(&pwd_clone)).await?;
    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let privileged = body.privileged;

    state.db.write(move |conn| {
        let changed = conn.execute(
            "INSERT INTO app_passwords (id, user_did, name, password_hash, privileged, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(user_did, name) DO UPDATE SET
                id = excluded.id, password_hash = excluded.password_hash, privileged = excluded.privileged,
                created_at = excluded.created_at, revoked_at = NULL
             WHERE app_passwords.revoked_at IS NOT NULL",
            params![id, viewer_did, name, password_hash, privileged, now],
        )?;
        if changed == 0 {
                return Err(XrpcError::bad_request(
                    "An app password with that name already exists",
                ));
        }
        Ok(Json(json!({
            "name": name,
            "password": raw_password,
            "createdAt": now,
            "privileged": privileged
        })))
    }).await
}

pub async fn list_app_passwords(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    state
        .db
        .read(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT name, created_at, privileged FROM app_passwords
             WHERE user_did = ?1 AND revoked_at IS NULL
             ORDER BY created_at DESC",
            )?;
            let passwords = stmt
                .query_map(params![viewer_did], |r| {
                    let name: String = r.get(0)?;
                    let created_at: String = r.get(1)?;
                    let privileged: bool = r.get(2)?;
                    Ok(json!({
                        "name": name,
                        "createdAt": created_at,
                        "privileged": privileged
                    }))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Json(json!({ "passwords": passwords })))
        })
        .await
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
    state
        .db
        .write(move |conn| {
            conn.execute(
                "UPDATE app_passwords SET revoked_at = ?1
             WHERE user_did = ?2 AND name = ?3 AND revoked_at IS NULL",
                params![now, viewer_did, body.name.trim()],
            )?;
            Ok(Json(json!({})))
        })
        .await
}
