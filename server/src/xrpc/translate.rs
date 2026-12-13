//! Backend translation endpoint (`app.openncut.translate.text`).
//!
//! Translates post/message text on behalf of authenticated clients via a
//! configured HTTP relay or translator adapter without leaking secrets or
//! requiring client egress.

use crate::auth::AuthViewer;
use crate::config::TranslateConfig;
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult, server::TempFile};
use axum::{Json, Router, extract::State, routing::post};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    process::Stdio,
    sync::Mutex,
    time::Duration,
};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

const MAX_TEXT_CHARS: usize = 4000;
const MAX_CACHE_ENTRIES: usize = 1024;
const UPSTREAM_TIMEOUT_SECS: u64 = 15;

#[derive(Clone)]
struct CachedTranslation {
    translated_text: String,
    target_language: String,
    source_language: Option<String>,
}

#[derive(Default)]
struct CacheInner {
    entries: HashMap<[u8; 32], CachedTranslation>,
    order: VecDeque<[u8; 32]>,
}

/// Bounded in-memory cache keyed by SHA-256 of `(text, target, source)`.
#[derive(Default)]
pub struct TranslateCache {
    inner: Mutex<CacheInner>,
}

impl TranslateCache {
    fn get(&self, key: &[u8; 32]) -> Option<CachedTranslation> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.entries.get(key).cloned()
    }

    fn insert(&self, key: [u8; 32], value: CachedTranslation) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.entries.get_mut(&key) {
            *existing = value;
            return;
        }
        while guard.entries.len() >= MAX_CACHE_ENTRIES {
            if let Some(oldest) = guard.order.pop_front() {
                guard.entries.remove(&oldest);
            } else {
                break;
            }
        }
        guard.order.push_back(key);
        guard.entries.insert(key, value);
    }
}

pub(crate) fn write_routes() -> Router<AppState> {
    Router::new().route("/xrpc/app.openncut.translate.text", post(translate_text))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateTextInput {
    pub text: String,
    pub target_language: String,
    pub source_language: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpstreamRequest<'a> {
    text: &'a str,
    target_language: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_language: Option<&'a str>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpstreamResponse {
    translated_text: String,
    target_language: Option<String>,
    source_language: Option<String>,
}

fn normalize_language_tag(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if !trimmed.is_ascii() || !(1..=35).contains(&trimmed.len()) {
        return None;
    }
    let mut subtags = trimmed.split('-');
    let primary = subtags.next()?;
    if !(2..=8).contains(&primary.len()) || !primary.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    for sub in subtags {
        if !(1..=8).contains(&sub.len()) || !sub.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
    }
    Some(trimmed.to_owned())
}

fn cache_key(text: &str, target_language: &str, source_language: Option<&str>) -> [u8; 32] {
    let target_lower = target_language.to_ascii_lowercase();
    let source_lower = source_language.map(str::to_ascii_lowercase);

    let mut hasher = Sha256::new();
    hasher.update((text.len() as u64).to_le_bytes());
    hasher.update(text.as_bytes());
    hasher.update((target_lower.len() as u64).to_le_bytes());
    hasher.update(target_lower.as_bytes());
    match source_lower.as_deref() {
        Some(src) => {
            hasher.update([1u8]);
            hasher.update((src.len() as u64).to_le_bytes());
            hasher.update(src.as_bytes());
        }
        None => {
            hasher.update([0u8]);
        }
    }
    hasher.finalize().into()
}

async fn request_upstream(
    cfg: &TranslateConfig,
    text: &str,
    target_language: &str,
    source_language: Option<&str>,
) -> Result<UpstreamResponse, String> {
    let payload = UpstreamRequest {
        text,
        target_language,
        source_language,
    };
    let body = serde_json::to_vec(&payload)
        .map_err(|error| format!("encode translate payload failed: {error}"))?;
    let path = std::env::temp_dir().join(format!(
        "open-campus-translate-{}.json",
        uuid::Uuid::new_v4()
    ));
    fs::write(&path, body).map_err(|error| format!("write translate payload failed: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    let _guard = TempFile(path.clone());

    let mut child = Command::new(&cfg.curl)
        .args([
            "--silent",
            "--show-error",
            "--fail-with-body",
            "--max-time",
            "10",
            "--request",
            "POST",
            &cfg.url,
            "--header",
            "@-",
            "--data-binary",
        ])
        .arg(format!("@{}", path.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("spawn curl failed: {error}"))?;

    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "curl stdin is unavailable".to_string())?;
        let mut headers = String::from("Content-Type: application/json\r\n");
        if let Some(token) = cfg
            .token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty() && !t.contains(['\r', '\n']))
        {
            headers.push_str(&format!("Authorization: Bearer {token}\r\n"));
        }
        stdin
            .write_all(headers.as_bytes())
            .await
            .map_err(|error| format!("write translate headers failed: {error}"))?;
    }

    let output = timeout(
        Duration::from_secs(UPSTREAM_TIMEOUT_SECS),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| "Translate request timed out".to_string())?
    .map_err(|error| format!("wait for curl failed: {error}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "Translate request failed ({}): {} {}",
            output.status,
            stderr.trim(),
            stdout.trim()
        ));
    }

    let parsed: UpstreamResponse = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("decode translate response failed: {error}"))?;
    if parsed.translated_text.trim().is_empty() {
        return Err("Translate upstream returned empty translatedText".into());
    }
    Ok(parsed)
}

