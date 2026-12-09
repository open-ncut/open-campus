mod queue;
mod transcode;

use super::{XrpcError, XrpcResult};
use crate::{
    auth::{
        SCOPE_ACCESS, SCOPE_VIDEO_LIMITS, SCOPE_VIDEO_UPLOAD, extract_bearer, require_viewer_did,
        verify_token,
    },
    cid::cid_from_bytes,
    state::AppState,
};
use axum::{
    Extension, Json, Router,
    body::to_bytes,
    extract::{Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use jsonwebtoken::{EncodingKey, Header, encode};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    io::AsyncWriteExt,
    sync::{Notify, Semaphore},
};
use uuid::Uuid;

const MAX_SIZE: u64 = 300_000_000;
const MAX_CAPTION_SIZE: usize = 20_000;
const PART_SIZE: u64 = 4 * 1024 * 1024;
const UPLOAD_TTL_SECONDS: i64 = 24 * 60 * 60;
const MAX_ACTOR_PENDING: u64 = 2;
const DAILY_ACTOR_BYTES: u64 = 1_200_000_000;
const MAX_GLOBAL_PENDING_BYTES: u64 = 2_400_000_000;

pub(super) fn sql_i64(value: u64) -> XrpcResult<i64> {
    i64::try_from(value).map_err(|_| XrpcError::internal("Video metadata exceeds storage limits"))
}

pub(super) fn sql_u64(value: i64, column: usize) -> rusqlite::Result<u64> {
    u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, value))
}

struct Service {
    tools: Option<transcode::Tools>,
    spool: PathBuf,
    part_slots: Semaphore,
    wake: Arc<Notify>,
}

pub(super) fn routes(state: &AppState) -> Router<AppState> {
    let service = Arc::new(Service {
        tools: transcode::Tools::from_env(),
        spool: state.config.blob_dir.join(".video-jobs"),
        part_slots: Semaphore::new(8),
        wake: Arc::new(Notify::new()),
    });
    if service.tools.is_some()
        && let Ok(runtime) = tokio::runtime::Handle::try_current()
    {
        runtime.spawn(queue::worker(
            state.clone(),
            Arc::downgrade(&service),
            service.wake.clone(),
        ));
    }

    Router::new()
        .route("/xrpc/com.atproto.server.getServiceAuth", get(service_auth))
        .route("/xrpc/app.bsky.video.getUploadLimits", get(upload_limits))
        .route("/xrpc/app.bsky.video.startUpload", post(start_upload))
        .route("/xrpc/app.bsky.video.uploadPart", post(upload_part))
        .route("/xrpc/app.bsky.video.finishUpload", post(finish_upload))
        .route("/xrpc/app.bsky.video.getUploadStatus", get(upload_status))
        .route("/xrpc/app.bsky.video.abortUpload", post(abort_upload))
        .route("/xrpc/app.bsky.video.getJobStatus", get(job_status))
        .layer(Extension(service))
}

#[derive(Deserialize)]
struct ServiceAuth {
    aud: String,
    lxm: String,
    exp: Option<usize>,
}

async fn service_auth(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ServiceAuth>,
) -> XrpcResult<Json<Value>> {
    let secret = &state.config.jwt_secret;
    let mut claims = extract_bearer(&headers)
        .and_then(|token| verify_token(token, secret, SCOPE_ACCESS))
        .ok_or_else(|| XrpcError::unauthorized("A valid access token is required"))?;
    let scope = match query.lxm.as_str() {
        "app.bsky.video.getUploadLimits" => SCOPE_VIDEO_LIMITS,
        "com.atproto.repo.uploadBlob" => SCOPE_VIDEO_UPLOAD,
        _ => {
            return Err(XrpcError::bad_request(
                "Unsupported service authentication method",
            ));
        }
    };
    if query.aud != state.config.service_did {
        return Err(XrpcError::bad_request(
            "Unsupported service authentication audience",
        ));
    }
    let now = Utc::now().timestamp().max(0) as usize;
    let max_ttl = if scope == SCOPE_VIDEO_UPLOAD {
        30 * 60
    } else {
        60
    };
    claims.exp = claims
        .exp
        .min(now.saturating_add(max_ttl))
        .min(query.exp.unwrap_or(usize::MAX));
    if claims.exp <= now {
        return Err(XrpcError::unauthorized("Session has expired"));
    }
    // Preserve the parent credential's revocation and session-version fields.
    claims.scope = scope.into();
    claims.iat = now;
    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|_| XrpcError::internal("Cannot issue a video service token"))?;
    Ok(Json(json!({"token": token})))
}

