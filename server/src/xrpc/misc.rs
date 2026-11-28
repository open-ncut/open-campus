use crate::auth::{extract_bearer, optional_viewer_did, require_viewer_did};
use crate::config::constant_time_eq;
use crate::state::AppState;
use crate::sync::dlxy::run_dlxy_sync_once;
use crate::sync::xym::run_xym_sync_once;
use crate::views::{build_profile_basic, get_user_by_actor};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

pub async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "open-campus" }))
}

#[derive(Debug, Deserialize)]
pub struct SyncQuery {
    pub pages: Option<usize>,
}

fn require_admin(state: &AppState, headers: &HeaderMap) -> XrpcResult<()> {
    if let Some(expected) = state.config.admin_token.as_deref() {
        let authorized = extract_bearer(headers)
            .is_some_and(|provided| constant_time_eq(provided.as_bytes(), expected.as_bytes()));
        if !authorized {
            return Err(XrpcError::unauthorized("Admin token required"));
        }
    }
    Ok(())
}

pub async fn trigger_dlxy_sync(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SyncQuery>,
) -> XrpcResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let pages = q
        .pages
        .unwrap_or(state.config.dlxy_initial_pages)
        .clamp(1, 10);
    let _guard = state
        .dlxy_sync_lock
        .try_lock()
        .map_err(|_| XrpcError::bad_request("Sync already in progress"))?;
    let report = run_dlxy_sync_once(state.db.clone(), state.config.clone(), pages)
        .await
        .map_err(XrpcError::internal)?;
    Ok(Json(json!({ "ok": true, "report": report })))
}

pub async fn trigger_xym_sync(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SyncQuery>,
) -> XrpcResult<Json<Value>> {
    require_admin(&state, &headers)?;
    let pages = q
        .pages
        .unwrap_or(state.config.xym_initial_pages)
        .clamp(1, 10);
    let _guard = state
        .xym_sync_lock
        .try_lock()
        .map_err(|_| XrpcError::bad_request("Sync already in progress"))?;
    let report = run_xym_sync_once(state.db.clone(), state.config.clone(), pages)
        .await
        .map_err(XrpcError::internal)?;
    Ok(Json(json!({ "ok": true, "report": report })))
}

struct SyncStateRow {
    last_post_id: Option<String>,
    posts_synced: i64,
    last_synced_at: Option<String>,
    last_error: Option<String>,
}

fn sync_status_value(state: &AppState, source: &str) -> Value {
    let row: Option<SyncStateRow> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT last_post_id, posts_synced, last_synced_at, last_error FROM sync_state WHERE source = ?1",
            params![source],
            |r| {
                Ok(SyncStateRow {
                    last_post_id: r.get(0)?,
                    posts_synced: r.get(1)?,
                    last_synced_at: r.get(2)?,
                    last_error: r.get(3)?,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    });
    match row {
        Some(r) => json!({
            "source": source,
            "lastPostId": r.last_post_id,
            "postsSynced": r.posts_synced,
            "lastSyncedAt": r.last_synced_at,
            "lastError": r.last_error
        }),
        None => json!({
            "source": source,
            "postsSynced": 0,
            "lastSyncedAt": null
        }),
    }
}

pub async fn dlxy_sync_status(State(state): State<AppState>) -> Json<Value> {
    Json(sync_status_value(&state, "dlxy"))
}

pub async fn xym_sync_status(State(state): State<AppState>) -> Json<Value> {
    Json(sync_status_value(&state, "xym"))
}

pub async fn all_sync_status(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "dlxy": sync_status_value(&state, "dlxy"),
        "xym": sync_status_value(&state, "xym"),
    }))
}

pub async fn serve_blob_path(
    State(state): State<AppState>,
    Path(cid): Path<String>,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, &cid).await
}

#[derive(Debug, Deserialize)]
pub struct GetBlobQuery {
    pub cid: String,
}

pub async fn serve_blob_xrpc(
    State(state): State<AppState>,
    Query(q): Query<GetBlobQuery>,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, &q.cid).await
}

async fn serve_blob_inner(state: &AppState, cid: &str) -> XrpcResult<Response> {
    let meta: Option<(String, String)> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT mime_type, file_path FROM blobs WHERE cid = ?1",
            params![cid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten()
    });
    let Some((mime, path)) = meta else {
        return Err(XrpcError::not_found("Blob not found"));
    };
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| XrpcError::not_found("Blob file missing"))?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            (
                header::CACHE_CONTROL,
                "public, max-age=31536000, immutable".into(),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (header::CONTENT_SECURITY_POLICY, "sandbox".into()),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
pub struct ProxyImageQuery {
    pub url: String,
    pub sig: Option<String>,
}

const MAX_PROXY_IMAGE_BYTES: usize = 10 * 1024 * 1024;

fn is_fake_ip_range(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let octets = v4.octets();
            // RFC 2544 benchmarking range 198.18.0.0/15, widely used by TUN/fake-ip proxies (Clash/Mihomo/sing-box)
            octets[0] == 198 && (octets[1] & 0xfe) == 18
        }
        std::net::IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .is_some_and(|v4| is_fake_ip_range(std::net::IpAddr::V4(v4))),
    }
}

