use super::{
    PART_SIZE, Service, XrpcError, XrpcResult, io_error, plan, sql_i64, sql_u64, transcode,
};
use crate::{cid::cid_from_bytes, state::AppState};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};
use tokio::{io::AsyncWriteExt, sync::Notify};
use uuid::Uuid;

const LEASE_SECONDS: i64 = 60;
const TERMINAL_RETENTION_SECONDS: i64 = 7 * 24 * 60 * 60;

#[derive(Clone)]
pub(super) struct Job {
    pub id: String,
    owner: String,
    pub size_bytes: u64,
    pub state: String,
    pub expires_at: i64,
    progress: Option<u8>,
    result_cid: Option<String>,
    failure_code: Option<String>,
    failure_reason: Option<String>,
}

impl Job {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            owner: row.get("owner_did")?,
            size_bytes: sql_u64(row.get::<_, i64>("size_bytes")?, 4)?,
            state: row.get("state")?,
            expires_at: row.get("expires_at")?,
            progress: row.get("progress")?,
            result_cid: row.get("result_cid")?,
            failure_code: row.get("failure_code")?,
            failure_reason: row.get("failure_reason")?,
        })
    }

    pub(super) fn for_owner(conn: &Connection, id: &str, owner: &str) -> XrpcResult<Self> {
        conn.query_row(
            "SELECT * FROM video_jobs WHERE id = ?1 AND owner_did = ?2",
            params![id, owner],
            Self::from_row,
        )
        .optional()?
        .ok_or_else(|| XrpcError::not_found("Video job not found"))
    }

    pub(super) fn ensure_uploading(&self) -> XrpcResult<()> {
        if self.state != "created" || self.expires_at <= Utc::now().timestamp() {
            return Err(XrpcError::bad_request("Video upload is no longer active"));
        }
        Ok(())
    }

    pub(super) fn transfer_finished(&self) -> bool {
        matches!(
            self.state.as_str(),
            "queued" | "processing" | "completed" | "failed"
        )
    }

    pub(super) fn transfer_status(&self, conn: &Connection) -> XrpcResult<Value> {
        let mut status = plan(&self.id, self.size_bytes, self.expires_at);
        let finished = self.transfer_finished();
        let state = if finished {
            "completed"
        } else if self.state == "created" && self.expires_at <= Utc::now().timestamp() {
            "expired"
        } else {
            &self.state
        };
        status["state"] = json!(state);
        let parts = conn
            .prepare("SELECT part_number FROM video_parts WHERE job_id = ?1 ORDER BY part_number")?
            .query_map([&self.id], |row| sql_u64(row.get(0)?, 0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        status["receivedParts"] = json!(parts);
        if finished {
            status["completedJobId"] = json!(self.id);
            status["jobStatus"] = self.status(conn)?;
        }
        Ok(status)
    }

    pub(super) fn status(&self, conn: &Connection) -> XrpcResult<Value> {
        let state = match self.state.as_str() {
            "completed" => "JOB_STATE_COMPLETED",
            "failed" | "aborted" | "expired" => "JOB_STATE_FAILED",
            "created" if self.expires_at <= Utc::now().timestamp() => "JOB_STATE_FAILED",
            "processing" => "JOB_STATE_ENCODING",
            _ => "JOB_STATE_QUEUED",
        };
        let mut status = json!({"jobId": self.id, "did": self.owner, "state": state});
        if let Some(progress) = self.progress {
            status["progress"] = json!(progress);
        }
        if let Some(result_cid) = &self.result_cid {
            let size = conn.query_row(
                "SELECT size FROM blobs WHERE cid = ?1",
                [result_cid],
                |row| sql_u64(row.get(0)?, 0),
            )?;
            status["blob"] = json!({
                "$type": "blob", "ref": {"$link": result_cid}, "size": size, "mimeType": "video/mp4"
            });
        }
        if let Some(failure_code) = &self.failure_code {
            status["failureCode"] = json!(failure_code);
        }
        if let Some(failure_reason) = &self.failure_reason {
            status["error"] = json!(failure_reason);
        }
        Ok(status)
    }
}

pub(super) async fn worker(state: AppState, service: Weak<Service>, wake: Arc<Notify>) {
    let mut last_sweep = None::<tokio::time::Instant>;
    loop {
        let Some(active) = service.upgrade() else {
            return;
        };
        if last_sweep.is_none_or(|previous| previous.elapsed() >= Duration::from_secs(60)) {
            if let Err(error) = sweep(&state, &active.spool).await {
                tracing::error!(message = %error.message, "Could not clean up video uploads");
            }
            last_sweep = Some(tokio::time::Instant::now());
        }
        let lease = Uuid::new_v4().simple().to_string();
        match claim(&state, &lease).await {
            Ok(Some(job)) => {
                process(&state, &active, job, &lease).await;
                continue;
            }
            Ok(None) => {}
            Err(error) => {
                tracing::error!(message = %error.message, "Could not reserve a video job")
            }
        }
        drop(active);
        tokio::select! {
            _ = wake.notified() => {},
            _ = tokio::time::sleep(Duration::from_secs(3)) => {},
        }
    }
}

async fn claim(state: &AppState, lease: &str) -> XrpcResult<Option<Job>> {
    let lease = lease.to_owned();
    state
        .db
        .write(move |conn| {
            let now = Utc::now().timestamp();
            Ok(conn.query_row(
            "UPDATE video_jobs SET state = 'processing', worker = ?1, lease_until = ?2, progress = 0
             WHERE id = (SELECT id FROM video_jobs WHERE state = 'queued'
                         OR (state = 'processing' AND lease_until <= ?3)
                         ORDER BY created_at, id LIMIT 1)
             RETURNING *",
            params![lease, now + LEASE_SECONDS, now],
            Job::from_row,
        ).optional()?)
        })
        .await
}

async fn process(state: &AppState, service: &Service, job: Job, lease: &str) {
    let Some(tools) = &service.tools else {
        return;
    };
    let job_dir = service.spool.join(&job.id);
    let work = WorkDirectory(job_dir.join(lease));
    let progress = AtomicU8::new(0);
    let result = prepare(state, &job, &job_dir, &work.0, tools, &progress);
    tokio::pin!(result);
    let mut heartbeat = tokio::time::interval(Duration::from_secs(5));
    // The claim already published an initial processing state.
    heartbeat.tick().await;
    let result = loop {
        tokio::select! {
            result = &mut result => break result,
            _ = heartbeat.tick() => {
                let id = job.id.clone();
                let lease = lease.to_owned();
                let percent = progress.load(Ordering::Relaxed);
                let extended = state.db.write(move |conn| {
                    Ok(conn.execute(
                        "UPDATE video_jobs SET lease_until = ?1, progress = ?2
                         WHERE id = ?3 AND state = 'processing' AND worker = ?4",
                        params![Utc::now().timestamp() + LEASE_SECONDS, percent, id, lease],
                    )? == 1)
                }).await;
                match extended {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(error) => {
                        tracing::error!(message = %error.message, "Could not extend video processing lease");
                        return;
                    }
                }
            }
        }
    };

    match publish_result(state, job.clone(), lease, result).await {
        Ok(true) => {
            if let Err(error) = tokio::fs::remove_dir_all(&job_dir).await
                && error.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(%error, "Could not remove finished video upload parts");
            }
        }
        Ok(false) => {}
        Err(error) => {
            tracing::error!(message = %error.message, "Could not save video processing result")
        }
    }
}

