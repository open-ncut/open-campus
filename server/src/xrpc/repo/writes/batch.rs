use super::{perform_create_record, perform_delete_record, perform_put_record};
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult, poll::WriteMode, record_uri, repo::repo_write_tx};
use axum::{Json, extract::State, http::HeaderMap};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
pub struct ApplyWritesInput {
    pub repo: String,
    pub writes: Vec<ApplyWriteOp>,
}

#[derive(Debug, Deserialize)]
pub struct ApplyWriteOp {
    #[serde(rename = "$type")]
    pub kind: String,
    pub collection: String,
    pub rkey: Option<String>,
    pub value: Option<Value>,
}

fn write_result(kind: &str, uri: String, cid: String) -> Value {
    json!({
        "$type": kind,
        "uri": uri,
        "cid": cid,
        "validationStatus": "valid"
    })
}

pub async fn apply_writes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ApplyWritesInput>,
) -> XrpcResult<Json<Value>> {
    let results = repo_write_tx(&state, &headers, &body.repo, move |tx, config, claims| {
        let viewer_did = &claims.sub;
        let audit_app_password_id = claims.app_password_id.as_deref();
        body.writes
            .into_iter()
            .map(|op| match op.kind.as_str() {
                "com.atproto.repo.applyWrites#create" => {
                    let record = op
                        .value
                        .ok_or_else(|| XrpcError::bad_request("Missing value for create write"))?;
                    let (uri, cid) = perform_create_record(
                        tx,
                        config,
                        viewer_did,
                        &op.collection,
                        op.rkey,
                        &record,
                        WriteMode::Create,
                        audit_app_password_id,
                    )?;
                    Ok(write_result(
                        "com.atproto.repo.applyWrites#createResult",
                        uri,
                        cid,
                    ))
                }
                "com.atproto.repo.applyWrites#update" => {
                    let rkey = op
                        .rkey
                        .ok_or_else(|| XrpcError::bad_request("Missing rkey for update write"))?;
                    let record = op
                        .value
                        .ok_or_else(|| XrpcError::bad_request("Missing value for update write"))?;
                    let (uri, cid) =
                        perform_put_record(tx, config, viewer_did, &op.collection, &rkey, &record)?;
                    Ok(write_result(
                        "com.atproto.repo.applyWrites#updateResult",
                        uri,
                        cid,
                    ))
                }
                "com.atproto.repo.applyWrites#delete" => {
                    let rkey = op
                        .rkey
                        .ok_or_else(|| XrpcError::bad_request("Missing rkey for delete write"))?;
                    perform_delete_record(
                        tx,
                        viewer_did,
                        &op.collection,
                        &rkey,
                        audit_app_password_id,
                    )?;
                    Ok(json!({ "$type": "com.atproto.repo.applyWrites#deleteResult" }))
                }
                other => Err(XrpcError::bad_request(format!(
                    "Unsupported applyWrites operation: {other}"
                ))),
            })
            .collect::<XrpcResult<Vec<_>>>()
    })
    .await?;

    Ok(Json(json!({ "results": results })))
}

fn resolve_subject_uri(conn: &rusqlite::Connection, record: &Value) -> XrpcResult<String> {
    let raw = record
        .pointer("/subject/uri")
        .and_then(|v| v.as_str())
        .ok_or_else(|| XrpcError::bad_request("Missing subject.uri"))?;
    Ok(crate::views::resolve_at_uri(conn, raw))
}