fn is_blocked_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let octets = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                // CGNAT 100.64.0.0/10
                || (octets[0] == 100 && (octets[1] & 0xc0) == 64)
                // Benchmarking 198.18.0.0/15
                || (octets[0] == 198 && (octets[1] & 0xfe) == 18)
                // Reserved / Class E 240.0.0.0/4
                || (octets[0] & 0xf0) == 240
                // "This network" 0.0.0.0/8
                || octets[0] == 0
        }
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_blocked_ip(std::net::IpAddr::V4(v4));
            }
            let segs = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // ULA fc00::/7
                || (segs[0] & 0xfe00) == 0xfc00
                // Link-local fe80::/10
                || (segs[0] & 0xffc0) == 0xfe80
        }
    }
}

fn is_blocked_resolved_ip(ip: std::net::IpAddr, host_is_ip_literal: bool) -> bool {
    if !host_is_ip_literal && is_fake_ip_range(ip) {
        return false;
    }
    is_blocked_ip(ip)
}

fn validate_proxy_image_url(raw: &str) -> Result<(reqwest::Url, String, u16), &'static str> {
    let parsed = reqwest::Url::parse(raw).map_err(|_| "Invalid image URL")?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err("Invalid image URL scheme");
    }
    let host = parsed.host_str().ok_or("Missing proxy host")?;
    let port = parsed.port_or_known_default().ok_or("Invalid proxy port")?;
    let host_unbracketed = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    let host_lower = host_unbracketed.trim_end_matches('.').to_ascii_lowercase();
    if host_lower.is_empty()
        || host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
    {
        return Err("Blocked proxy host");
    }
    if let Ok(ip) = host_lower.parse::<std::net::IpAddr>()
        && is_blocked_ip(ip)
    {
        return Err("Blocked private IP address");
    }
    let host_owned = host_unbracketed.to_string();
    Ok((parsed, host_owned, port))
}

pub async fn proxy_image(
    State(state): State<AppState>,
    Query(q): Query<ProxyImageQuery>,
) -> XrpcResult<Response> {
    let (parsed_url, host, port) =
        validate_proxy_image_url(&q.url).map_err(XrpcError::bad_request)?;

    let Some(sig) = q.sig.as_deref() else {
        return Err(XrpcError::bad_request("Missing image proxy signature"));
    };
    if !state.config.verify_proxy_image_sig(&q.url, sig) {
        return Err(XrpcError::bad_request("Invalid image proxy signature"));
    }

    let host_is_ip_literal = host.parse::<std::net::IpAddr>().is_ok();
    let addrs = tokio::net::lookup_host((host.as_str(), port))
        .await
        .map_err(|e| XrpcError::bad_gateway(format!("DNS lookup failed: {e}")))?;
    let mut validated_addrs = Vec::new();
    for addr in addrs {
        if is_blocked_resolved_ip(addr.ip(), host_is_ip_literal) {
            return Err(XrpcError::bad_request("Blocked private IP address"));
        }
        validated_addrs.push(addr);
    }
    if validated_addrs.is_empty() {
        return Err(XrpcError::bad_request("Blocked private IP address"));
    }

    let client = reqwest::Client::builder()
        .resolve_to_addrs(&host, &validated_addrs)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .user_agent("OpenCampus/0.1")
        .build()
        .map_err(|e| XrpcError::internal(format!("Failed to build proxy client: {e}")))?;

    let mut resp = client
        .get(parsed_url)
        .send()
        .await
        .map_err(|e| XrpcError::bad_gateway(format!("Upstream image fetch failed: {e}")))?;

    if resp.status().is_redirection() {
        return Err(XrpcError::bad_request("Redirects are not allowed"));
    }
    if !resp.status().is_success() {
        return Err(XrpcError::not_found("Upstream image unavailable"));
    }

    let content_type = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let mime_essence = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if !mime_essence.starts_with("image/") || mime_essence == "image/svg+xml" {
        return Err(XrpcError::bad_request("Unsupported image content type"));
    }

    if let Some(len) = resp.content_length()
        && len > MAX_PROXY_IMAGE_BYTES as u64
    {
        return Err(XrpcError::bad_request("Image too large"));
    }

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| XrpcError::internal(format!("Read image body failed: {e}")))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_PROXY_IMAGE_BYTES {
            return Err(XrpcError::bad_request("Image too large"));
        }
        bytes.extend_from_slice(&chunk);
    }

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=86400".into()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
        ],
        bytes,
    )
        .into_response())
}

