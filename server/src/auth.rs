use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};
use axum::http::HeaderMap;
use chrono::{Duration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub scope: String,
    pub exp: usize,
    pub iat: usize,
}

pub const SCOPE_ACCESS: &str = "com.atproto.access";
pub const SCOPE_REFRESH: &str = "com.atproto.refresh";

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
    let now = Utc::now();
    let access_claims = Claims {
        sub: did.to_string(),
        scope: SCOPE_ACCESS.to_string(),
        iat: now.timestamp() as usize,
        exp: (now + Duration::hours(24)).timestamp() as usize,
    };
    let refresh_claims = Claims {
        sub: did.to_string(),
        scope: SCOPE_REFRESH.to_string(),
        iat: now.timestamp() as usize,
        exp: (now + Duration::days(30)).timestamp() as usize,
    };
    let key = EncodingKey::from_secret(secret.as_bytes());
    let access =
        encode(&Header::default(), &access_claims, &key).map_err(|e| format!("jwt error: {e}"))?;
    let refresh =
        encode(&Header::default(), &refresh_claims, &key).map_err(|e| format!("jwt error: {e}"))?;
    Ok((access, refresh))
}

pub fn verify_token(token: &str, secret: &str, expected_scope: &str) -> Option<Claims> {
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
    .ok()?;
    if data.claims.scope == expected_scope {
        Some(data.claims)
    } else {
        None
    }
}

pub fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

pub fn optional_viewer_did(headers: &HeaderMap, secret: &str) -> Option<String> {
    let token = extract_bearer(headers)?;
    verify_token(token, secret, SCOPE_ACCESS).map(|c| c.sub)
}

pub fn require_viewer_did(headers: &HeaderMap, secret: &str) -> Result<String, &'static str> {
    let token = extract_bearer(headers).ok_or("Missing Authorization Bearer token")?;
    verify_token(token, secret, SCOPE_ACCESS)
        .map(|c| c.sub)
        .ok_or("Invalid or expired access token")
}

pub fn normalize_handle(raw: &str, domain: &str) -> String {
    let cleaned = raw.trim().trim_start_matches('@').to_lowercase();
    if cleaned.contains('.') {
        cleaned
    } else {
        format!("{cleaned}.{domain}")
    }
}
