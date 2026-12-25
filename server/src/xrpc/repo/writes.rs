mod batch;

pub use batch::{ApplyWriteOp, ApplyWritesInput, apply_writes};
use batch::{create_follow, create_like, create_repost};

use super::media::{blob_exists, extract_embed_media};
use super::{blocks, repo_write_tx, validate_rkey};
use crate::cid::{cid_from_bytes, next_tid};
use crate::state::AppState;
use crate::xrpc::{
    XrpcError, XrpcResult, auxiliary,
    graph::{GraphCollection, GraphWrite},
    poll::{self, WriteMode},
    post_cleanup::{
        SuppressionReason, purge_deleted_post_dependents, purge_record_notifications,
        suppress_post_external_id,
    },
    post_features::PostWrite,
    verification,
};
use axum::{Json, extract::State, http::HeaderMap};
use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
pub struct CreateRecordInput {
    pub repo: String,
    pub collection: String,
    pub rkey: Option<String>,
    pub record: Value,
}

pub async fn create_record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateRecordInput>,
) -> XrpcResult<Json<Value>> {
    let (uri, cid) = repo_write_tx(&state, &headers, &body.repo, move |tx, cfg, claims| {
        perform_create_record(
            tx,
            cfg,
            &claims.sub,
            &body.collection,
            body.rkey,
            &body.record,
            WriteMode::Create,
            claims.app_password_id.as_deref(),
        )
    })
    .await?;
    Ok(record_write_response(uri, cid))
}

fn record_write_response(uri: String, cid: String) -> Json<Value> {
    Json(json!({
        "uri": uri,
        "cid": cid,
        "validationStatus": "valid"
    }))
}

fn normalize_created_at(raw: Option<&str>) -> Result<String, XrpcError> {
    let Some(s) = raw else {
        return Ok(Utc::now().to_rfc3339());
    };
    let parsed = chrono::DateTime::parse_from_rfc3339(s)
        .map_err(|_| XrpcError::bad_request("Invalid createdAt timestamp"))?;
    let parsed_utc = parsed.with_timezone(&Utc);
    if parsed_utc > Utc::now() + chrono::Duration::minutes(5) {
        return Err(XrpcError::bad_request("createdAt cannot be in the future"));
    }
    Ok(parsed_utc.to_rfc3339())
}

fn extract_created_at(record: &Value) -> Result<String, XrpcError> {
    let raw = match record.get("createdAt") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => return Err(XrpcError::bad_request("Invalid createdAt timestamp")),
    };
    normalize_created_at(raw)
}

#[allow(clippy::too_many_arguments)]
pub(in crate::xrpc::repo) fn perform_create_record(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    viewer_did: &str,
    collection: &str,
    rkey: Option<String>,
    record: &Value,
    mode: WriteMode,
    audit_app_password_id: Option<&str>,
) -> XrpcResult<(String, String)> {
    let rkey = rkey.unwrap_or_else(next_tid);
    validate_rkey(&rkey).map_err(XrpcError::bad_request)?;
    let uri = format!("at://{viewer_did}/{collection}/{rkey}");
    let created_at = extract_created_at(record)?;
    if collection == verification::COLLECTION {
        verification::ensure_trusted(conn, viewer_did)?;
        let (uri, cid) = auxiliary::save(conn, viewer_did, collection, &rkey, record, false)?;
        let subject_did =
            verification::index_create(conn, viewer_did, &rkey, &uri, &cid, record, &created_at)?;
        verification::write_audit(
            conn,
            "create",
            viewer_did,
            Some(&subject_did),
            &uri,
            audit_app_password_id,
            json!({
                "collection": collection,
                "rkey": rkey,
                "cid": cid,
            }),
        )?;
        return Ok((uri, cid));
    }
    if collection == crate::labels::LABELER_SERVICE_COLLECTION {
        crate::labels::ensure_trusted_labeler(conn, viewer_did)?;
        crate::labels::validate_labeler_service_record(&rkey, record)?;
        return auxiliary::save(conn, viewer_did, collection, &rkey, record, false);
    }
    if auxiliary::supports(collection) {
        return auxiliary::save(conn, viewer_did, collection, &rkey, record, false);
    }
    if collection == blocks::COLLECTION {
        return blocks::create(conn, viewer_did, uri, rkey, record, created_at);
    }
    if let Some(collection) = GraphCollection::from_nsid(collection) {
        return collection.write(
            conn,
            viewer_did,
            &rkey,
            record.clone(),
            created_at,
            GraphWrite::Create,
        );
    }
    let record_bytes =
        serde_json::to_vec(record).map_err(|e| XrpcError::internal(e.to_string()))?;
    let cid = cid_from_bytes(&record_bytes);

    create_collection_record(
        conn,
        cfg,
        viewer_did,
        collection,
        &uri,
        &rkey,
        &cid,
        record,
        &created_at,
        mode,
    )?;
    Ok((uri, cid))
}

