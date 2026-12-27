mod cookies;
mod handle;
mod refresh;
mod revocation;

pub use cookies::{
    admin_clear_cookie_header, admin_set_cookie_header, blob_clear_cookie_header, blob_cookie_name,
    blob_set_cookie_header, extract_cookie_values,
};
pub use handle::{is_reserved_handle, normalize_handle, validate_handle, validate_handle_syntax};
pub(crate) use refresh::{record_token_login, record_token_refresh};
pub use revocation::{load_revoked_tokens, revoke_session, try_revoke_jti};

use crate::{
    config::RequireLogin,
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum::{
    extract::{FromRequestParts, Request, State},
    http::{HeaderMap, Method, header, request::Parts},
    middleware::Next,
    response::Response,
};
use chrono::{Duration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use revocation::is_claims_revoked;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub scope: String,
    pub exp: usize,
    pub iat: usize,
    #[serde(default)]
    pub jti: String,
    #[serde(default)]
    pub sid: String,
    #[serde(default)]
    pub app_password: bool,
    #[serde(default)]
    pub privileged: bool,
    #[serde(default)]
    pub session_version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_password_id: Option<String>,
}

pub const SCOPE_ACCESS: &str = "com.atproto.access";
pub const SCOPE_REFRESH: &str = "com.atproto.refresh";
pub const SCOPE_VIDEO_UPLOAD: &str = "open-campus.video.upload";
pub const SCOPE_VIDEO_LIMITS: &str = "open-campus.video.limits";
pub const SCOPE_ADMIN: &str = "open-campus.admin";
pub const ACCESS_TOKEN_TTL_SECS: i64 = 24 * 60 * 60;
pub const ADMIN_SESSION_TTL_SECS: i64 = 2 * 60 * 60;
pub const BLOB_COOKIE_NAME_PROD: &str = "__Host-oc_blob";
pub const BLOB_COOKIE_NAME_DEV: &str = "oc_blob";
pub const ADMIN_COOKIE_NAME: &str = "oc_admin";

pub fn hash_password(password: &str) -> Result<String, String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| format!("password hash failed: {e}"))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn issue_tokens(did: &str, secret: &str) -> Result<(String, String), String> {
    issue_tokens_with_flags(did, secret, false, true)
}

pub fn issue_tokens_with_flags(
    did: &str,
    secret: &str,
    app_password: bool,
    privileged: bool,
) -> Result<(String, String), String> {
    issue_versioned_tokens(did, secret, app_password, privileged, 0, None)
}

pub(crate) fn issue_versioned_tokens(
    did: &str,
    secret: &str,
    app_password: bool,
    privileged: bool,
    session_version: u64,
    app_password_id: Option<&str>,
) -> Result<(String, String), String> {
    let now = Utc::now();
    let sid = Uuid::new_v4().to_string();
    let access_claims = Claims {
        sub: did.to_string(),
        scope: SCOPE_ACCESS.to_string(),
        iat: now.timestamp() as usize,
        exp: (now + Duration::seconds(ACCESS_TOKEN_TTL_SECS)).timestamp() as usize,
        jti: Uuid::new_v4().to_string(),
        sid,
        app_password,
        privileged,
        session_version,
        app_password_id: app_password_id.map(str::to_owned),
    };
    let refresh_claims = Claims {
        scope: SCOPE_REFRESH.to_string(),
        exp: (now + Duration::days(30)).timestamp() as usize,
        jti: Uuid::new_v4().to_string(),
        ..access_claims.clone()
    };
    let key = EncodingKey::from_secret(secret.as_bytes()).map_err(|e| format!("jwt error: {e}"))?;
    let access =
        encode(&Header::default(), &access_claims, &key).map_err(|e| format!("jwt error: {e}"))?;
    let refresh =
        encode(&Header::default(), &refresh_claims, &key).map_err(|e| format!("jwt error: {e}"))?;
    Ok((access, refresh))
}

