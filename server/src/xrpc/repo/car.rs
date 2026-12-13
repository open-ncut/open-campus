mod codec;
mod restore;
mod verify;

use super::{ListQuery, list_records_in, records};
use crate::account_state::ACTIVE_LOCAL_USER_SQL;
use crate::xrpc::{XrpcError, XrpcResult};
use crate::{cid::next_tid, config::Config, plc::decrypt_key_material, state::AppState};
use atrium_api::types::string::Did;
use axum::{
    Router,
    extract::{Query, State},
    http::header,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use p256::{SecretKey, ecdsa::SigningKey, pkcs8::DecodePrivateKey};
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::Value;
use std::future::Future;
use tokio::sync::Semaphore;
use zeroize::Zeroizing;

const CAR_MIME: &str = "application/vnd.ipld.car";
const MAX_RECORDS: usize = 50_000;
const MAX_RECORD_BYTES: usize = 1_048_576;
const MAX_CAR_BYTES: usize = 32 * 1_048_576;
static ARCHIVE_SLOTS: Semaphore = Semaphore::const_new(2);

pub(in crate::xrpc) fn routes() -> Router<AppState> {
    Router::new()
        .route("/xrpc/com.atproto.sync.getRepo", get(get_repo))
        .route(
            "/xrpc/com.atproto.repo.importRepo",
            post(restore::import_repo),
        )
}

#[derive(Deserialize)]
struct GetRepoQuery {
    did: String,
    since: Option<String>,
}

async fn get_repo(
    State(state): State<AppState>,
    Query(query): Query<GetRepoQuery>,
) -> XrpcResult<Response> {
    let did = query
        .did
        .parse::<Did>()
        .map_err(|_| XrpcError::bad_request("Invalid DID"))?;
    if query.since.is_some() {
        return Err(XrpcError::bad_request(
            "This server provides full repository archives",
        ));
    }
    let slot = ARCHIVE_SLOTS.try_acquire().map_err(|_| archive_busy())?;
    let cfg = state.config.clone();
    let (did, key, rev, records, slot) = state
        .db
        .read(move |conn| {
            let key = account_signing_key(conn, &cfg, did.as_str())?;
            let rev = next_tid()
                .parse()
                .map_err(|_| XrpcError::internal("Could not generate a repository revision"))?;
            let records = collect_records(conn, &cfg.public_url, did.as_str())?;
            Ok((did, key, rev, records, slot))
        })
        .await?;
    let archive = run_in_worker(async move {
        let _slot = slot;
        codec::export(did, key, rev, records).await
    })
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, CAR_MIME),
            (header::CONTENT_DISPOSITION, "attachment; filename=repo.car"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        archive,
    )
        .into_response())
}

fn account_signing_key(conn: &Connection, cfg: &Config, did: &str) -> XrpcResult<SigningKey> {
    let encrypted: Vec<u8> = conn
        .query_row(
            &format!(
                "SELECT signing_key_enc FROM users
                 WHERE did = ?1 AND {ACTIVE_LOCAL_USER_SQL} AND signing_key_enc IS NOT NULL"
            ),
            [did],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| {
            XrpcError::new(
                axum::http::StatusCode::NOT_FOUND,
                "RepoNotFound",
                "Local repository not found",
            )
        })?;
    let pkcs8 = Zeroizing::new(
        decrypt_key_material(&cfg.derive_kek(), &encrypted, did.as_bytes())
            .map_err(|_| XrpcError::internal("Could not load the repository signing key"))?,
    );
    SecretKey::from_pkcs8_der(&pkcs8)
        .map(SigningKey::from)
        .map_err(|_| XrpcError::internal("Could not load the repository signing key"))
}

type ArchiveRecords = Vec<(String, Vec<u8>)>;

fn collect_records(conn: &Connection, public_url: &str, did: &str) -> XrpcResult<ArchiveRecords> {
    let mut records = Vec::new();
    let mut total_bytes = 0;
    for collection in records::collections(conn, did)? {
        let uri_prefix = format!("at://{did}/{collection}/");
        let mut cursor = None;
        loop {
            let page = list_records_in(
                conn,
                public_url,
                ListQuery {
                    repo: did.to_owned(),
                    collection: collection.clone(),
                    reverse: true,
                    limit: Some(100),
                    cursor,
                },
            )?;
            for record in page["records"].as_array().ok_or_else(invalid_record)? {
                let rkey = record["uri"]
                    .as_str()
                    .and_then(|uri| uri.strip_prefix(&uri_prefix))
                    .ok_or_else(invalid_record)?;
                super::validate_rkey(rkey).map_err(|_| invalid_record())?;
                if records.len() == MAX_RECORDS {
                    return Err(archive_too_large());
                }
                let value = record
                    .get("value")
                    .filter(|value| value.is_object())
                    .ok_or_else(invalid_record)?;
                let encoded = codec::encode_record(value)?;
                if encoded.len() > MAX_RECORD_BYTES {
                    return Err(archive_too_large());
                }
                let path = format!("{collection}/{rkey}");
                total_bytes += path.len() + encoded.len();
                if total_bytes > MAX_CAR_BYTES {
                    return Err(archive_too_large());
                }
                records.push((path, encoded));
            }
            cursor = page
                .get("cursor")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if cursor.is_none() {
                break;
            }
        }
    }
    Ok(records)
}

async fn run_in_worker<T: Send + 'static>(
    task: impl Future<Output = XrpcResult<T>> + Send + 'static,
) -> XrpcResult<T> {
    let runtime = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || runtime.block_on(task))
        .await
        .map_err(|error| {
            tracing::error!(%error, "repository archive worker failed");
            XrpcError::internal("Repository archive processing failed")
        })?
}

fn invalid_record() -> XrpcError {
    XrpcError::internal("A public repository record cannot be encoded as AT Protocol data")
}

fn archive_too_large() -> XrpcError {
    XrpcError::bad_request_with_code("RepoTooLarge", "Repository exceeds archive size limits")
}

fn archive_busy() -> XrpcError {
    XrpcError::too_many_requests_with_message(
        "Repository archive workers are busy. Please try again.",
    )
}