#[allow(clippy::too_many_arguments)]
fn create_collection_record(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    viewer_did: &str,
    collection: &str,
    uri: &str,
    rkey: &str,
    cid: &str,
    record: &Value,
    created_at: &str,
    mode: WriteMode,
) -> XrpcResult<()> {
    match collection {
        "app.bsky.feed.post" => save_post(
            conn,
            PostWrite {
                uri,
                cid,
                author: viewer_did,
                created_at,
                record,
            },
            rkey,
            false,
            mode,
        )?,
        "app.bsky.feed.like" => {
            create_like(conn, cfg, viewer_did, uri, rkey, cid, record, created_at)?
        }
        "app.bsky.feed.repost" => {
            create_repost(conn, viewer_did, uri, rkey, cid, record, created_at)?
        }
        "app.bsky.graph.follow" => {
            create_follow(conn, viewer_did, uri, rkey, cid, record, created_at)?
        }
        _ => {
            return Err(XrpcError::bad_request(format!(
                "Unsupported record collection: {collection}"
            )));
        }
    }

    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct DeleteRecordInput {
    pub repo: String,
    pub collection: String,
    pub rkey: String,
}

pub async fn delete_record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<DeleteRecordInput>,
) -> XrpcResult<Json<Value>> {
    repo_write_tx(&state, &headers, &body.repo, move |tx, _, claims| {
        perform_delete_record(
            tx,
            &claims.sub,
            &body.collection,
            &body.rkey,
            claims.app_password_id.as_deref(),
        )
    })
    .await?;
    Ok(Json(json!({})))
}

pub(super) fn perform_delete_record(
    conn: &rusqlite::Connection,
    viewer_did: &str,
    collection: &str,
    rkey: &str,
    audit_app_password_id: Option<&str>,
) -> XrpcResult<()> {
    validate_rkey(rkey).map_err(XrpcError::bad_request)?;
    if let Some(collection) = GraphCollection::from_nsid(collection) {
        return collection.delete(conn, viewer_did, rkey);
    }
    if collection == verification::COLLECTION {
        let uri = format!("at://{viewer_did}/{collection}/{rkey}");
        if let Some(subject_did) = verification::unindex_delete(conn, viewer_did, rkey)? {
            verification::write_audit(
                conn,
                "delete",
                viewer_did,
                Some(&subject_did),
                &uri,
                audit_app_password_id,
                json!({
                    "collection": collection,
                    "rkey": rkey,
                }),
            )?;
        }
        auxiliary::remove(conn, viewer_did, collection, rkey)?;
        return Ok(());
    }
    if collection == crate::labels::LABELER_SERVICE_COLLECTION || auxiliary::supports(collection) {
        auxiliary::remove(conn, viewer_did, collection, rkey)?;
        return Ok(());
    }
    let uri = format!("at://{viewer_did}/{collection}/{rkey}");

    match collection {
        "app.bsky.feed.post" => delete_post(conn, viewer_did, &uri, rkey)?,
        "app.bsky.feed.like" => {
            conn.execute(
                "DELETE FROM feed_likes WHERE uri = ?1 AND user_did = ?2",
                params![&uri, viewer_did],
            )?;
            delete_interaction(conn, "likes", "user_did", viewer_did, &uri);
        }
        "app.bsky.feed.repost" => {
            delete_interaction(conn, "reposts", "user_did", viewer_did, &uri);
        }
        blocks::COLLECTION => {
            conn.execute(
                "DELETE FROM blocks WHERE uri = ?1 AND blocker_did = ?2",
                params![&uri, viewer_did],
            )?;
        }
        "app.bsky.graph.follow" => {
            delete_interaction(conn, "follows", "follower_did", viewer_did, &uri);
        }
        _ => {}
    }

    Ok(())
}

