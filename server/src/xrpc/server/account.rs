mod mail;

use crate::{
    auth::{hash_password, require_main_password_session_did, verify_password},
    config::Config,
    security::{OptionalPeerIp, PasswordResetLimit},
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    middleware,
    routing::post,
};
pub const MIN_PASSWORD_BYTES: usize = 8;

pub(in crate::xrpc) fn normalize_email(email: &str) -> XrpcResult<String> {
    mail::normalize_email(email)
}

pub(in crate::xrpc) fn validate_password(password: Option<&str>) -> XrpcResult<&str> {
    password
        .filter(|p| p.len() >= MIN_PASSWORD_BYTES)
        .ok_or_else(|| XrpcError::bad_request("Password must be at least 8 characters"))
}

use mail::{Purpose, consume_code, issue_code, mail_config, token_hash, verify_code};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(super) fn routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/xrpc/com.atproto.server.requestPasswordReset",
            post(request_password_reset),
        )
        .route(
            "/xrpc/com.atproto.server.resetPassword",
            post(reset_password),
        )
        .route(
            "/xrpc/com.atproto.server.requestEmailConfirmation",
            post(request_email_confirmation),
        )
        .route("/xrpc/com.atproto.server.confirmEmail", post(confirm_email))
        .route(
            "/xrpc/com.atproto.server.requestEmailUpdate",
            post(request_email_update),
        )
        .route("/xrpc/com.atproto.server.updateEmail", post(update_email))
        .route(
            "/xrpc/com.atproto.server.requestAccountDelete",
            post(request_account_delete),
        )
        .route(
            "/xrpc/com.atproto.server.deleteAccount",
            post(delete_account),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_write,
        ))
}

pub(super) fn primary_account(headers: &HeaderMap, config: &Config) -> XrpcResult<String> {
    require_main_password_session_did(headers, &config.jwt_secret)
        .map_err(|_| XrpcError::unauthorized("A primary account session is required"))
}

#[derive(Debug)]
struct EmailAccount {
    address: Option<String>,
    confirmed: bool,
    factor: bool,
}

