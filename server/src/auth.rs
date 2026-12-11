use crate::{
    config::{Config, RequireLogin},
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};
use axum::{
    extract::{FromRequestParts, Request, State},
    http::{HeaderMap, HeaderValue, Method, header, request::Parts},
    middleware::Next,
    response::Response,
};
use chrono::{Duration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};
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

static REVOKED_JTIS: OnceLock<RwLock<HashMap<String, usize>>> = OnceLock::new();

fn revoked_jtis() -> &'static RwLock<HashMap<String, usize>> {
    REVOKED_JTIS.get_or_init(|| RwLock::new(HashMap::new()))
}

pub fn load_revoked_tokens(conn: &rusqlite::Connection) {
    let now = Utc::now().timestamp().max(0) as usize;
    let _ = conn.execute(
        "DELETE FROM revoked_tokens WHERE exp <= ?1",
        rusqlite::params![now as i64],
    );
    let Ok(mut stmt) = conn.prepare("SELECT jti, exp FROM revoked_tokens WHERE exp > ?1") else {
        return;
    };
    let Ok(rows) = stmt.query_map(rusqlite::params![now as i64], |r| {
        let jti: String = r.get(0)?;
        let exp: i64 = r.get(1)?;
        Ok((jti, exp.max(0) as usize))
    }) else {
        return;
    };
    if let Ok(mut map) = revoked_jtis().write() {
        for (jti, exp) in rows.flatten() {
            map.insert(jti, exp);
        }
    }
}

fn sid_revocation_key(sid: &str) -> String {
    format!("sid:{sid}")
}

fn persist_revocations(db: &crate::db::Db, entries: &[(&str, usize)], now: usize) {
    db.with_conn(|conn| {
        let _ = conn.execute(
            "DELETE FROM revoked_tokens WHERE exp <= ?1",
            rusqlite::params![now as i64],
        );
        for (key, exp) in entries {
            let _ = conn.execute(
                "INSERT OR REPLACE INTO revoked_tokens (jti, exp) VALUES (?1, ?2)",
                rusqlite::params![key, *exp as i64],
            );
        }
    });
}

pub fn try_revoke_jti(db: &crate::db::Db, claims: &Claims) -> bool {
    if claims.jti.is_empty() {
        return false;
    }
    let now = Utc::now().timestamp().max(0) as usize;
    let newly_revoked = if let Ok(mut map) = revoked_jtis().write() {
        if map.len() > 256 {
            map.retain(|_, exp| *exp > now);
        }
        if map.contains_key(&claims.jti)
            || (!claims.sid.is_empty() && map.contains_key(&sid_revocation_key(&claims.sid)))
        {
            false
        } else {
            map.insert(claims.jti.clone(), claims.exp);
            true
        }
    } else {
        return false;
    };

    if newly_revoked {
        persist_revocations(db, &[(&claims.jti, claims.exp)], now);
    }
    newly_revoked
}

pub fn revoke_session(db: &crate::db::Db, claims: &Claims) {
    let now = Utc::now().timestamp().max(0) as usize;
    let sid_exp = claims
        .exp
        .max((Utc::now() + Duration::days(30)).timestamp().max(0) as usize);
    let sid_key = (!claims.sid.is_empty()).then(|| sid_revocation_key(&claims.sid));

    if let Ok(mut map) = revoked_jtis().write() {
        if map.len() > 256 {
            map.retain(|_, exp| *exp > now);
        }
        if !claims.jti.is_empty() {
            map.insert(claims.jti.clone(), claims.exp);
        }
        if let Some(ref key) = sid_key {
            map.insert(key.clone(), sid_exp);
        }
    }

    let mut entries: Vec<(&str, usize)> = Vec::with_capacity(2);
    if !claims.jti.is_empty() {
        entries.push((&claims.jti, claims.exp));
    }
    if let Some(ref key) = sid_key {
        entries.push((key.as_str(), sid_exp));
    }
    if !entries.is_empty() {
        persist_revocations(db, &entries, now);
    }
}