fn delete_post(
    conn: &rusqlite::Connection,
    viewer_did: &str,
    uri: &str,
    rkey: &str,
) -> XrpcResult<()> {
    let now = Utc::now().to_rfc3339();
    suppress_post_external_id(
        conn,
        uri,
        Some(viewer_did),
        SuppressionReason::UserDeleted,
        viewer_did,
        &now,
    )?;
    conn.execute(
        "DELETE FROM posts WHERE uri = ?1 AND author_did = ?2",
        params![uri, viewer_did],
    )?;
    purge_deleted_post_dependents(conn, viewer_did, uri, rkey, true)?;
    Ok(())
}

fn delete_interaction(
    conn: &rusqlite::Connection,
    table: &str,
    owner_col: &str,
    viewer_did: &str,
    uri: &str,
) {
    let _ = conn.execute(
        &format!("DELETE FROM {table} WHERE uri = ?1 AND {owner_col} = ?2"),
        params![uri, viewer_did],
    );
    let _ = purge_record_notifications(conn, uri);
}

#[derive(Debug, Deserialize)]
pub struct PutRecordInput {
    pub repo: String,
    pub collection: String,
    pub rkey: String,
    pub record: Value,
}

pub async fn put_record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PutRecordInput>,
) -> XrpcResult<Json<Value>> {
    let (uri, cid) = repo_write_tx(&state, &headers, &body.repo, move |tx, cfg, claims| {
        perform_put_record(
            tx,
            cfg,
            &claims.sub,
            &body.collection,
            &body.rkey,
            &body.record,
        )
    })
    .await?;
    Ok(record_write_response(uri, cid))
}

pub(in crate::xrpc::repo) fn perform_put_record(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    viewer_did: &str,
    collection: &str,
    rkey: &str,
    record: &Value,
) -> XrpcResult<(String, String)> {
    validate_rkey(rkey).map_err(XrpcError::bad_request)?;
    if let Some(collection) = GraphCollection::from_nsid(collection) {
        return collection.write(
            conn,
            viewer_did,
            rkey,
            record.clone(),
            extract_created_at(record)?,
            GraphWrite::Put,
        );
    }
    let uri = format!("at://{viewer_did}/{collection}/{rkey}");
    let cid = cid_from_bytes(&serde_json::to_vec(record).unwrap_or_default());

    if collection == crate::labels::LABELER_SERVICE_COLLECTION {
        crate::labels::ensure_trusted_labeler(conn, viewer_did)?;
        crate::labels::validate_labeler_service_record(rkey, record)?;
        return auxiliary::save(conn, viewer_did, collection, rkey, record, true);
    }
    if auxiliary::supports(collection) {
        return auxiliary::save(conn, viewer_did, collection, rkey, record, true);
    }
    match collection {
        "app.bsky.actor.profile" => {
            save_profile_record(conn, cfg, viewer_did, collection, rkey, record)
        }
        "app.bsky.feed.post" => {
            save_post(
                conn,
                PostWrite {
                    uri: &uri,
                    cid: &cid,
                    author: viewer_did,
                    created_at: &extract_created_at(record)?,
                    record,
                },
                rkey,
                true,
                WriteMode::Update,
            )?;
            Ok((uri, cid))
        }
        _ => Err(XrpcError::bad_request(format!(
            "Unsupported collection for putRecord: {collection}"
        ))),
    }
}

fn save_profile_record(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    viewer_did: &str,
    collection: &str,
    rkey: &str,
    record: &Value,
) -> XrpcResult<(String, String)> {
    if rkey != "self" {
        return Err(XrpcError::bad_request("Profile record key must be self"));
    }
    crate::labels::validate_self_labels(record).map_err(XrpcError::bad_request)?;
    let (uri, cid) = auxiliary::save(conn, viewer_did, collection, rkey, record, true)?;
    let display_name = record
        .get("displayName")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let description = record
        .get("description")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned);
    let avatar_url = record
        .pointer("/avatar/ref/$link")
        .and_then(|v| v.as_str())
        .filter(|c| blob_exists(conn, c))
        .map(|c| cfg.blob_url(c));
    let banner_url = record
        .pointer("/banner/ref/$link")
        .and_then(|v| v.as_str())
        .filter(|c| blob_exists(conn, c))
        .map(|c| cfg.blob_url(c));

    conn.execute(
        "UPDATE users SET
           display_name = ?1,
           description = ?2,
           avatar_url = ?3,
           banner_url = ?4
         WHERE did = ?5",
        params![
            display_name,
            description,
            avatar_url,
            banner_url,
            viewer_did
        ],
    )
    .map_err(|e| XrpcError::internal(format!("update profile failed: {e}")))?;
    crate::xrpc::graph::record_starter_pack_join(conn, viewer_did, &uri, &cid, record)?;
    Ok((uri, cid))
}