async fn prepare(
    state: &AppState,
    job: &Job,
    job_dir: &Path,
    work: &Path,
    tools: &transcode::Tools,
    progress: &AtomicU8,
) -> Result<transcode::Output, transcode::Failure> {
    tokio::fs::create_dir(work).await?;
    let id = job.id.clone();
    let parts = state.db.read(move |conn| {
        Ok(conn.prepare(
            "SELECT part_number, cid, size_bytes FROM video_parts WHERE job_id = ?1 ORDER BY part_number",
        )?.query_map([id], |row| {
            Ok((sql_u64(row.get(0)?, 0)?, row.get::<_,String>(1)?, sql_u64(row.get(2)?, 2)?))
        })?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await.map_err(|error| {
        tracing::error!(message = %error.message, "Could not read stored video parts");
        transcode::Failure::storage()
    })?;
    if parts.len() as u64 != job.size_bytes.div_ceil(PART_SIZE) {
        return Err(transcode::Failure::storage());
    }

    let mut file = tokio::fs::File::create(work.join("input")).await?;
    for (part_number, expected_cid, size) in parts {
        let bytes = tokio::fs::read(job_dir.join(part_number.to_string())).await?;
        if bytes.len() as u64 != size || cid_from_bytes(&bytes) != expected_cid {
            return Err(transcode::Failure::storage());
        }
        file.write_all(&bytes).await?;
    }
    file.shutdown().await?;
    drop(file);
    tools.transcode(work, progress).await
}

struct WorkDirectory(PathBuf);
impl Drop for WorkDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn publish_result(
    state: &AppState,
    job: Job,
    lease: &str,
    result: Result<transcode::Output, transcode::Failure>,
) -> XrpcResult<bool> {
    let lease = lease.to_owned();
    let blobs = state.config.blob_dir.clone();
    state.db.write(move |conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let owns = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM video_jobs WHERE id = ?1 AND state = 'processing' AND worker = ?2)",
            params![job.id, lease],
            |r| r.get::<_, bool>(0),
        )?;
        if !owns {
            return Ok(false);
        }
        match result {
            Err(failure) => {
                tx.execute(
                    "UPDATE video_jobs SET state = 'failed', worker = NULL, lease_until = NULL,
                        failure_code = ?1, failure_reason = ?2 WHERE id = ?3",
                    params![failure.code, failure.reason, job.id],
                )?;
            }
            Ok(output) => {
                for asset in [&output.video, &output.thumbnail] {
                    let destination = blobs.join(&asset.cid);
                    // Jobs write to the same filesystem under the blob root. A
                    // hard link publishes the complete, verified asset at once.
                    match std::fs::hard_link(&asset.path, &destination) {
                        Ok(()) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(io_error(error)),
                    }
                    tx.execute(
                        "INSERT INTO blobs (cid, mime_type, size, file_path, uploader_did, created_at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                         ON CONFLICT(cid) DO UPDATE SET mime_type = excluded.mime_type,
                             size = excluded.size, file_path = excluded.file_path",
                        params![asset.cid, asset.mime, sql_i64(asset.size)?, destination.to_string_lossy(), job.owner, Utc::now().to_rfc3339()],
                    )?;
                }
                std::fs::File::open(&blobs).and_then(|dir| dir.sync_all()).map_err(io_error)?;
                tx.execute(
                    "INSERT OR IGNORE INTO video_media (cid, thumbnail_cid, width, height) VALUES (?1, ?2, ?3, ?4)",
                    params![output.video.cid, output.thumbnail.cid, output.width, output.height],
                )?;
                tx.execute(
                    "UPDATE video_jobs SET state = 'completed', progress = 100, result_cid = ?1,
                        worker = NULL, lease_until = NULL WHERE id = ?2",
                    params![output.video.cid, job.id],
                )?;
            }
        }
        tx.execute("DELETE FROM video_parts WHERE job_id = ?1", [&job.id])?;
        tx.commit()?;
        Ok(true)
    }).await
}

