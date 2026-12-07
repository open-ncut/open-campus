mod health;
pub use health::health;

use crate::auth::has_active_blob_session;
use crate::config::RequireLogin;
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    body::Body,
    extract::{Path, Query, Request, State},
    http::{HeaderValue, StatusCode, header},
    response::Response,
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use tower_http::services::ServeFile;

struct SyncStateRow {
    last_post_id: Option<String>,
    posts_synced: i64,
    last_synced_at: Option<String>,
    last_error: Option<String>,
}

async fn sync_status_value(state: &AppState, source: &str) -> XrpcResult<Value> {
    let source = source.to_owned();
    let status_source = source.clone();
    let row: Option<SyncStateRow> = state
        .db
        .read(move |conn| {
            let row = conn
                .query_row(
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
                .flatten();
            Ok(row)
        })
        .await?;
    Ok(match row {
        Some(r) => json!({
            "source": status_source,
            "lastPostId": r.last_post_id,
            "postsSynced": r.posts_synced,
            "lastSyncedAt": r.last_synced_at,
            "lastError": r.last_error
        }),
        None => json!({
            "source": status_source,
            "postsSynced": 0,
            "lastSyncedAt": null
        }),
    })
}

pub async fn dlxy_sync_status(State(state): State<AppState>) -> XrpcResult<Json<Value>> {
    Ok(Json(sync_status_value(&state, "dlxy").await?))
}

pub async fn xym_sync_status(State(state): State<AppState>) -> XrpcResult<Json<Value>> {
    Ok(Json(sync_status_value(&state, "xym").await?))
}

pub async fn all_sync_status(State(state): State<AppState>) -> XrpcResult<Json<Value>> {
    let sources: Vec<Value> = state
        .db
        .read(|conn| {
            let mut stmt = match conn.prepare(
                "SELECT s.source_key, s.driver, s.school_id, s.school_name, s.feed_rkey,
                        s.enabled, s.pinned, st.last_post_id, COALESCE(st.posts_synced, 0),
                        st.last_synced_at, st.last_error
                 FROM sync_sources s
                 LEFT JOIN sync_state st ON st.source = s.source_key
                 ORDER BY s.pinned DESC, s.driver ASC, s.school_id ASC",
            ) {
                Ok(s) => s,
                Err(_) => return Ok(vec![]),
            };
            let sources = stmt
                .query_map([], |r| {
                    Ok(json!({
                        "sourceKey": r.get::<_, String>(0)?,
                        "driver": r.get::<_, String>(1)?,
                        "schoolId": r.get::<_, i64>(2)?,
                        "schoolName": r.get::<_, String>(3)?,
                        "feedRkey": r.get::<_, String>(4)?,
                        "enabled": r.get::<_, i64>(5)? != 0,
                        "pinned": r.get::<_, i64>(6)? != 0,
                        "lastPostId": r.get::<_, Option<String>>(7)?,
                        "postsSynced": r.get::<_, i64>(8)?,
                        "lastSyncedAt": r.get::<_, Option<String>>(9)?,
                        "lastError": r.get::<_, Option<String>>(10)?,
                    }))
                })
                .ok()
                .map(|it| it.filter_map(Result::ok).collect())
                .unwrap_or_default();
            Ok(sources)
        })
        .await?;
    Ok(Json(json!({
        "dlxy": sync_status_value(&state, "dlxy").await?,
        "xym": sync_status_value(&state, "xym").await?,
        "sources": sources,
    })))
}

pub async fn serve_blob_path(
    State(state): State<AppState>,
    Path(cid): Path<String>,
    request: Request,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, cid, request).await
}

#[derive(Debug, Deserialize)]
pub struct GetBlobQuery {
    pub cid: String,
}

pub async fn serve_blob_xrpc(
    State(state): State<AppState>,
    Query(q): Query<GetBlobQuery>,
    request: Request,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, q.cid, request).await
}

async fn serve_blob_inner(state: &AppState, cid: String, request: Request) -> XrpcResult<Response> {
    match state.config.require_login {
        RequireLogin::Off => {}
        RequireLogin::Shadow => {
            if !has_active_blob_session(state, request.headers()).await? {
                tracing::info!(
                    event = "anonymous_allowed",
                    method = %request.method(),
                    path = %request.uri().path(),
                    "blob auth shadow: allowing unauthenticated blob request"
                );
            }
        }
        RequireLogin::On => {
            if !has_active_blob_session(state, request.headers()).await? {
                return Err(XrpcError::unauthorized("Authentication required"));
            }
        }
    }
    // Only canonical content-addressed blobs are addressable; this also prevents
    // any path traversal through the fallback filesystem join.
    if !crate::cid::is_valid_cid_v1_raw(&cid) {
        return Err(XrpcError::not_found("Blob not found"));
    }
    let fallback = state.config.blob_dir.join(&cid);
    let (mime, path): (String, String) = state
        .db
        .read(move |conn| {
            conn.query_row(
                "SELECT mime_type, file_path FROM blobs WHERE cid = ?1",
                [cid],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| XrpcError::not_found("Blob not found"))
        })
        .await?;
    let path = if tokio::fs::metadata(&path)
        .await
        .is_ok_and(|meta| meta.is_file())
    {
        std::path::PathBuf::from(path)
    } else {
        fallback
    };
    let mime = mime
        .parse()
        .unwrap_or_else(|_| "application/octet-stream".parse().expect("valid MIME"));
    let mut response = ServeFile::new_with_mime(path, &mime)
        .try_call(request)
        .await
        .map_err(|error| {
            tracing::error!(%error, "Cannot stream blob");
            XrpcError::internal("Cannot stream blob")
        })?
        .map(Body::new);
    if response.status() == StatusCode::NOT_FOUND {
        return Err(XrpcError::not_found("Blob file missing"));
    }
    let cache = response.status().is_success();
    let headers = response.headers_mut();
    if cache {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, no-store"),
        );
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox"),
    );
    Ok(response)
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

pub async fn empty_ok() -> Json<Value> {
    Json(json!({}))
}

pub async fn get_labeler_services(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "views": [crate::labels::build_labeler_service_view(&state.config)]
    }))
}

pub async fn unspecced_config() -> Json<Value> {
    Json(json!({ "checkEmailConfirmed": false }))
}

pub async fn unspecced_age_assurance() -> Json<Value> {
    Json(json!({ "status": "assured", "access": "full" }))
}