pub fn issue_admin_token(did: &str, secret: &str, session_version: u64) -> Result<String, String> {
    let now = Utc::now();
    let claims = Claims {
        sub: did.to_string(),
        scope: SCOPE_ADMIN.to_string(),
        iat: now.timestamp() as usize,
        exp: (now + Duration::seconds(ADMIN_SESSION_TTL_SECS)).timestamp() as usize,
        jti: Uuid::new_v4().to_string(),
        sid: Uuid::new_v4().to_string(),
        app_password: false,
        privileged: true,
        session_version,
        app_password_id: None,
    };
    let key = EncodingKey::from_secret(secret.as_bytes()).map_err(|e| format!("jwt error: {e}"))?;
    encode(&Header::default(), &claims, &key).map_err(|e| format!("jwt error: {e}"))
}

fn is_safe_segment(seg: &str) -> bool {
    !seg.is_empty() && seg != "." && seg != ".." && !seg.contains('\\')
}

fn is_safe_subpath(rest: &str) -> bool {
    !rest.is_empty() && rest.split('/').all(is_safe_segment)
}

fn is_safe_single_segment(rest: &str) -> bool {
    !rest.contains('/') && is_safe_segment(rest)
}

/// Returns `true` when `method` + `path` may bypass the site-wide viewer login gate.
pub fn anonymous_allowed(method: &Method, path: &str) -> bool {
    if *method == Method::GET && path == "/health" {
        return true;
    }
    if *method == Method::GET
        && (path
            .strip_prefix("/.well-known/")
            .is_some_and(is_safe_subpath)
            || path.strip_prefix("/plc/").is_some_and(is_safe_subpath))
    {
        return true;
    }
    if path == "/admin/ui/"
        || path.strip_prefix("/admin/").is_some_and(is_safe_subpath)
        || path.strip_prefix("/internal/").is_some_and(is_safe_subpath)
    {
        return true;
    }
    if *method == Method::GET
        && path
            .strip_prefix("/blobs/")
            .is_some_and(is_safe_single_segment)
    {
        return true;
    }
    if matches!(*method, Method::GET | Method::HEAD)
        && (path == "/updates/manifest"
            || path
                .strip_prefix("/updates/assets/")
                .is_some_and(is_safe_single_segment))
    {
        return true;
    }
    if let Some(nsid) = path.strip_prefix("/xrpc/") {
        return match *method {
            Method::GET => matches!(
                nsid,
                "com.atproto.server.describeServer"
                    | "com.atproto.temp.checkHandleAvailability"
                    | "com.atproto.identity.resolveHandle"
                    | "com.atproto.identity.resolveDid"
                    | "com.atproto.identity.resolveIdentity"
                    | "app.bsky.unspecced.getConfig"
                    | "app.bsky.ageassurance.getConfig"
                    | "org.openncut.migration.searchShadow"
                    | "org.openncut.migration.listBindings"
            ),
            Method::POST => matches!(
                nsid,
                "com.atproto.server.createAccount"
                    | "com.atproto.server.createSession"
                    | "com.atproto.server.refreshSession"
                    | "com.atproto.server.deleteSession"
                    | "com.atproto.server.requestPasswordReset"
                    | "com.atproto.server.resetPassword"
                    | "com.atproto.server.requestEmailConfirmation"
                    | "com.atproto.server.confirmEmail"
                    | "com.atproto.server.requestAccountDelete"
                    | "org.openncut.migration.createChallenge"
                    | "org.openncut.migration.verifyAndApply"
                    | "org.openncut.migration.updateSyncMode"
                    | "app.openncut.invite.validate"
            ),
            _ => false,
        };
    }
    false
}