fn is_claims_revoked(claims: &Claims) -> bool {
    let Ok(map) = revoked_jtis().read() else {
        return false;
    };
    if !claims.jti.is_empty() && map.contains_key(&claims.jti) {
        return true;
    }
    if !claims.sid.is_empty() && map.contains_key(&sid_revocation_key(&claims.sid)) {
        return true;
    }
    false
}

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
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
    let key = EncodingKey::from_secret(secret.as_bytes());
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
    let key = EncodingKey::from_secret(secret.as_bytes());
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
///
/// Only explicit functional endpoints (auth, identity, health, migration claims)
/// and self-authenticated surfaces (`/admin/*`, `/internal/*`) are allowlisted.
/// All content XRPC methods and unknown paths are denied by default.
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
    // Admin and internal routes enforce their own authentication middlewares.
    if path == "/admin/ui/"
        || path.strip_prefix("/admin/").is_some_and(is_safe_subpath)
        || path.strip_prefix("/internal/").is_some_and(is_safe_subpath)
    {
        return true;
    }
    // `/blobs/{cid}` is allowlisted here because `serve_blob_inner` enforces
    // blob cookie and Bearer authentication directly (avoiding duplicate cookie
    // parsing in the login-gate middleware).
    if *method == Method::GET
        && path
            .strip_prefix("/blobs/")
            .is_some_and(is_safe_single_segment)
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

/// Returns the video service-token scope accepted by the login gate for `method` + `path`,
/// if any.
///
/// Only video endpoints that already verify a scoped video service token via
/// `video::service_owner` are listed here. All other endpoints require an access token
/// (or must be explicitly allowlisted in [`anonymous_allowed`]).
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

fn load_session_state(
    conn: &rusqlite::Connection,
    claims: &Claims,
) -> rusqlite::Result<(Option<String>, bool)> {
    let (lifecycle_state, version, password_active): (Option<String>, i64, bool) = conn.query_row(
        "SELECT (SELECT lifecycle_state FROM users WHERE did = ?1),
                COALESCE((SELECT version FROM account_session_versions WHERE user_did = ?1), 0),
                ?2 IS NULL OR EXISTS(SELECT 1 FROM app_passwords
                    WHERE id = ?2 AND user_did = ?1 AND revoked_at IS NULL)",
        rusqlite::params![claims.sub, claims.app_password_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let valid = i64::try_from(claims.session_version).ok() == Some(version) && password_active;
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
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
    .ok()?;
    if data.claims.scope != expected_scope {
        return None;
    }
    if is_claims_revoked(&data.claims) {
        return None;
    }
    Some(data.claims)
}

pub fn decode_any_token(token: &str, secret: &str) -> Option<Claims> {
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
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

pub fn blob_cookie_name(config: &Config) -> &'static str {
    if config.is_production {
        BLOB_COOKIE_NAME_PROD
    } else {
        BLOB_COOKIE_NAME_DEV
    }
}

fn format_blob_cookie(config: &Config, value: &str, max_age: i64) -> String {
    let name = blob_cookie_name(config);
    let secure = if config.is_production { "; Secure" } else { "" };
    format!("{name}={value}; Path=/; HttpOnly{secure}; SameSite=Lax; Max-Age={max_age}")
}

pub fn blob_set_cookie_header(config: &Config, access_jwt: &str) -> Result<HeaderValue, String> {
    let raw = format_blob_cookie(config, access_jwt, ACCESS_TOKEN_TTL_SECS);
    HeaderValue::from_str(&raw).map_err(|e| format!("invalid blob cookie header: {e}"))
}

pub fn blob_clear_cookie_header(config: &Config) -> HeaderValue {
    let raw = format_blob_cookie(config, "", 0);
    HeaderValue::from_str(&raw).expect("clear blob cookie header is valid ASCII")
}

fn format_admin_cookie(config: &Config, value: &str, max_age: i64) -> String {
    let secure = if config.is_production { "; Secure" } else { "" };
    format!(
        "{ADMIN_COOKIE_NAME}={value}; Path=/admin; HttpOnly{secure}; SameSite=Strict; Max-Age={max_age}"
    )
}

pub fn admin_set_cookie_header(config: &Config, admin_jwt: &str) -> Result<HeaderValue, String> {
    let raw = format_admin_cookie(config, admin_jwt, ADMIN_SESSION_TTL_SECS);
    HeaderValue::from_str(&raw).map_err(|e| format!("invalid admin cookie header: {e}"))
}

pub fn admin_clear_cookie_header(config: &Config) -> HeaderValue {
    let raw = format_admin_cookie(config, "", 0);
    HeaderValue::from_str(&raw).expect("clear admin cookie header is valid ASCII")
}

/// Parse all `Cookie` headers and return non-empty values matching `cookie_name`.
/// Malformed or non-UTF-8 cookie headers are ignored and treated as absent.
pub fn extract_cookie_values<'a>(headers: &'a HeaderMap, cookie_name: &str) -> Vec<&'a str> {
    let mut values = Vec::new();
    for header_value in headers.get_all(header::COOKIE) {
        let Ok(raw) = header_value.to_str() else {
            continue;
        };
        for part in raw.split(';') {
            let trimmed = part.trim();
            let Some((name, value)) = trimmed.split_once('=') else {
                continue;
            };
            let name = name.trim();
            let value = value.trim();
            if name == cookie_name && !value.is_empty() {
                values.push(value);
            }
        }
    }
    values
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

/// Requires an access token that is NOT a non-privileged App Password.
pub fn require_primary_session_did(
    headers: &HeaderMap,
    secret: &str,
) -> Result<String, &'static str> {
    let claims = require_viewer_claims(headers, secret)?;
    if claims.app_password && !claims.privileged {
        return Err("App password does not have permission for this operation");
    }
    Ok(claims.sub)
}

