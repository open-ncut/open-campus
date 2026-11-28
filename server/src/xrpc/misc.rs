use crate::auth::{optional_viewer_did, require_viewer_did};
use crate::state::AppState;
use crate::sync::dlxy::run_dlxy_sync_once;
use crate::views::{build_profile_basic, get_user_by_actor};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "open-campus" }))
}

#[derive(Debug, Deserialize)]
pub struct SyncQuery {
    pub pages: Option<usize>,
}

pub async fn trigger_dlxy_sync(
    State(state): State<AppState>,
    Query(q): Query<SyncQuery>,
) -> XrpcResult<Json<Value>> {
    let pages = q.pages.unwrap_or(state.config.dlxy_initial_pages);
    let report = run_dlxy_sync_once(state.db.clone(), state.config.clone(), pages)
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

pub async fn dlxy_sync_status(State(state): State<AppState>) -> Json<Value> {
    let row: Option<SyncStateRow> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT last_post_id, posts_synced, last_synced_at, last_error FROM sync_state WHERE source = 'dlxy'",
            [],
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
        Some(r) => Json(json!({
            "source": "dlxy",
            "lastPostId": r.last_post_id,
            "postsSynced": r.posts_synced,
            "lastSyncedAt": r.last_synced_at,
            "lastError": r.last_error
        })),
        None => Json(json!({
            "source": "dlxy",
            "postsSynced": 0,
            "lastSyncedAt": null
        })),
    }
}

pub async fn serve_blob_path(
    State(state): State<AppState>,
    Path(cid): Path<String>,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, &cid)
}

#[derive(Debug, Deserialize)]
pub struct GetBlobQuery {
    pub cid: String,
}

pub async fn serve_blob_xrpc(
    State(state): State<AppState>,
    Query(q): Query<GetBlobQuery>,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, &q.cid)
}

fn serve_blob_inner(state: &AppState, cid: &str) -> XrpcResult<Response> {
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
    let bytes = std::fs::read(&path).map_err(|_| XrpcError::not_found("Blob file missing"))?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            (
                header::CACHE_CONTROL,
                "public, max-age=31536000, immutable".into(),
            ),
        ],
        bytes,
    )
        .into_response())
}

#[derive(Debug, Deserialize)]
pub struct ProxyImageQuery {
    pub url: String,
}

pub async fn proxy_image(
    State(state): State<AppState>,
    Query(q): Query<ProxyImageQuery>,
) -> XrpcResult<Response> {
    if !(q.url.starts_with("http://") || q.url.starts_with("https://")) {
        return Err(XrpcError::bad_request("Invalid image URL"));
    }
    let resp = state
        .http
        .get(&q.url)
        .send()
        .await
        .map_err(|e| XrpcError::bad_request(format!("Upstream image fetch failed: {e}")))?;

    if !resp.status().is_success() {
        return Err(XrpcError::not_found("Upstream image unavailable"));
    }

    let content_type = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .to_string();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| XrpcError::internal(format!("Read image body failed: {e}")))?;

    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "public, max-age=86400".into()),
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

pub async fn update_seen(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    state.db.with_conn(|conn| {
        let _ = conn.execute(
            "UPDATE notifications SET is_read = 1 WHERE recipient_did = ?1",
            params![viewer],
        );
    });
    Ok(Json(json!({})))
}

pub async fn notification_preferences() -> Json<Value> {
    Json(json!({ "preferences": {} }))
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

pub async fn unspecced_age_assurance() -> Json<Value> {
    Json(json!({ "status": "assured", "access": "full" }))
}
