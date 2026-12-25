use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::Router;
use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use std::io::ErrorKind;

const DEFAULT_CHANNEL: &str = "production";
const HEADER_PROTOCOL_VERSION: HeaderName = HeaderName::from_static("expo-protocol-version");
const HEADER_SFV_VERSION: HeaderName = HeaderName::from_static("expo-sfv-version");
const HEADER_SIGNATURE: HeaderName = HeaderName::from_static("expo-signature");

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/updates/manifest", get(get_manifest))
        .route("/updates/assets/{asset_key}", get(get_asset))
}

fn is_safe_segment(raw: &str, max_len: usize) -> bool {
    !raw.is_empty()
        && raw.len() <= max_len
        && raw != "."
        && raw != ".."
        && !raw.contains("..")
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// Extract `channel="..."` from RFC 8941 SFV dictionary sent in `expo-extra-params`
/// (populated by `Updates.setExtraParamAsync('channel', ...)`).
fn extract_channel_from_extra_params(raw: &str) -> Option<String> {
    for part in raw.split(',') {
        let trimmed = part.trim();
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        if key.trim() != "channel" {
            continue;
        }
        let val = value.trim();
        let unquoted = val
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(val)
            .trim();
        if !unquoted.is_empty() {
            return Some(unquoted.to_owned());
        }
    }
    None
}

fn resolve_channel(headers: &HeaderMap) -> Result<String, XrpcError> {
    let raw = header_str(headers, "expo-channel-name")
        .map(str::to_owned)
        .or_else(|| {
            header_str(headers, "expo-extra-params").and_then(extract_channel_from_extra_params)
        })
        .unwrap_or_else(|| DEFAULT_CHANNEL.to_owned());
    if !is_safe_segment(&raw, 64) {
        return Err(XrpcError::bad_request("Invalid expo channel name"));
    }
    Ok(raw)
}

fn no_update_response() -> XrpcResult<Response> {
    Response::builder()
        .status(StatusCode::NO_CONTENT)
        .header(HEADER_PROTOCOL_VERSION, "1")
        .header(HEADER_SFV_VERSION, "0")
        .header(header::CACHE_CONTROL, "private, max-age=0")
        .body(Body::empty())
        .map_err(|e| XrpcError::internal(format!("failed to build OTA 204 response: {e}")))
}

async fn get_manifest(State(state): State<AppState>, headers: HeaderMap) -> XrpcResult<Response> {
    let platform = header_str(&headers, "expo-platform")
        .ok_or_else(|| XrpcError::bad_request("Missing expo-platform header"))?;
    if !matches!(platform, "android" | "ios") {
        return Err(XrpcError::bad_request("Unsupported expo-platform"));
    }

    let runtime_version = header_str(&headers, "expo-runtime-version")
        .ok_or_else(|| XrpcError::bad_request("Missing expo-runtime-version header"))?;
    if !is_safe_segment(runtime_version, 64) {
        return Err(XrpcError::bad_request("Invalid expo-runtime-version"));
    }

    let channel = resolve_channel(&headers)?;

    let release_dir = state
        .config
        .ota_dir
        .join(runtime_version)
        .join(&channel)
        .join(platform)
        .join("current");

    let manifest_bytes = match tokio::fs::read(release_dir.join("manifest.json")).await {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return no_update_response(),
        Err(err) => {
            return Err(XrpcError::internal(format!(
                "failed to read OTA manifest: {err}"
            )));
        }
    };

    let update_id = match tokio::fs::read_to_string(release_dir.join("update-id.txt")).await {
        Ok(raw) if !raw.trim().is_empty() => Some(raw.trim().to_owned()),
        _ => serde_json::from_slice::<serde_json::Value>(&manifest_bytes)
            .ok()
            .and_then(|v| v.get("id").and_then(|id| id.as_str()).map(str::to_owned)),
    };

    if let (Some(current_id), Some(latest_id)) = (
        header_str(&headers, "expo-current-update-id"),
        update_id.as_deref(),
    ) && current_id.eq_ignore_ascii_case(latest_id)
    {
        return no_update_response();
    }

    let signature = match tokio::fs::read_to_string(release_dir.join("manifest.sig")).await {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(HeaderValue::from_str(trimmed).map_err(|e| {
                    XrpcError::internal(format!("invalid OTA manifest signature header: {e}"))
                })?)
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => None,
        Err(err) => {
            return Err(XrpcError::internal(format!(
                "failed to read OTA manifest signature: {err}"
            )));
        }
    };

    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(HEADER_PROTOCOL_VERSION, "1")
        .header(HEADER_SFV_VERSION, "0")
        .header(header::CACHE_CONTROL, "private, max-age=0")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");

    if let Some(sig) = signature {
        builder = builder.header(HEADER_SIGNATURE, sig);
    }

    builder
        .body(Body::from(manifest_bytes))
        .map_err(|e| XrpcError::internal(format!("failed to build OTA manifest response: {e}")))
}

fn asset_content_type(asset_key: &str) -> &'static str {
    let ext = asset_key
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "hbc" | "js" | "bundle" => "application/javascript",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

async fn get_asset(
    State(state): State<AppState>,
    AxumPath(asset_key): AxumPath<String>,
) -> XrpcResult<Response> {
    if !is_safe_segment(&asset_key, 128) {
        return Err(XrpcError::bad_request("Invalid OTA asset key"));
    }

    let asset_path = state.config.ota_dir.join("assets").join(&asset_key);
    let bytes = match tokio::fs::read(&asset_path).await {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return Err(XrpcError::not_found("OTA asset not found"));
        }
        Err(err) => {
            return Err(XrpcError::internal(format!(
                "failed to read OTA asset: {err}"
            )));
        }
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, asset_content_type(&asset_key))
        .header(header::CACHE_CONTROL, "public, max-age=31536000, immutable")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(bytes))
        .map_err(|e| XrpcError::internal(format!("failed to build OTA asset response: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, RequireLogin};
    use crate::db::Db;
    use crate::xrpc::build_router;
    use axum::body::to_bytes;
    use axum::http::Request;
    use std::path::{Path, PathBuf};
    use tower::ServiceExt;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("open-campus-ota-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn test_app(ota_dir: &Path, require_login: RequireLogin) -> Router {
        let mut cfg = Config::from_env();
        cfg.ota_dir = ota_dir.to_path_buf();
        cfg.require_login = require_login;
        let db = Db::open_in_memory().expect("in-memory db");
        build_router(AppState::new(cfg, db))
    }

    #[tokio::test]
    async fn manifest_returns_204_when_no_release_exists() {
        let tmp = TempDir::new();
        let app = test_app(tmp.path(), RequireLogin::On);

        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/updates/manifest")
                    .header("expo-platform", "android")
                    .header("expo-runtime-version", "oc-1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(resp.status(), StatusCode::NO_CONTENT);
        assert_eq!(resp.headers().get("expo-protocol-version").unwrap(), "1");
    }

    #[tokio::test]
    async fn manifest_serves_exact_bytes_signature_and_deduplicates_current_id() {
        let tmp = TempDir::new();
        let release_dir = tmp.path().join("oc-1/production/android/current");
        std::fs::create_dir_all(&release_dir).unwrap();

        let raw_manifest = br#"{"id":"11111111-2222-4333-8444-555555555555","createdAt":"2026-12-14T00:00:00.000Z","runtimeVersion":"oc-1","launchAsset":{"hash":"abc","key":"bundle","contentType":"application/javascript","url":"https://open.oak.md/updates/assets/bundle.hbc"},"assets":[],"metadata":{"channel":"production"},"extra":{}}"#;
        let sig = r#"sig="dGVzdA==", keyid="main", alg="rsa-v1_5-sha256""#;
        std::fs::write(release_dir.join("manifest.json"), raw_manifest).unwrap();
        std::fs::write(release_dir.join("manifest.sig"), format!("{sig}\n")).unwrap();
        std::fs::write(
            release_dir.join("update-id.txt"),
            "11111111-2222-4333-8444-555555555555\n",
        )
        .unwrap();

        let app = test_app(tmp.path(), RequireLogin::On);

        // Fresh client receives 200 + exact bytes + signature header.
        let resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/updates/manifest")
                    .header("expo-platform", "android")
                    .header("expo-runtime-version", "oc-1")
                    .header(
                        "expo-extra-params",
                        r#"android-build-number="1", channel="production""#,
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers().get("expo-protocol-version").unwrap(), "1");
        assert_eq!(resp.headers().get("expo-sfv-version").unwrap(), "0");
        assert_eq!(resp.headers().get("expo-signature").unwrap(), sig);
        let body = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        assert_eq!(body.as_ref(), raw_manifest);

        // Client already running the same update ID gets 204.
        let resp2 = app
            .oneshot(
                Request::builder()
                    .uri("/updates/manifest")
                    .header("expo-platform", "android")
                    .header("expo-runtime-version", "oc-1")
                    .header(
                        "expo-current-update-id",
                        "11111111-2222-4333-8444-555555555555",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(resp2.status(), StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn asset_endpoint_serves_immutable_bytes_and_rejects_traversal() {
        let tmp = TempDir::new();
        let assets_dir = tmp.path().join("assets");
        std::fs::create_dir_all(&assets_dir).unwrap();
        std::fs::write(assets_dir.join("abc123.hbc"), b"hermes-bytecode").unwrap();

        let app = test_app(tmp.path(), RequireLogin::On);

        let ok_resp = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/updates/assets/abc123.hbc")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok_resp.status(), StatusCode::OK);
        assert_eq!(
            ok_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/javascript"
        );
        assert_eq!(
            ok_resp.headers().get(header::CACHE_CONTROL).unwrap(),
            "public, max-age=31536000, immutable"
        );
        let body = to_bytes(ok_resp.into_body(), usize::MAX).await.unwrap();
        assert_eq!(body.as_ref(), b"hermes-bytecode");

        let bad_resp = app
            .oneshot(
                Request::builder()
                    .uri("/updates/manifest")
                    .header("expo-platform", "android")
                    .header("expo-runtime-version", "../etc")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_resp.status(), StatusCode::BAD_REQUEST);
    }
}