fn service_owner(state: &AppState, headers: &HeaderMap, scope: &str) -> XrpcResult<String> {
    extract_bearer(headers)
        .and_then(|token| verify_token(token, &state.config.jwt_secret, scope))
        .filter(|claims| claims.exp > Utc::now().timestamp().max(0) as usize)
        .map(|claims| claims.sub)
        .ok_or_else(|| XrpcError::unauthorized("A valid video service token is required"))
}

fn check_capacity(conn: &Connection, owner: &str, additional: u64, now: i64) -> XrpcResult<()> {
    let stats: (u64, u64, u64) = conn.query_row(
        "SELECT
           (SELECT count(*) FROM video_jobs WHERE owner_did = ?1 AND
             ((state = 'created' AND expires_at > ?2) OR state IN ('queued', 'processing'))),
           COALESCE((SELECT sum(size_bytes) FROM video_jobs WHERE owner_did = ?1
             AND created_at > ?3 AND state NOT IN ('aborted', 'expired')), 0),
           COALESCE((SELECT sum(size_bytes) FROM video_jobs WHERE
             (state = 'created' AND expires_at > ?2) OR state IN ('queued', 'processing')), 0)",
        params![owner, now, now - UPLOAD_TTL_SECONDS],
        |row| {
            Ok((
                sql_u64(row.get(0)?, 0)?,
                sql_u64(row.get(1)?, 1)?,
                sql_u64(row.get(2)?, 2)?,
            ))
        },
    )?;
    if stats.0 >= MAX_ACTOR_PENDING
        || stats.1.saturating_add(additional) > DAILY_ACTOR_BYTES
        || stats.2.saturating_add(additional) > MAX_GLOBAL_PENDING_BYTES
    {
        return Err(XrpcError::too_many_requests());
    }
    Ok(())
}