pub async fn translate_text(
    State(state): State<AppState>,
    AuthViewer(_viewer_did): AuthViewer,
    Json(body): Json<TranslateTextInput>,
) -> XrpcResult<Json<Value>> {
    if body.text.trim().is_empty() {
        return Err(XrpcError::bad_request("Text must not be empty"));
    }
    if body.text.chars().count() > MAX_TEXT_CHARS {
        return Err(XrpcError::bad_request_with_code(
            "TextTooLong",
            format!("Text exceeds maximum length of {MAX_TEXT_CHARS} characters"),
        ));
    }

    let target_language = normalize_language_tag(&body.target_language).ok_or_else(|| {
        XrpcError::bad_request_with_code("InvalidTargetLanguage", "Invalid target language")
    })?;

    let source_language = match body.source_language.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) if raw.eq_ignore_ascii_case("auto") => None,
        Some(raw) => Some(normalize_language_tag(raw).ok_or_else(|| {
            XrpcError::bad_request_with_code("InvalidSourceLanguage", "Invalid source language")
        })?),
    };

    let Some(cfg) = state.config.translate.as_ref() else {
        return Err(XrpcError::service_unavailable(
            "Translation service is not configured",
        ));
    };

    let key = cache_key(&body.text, &target_language, source_language.as_deref());
    if let Some(hit) = state.translate_cache.get(&key) {
        return Ok(Json(json!({
            "translatedText": hit.translated_text,
            "targetLanguage": hit.target_language,
            "sourceLanguage": hit.source_language,
        })));
    }

    let upstream = match request_upstream(
        cfg,
        &body.text,
        &target_language,
        source_language.as_deref(),
    )
    .await
    {
        Ok(res) => res,
        Err(error) => {
            tracing::warn!(%error, "Translation upstream request failed");
            return Err(XrpcError::service_unavailable(
                "Translation service unavailable",
            ));
        }
    };

    let result_target = upstream
        .target_language
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| target_language.clone());
    let result_source = upstream
        .source_language
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| source_language.clone());

    let entry = CachedTranslation {
        translated_text: upstream.translated_text,
        target_language: result_target,
        source_language: result_source,
    };
    state.translate_cache.insert(key, entry.clone());

    Ok(Json(json!({
        "translatedText": entry.translated_text,
        "targetLanguage": entry.target_language,
        "sourceLanguage": entry.source_language,
    })))
}