pub async fn get_unread_count(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    let Some(viewer) = optional_viewer_did(&headers, &state.config.jwt_secret) else {
        return Json(json!({ "count": 0 }));
    };
    let count: i64 = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM notifications WHERE recipient_did = ?1 AND is_read = 0",
            params![viewer],
            |r| r.get(0),
        )
        .unwrap_or(0)
    });
    Json(json!({ "count": count }))
}

struct NotificationRow {
    author_did: String,
    reason: String,
    reason_subject: Option<String>,
    uri: String,
    cid: String,
    rec_json: String,
    is_read: i64,
    created_at: String,
}

pub async fn list_notifications(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;

    let notifications: Vec<Value> = state.db.with_conn(|conn| {
        let mut stmt = match conn.prepare(
            "SELECT author_did, reason, reason_subject, record_uri, record_cid, record_json, is_read, created_at
             FROM notifications
             WHERE recipient_did = ?1
             ORDER BY created_at DESC
             LIMIT 50",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows: Vec<NotificationRow> = stmt
            .query_map(params![viewer], |r| {
                Ok(NotificationRow {
                    author_did: r.get(0)?,
                    reason: r.get(1)?,
                    reason_subject: r.get(2)?,
                    uri: r.get(3)?,
                    cid: r.get(4)?,
                    rec_json: r.get(5)?,
                    is_read: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })
            .ok()
            .map(|it| it.filter_map(Result::ok).collect())
            .unwrap_or_default();

        rows.into_iter()
            .filter_map(|row| {
                let author = get_user_by_actor(conn, &row.author_did).ok()??;
                let record: Value = serde_json::from_str(&row.rec_json).unwrap_or(json!({}));
                let mut n = json!({
                    "uri": row.uri,
                    "cid": row.cid,
                    "author": build_profile_basic(conn, &author, Some(&viewer)),
                    "reason": row.reason,
                    "record": record,
                    "isRead": row.is_read != 0,
                    "indexedAt": row.created_at,
                    "labels": []
                });
                if let Some(subj) = row.reason_subject {
                    n["reasonSubject"] = json!(subj);
                }
                Some(n)
            })
            .collect()
    });

    Ok(Json(json!({ "notifications": notifications })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateSeenInput {
    #[serde(rename = "seenAt")]
    pub seen_at: Option<String>,
}

pub async fn update_seen(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let seen_at = if body.iter().all(|b| b.is_ascii_whitespace()) {
        None
    } else {
        let parsed: UpdateSeenInput = serde_json::from_slice(&body)
            .map_err(|_| XrpcError::bad_request("Invalid JSON body"))?;
        parsed.seen_at.filter(|s| !s.trim().is_empty())
    };
    state.db.with_conn(|conn| {
        if let Some(seen_at) = seen_at {
            let _ = conn.execute(
                "UPDATE notifications SET is_read = 1 WHERE recipient_did = ?1 AND created_at <= ?2",
                params![viewer, seen_at],
            );
        } else {
            let _ = conn.execute(
                "UPDATE notifications SET is_read = 1 WHERE recipient_did = ?1",
                params![viewer],
            );
        }
    });
    Ok(Json(json!({})))
}

pub async fn notification_preferences() -> Json<Value> {
    Json(json!({ "preferences": {} }))
}

pub async fn get_grouped_notifications() -> Json<Value> {
    Json(json!({
        "groups": [],
        "relatedViews": []
    }))
}

pub async fn age_assurance_config() -> Json<Value> {
    Json(json!({ "regions": [] }))
}

pub async fn age_assurance_state() -> Json<Value> {
    Json(json!({
        "state": {
            "status": "assured",
            "access": "full"
        },
        "metadata": {
            "accountCreatedAt": "2026-01-01T00:00:00Z"
        }
    }))
}

pub async fn empty_drafts() -> Json<Value> {
    Json(json!({ "drafts": [] }))
}

pub async fn empty_bookmarks() -> Json<Value> {
    Json(json!({ "bookmarks": [] }))
}

pub async fn empty_ok() -> Json<Value> {
    Json(json!({}))
}

pub async fn get_labeler_services() -> Json<Value> {
    Json(json!({ "views": [] }))
}

pub async fn unspecced_config() -> Json<Value> {
    Json(json!({ "checkEmailConfirmed": false }))
}

pub async fn unspecced_trending() -> Json<Value> {
    Json(json!({ "topics": [], "suggested": [] }))
}

pub async fn unspecced_trends() -> Json<Value> {
    Json(json!({ "trends": [] }))
}

pub async fn unspecced_age_assurance() -> Json<Value> {
    Json(json!({ "status": "assured", "access": "full" }))
}