async fn upload_limits(
    State(state): State<AppState>,
    Extension(service): Extension<Arc<Service>>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let owner = service_owner(&state, &headers, SCOPE_VIDEO_LIMITS)?;
    if service.tools.is_none() {
        return Ok(Json(
            json!({"canUpload": false, "message": "Video processing is unavailable on this server."}),
        ));
    }
    let available = state
        .db
        .read(
            move |conn| match check_capacity(conn, &owner, 1, Utc::now().timestamp()) {
                Ok(()) => Ok(true),
                Err(error) if error.status == StatusCode::TOO_MANY_REQUESTS => Ok(false),
                Err(error) => Err(error),
            },
        )
        .await?;
    Ok(Json(json!({"canUpload": available})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StartUpload {
    size_bytes: u64,
    mime_type: String,
    name: String,
}

async fn start_upload(
    State(state): State<AppState>,
    Extension(service): Extension<Arc<Service>>,
    headers: HeaderMap,
    Json(input): Json<StartUpload>,
) -> XrpcResult<Json<Value>> {
    let owner = service_owner(&state, &headers, SCOPE_VIDEO_UPLOAD)?;
    if service.tools.is_none() {
        return Err(XrpcError::service_unavailable(
            "Video processing is unavailable on this server",
        ));
    }
    if !(1..=MAX_SIZE).contains(&input.size_bytes) {
        return Err(XrpcError::bad_request(
            "Video must be no larger than 300 MB",
        ));
    }
    if !matches!(
        input.mime_type.as_str(),
        "video/mp4" | "video/webm" | "video/mpeg" | "video/quicktime" | "image/gif"
    ) {
        return Err(XrpcError::bad_request("Unsupported video format"));
    }
    if input.name.is_empty()
        || input.name.len() > 128
        || !input
            .name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(XrpcError::bad_request("Invalid video filename"));
    }

    state.db.write(move |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = Utc::now().timestamp();
        let existing: Option<(String, u64, String, i64)> = tx.query_row(
            "SELECT id, size_bytes, mime_type, expires_at FROM video_jobs WHERE owner_did = ?1 AND name = ?2",
            params![owner, input.name],
            |row| {
                Ok((
                    row.get(0)?,
                    sql_u64(row.get(1)?, 1)?,
                    row.get(2)?,
                    row.get(3)?,
                ))
            },
        ).optional()?;
        let (id, expires_at) = if let Some((id, size, mime, expiry)) = existing {
            if size != input.size_bytes || mime != input.mime_type {
                return Err(XrpcError::bad_request("Upload name is already in use"));
            }
            (id, expiry)
        } else {
            check_capacity(&tx, &owner, input.size_bytes, now)?;
            let id = Uuid::new_v4().simple().to_string();
            let expiry = now + UPLOAD_TTL_SECONDS;
            tx.execute(
                "INSERT INTO video_jobs (id, owner_did, name, mime_type, size_bytes, state, created_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'created', ?6, ?7)",
                params![id, owner, input.name, input.mime_type, sql_i64(input.size_bytes)?, now, expiry],
            )?;
            (id, expiry)
        };
        tx.commit()?;
        Ok(Json(plan(&id, input.size_bytes, expires_at)))
    }).await
}

fn plan(id: &str, size_bytes: u64, expires_at: i64) -> Value {
    json!({
        "jobId": id,
        "partSizeBytes": PART_SIZE,
        "partCount": size_bytes.div_ceil(PART_SIZE),
        "expiresAt": DateTime::<Utc>::from_timestamp(expires_at, 0)
            .map(|date| date.to_rfc3339()).unwrap_or_default(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    job_id: String,
    part_number: u64,
}

async fn upload_part(
    State(state): State<AppState>,
    Extension(service): Extension<Arc<Service>>,
    Query(part): Query<Part>,
    request: Request,
) -> XrpcResult<Json<Value>> {
    let owner = service_owner(&state, request.headers(), SCOPE_VIDEO_UPLOAD)?;
    if request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        != Some("application/octet-stream")
    {
        return Err(XrpcError::bad_request(
            "Expected an application/octet-stream video part",
        ));
    }
    if part.part_number == 0 || part.part_number > MAX_SIZE.div_ceil(PART_SIZE) {
        return Err(XrpcError::bad_request("Invalid video part number"));
    }
    let _permit = service
        .part_slots
        .try_acquire()
        .map_err(|_| XrpcError::too_many_requests())?;
    let bytes = tokio::time::timeout(
        Duration::from_secs(85),
        to_bytes(request.into_body(), PART_SIZE as usize),
    )
    .await
    .map_err(|_| XrpcError::bad_request("Video part upload timed out"))?
    .map_err(|_| XrpcError::bad_request("Cannot read video part"))?;
    let size = bytes.len() as u64;
    let cid = cid_from_bytes(&bytes);

    tokio::fs::create_dir_all(&service.spool)
        .await
        .map_err(io_error)?;
    let temporary = TemporaryFile(
        service
            .spool
            .join(format!("{}.upload", Uuid::new_v4().simple())),
    );
    let mut file = tokio::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temporary.0)
        .await
        .map_err(io_error)?;
    file.write_all(&bytes).await.map_err(io_error)?;
    file.sync_all().await.map_err(io_error)?;
    drop(file);

    let spool = service.spool.clone();
    state.db.write(move |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let job = queue::Job::for_owner(&tx, &part.job_id, &owner)?;
        job.ensure_uploading()?;
        let offset = (part.part_number - 1) * PART_SIZE;
        let expected = job.size_bytes.saturating_sub(offset).min(PART_SIZE);
        if expected == 0 || size != expected {
            return Err(XrpcError::bad_request("Video part size does not match the upload plan"));
        }
        let previous: Option<String> = tx.query_row(
            "SELECT cid FROM video_parts WHERE job_id = ?1 AND part_number = ?2",
            params![job.id, sql_i64(part.part_number)?], |row| row.get(0),
        ).optional()?;
        if previous.as_ref().is_some_and(|saved| saved != &cid) {
            return Err(XrpcError::bad_request("An uploaded part cannot be replaced"));
        }
        let work = spool.join(&job.id);
        std::fs::create_dir_all(&work).map_err(io_error)?;
        std::fs::rename(&temporary.0, work.join(part.part_number.to_string())).map_err(io_error)?;
        std::fs::File::open(&work).and_then(|dir| dir.sync_all()).map_err(io_error)?;
        tx.execute(
            "INSERT OR IGNORE INTO video_parts (job_id, part_number, cid, size_bytes) VALUES (?1, ?2, ?3, ?4)",
            params![job.id, sql_i64(part.part_number)?, cid, sql_i64(size)?],
        )?;
        tx.commit()?;
        Ok(Json(json!({"partNumber": part.part_number, "sizeBytes": size})))
    }).await
}

struct TemporaryFile(PathBuf);

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobQuery {
    job_id: String,
}

async fn finish_upload(
    State(state): State<AppState>,
    Extension(service): Extension<Arc<Service>>,
    headers: HeaderMap,
    Json(input): Json<JobQuery>,
) -> XrpcResult<Json<Value>> {
    let owner = service_owner(&state, &headers, SCOPE_VIDEO_UPLOAD)?;
    let response = state
        .db
        .write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut job = queue::Job::for_owner(&tx, &input.job_id, &owner)?;
            if job.state == "created" {
                job.ensure_uploading()?;
                let (count, total): (u64, u64) = tx.query_row(
                "SELECT count(*), COALESCE(sum(size_bytes), 0) FROM video_parts WHERE job_id = ?1",
                 [&job.id], |row| Ok((sql_u64(row.get(0)?, 0)?, sql_u64(row.get(1)?, 1)?)),
            )?;
                if count != job.size_bytes.div_ceil(PART_SIZE) || total != job.size_bytes {
                    return Err(XrpcError::bad_request_with_code(
                        "MissingParts",
                        "Upload is missing video parts",
                    ));
                }
                tx.execute(
                    "UPDATE video_jobs SET state = 'queued' WHERE id = ?1",
                    [&job.id],
                )?;
                job.state = "queued".into();
            }
            if !job.transfer_finished() {
                return Err(XrpcError::bad_request("Video upload is no longer active"));
            }
            let payload = json!({"completedJobId": job.id, "jobStatus": job.status(&tx)?});
            tx.commit()?;
            Ok(Json(payload))
        })
        .await?;
    service.wake.notify_one();
    Ok(response)
}

