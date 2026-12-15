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
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower_http::services::ServeFile;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncChannelStatus {
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_post_id: Option<String>,
    pub posts_synced: i64,
    pub last_synced_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSourceStatus {
    pub source_key: String,
    pub driver: String,
    pub school_id: i64,
    pub school_name: String,
    pub feed_rkey: String,
    pub enabled: bool,
    pub pinned: bool,
    pub last_post_id: Option<String>,
    pub posts_synced: i64,
    pub last_synced_at: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllSyncStatus {
    pub dlxy: SyncChannelStatus,
    pub xym: SyncChannelStatus,
    pub sources: Vec<SyncSourceStatus>,
}

async fn load_sync_channel(state: &AppState, source: &str) -> XrpcResult<SyncChannelStatus> {
    let source = source.to_owned();
    let fallback_source = source.clone();
    let status_source = source.clone();
    let row = state
        .db
        .read(move |conn| {
            let row = conn
                .query_row(
                    "SELECT last_post_id, posts_synced, last_synced_at, last_error FROM sync_state WHERE source = ?1",
                    params![source],
                    |r| {
                        Ok(SyncChannelStatus {
                            source: status_source.clone(),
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
    Ok(row.unwrap_or(SyncChannelStatus {
        source: fallback_source,
        last_post_id: None,
        posts_synced: 0,
        last_synced_at: None,
        last_error: None,
    }))
}

pub(crate) async fn load_all_sync_status(state: &AppState) -> XrpcResult<AllSyncStatus> {
    let sources: Vec<SyncSourceStatus> = state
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
                    Ok(SyncSourceStatus {
                        source_key: r.get(0)?,
                        driver: r.get(1)?,
                        school_id: r.get(2)?,
                        school_name: r.get(3)?,
                        feed_rkey: r.get(4)?,
                        enabled: r.get::<_, i64>(5)? != 0,
                        pinned: r.get::<_, i64>(6)? != 0,
                        last_post_id: r.get(7)?,
                        posts_synced: r.get(8)?,
                        last_synced_at: r.get(9)?,
                        last_error: r.get(10)?,
                    })
                })
                .ok()
                .map(|it| it.filter_map(Result::ok).collect())
                .unwrap_or_default();
            Ok(sources)
        })
        .await?;
    Ok(AllSyncStatus {
        dlxy: load_sync_channel(state, "dlxy").await?,
        xym: load_sync_channel(state, "xym").await?,
        sources,
    })
}

pub async fn all_sync_status(State(state): State<AppState>) -> XrpcResult<Json<AllSyncStatus>> {
    Ok(Json(load_all_sync_status(&state).await?))
}

#[derive(Debug, Default, Deserialize)]
pub struct BlobPathQuery {
    pub w: Option<u32>,
}

pub async fn serve_blob_path(
    State(state): State<AppState>,
    Path(cid): Path<String>,
    Query(q): Query<BlobPathQuery>,
    request: Request,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, cid, q.w, request).await
}

#[derive(Debug, Deserialize)]
pub struct GetBlobQuery {
    pub cid: String,
    #[serde(default)]
    pub w: Option<u32>,
}

pub async fn serve_blob_xrpc(
    State(state): State<AppState>,
    Query(q): Query<GetBlobQuery>,
    request: Request,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, q.cid, q.w, request).await
}

async fn serve_blob_inner(
    state: &AppState,
    cid: String,
    requested_w: Option<u32>,
    request: Request,
) -> XrpcResult<Response> {
    match state.config.require_login {
        RequireLogin::Off => {}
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
    let cid_query = cid.clone();
    let (mime, path): (String, String) = state
        .db
        .read(move |conn| {
            conn.query_row(
                "SELECT mime_type, file_path FROM blobs WHERE cid = ?1",
                [cid_query],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| XrpcError::not_found("Blob not found"))
        })
        .await?;
    let orig_path = if tokio::fs::metadata(&path)
        .await
        .is_ok_and(|meta| meta.is_file())
    {
        std::path::PathBuf::from(path)
    } else {
        fallback
    };

    let mut serve_path = orig_path.clone();
    let mut serve_mime = mime.clone();
    if let Some(w) = requested_w {
        let want_webp = super::blob_thumb::accepts_webp(request.headers());
        if let Some((variant_path, variant_mime)) = super::blob_thumb::resolve_blob_variant(
            &state.config.blob_dir,
            &cid,
            &orig_path,
            &mime,
            w,
            want_webp,
        )
        .await
        {
            serve_path = variant_path;
            serve_mime = variant_mime.to_string();
        }
    }

    let mime = serve_mime
        .parse()
        .unwrap_or_else(|_| "application/octet-stream".parse().expect("valid MIME"));
    let mut response = ServeFile::new_with_mime(serve_path, &mime)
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
    if requested_w.is_some() {
        headers.insert(header::VARY, HeaderValue::from_static("Accept"));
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
