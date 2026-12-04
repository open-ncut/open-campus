use super::{
    ARCHIVE_SLOTS, ArchiveRecords, CAR_MIME, MAX_CAR_BYTES, account_signing_key, archive_busy,
    archive_too_large, codec, run_in_worker, verify,
};
use crate::{
    auth::{SCOPE_ACCESS, extract_bearer, verify_token},
    config::Config,
    state::AppState,
    views::try_resolve_at_uri,
    xrpc::{
        XrpcError, XrpcResult, auxiliary,
        poll::WriteMode,
        repo::{
            GetRecordQuery, perform_create_record, perform_put_record, read_record,
            records::Interaction,
        },
    },
};
use atrium_api::types::string::Did;
use axum::{
    body::to_bytes,
    extract::{Request, State},
    http::{StatusCode, header},
};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::time::Duration;

const PROFILE: &str = "app.bsky.actor.profile";

pub(super) async fn import_repo(
    State(state): State<AppState>,
    request: Request,
) -> XrpcResult<StatusCode> {
    let token = extract_bearer(request.headers())
        .ok_or_else(|| XrpcError::unauthorized("Sign in with your main account password"))?
        .to_owned();
    let claims = verify_token(&token, &state.config.jwt_secret, SCOPE_ACCESS)
        .filter(|claims| !claims.app_password)
        .ok_or_else(|| XrpcError::unauthorized("Sign in with your main account password"))?;
    let did = claims
        .sub
        .parse::<Did>()
        .map_err(|_| XrpcError::unauthorized("Invalid account DID"))?;
    let content_type = request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());
    if content_type != Some(CAR_MIME) {
        return Err(XrpcError {
            status: StatusCode::UNSUPPORTED_MEDIA_TYPE,
            error: "InvalidContentType".into(),
            message: format!("Repository archives require {CAR_MIME}"),
        });
    }
    let length = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|length| *length > 0)
        .ok_or_else(|| XrpcError::bad_request("Repository archives require Content-Length"))?;
    if length > MAX_CAR_BYTES {
        return Err(archive_too_large());
    }

    let slot = ARCHIVE_SLOTS.try_acquire().map_err(|_| archive_busy())?;
    let cfg = state.config.clone();
    let verify_cfg = cfg.clone();
    let (did, key, slot) = state
        .db
        .read(move |conn| {
            let key = *account_signing_key(conn, &verify_cfg, did.as_str())?.verifying_key();
            Ok((did, key, slot))
        })
        .await?;
    let bytes = tokio::time::timeout(
        Duration::from_secs(30),
        to_bytes(request.into_body(), length),
    )
    .await
    .map_err(|_| XrpcError::bad_request("Repository archive upload timed out"))?
    .map_err(|_| XrpcError::bad_request("Archive body does not match its Content-Length"))?;
    if bytes.len() != length {
        return Err(XrpcError::bad_request(
            "Archive body does not match its Content-Length",
        ));
    }
    let (did, records, slot) = run_in_worker(async move {
        let records = verify::verify(&bytes, &did, &key).await?;
        Ok((did, records, slot))
    })
    .await?;
    state
        .db
        .write(move |conn| {
            let _slot = slot;
            let tx = conn.transaction()?;
            let did = did.as_str();
            let current_version = tx.query_row(
                "SELECT COALESCE((SELECT version FROM account_session_versions WHERE user_did = ?1), 0)",
                [did],
                |row| row.get::<_, i64>(0),
            )?;
            if verify_token(&token, &cfg.jwt_secret, SCOPE_ACCESS).is_none()
                || i64::try_from(claims.session_version).ok() != Some(current_version)
            {
                return Err(XrpcError::unauthorized("Session has expired"));
            }
            if account_signing_key(&tx, &cfg, did)?.verifying_key() != &key {
                return Err(XrpcError::bad_request(
                    "The repository signing key changed during import",
                ));
            }
            restore_records(&tx, &cfg, did, records)?;
            tx.commit()?;
            Ok(StatusCode::OK)
        })
        .await
}