async fn upload_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<JobQuery>,
) -> XrpcResult<Json<Value>> {
    let owner = service_owner(&state, &headers, SCOPE_VIDEO_UPLOAD)?;
    state
        .db
        .read(move |conn| {
            let job = queue::Job::for_owner(conn, &query.job_id, &owner)?;
            Ok(Json(job.transfer_status(conn)?))
        })
        .await
}

async fn abort_upload(
    State(state): State<AppState>,
    Extension(service): Extension<Arc<Service>>,
    headers: HeaderMap,
    Json(input): Json<JobQuery>,
) -> XrpcResult<Json<Value>> {
    let owner = service_owner(&state, &headers, SCOPE_VIDEO_UPLOAD)?;
    let response = state
        .db
        .write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let mut job = queue::Job::for_owner(&tx, &input.job_id, &owner)?;
            if job.state == "created" {
                job.state = if job.expires_at <= Utc::now().timestamp() {
                    "expired"
                } else {
                    "aborted"
                }
                .into();
                tx.execute(
                    "UPDATE video_jobs SET state = ?1 WHERE id = ?2",
                    params![job.state, job.id],
                )?;
            }
            let payload = job.transfer_status(&tx)?;
            tx.commit()?;
            Ok(Json(payload))
        })
        .await?;
    service.wake.notify_one();
    Ok(response)
}

async fn job_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<JobQuery>,
) -> XrpcResult<Json<Value>> {
    let owner =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    state
        .db
        .read(move |conn| {
            let job = queue::Job::for_owner(conn, &query.job_id, &owner)?;
            Ok(Json(json!({"jobStatus": job.status(conn)?})))
        })
        .await
}