pub fn normalize_handle(raw: &str, domain: &str) -> String {
    let cleaned = raw.trim().trim_start_matches('@').to_lowercase();
    if cleaned.contains('.') {
        cleaned
    } else {
        format!("{cleaned}.{domain}")
    }
}

/// Reserved campus subdomains and system handles that regular users cannot self-claim.
pub fn is_reserved_handle(handle: &str, domain: &str) -> bool {
    let lower = handle.to_ascii_lowercase();
    let dom = domain.to_ascii_lowercase();
    let Some(prefix) = lower.strip_suffix(&format!(".{dom}")) else {
        return false;
    };
    if matches!(
        prefix,
        "system" | "admin" | "root" | "labeler" | "verify" | "plc" | "dlxy" | "xym" | "treehole"
    ) {
        return true;
    }
    if prefix.starts_with("dlxy-") || prefix.starts_with("xym-") || prefix.starts_with("anon-") {
        return true;
    }
    for reserved_ns in [".dlxy", ".xym", ".treehole", ".official", ".club"] {
        if prefix.ends_with(reserved_ns) {
            return true;
        }
    }
    false
}

pub fn validate_handle(handle: &str, domain: &str) -> Result<(), &'static str> {
    validate_handle_syntax(handle)?;
    let suffix = format!(".{}", domain.to_ascii_lowercase());
    let Some(prefix) = handle.strip_suffix(&suffix) else {
        return Err("Handle must end with the server domain");
    };
    if prefix.is_empty() || prefix.contains('.') {
        return Err("Handle must contain a single non-empty label before the domain");
    }
    if is_reserved_handle(handle, domain) {
        return Err("Handle is in a reserved namespace");
    }
    Ok(())
}

pub fn validate_handle_syntax(handle: &str) -> Result<(), &'static str> {
    if handle.len() < 3 || handle.len() > 253 {
        return Err("Handle length must be between 3 and 253 characters");
    }
    if !handle
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return Err("Handle may only contain lowercase ASCII letters, digits, '.', and '-'");
    }
    if handle.starts_with('.')
        || handle.ends_with('.')
        || handle.starts_with('-')
        || handle.ends_with('-')
        || handle.contains("..")
    {
        return Err("Invalid handle syntax");
    }
    let labels: Vec<&str> = handle.split('.').collect();
    if labels.len() < 2 {
        return Err("Handle must be a valid domain name");
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-') {
            return Err("Invalid handle label");
        }
    }
    if labels
        .last()
        .is_some_and(|tld| !tld.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()))
    {
        return Err("Handle TLD must start with an ASCII letter");
    }
    Ok(())
}