/// Returns the video service-token scope accepted by the login gate for `method` + `path`, if any.
pub fn video_service_token_scope(method: &Method, path: &str) -> Option<&'static str> {
    let nsid = path.strip_prefix("/xrpc/")?;
    match *method {
        Method::GET => match nsid {
            "app.bsky.video.getUploadLimits" => Some(SCOPE_VIDEO_LIMITS),
            "app.bsky.video.getUploadStatus" => Some(SCOPE_VIDEO_UPLOAD),
            _ => None,
        },
        Method::POST => match nsid {
            "app.bsky.video.startUpload"
            | "app.bsky.video.uploadPart"
            | "app.bsky.video.finishUpload"
            | "app.bsky.video.abortUpload" => Some(SCOPE_VIDEO_UPLOAD),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) async fn require_login(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> XrpcResult<Response> {
    if state.config.require_login == RequireLogin::Off {
        return Ok(next.run(req).await);
    }
    if req.method() == Method::OPTIONS {
        return Ok(next.run(req).await);
    }
    if anonymous_allowed(req.method(), req.uri().path()) {
        return Ok(next.run(req).await);
    }
    if optional_viewer_did(req.headers(), &state.config.jwt_secret).is_some() {
        return Ok(next.run(req).await);
    }
    if let Some(scope) = video_service_token_scope(req.method(), req.uri().path())
        && extract_bearer(req.headers())
            .and_then(|token| verify_token(token, &state.config.jwt_secret, scope))
            .is_some()
    {
        return Ok(next.run(req).await);
    }
    match state.config.require_login {
        RequireLogin::Off => Ok(next.run(req).await),
        RequireLogin::On => Err(XrpcError::unauthorized("Authentication required")),
    }
}

/// Load current account lifecycle state and check whether `claims` remain valid
/// (matching `account_session_versions`, active `app_passwords`, and non-merged/non-opted-out lifecycle).
pub(crate) fn load_session_state(
    conn: &rusqlite::Connection,
    claims: &Claims,
) -> rusqlite::Result<(Option<String>, bool)> {
    let (lifecycle_state, merged_into_did, version, password_active): (
        Option<String>,
        Option<String>,
        i64,
        bool,
    ) = conn.query_row(
        "SELECT (SELECT lifecycle_state FROM users WHERE did = ?1),
                (SELECT merged_into_did FROM users WHERE did = ?1),
                COALESCE((SELECT version FROM account_session_versions WHERE user_did = ?1), 0),
                ?2 IS NULL OR EXISTS(SELECT 1 FROM app_passwords
                    WHERE id = ?2 AND user_did = ?1 AND revoked_at IS NULL)",
        rusqlite::params![claims.sub, claims.app_password_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let lifecycle_blocked = lifecycle_state
        .as_deref()
        .is_some_and(|state| matches!(state, "merged" | "opted_out"))
        || merged_into_did.is_some();
    let valid = !lifecycle_blocked
        && i64::try_from(claims.session_version).ok() == Some(version)
        && password_active;
    Ok((lifecycle_state, valid))
}

pub(crate) async fn validate_account_session(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> XrpcResult<Response> {
    let path = req.uri().path();
    if path.starts_with("/xrpc/")
        && let Some(claims) = extract_bearer(req.headers())
            .and_then(|token| decode_any_token(token, &state.config.jwt_secret))
    {
        let writes_as_active = req.method() == Method::POST
            && !matches!(
                path.strip_prefix("/xrpc/com.atproto.server."),
                Some(
                    "activateAccount"
                        | "deactivateAccount"
                        | "refreshSession"
                        | "deleteSession"
                        | "requestAccountDelete"
                        | "deleteAccount"
                )
            );
        state
            .db
            .read(move |conn| {
                let (lifecycle_state, valid) = load_session_state(conn, &claims)?;
                if !valid {
                    return Err(XrpcError::unauthorized("Session has expired"));
                }
                if writes_as_active && lifecycle_state.as_deref() == Some("deactivated") {
                    return Err(XrpcError::bad_request_with_code(
                        "AccountDeactivated",
                        "Reactivate the account before making changes",
                    ));
                }
                Ok(())
            })
            .await?;
    }
    Ok(next.run(req).await)
}

pub fn verify_token(token: &str, secret: &str, expected_scope: &str) -> Option<Claims> {
    let key = DecodingKey::from_secret(secret.as_bytes()).ok()?;
    let data = decode::<Claims>(token, &key, &Validation::default()).ok()?;
    if data.claims.scope != expected_scope {
        return None;
    }
    if is_claims_revoked(&data.claims) {
        return None;
    }
    Some(data.claims)
}

/// Verify a JWT for `expected_scope` and strictly reject any App Password token (even privileged ones).
pub fn verify_main_password_token(
    token: &str,
    secret: &str,
    expected_scope: &str,
) -> Option<Claims> {
    verify_token(token, secret, expected_scope).filter(|claims| !claims.app_password)
}

pub fn decode_any_token(token: &str, secret: &str) -> Option<Claims> {
    let key = DecodingKey::from_secret(secret.as_bytes()).ok()?;
    decode::<Claims>(token, &key, &Validation::default())
        .ok()
        .map(|data| data.claims)
}

pub fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

/// Validate whether the request carries an active, non-revoked access JWT via
/// either `Authorization: Bearer` or the configured blob cookie.
pub(crate) async fn has_active_blob_session(
    state: &AppState,
    headers: &HeaderMap,
) -> XrpcResult<bool> {
    const MAX_VERIFIED_CANDIDATES: usize = 4;

    let mut verified_claims = Vec::new();
    let secret = &state.config.jwt_secret;

    if let Some(token) = extract_bearer(headers)
        && let Some(claims) = verify_token(token, secret, SCOPE_ACCESS)
    {
        verified_claims.push(claims);
    }

    let cookie_name = blob_cookie_name(&state.config);
    for token in extract_cookie_values(headers, cookie_name) {
        if verified_claims.len() >= MAX_VERIFIED_CANDIDATES {
            break;
        }
        if let Some(claims) = verify_token(token, secret, SCOPE_ACCESS) {
            verified_claims.push(claims);
        }
    }

    if verified_claims.is_empty() {
        return Ok(false);
    }

    state
        .db
        .read(move |conn| -> XrpcResult<bool> {
            for claims in verified_claims {
                let (lifecycle_state, valid) = load_session_state(conn, &claims)?;
                if valid && lifecycle_state.as_deref() == Some("active") {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await
}

pub fn optional_viewer_did(headers: &HeaderMap, secret: &str) -> Option<String> {
    let token = extract_bearer(headers)?;
    verify_token(token, secret, SCOPE_ACCESS).map(|c| c.sub)
}

pub fn require_viewer_claims(headers: &HeaderMap, secret: &str) -> Result<Claims, &'static str> {
    let token = extract_bearer(headers).ok_or("Missing Authorization Bearer token")?;
    verify_token(token, secret, SCOPE_ACCESS).ok_or("Invalid or expired access token")
}

pub fn require_viewer_did(headers: &HeaderMap, secret: &str) -> Result<String, &'static str> {
    require_viewer_claims(headers, secret).map(|c| c.sub)
}

/// Strictly requires a main-password access session (`!claims.app_password`).
/// Rejects both ordinary and privileged App Passwords.
pub fn require_main_password_claims(
    headers: &HeaderMap,
    secret: &str,
) -> Result<Claims, &'static str> {
    let claims = require_viewer_claims(headers, secret)?;
    if claims.app_password {
        return Err("A primary account session is required");
    }
    Ok(claims)
}

/// Strictly requires a main-password access session (`!claims.app_password`) and returns the viewer DID.
pub fn require_main_password_session_did(
    headers: &HeaderMap,
    secret: &str,
) -> Result<String, &'static str> {
    require_main_password_claims(headers, secret).map(|c| c.sub)
}

/// Requires either a main-password access session or an ATProto `privileged` App Password
/// (`!claims.app_password || claims.privileged`).
pub fn require_privileged_or_main_session_did(
    headers: &HeaderMap,
    secret: &str,
) -> Result<String, &'static str> {
    let claims = require_viewer_claims(headers, secret)?;
    if claims.app_password && !claims.privileged {
        return Err("App password does not have permission for this operation");
    }
    Ok(claims.sub)
}

pub use require_privileged_or_main_session_did as require_primary_session_did;

pub struct AuthViewer(pub String);

impl FromRequestParts<AppState> for AuthViewer {
    type Rejection = XrpcError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        require_viewer_did(&parts.headers, &state.config.jwt_secret)
            .map(Self)
            .map_err(XrpcError::unauthorized)
    }
}

pub struct OptionalViewer(pub Option<String>);

impl FromRequestParts<AppState> for OptionalViewer {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(optional_viewer_did(
            &parts.headers,
            &state.config.jwt_secret,
        )))
    }
}