fn save_post(
    conn: &rusqlite::Connection,
    write: PostWrite<'_>,
    rkey: &str,
    replace: bool,
    mode: WriteMode,
) -> XrpcResult<()> {
    crate::xrpc::moderation::ensure_post_not_removed(conn, write.uri)?;
    if let Err(msg) = crate::labels::validate_self_labels(write.record) {
        if mode == WriteMode::Import {
            tracing::warn!(uri = %write.uri, error = msg, "ignoring invalid imported post self-labels");
        } else {
            return Err(XrpcError::bad_request(msg));
        }
    }
    let text = write.record["text"].as_str().unwrap_or_default();
    let facets = write.record.get("facets").map(Value::to_string);
    let (kind, images) = extract_embed_media(conn, write.record);
    let images_json = json!(images).to_string();
    let embed = crate::xrpc::video::validate_post_video(conn, write.record)?
        .or_else(|| kind.metadata(&images));

    let reply = &write.record["reply"];
    let root = reply
        .pointer("/root/uri")
        .and_then(Value::as_str)
        .map(|uri| crate::views::try_resolve_at_uri(conn, uri))
        .transpose()?;
    let parent = reply
        .pointer("/parent/uri")
        .and_then(Value::as_str)
        .map(|uri| crate::views::try_resolve_at_uri(conn, uri))
        .transpose()?;
    if parent.as_deref() == Some(write.uri) || root.as_deref() == Some(write.uri) {
        return Err(XrpcError::bad_request("Cannot reply to self"));
    }
    let previous = if replace {
        conn.query_row(
            "SELECT created_at, reply_parent_uri FROM posts WHERE uri = ?1 AND author_did = ?2",
            params![write.uri, write.author],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .optional()?
    } else {
        None
    };
    let write = PostWrite {
        created_at: previous
            .as_ref()
            .map_or(write.created_at, |(time, _)| time.as_str()),
        ..write
    };
    let same_parent = previous.as_ref().is_some_and(|(_, uri)| uri == &parent);
    write.validate(conn, root.as_deref(), parent.as_deref(), same_parent)?;

    if mode == WriteMode::Update && poll::has_poll(conn, write.uri)? {
        return Err(poll::immutable());
    }
    let poll_meta = match poll::validate_record(conn, write.record, write.created_at, mode) {
        Ok(poll) => poll,
        Err(error) if mode == WriteMode::Import => {
            tracing::warn!(uri = %write.uri, ?error, "skipping invalid imported poll");
            None
        }
        Err(error) => return Err(error),
    };
    if mode == WriteMode::Create && poll_meta.is_some() {
        poll::ensure_quota(conn, write.author)?;
    }

    let saved = conn.execute(
        "INSERT INTO posts (uri, rkey, cid, author_did, text, images_json, facets_json,
                            reply_root_uri, reply_root_cid, reply_parent_uri, reply_parent_cid,
                            source, created_at, embed_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'local', ?12, ?13)
         ON CONFLICT(uri) DO UPDATE SET cid = excluded.cid, text = excluded.text,
             images_json = excluded.images_json, facets_json = excluded.facets_json,
             reply_root_uri = excluded.reply_root_uri, reply_root_cid = excluded.reply_root_cid,
             reply_parent_uri = excluded.reply_parent_uri, reply_parent_cid = excluded.reply_parent_cid,
             embed_json = excluded.embed_json
         WHERE ?14",
        params![
            write.uri, rkey, write.cid, write.author, text, images_json, facets,
            root, reply.pointer("/root/cid").and_then(Value::as_str),
            parent, reply.pointer("/parent/cid").and_then(Value::as_str),
            write.created_at, embed, replace,
        ],
    )?;
    if saved == 0 {
        return Err(XrpcError::bad_request("Record already exists"));
    }
    write.store(conn, parent.as_deref(), previous.is_none())?;
    if let Some(poll) = &poll_meta {
        poll::insert_poll(conn, write.uri, poll, write.created_at)?;
    }
    Ok(())
}