#[allow(clippy::too_many_arguments)]
fn create_post_interaction(
    conn: &rusqlite::Connection,
    table: &str,
    reason: &str,
    viewer_did: &str,
    uri: &str,
    rkey: &str,
    cid: &str,
    subject_uri: &str,
    record: &Value,
    created_at: &str,
) -> XrpcResult<()> {
    if let Ok(Some(old_uri)) = conn
        .query_row(
            &format!("SELECT uri FROM {table} WHERE user_did = ?1 AND post_uri = ?2"),
            params![viewer_did, subject_uri],
            |r| r.get::<_, String>(0),
        )
        .optional()
    {
        let _ = conn.execute(
            "DELETE FROM notifications WHERE record_uri = ?1",
            params![old_uri],
        );
    }

    conn.execute(
        &format!(
            "INSERT OR REPLACE INTO {table} (uri, rkey, user_did, post_uri, created_at, cid, record_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)"
        ),
        params![
            uri,
            rkey,
            viewer_did,
            subject_uri,
            created_at,
            cid,
            record.to_string()
        ],
    )
    .map_err(|e| XrpcError::bad_request(format!("{reason} failed: {e}")))?;

    create_notification_for_post(
        conn,
        subject_uri,
        viewer_did,
        reason,
        uri,
        cid,
        record,
        created_at,
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn create_like(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    viewer_did: &str,
    uri: &str,
    rkey: &str,
    cid: &str,
    record: &Value,
    created_at: &str,
) -> XrpcResult<()> {
    let subject_uri = resolve_subject_uri(conn, record)?;
    let subject_collection = record_uri::collection(&subject_uri)?;
    if subject_collection == "app.bsky.feed.generator" {
        let known = crate::views::build_feed_generators_for_db(conn, cfg)
            .iter()
            .any(|feed| feed.uri == subject_uri);
        if !known {
            return Err(XrpcError::not_found("Feed generator not found"));
        }
        conn.execute(
            "INSERT OR REPLACE INTO feed_likes(uri, rkey, user_did, feed_uri, created_at, cid, record_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![uri, rkey, viewer_did, subject_uri, created_at, cid, record.to_string()],
        )?;
        return Ok(());
    }
    if subject_collection == crate::labels::LABELER_SERVICE_COLLECTION {
        let (target_did, target_rkey) = subject_uri
            .strip_prefix("at://")
            .and_then(|rest| rest.split_once('/'))
            .and_then(|(did, tail)| tail.split_once('/').map(|(_, rk)| (did, rk)))
            .ok_or_else(|| XrpcError::bad_request("Invalid labeler service URI"))?;
        if target_rkey != "self" || !crate::labels::is_active_labeler(conn, cfg, target_did)? {
            return Err(XrpcError::not_found("Labeler service not found"));
        }
        conn.execute(
            "INSERT OR REPLACE INTO feed_likes(uri, rkey, user_did, feed_uri, created_at, cid, record_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![uri, rkey, viewer_did, subject_uri, created_at, cid, record.to_string()],
        )?;
        return Ok(());
    }
    create_post_interaction(
        conn,
        "likes",
        "like",
        viewer_did,
        uri,
        rkey,
        cid,
        &subject_uri,
        record,
        created_at,
    )
}

pub(super) fn create_repost(
    conn: &rusqlite::Connection,
    viewer_did: &str,
    uri: &str,
    rkey: &str,
    cid: &str,
    record: &Value,
    created_at: &str,
) -> XrpcResult<()> {
    let subject_uri = resolve_subject_uri(conn, record)?;
    create_post_interaction(
        conn,
        "reposts",
        "repost",
        viewer_did,
        uri,
        rkey,
        cid,
        &subject_uri,
        record,
        created_at,
    )
}

pub(super) fn create_follow(
    conn: &rusqlite::Connection,
    viewer_did: &str,
    uri: &str,
    rkey: &str,
    cid: &str,
    record: &Value,
    created_at: &str,
) -> XrpcResult<()> {
    let subject_did = record
        .get("subject")
        .and_then(|v| v.as_str())
        .ok_or_else(|| XrpcError::bad_request("Missing subject DID"))?
        .to_string();

    if let Ok(Some(old_uri)) = conn
        .query_row(
            "SELECT uri FROM follows WHERE follower_did = ?1 AND followee_did = ?2",
            params![viewer_did, subject_did],
            |r| r.get::<_, String>(0),
        )
        .optional()
    {
        let _ = conn.execute(
            "DELETE FROM notifications WHERE record_uri = ?1",
            params![old_uri],
        );
    }

    conn.execute(
        "INSERT OR REPLACE INTO follows (uri, rkey, follower_did, followee_did, created_at, cid, record_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![uri, rkey, viewer_did, subject_did, created_at, cid, record.to_string()],
    )
    .map_err(|e| XrpcError::bad_request(format!("follow failed: {e}")))?;

    if subject_did != viewer_did {
        let rec_json = serde_json::to_string(record).unwrap_or_else(|_| "{}".into());
        let _ = conn.execute(
            "INSERT INTO notifications (recipient_did, author_did, reason, reason_subject, record_uri, record_cid, record_json, created_at)
             VALUES (?1, ?2, 'follow', NULL, ?3, ?4, ?5, ?6)",
            params![subject_did, viewer_did, uri, cid, rec_json, created_at],
        );
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn create_notification_for_post(
    conn: &rusqlite::Connection,
    post_uri: &str,
    actor_did: &str,
    reason: &str,
    record_uri: &str,
    record_cid: &str,
    record: &Value,
    created_at: &str,
) {
    let author_did: Option<String> = conn
        .query_row(
            "SELECT author_did FROM posts WHERE uri = ?1",
            params![post_uri],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();
    if let Some(recipient) = author_did
        && recipient != actor_did
    {
        let rec_json = serde_json::to_string(record).unwrap_or_else(|_| "{}".into());
        let _ = conn.execute(
            "INSERT INTO notifications (recipient_did, author_did, reason, reason_subject, record_uri, record_cid, record_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                recipient,
                actor_did,
                reason,
                post_uri,
                record_uri,
                record_cid,
                rec_json,
                created_at
            ],
        );
    }
}