fn restore_records(
    conn: &Connection,
    cfg: &Config,
    did: &str,
    mut records: ArchiveRecords,
) -> XrpcResult<()> {
    records.sort_by_key(|(path, _)| {
        let (collection, _) = split(path);
        match collection {
            "app.bsky.feed.post" | "app.bsky.graph.list" => 0,
            PROFILE | auxiliary::THREADGATE | auxiliary::POSTGATE => 2,
            _ => 1,
        }
    });
    let previous_notice = conn.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM notifications",
        [],
        |row| row.get::<_, i64>(0),
    )?;
    let mut query = GetRecordQuery {
        repo: did.to_owned(),
        collection: String::new(),
        rkey: String::new(),
        cid: None,
    };
    for (path, bytes) in records {
        let (collection, rkey) = split(&path);
        let value = verify::decode_record(&bytes, collection)?;
        query.collection.clear();
        query.collection.push_str(collection);
        query.rkey.clear();
        query.rkey.push_str(rkey);
        match read_record(conn, &query) {
            Ok(existing) => {
                let existing = &existing["value"];
                if codec::encode_record(existing)? == bytes {
                    continue;
                }
                if collection != PROFILE || !profile_is_empty(conn, did, existing)? {
                    return Err(conflict(&path));
                }
            }
            Err(error) if error.status == StatusCode::NOT_FOUND => {}
            Err(error) => return Err(error),
        }

        if collection == PROFILE {
            perform_put_record(conn, cfg, did, collection, rkey, &value)?;
        } else {
            ensure_no_subject_conflict(conn, did, collection, &path, &value)?;
            perform_create_record(
                conn,
                cfg,
                did,
                collection,
                Some(rkey.into()),
                &value,
                WriteMode::Import,
                None,
            )?;
        }
        let saved = read_record(conn, &query)?;
        if codec::encode_record(&saved["value"])? != bytes {
            return Err(XrpcError::bad_request_with_code(
                "InvalidRepo",
                format!("The local server cannot preserve archived record {path}"),
            ));
        }
    }
    // Replay enters through the normal write path. Drop notifications generated by the
    // restore while the transaction still holds them, including cascading push deliveries.
    conn.execute(
        "DELETE FROM notifications WHERE id > ?1 AND author_did = ?2",
        params![previous_notice, did],
    )?;
    Ok(())
}

fn profile_is_empty(conn: &Connection, did: &str, record: &Value) -> XrpcResult<bool> {
    if record != &serde_json::json!({"$type": PROFILE}) {
        return Ok(false);
    }
    let has_profile = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM aux_records WHERE author_did = ?1 AND collection = ?2)
             OR EXISTS(SELECT 1 FROM users WHERE did = ?1 AND
                       (display_name IS NOT NULL OR description IS NOT NULL
                        OR avatar_url IS NOT NULL OR banner_url IS NOT NULL))",
        params![did, PROFILE],
        |row| row.get::<_, bool>(0),
    )?;
    Ok(!has_profile)
}

fn ensure_no_subject_conflict(
    conn: &Connection,
    did: &str,
    collection: &str,
    path: &str,
    value: &Value,
) -> XrpcResult<()> {
    let Some(interaction) = Interaction::for_collection(collection) else {
        return Ok(());
    };
    let subject = match interaction {
        Interaction::Follow => value["subject"].as_str().map(str::to_owned),
        _ => value
            .pointer("/subject/uri")
            .and_then(Value::as_str)
            .map(|uri| try_resolve_at_uri(conn, uri))
            .transpose()?,
    };
    if let Some(subject) = subject
        && interaction.has_subject(conn, did, &subject)?
    {
        return Err(conflict(path));
    }
    Ok(())
}

fn split(path: &str) -> (&str, &str) {
    path.split_once('/').expect("validated repository path")
}

fn conflict(path: &str) -> XrpcError {
    XrpcError {
        status: StatusCode::CONFLICT,
        error: "RepoConflict".into(),
        message: format!("Archive conflicts with local record {path}"),
    }
}
