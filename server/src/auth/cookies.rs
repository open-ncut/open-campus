use super::{
    ACCESS_TOKEN_TTL_SECS, ADMIN_COOKIE_NAME, ADMIN_SESSION_TTL_SECS, BLOB_COOKIE_NAME_DEV,
    BLOB_COOKIE_NAME_PROD,
};
use crate::config::Config;
use axum::http::{HeaderMap, HeaderValue, header};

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