fn io_error(error: std::io::Error) -> XrpcError {
    tracing::error!(%error, "Video file operation failed");
    XrpcError::internal("Video storage is unavailable")
}

pub(super) fn validate_caption_file(body: &[u8]) -> XrpcResult<()> {
    let header = std::str::from_utf8(body).ok().and_then(|text| {
        text.trim_start_matches('\u{feff}')
            .split(['\r', '\n'])
            .next()
    });
    if body.len() > MAX_CAPTION_SIZE
        || !header.is_some_and(|line| {
            line == "WEBVTT" || line.starts_with("WEBVTT ") || line.starts_with("WEBVTT\t")
        })
    {
        return Err(XrpcError::bad_request("Invalid WebVTT caption file"));
    }
    Ok(())
}

pub(super) fn validate_post_video(conn: &Connection, record: &Value) -> XrpcResult<Option<String>> {
    let embed = post_media(record);
    if embed["$type"] != "app.bsky.embed.video" {
        return Ok(None);
    }
    let cid = embed
        .pointer("/video/ref/$link")
        .and_then(Value::as_str)
        .filter(|cid| crate::cid::is_valid_cid_v1_raw(cid))
        .ok_or_else(|| XrpcError::bad_request("Invalid video blob"))?;
    let size: Option<u64> = conn.query_row(
        "SELECT b.size FROM video_media v JOIN blobs b USING (cid) WHERE v.cid = ?1 AND b.mime_type = 'video/mp4'",
        [cid], |row| sql_u64(row.get(0)?, 0),
    ).optional()?;
    if size.is_none()
        || size != embed["video"]["size"].as_u64()
        || embed["video"]["mimeType"] != "video/mp4"
    {
        return Err(XrpcError::bad_request(
            "Video blob was not successfully processed",
        ));
    }
    if let Some(captions) = embed.get("captions") {
        let captions = captions
            .as_array()
            .filter(|tracks| tracks.len() <= 20)
            .ok_or_else(|| XrpcError::bad_request("Invalid video captions"))?;
        for track in captions {
            let cid = track
                .pointer("/file/ref/$link")
                .and_then(Value::as_str)
                .filter(|cid| crate::cid::is_valid_cid_v1_raw(cid))
                .ok_or_else(|| XrpcError::bad_request("Invalid caption blob"))?;
            let size: Option<u64> = conn.query_row(
                "SELECT size FROM blobs WHERE cid = ?1 AND mime_type = 'text/vtt' AND size <= ?2",
                params![cid, MAX_CAPTION_SIZE as i64], |row| sql_u64(row.get(0)?, 0),
            ).optional()?;
            if size.is_none()
                || size != track["file"]["size"].as_u64()
                || track["file"]["mimeType"] != "text/vtt"
            {
                return Err(XrpcError::bad_request("Invalid caption blob"));
            }
        }
    }
    Ok(Some(json!({"$type": "app.bsky.embed.video"}).to_string()))
}

fn post_media(record: &Value) -> &Value {
    let embed = &record["embed"];
    if embed["$type"] == "app.bsky.embed.recordWithMedia" {
        &embed["media"]
    } else {
        embed
    }
}

pub(super) fn embed_view(
    conn: &Connection,
    state: &crate::config::Config,
    embed: &Value,
) -> rusqlite::Result<Option<Value>> {
    let Some(cid) = embed.pointer("/video/ref/$link").and_then(Value::as_str) else {
        return Ok(None);
    };
    conn.query_row(
        "SELECT thumbnail_cid, width, height FROM video_media WHERE cid = ?1",
        [cid],
        |row| {
            let thumb: String = row.get(0)?;
            let width: u32 = row.get(1)?;
            let height: u32 = row.get(2)?;
            let mut view = json!({
                "$type": "app.bsky.embed.video#view", "cid": cid,
                "playlist": state.blob_url(cid), "thumbnail": state.blob_url(&thumb),
                "aspectRatio": {"width": width, "height": height},
            });
            for field in ["alt", "presentation"] {
                if let Some(value) = embed[field].as_str() {
                    view[field] = json!(value);
                }
            }
            Ok(view)
        },
    )
    .optional()
}