fn email_account(conn: &Connection, did: &str) -> XrpcResult<EmailAccount> {
    conn.query_row(
        "SELECT email, email_confirmed, email_auth_factor FROM users WHERE did = ?1",
        [did],
        |row| {
            Ok(EmailAccount {
                address: row.get(0)?,
                confirmed: row.get(1)?,
                factor: row.get(2)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| XrpcError::bad_request_with_code("AccountNotFound", "Account not found"))
}

fn email_required(email: Option<&str>) -> XrpcResult<&str> {
    email.ok_or_else(|| {
        XrpcError::bad_request_with_code("InvalidEmail", "The account has no email address")
    })
}

async fn request_primary_code(
    state: &AppState,
    headers: &HeaderMap,
    purpose: Purpose,
) -> XrpcResult<StatusCode> {
    let did = primary_account(headers, &state.config)?;
    let account = state
        .db
        .read({
            let did = did.clone();
            move |conn| email_account(conn, &did)
        })
        .await?;
    issue_code(
        state,
        &did,
        email_required(account.address.as_deref())?,
        purpose,
    )
    .await?;
    Ok(StatusCode::OK)
}

#[derive(Deserialize)]
struct EmailInput {
    email: String,
}

async fn request_password_reset(
    State(state): State<AppState>,
    headers: HeaderMap,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    Json(input): Json<EmailInput>,
) -> XrpcResult<StatusCode> {
    mail_config(&state.config)?;
    let email = normalize_email(&input.email)?;
    match crate::security::check_password_reset_limit(&state, &headers, peer_ip, &email) {
        PasswordResetLimit::Allowed => {}
        PasswordResetLimit::Throttled => {
            tracing::info!(
                target: "open_campus::audit",
                event = "password_reset_throttled",
                email_domain = email_domain(&email),
                "password reset throttled"
            );
            return Ok(StatusCode::OK);
        }
        PasswordResetLimit::IpLimited => return Err(XrpcError::too_many_requests()),
    }
    let account = state
        .db
        .read(move |conn| {
            Ok(conn.query_row(
            "SELECT did, email FROM users WHERE lower(email) = ?1 AND password_hash IS NOT NULL
             AND lifecycle_state IN ('active', 'deactivated')",
            [email],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        ).optional()?)
        })
        .await?;
    if let Some((did, email)) = account {
        issue_code(&state, &did, &email, Purpose::PasswordReset).await?;
        tracing::info!(
            target: "open_campus::audit",
            event = "password_reset_requested",
            did = %did,
            email_domain = email_domain(&email),
            "password reset requested"
        );
    }
    Ok(StatusCode::OK)
}

fn email_domain(email: &str) -> &str {
    email.rsplit_once('@').map_or("", |(_, domain)| domain)
}

#[derive(Deserialize)]
struct ResetPasswordInput {
    token: String,
    password: String,
}

async fn reset_password(
    State(state): State<AppState>,
    Json(input): Json<ResetPasswordInput>,
) -> XrpcResult<StatusCode> {
    validate_password(Some(&input.password))?;
    let digest = token_hash(&state.config, Purpose::PasswordReset, &input.token);
    let purpose = Purpose::PasswordReset;
    state
        .db
        .read(move |conn| verify_code(conn, purpose, &digest, None))
        .await?;
    let password_hash = state
        .password_task(move || hash_password(&input.password))
        .await?;
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let did = consume_code(&tx, purpose, &digest, None)?;
            tx.execute(
                "UPDATE users SET password_hash = ?2 WHERE did = ?1",
                params![did, password_hash],
            )?;
            invalidate_sessions(&tx, &did)?;
            tx.commit()?;
            tracing::info!(
                target: "open_campus::audit",
                event = "password_reset_completed",
                did = %did,
                "password reset completed"
            );
            Ok(StatusCode::OK)
        })
        .await
}

pub(super) fn invalidate_sessions(conn: &Connection, did: &str) -> XrpcResult<()> {
    conn.execute(
        "INSERT INTO account_session_versions(user_did, version) VALUES (?1, 1)
         ON CONFLICT(user_did) DO UPDATE SET version = version + 1",
        [did],
    )?;
    Ok(())
}

async fn request_email_confirmation(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<StatusCode> {
    request_primary_code(&state, &headers, Purpose::EmailConfirmation).await
}

#[derive(Deserialize)]
struct ConfirmEmailInput {
    email: String,
    token: String,
}

async fn confirm_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ConfirmEmailInput>,
) -> XrpcResult<StatusCode> {
    let did = primary_account(&headers, &state.config)?;
    let email = normalize_email(&input.email)?;
    let digest = token_hash(&state.config, Purpose::EmailConfirmation, &input.token);
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let account = email_account(&tx, &did)?;
            if !account
                .address
                .is_some_and(|address| address.eq_ignore_ascii_case(&email))
            {
                return Err(XrpcError::bad_request_with_code(
                    "InvalidEmail",
                    "Email does not match the account",
                ));
            }
            consume_code(&tx, Purpose::EmailConfirmation, &digest, Some(&did))?;
            tx.execute("UPDATE users SET email_confirmed = 1 WHERE did = ?1", [did])?;
            tx.commit()?;
            Ok(StatusCode::OK)
        })
        .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EmailUpdate {
    token_required: bool,
}

async fn request_email_update(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<EmailUpdate>> {
    let did = primary_account(&headers, &state.config)?;
    let account = state
        .db
        .read({
            let did = did.clone();
            move |conn| email_account(conn, &did)
        })
        .await?;
    if account.confirmed {
        issue_code(
            &state,
            &did,
            email_required(account.address.as_deref())?,
            Purpose::EmailUpdate,
        )
        .await?;
    }
    Ok(Json(EmailUpdate {
        token_required: account.confirmed,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateEmailInput {
    email: String,
    token: Option<String>,
    email_auth_factor: Option<bool>,
}

async fn update_email(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<UpdateEmailInput>,
) -> XrpcResult<StatusCode> {
    let did = primary_account(&headers, &state.config)?;
    let email = normalize_email(&input.email)?;
    let purpose = Purpose::EmailUpdate;
    let digest = input
        .token
        .as_deref()
        .map(|code| token_hash(&state.config, purpose, code));
    if input.email_auth_factor == Some(true) {
        mail_config(&state.config)?;
    }
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let account = email_account(&tx, &did)?;
        let changed = !account.address.is_some_and(|old| old.eq_ignore_ascii_case(&email));
        let factor = input.email_auth_factor.unwrap_or(account.factor && !changed);
        if factor && (!account.confirmed || changed) {
            return Err(XrpcError::bad_request("Verify the email before enabling two-factor authentication"));
        }
        if account.confirmed && (changed || (account.factor && !factor)) {
            let digest = digest.as_ref().ok_or_else(|| {
                XrpcError::bad_request_with_code("TokenRequired", "Email verification code required")
            })?;
            consume_code(&tx, purpose, digest, Some(&did))?;
        }
        if changed {
            let used: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM users WHERE lower(email) = ?1 AND did != ?2)",
                params![email, did],
                |row| row.get(0),
            )?;
            if used {
                return Err(XrpcError::bad_request_with_code("InvalidEmail", "Email address is already in use"));
            }
            tx.execute("DELETE FROM account_email_tokens WHERE user_did = ?1", [&did])?;
        }
        tx.execute(
            "UPDATE users SET email = ?2, email_confirmed = ?3, email_auth_factor = ?4 WHERE did = ?1",
            params![did, email, account.confirmed && !changed, factor],
        )?;
        tx.commit()?;
        Ok(StatusCode::OK)
    }).await
}

pub(crate) async fn verify_login_factor(
    state: &AppState,
    did: &str,
    email: &str,
    token: Option<&str>,
) -> XrpcResult<()> {
    let purpose = Purpose::Login;
    let Some(token) = token.filter(|token| !token.is_empty()) else {
        issue_code(state, did, email, purpose).await?;
        return Err(XrpcError::bad_request_with_code(
            "AuthFactorTokenRequired",
            "Enter the verification code sent to your email",
        ));
    };
    let digest = token_hash(&state.config, purpose, token);
    let did = did.to_owned();
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            consume_code(&tx, purpose, &digest, Some(&did))?;
            tx.commit()?;
            Ok(())
        })
        .await
}