async fn sweep(state: &AppState, spool: &Path) -> XrpcResult<()> {
    let active = state.db.write(|conn| {
        let now = Utc::now().timestamp();
        conn.execute(
            "UPDATE video_jobs SET state = 'expired' WHERE state = 'created' AND expires_at <= ?1",
            [now],
        )?;
        conn.execute(
            "DELETE FROM video_parts WHERE job_id IN (SELECT id FROM video_jobs WHERE state IN ('aborted', 'expired'))",
            [],
        )?;
        conn.execute(
            "DELETE FROM video_jobs WHERE state IN ('completed', 'failed', 'aborted', 'expired') AND created_at <= ?1",
            [now - TERMINAL_RETENTION_SECONDS],
        )?;
        let mut stmt = conn.prepare(
            "SELECT id FROM video_jobs WHERE state IN ('created', 'queued', 'processing')",
        )?;
        Ok(stmt.query_map([], |row| row.get::<_,String>(0))?.collect::<rusqlite::Result<HashSet<_>>>()?)
    }).await?;
    let mut entries = match tokio::fs::read_dir(spool).await {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io_error(error)),
    };
    while let Some(entry) = entries.next_entry().await.map_err(io_error)? {
        let name = entry.file_name().to_string_lossy().into_owned();
        let file_type = entry.file_type().await.map_err(io_error)?;
        if file_type.is_dir()
            && Uuid::parse_str(&name).is_ok()
            && !active.contains(&name)
            && entry
                .metadata()
                .await
                .ok()
                .and_then(|metadata| metadata.modified().ok())
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age > Duration::from_secs(60))
        {
            let _ = tokio::fs::remove_dir_all(entry.path()).await;
        } else if let Some(id) = name.strip_suffix(".upload")
            && file_type.is_file()
            && Uuid::parse_str(id).is_ok()
            && entry
                .metadata()
                .await
                .ok()
                .and_then(|metadata| metadata.modified().ok())
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age > Duration::from_secs(7200))
        {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
    Ok(())
}