async fn request_account_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<StatusCode> {
    request_primary_code(&state, &headers, Purpose::AccountDeletion).await
}

#[derive(Deserialize)]
struct DeleteAccountInput {
    did: String,
    password: String,
    token: String,
}

async fn delete_account(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<DeleteAccountInput>,
) -> XrpcResult<StatusCode> {
    let did = primary_account(&headers, &state.config)?;
    if did != input.did {
        return Err(XrpcError::unauthorized(
            "The session does not belong to this account",
        ));
    }
    let purpose = Purpose::AccountDeletion;
    let digest = token_hash(&state.config, purpose, &input.token);
    let password_hash = state
        .db
        .read(move |conn| {
            let did = verify_code(conn, purpose, &digest, Some(&input.did))?;
            conn.query_row(
                "SELECT password_hash FROM users WHERE did = ?1",
                [did],
                |row| row.get::<_, Option<String>>(0),
            )?
            .ok_or_else(|| XrpcError::unauthorized("Account password is required"))
        })
        .await?;
    let verified = state
        .password_task({
            let hash = password_hash.clone();
            move || Ok(verify_password(&input.password, &hash))
        })
        .await?;
    if !verified {
        return Err(XrpcError::unauthorized("Invalid account password"));
    }
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            consume_code(&tx, purpose, &digest, Some(&did))?;
            let current_hash: String = tx.query_row(
                "SELECT password_hash FROM users WHERE did = ?1",
                [&did],
                |row| row.get(0),
            )?;
            if password_hash != current_hash {
                return Err(XrpcError::unauthorized("Account password has changed"));
            }
            delete_user(&tx, &did)?;
            invalidate_sessions(&tx, &did)?;
            tx.commit()?;
            Ok(StatusCode::OK)
        })
        .await
}

fn delete_user(conn: &Connection, did: &str) -> XrpcResult<()> {
    crate::xrpc::chat::delete_user_chat(conn, did)?;
    conn.execute(
        "UPDATE users SET merged_into_did = NULL, lifecycle_state = 'shadow'
         WHERE merged_into_did = ?1",
        [did],
    )?;
    conn.execute(
        "UPDATE users SET persona_owner_did = NULL WHERE persona_owner_did = ?1",
        [did],
    )?;
    conn.execute(
        "UPDATE external_identities SET owner_did = NULL, claim_status = 'unclaimed',
         sync_mode = 'mirror_to_shadow', verified_via = NULL, claimed_at = NULL
         WHERE owner_did = ?1",
        [did],
    )?;
    conn.execute(
        "UPDATE claim_challenges SET requester_did = NULL WHERE requester_did = ?1",
        [did],
    )?;
    crate::invite::on_user_deleted(conn, did, chrono::Utc::now())?;
    conn.execute("DELETE FROM notifications WHERE author_did = ?1", [did])?;
    conn.execute("DELETE FROM users WHERE did = ?1", [did])?;
    Ok(())
}
