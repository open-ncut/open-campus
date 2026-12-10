mod blocks;
mod car;
mod records;
pub(super) use car::routes;
use records::Interaction;
pub(super) use records::{ListQuery, describe_repo, list_records_page, require_repo};

use super::{
    auxiliary,
    graph::{GraphCollection, GraphWrite},
    poll::{self, WriteMode},
    post_features::{self, PostWrite},
    verification,
};
use crate::auth::{require_viewer_claims, require_viewer_did};
use crate::cid::{cid_from_bytes, next_tid};
use crate::state::AppState;
use crate::views::{
    EMBED_TYPE_GALLERY, EMBED_TYPE_IMAGES, MAX_EMBED_IMAGES, MAX_GALLERY_IMAGES, StoredImage,
    gallery_embed_metadata, get_post_by_uri, image_dimensions, is_gallery_embed,
};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, header},
};
use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

const ALLOWED_BLOB_MIMES: &[&str] = &[
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "image/avif",
    "video/mp4",
    "text/vtt",
    "application/octet-stream",
];

pub async fn upload_blob(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> XrpcResult<Json<Value>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;

    if body.is_empty() {
        return Err(XrpcError::bad_request("Empty blob body"));
    }

    let mime_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .split(';')
        .next()
        .unwrap_or("application/octet-stream")
        .trim()
        .to_ascii_lowercase();

    if !ALLOWED_BLOB_MIMES.contains(&mime_type.as_str()) {
        return Err(XrpcError::bad_request("Unsupported blob MIME type"));
    }
    if mime_type == "text/vtt" {
        super::video::validate_caption_file(&body)?;
    }

    let cid = cid_from_bytes(&body);
    let size = body.len() as i64;

    tokio::fs::create_dir_all(&state.config.blob_dir)
        .await
        .map_err(|e| XrpcError::internal(format!("create blob dir failed: {e}")))?;
    let file_path = state.config.blob_dir.join(&cid);
    if !tokio::fs::try_exists(&file_path).await.unwrap_or(false) {
        tokio::fs::write(&file_path, &body)
            .await
            .map_err(|e| XrpcError::internal(format!("write blob failed: {e}")))?;
    }

    let now = Utc::now().to_rfc3339();
    let path_str = file_path.to_string_lossy().to_string();

    let cid_for_db = cid.clone();
    let mime_for_db = mime_type.clone();
    state
        .db
        .write(move |conn| {
            let _ = conn.execute(
                "INSERT OR IGNORE INTO blobs (cid, mime_type, size, file_path, uploader_did, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![cid_for_db, mime_for_db, size, path_str, viewer_did, now],
            );
            Ok(())
        })
        .await?;

    Ok(Json(json!({
        "blob": {
            "$type": "blob",
            "ref": { "$link": cid },
            "mimeType": mime_type,
            "size": size
        }
    })))
}

async fn verify_repo_owner(state: &AppState, repo: &str, viewer_did: &str) -> XrpcResult<()> {
    if repo == viewer_did {
        return Ok(());
    }
    let repo = repo.to_owned();
    let resolved = state
        .db
        .read(move |conn| Ok(crate::views::get_user_by_actor(conn, &repo)?))
        .await?
        .is_some_and(|u| u.did == viewer_did);
    if resolved {
        return Ok(());
    }
    Err(XrpcError::bad_request(
        "Repo does not match authenticated user",
    ))
}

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
    let claims = require_viewer_claims(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    verify_repo_owner(&state, &body.repo, &claims.sub).await?;
    let (uri, cid) = state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let result = perform_create_record(
                &tx,
                &state.config,
                &claims.sub,
                &body.collection,
                body.rkey,
                &body.record,
                WriteMode::Create,
                claims.app_password_id.as_deref(),
            )?;
            tx.commit()?;
            Ok(result)
        })
        .await?;
    Ok(record_write_response(uri, cid))
}

/// Response body shared by `createRecord` and `putRecord`.
fn record_write_response(uri: String, cid: String) -> Json<Value> {
    Json(json!({
        "uri": uri,
        "cid": cid,
        "validationStatus": "valid"
    }))
}

pub(super) fn validate_rkey(rkey: &str) -> Result<(), &'static str> {
    if rkey.is_empty() || rkey.len() > 512 {
        return Err("Invalid rkey length");
    }
    if rkey == "." || rkey == ".." {
        return Err("Invalid rkey");
    }
    if !rkey
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'~' | b'-'))
    {
        return Err("Invalid rkey characters");
    }
    Ok(())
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
fn perform_create_record(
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

/// Dispatch a create for the collections that are not handled by the
/// auxiliary/block/graph stores.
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

#[allow(clippy::too_many_arguments)]
fn create_like(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    viewer_did: &str,
    uri: &str,
    rkey: &str,
    cid: &str,
    record: &Value,
    created_at: &str,
) -> XrpcResult<()> {
    let raw_subject_uri = record
        .pointer("/subject/uri")
        .and_then(|v| v.as_str())
        .ok_or_else(|| XrpcError::bad_request("Missing subject.uri"))?;
    let subject_uri = crate::views::resolve_at_uri(conn, raw_subject_uri);

    if super::record_uri::collection(&subject_uri)? == "app.bsky.feed.generator" {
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
    if let Ok(Some(old_uri)) = conn
        .query_row(
            "SELECT uri FROM likes WHERE user_did = ?1 AND post_uri = ?2",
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
        "INSERT OR REPLACE INTO likes (uri, rkey, user_did, post_uri, created_at, cid, record_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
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
    .map_err(|e| XrpcError::bad_request(format!("like failed: {e}")))?;

    create_notification_for_post(
        conn,
        &subject_uri,
        viewer_did,
        "like",
        uri,
        cid,
        record,
        created_at,
    );

    Ok(())
}

fn create_repost(
    conn: &rusqlite::Connection,
    viewer_did: &str,
    uri: &str,
    rkey: &str,
    cid: &str,
    record: &Value,
    created_at: &str,
) -> XrpcResult<()> {
    let raw_subject_uri = record
        .pointer("/subject/uri")
        .and_then(|v| v.as_str())
        .ok_or_else(|| XrpcError::bad_request("Missing subject.uri"))?;
    let subject_uri = crate::views::resolve_at_uri(conn, raw_subject_uri);

    if let Ok(Some(old_uri)) = conn
        .query_row(
            "SELECT uri FROM reposts WHERE user_did = ?1 AND post_uri = ?2",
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
        "INSERT OR REPLACE INTO reposts (uri, rkey, user_did, post_uri, created_at, cid, record_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![uri, rkey, viewer_did, subject_uri, created_at, cid, record.to_string()],
    )
    .map_err(|e| XrpcError::bad_request(format!("repost failed: {e}")))?;

    create_notification_for_post(
        conn,
        &subject_uri,
        viewer_did,
        "repost",
        uri,
        cid,
        record,
        created_at,
    );

    Ok(())
}

fn create_follow(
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
    let claims = require_viewer_claims(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    verify_repo_owner(&state, &body.repo, &claims.sub).await?;
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            perform_delete_record(
                &tx,
                &claims.sub,
                &body.collection,
                &body.rkey,
                claims.app_password_id.as_deref(),
            )?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({})))
}

fn perform_delete_record(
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
    if auxiliary::supports(collection) {
        auxiliary::remove(conn, viewer_did, collection, rkey)?;
        return Ok(());
    }
    let uri = format!("at://{viewer_did}/{collection}/{rkey}");

    match collection {
        "app.bsky.feed.post" => delete_post(conn, viewer_did, &uri, rkey)?,
        "app.bsky.feed.like" => delete_like(conn, viewer_did, &uri)?,
        "app.bsky.feed.repost" => delete_repost(conn, viewer_did, &uri)?,
        blocks::COLLECTION => delete_block(conn, viewer_did, &uri)?,
        "app.bsky.graph.follow" => delete_follow(conn, viewer_did, &uri)?,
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
    auxiliary::remove(conn, viewer_did, auxiliary::THREADGATE, rkey)?;
    auxiliary::remove(conn, viewer_did, auxiliary::POSTGATE, rkey)?;
    // If this post originated from an external sync source, tombstone its `external_id`
    // so periodic sync will never resurrect a user-deleted post.
    if let Ok(Some(ext_id)) = conn
        .query_row(
            "SELECT external_id FROM posts WHERE uri = ?1 AND author_did = ?2 AND external_id IS NOT NULL",
            params![uri, viewer_did],
            |r| r.get::<_, String>(0),
        )
        .optional()
    {
        let now = Utc::now().to_rfc3339();
        let _ = conn.execute(
            "INSERT OR REPLACE INTO suppressed_external_items (external_id, reason, actor_did, created_at)
             VALUES (?1, 'user_deleted', ?2, ?3)",
            params![ext_id, viewer_did, now],
        );
    }
    let _ = conn.execute(
        "DELETE FROM posts WHERE uri = ?1 AND author_did = ?2",
        params![uri, viewer_did],
    );
    let _ = conn.execute(
        "DELETE FROM notifications WHERE record_uri = ?1 OR reason_subject = ?1",
        params![uri],
    );
    Ok(())
}

fn delete_like(conn: &rusqlite::Connection, viewer_did: &str, uri: &str) -> XrpcResult<()> {
    conn.execute(
        "DELETE FROM feed_likes WHERE uri = ?1 AND user_did = ?2",
        params![uri, viewer_did],
    )?;
    let _ = conn.execute(
        "DELETE FROM likes WHERE uri = ?1 AND user_did = ?2",
        params![uri, viewer_did],
    );
    let _ = conn.execute(
        "DELETE FROM notifications WHERE record_uri = ?1 OR reason_subject = ?1",
        params![uri],
    );
    Ok(())
}

fn delete_repost(conn: &rusqlite::Connection, viewer_did: &str, uri: &str) -> XrpcResult<()> {
    let _ = conn.execute(
        "DELETE FROM reposts WHERE uri = ?1 AND user_did = ?2",
        params![uri, viewer_did],
    );
    let _ = conn.execute(
        "DELETE FROM notifications WHERE record_uri = ?1 OR reason_subject = ?1",
        params![uri],
    );
    Ok(())
}

fn delete_block(conn: &rusqlite::Connection, viewer_did: &str, uri: &str) -> XrpcResult<()> {
    conn.execute(
        "DELETE FROM blocks WHERE uri = ?1 AND blocker_did = ?2",
        params![uri, viewer_did],
    )?;
    Ok(())
}

fn delete_follow(conn: &rusqlite::Connection, viewer_did: &str, uri: &str) -> XrpcResult<()> {
    let _ = conn.execute(
        "DELETE FROM follows WHERE uri = ?1 AND follower_did = ?2",
        params![uri, viewer_did],
    );
    let _ = conn.execute(
        "DELETE FROM notifications WHERE record_uri = ?1 OR reason_subject = ?1",
        params![uri],
    );
    Ok(())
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
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    verify_repo_owner(&state, &body.repo, &viewer_did).await?;
    let (uri, cid) = state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let result = perform_put_record(
                &tx,
                &state.config,
                &viewer_did,
                &body.collection,
                &body.rkey,
                &body.record,
            )?;
            tx.commit()?;
            Ok(result)
        })
        .await?;
    Ok(record_write_response(uri, cid))
}

fn perform_put_record(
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

/// Persist `app.bsky.actor.profile` and mirror display fields onto `users`.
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
    super::graph::record_starter_pack_join(conn, viewer_did, &uri, &cid, record)?;
    Ok((uri, cid))
}

fn save_post(
    conn: &rusqlite::Connection,
    write: PostWrite<'_>,
    rkey: &str,
    replace: bool,
    mode: WriteMode,
) -> XrpcResult<()> {
    super::moderation::ensure_post_not_removed(conn, write.uri)?;
    let text = write.record["text"].as_str().unwrap_or_default();
    let facets = write.record.get("facets").map(Value::to_string);
    let (kind, images) = extract_embed_media(conn, write.record);
    let images_json = json!(images).to_string();
    let embed =
        super::video::validate_post_video(conn, write.record)?.or_else(|| kind.metadata(&images));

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

pub async fn apply_writes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ApplyWritesInput>,
) -> XrpcResult<Json<Value>> {
    let claims = require_viewer_claims(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    verify_repo_owner(&state, &body.repo, &claims.sub).await?;

    let config = state.config.clone();
    let results = state
        .db
        .write(move |conn| -> XrpcResult<Vec<Value>> {
            let tx = conn
                .transaction()
                .map_err(|e| XrpcError::internal(format!("begin transaction failed: {e}")))?;
            let viewer_did = &claims.sub;
            let audit_app_password_id = claims.app_password_id.as_deref();
            let mut results = Vec::with_capacity(body.writes.len());
            for op in body.writes {
                match op.kind.as_str() {
                    "com.atproto.repo.applyWrites#create" => {
                        let record = op.value.ok_or_else(|| {
                            XrpcError::bad_request("Missing value for create write")
                        })?;
                        let (uri, cid) = perform_create_record(
                            &tx,
                            &config,
                            viewer_did,
                            &op.collection,
                            op.rkey,
                            &record,
                            WriteMode::Create,
                            audit_app_password_id,
                        )?;
                        results.push(json!({
                            "$type": "com.atproto.repo.applyWrites#createResult",
                            "uri": uri,
                            "cid": cid,
                            "validationStatus": "valid"
                        }));
                    }
                    "com.atproto.repo.applyWrites#update" => {
                        let rkey = op.rkey.ok_or_else(|| {
                            XrpcError::bad_request("Missing rkey for update write")
                        })?;
                        let record = op.value.ok_or_else(|| {
                            XrpcError::bad_request("Missing value for update write")
                        })?;
                        let (uri, cid) = perform_put_record(
                            &tx,
                            &config,
                            viewer_did,
                            &op.collection,
                            &rkey,
                            &record,
                        )?;
                        results.push(json!({
                            "$type": "com.atproto.repo.applyWrites#updateResult",
                            "uri": uri,
                            "cid": cid,
                            "validationStatus": "valid"
                        }));
                    }
                    "com.atproto.repo.applyWrites#delete" => {
                        let rkey = op.rkey.ok_or_else(|| {
                            XrpcError::bad_request("Missing rkey for delete write")
                        })?;
                        perform_delete_record(
                            &tx,
                            viewer_did,
                            &op.collection,
                            &rkey,
                            audit_app_password_id,
                        )?;
                        results.push(json!({
                            "$type": "com.atproto.repo.applyWrites#deleteResult"
                        }));
                    }
                    other => {
                        return Err(XrpcError::bad_request(format!(
                            "Unsupported applyWrites operation: {other}"
                        )));
                    }
                }
            }
            tx.commit()
                .map_err(|e| XrpcError::internal(format!("commit transaction failed: {e}")))?;
            Ok(results)
        })
        .await?;

    Ok(Json(json!({ "results": results })))
}

#[derive(Debug, Deserialize)]
pub struct GetRecordQuery {
    pub repo: String,
    pub collection: String,
    pub rkey: String,
    pub cid: Option<String>,
}

pub async fn get_record(
    State(state): State<AppState>,
    Query(q): Query<GetRecordQuery>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .read(move |conn| {
            let result = read_record(conn, &q).map_err(|mut error| {
                if error.status == axum::http::StatusCode::NOT_FOUND {
                    error.error = "RecordNotFound".into();
                }
                error
            })?;
            if let Some(cid) = &q.cid
                && result["cid"].as_str() != Some(cid)
            {
                return Err(XrpcError::new(
                    axum::http::StatusCode::NOT_FOUND,
                    "RecordNotFound",
                    "Record version not found",
                ));
            }
            Ok(Json(result))
        })
        .await
}

fn read_record(conn: &rusqlite::Connection, q: &GetRecordQuery) -> XrpcResult<Value> {
    validate_rkey(&q.rkey).map_err(XrpcError::bad_request)?;
    if let Some(collection) = GraphCollection::from_nsid(&q.collection) {
        return collection.get(conn, &q.repo, &q.rkey);
    }
    if q.collection == blocks::COLLECTION {
        return blocks::get(conn, &q.repo, &q.rkey);
    }
    if q.collection == verification::COLLECTION || auxiliary::supports(&q.collection) {
        return auxiliary::get(conn, &q.repo, &q.collection, &q.rkey);
    }
    match q.collection.as_str() {
        "app.bsky.actor.profile" => return read_profile_record(conn, q),
        "app.bsky.feed.post" => return read_post_record(conn, q),
        _ => {}
    }
    if let Some(relation) = Interaction::for_collection(&q.collection) {
        return relation.record(conn, &q.repo, &q.collection, &q.rkey);
    }

    Err(XrpcError::not_found("Record not found"))
}

fn read_profile_record(conn: &rusqlite::Connection, q: &GetRecordQuery) -> XrpcResult<Value> {
    let user = crate::views::get_user_by_actor(conn, &q.repo)
        .map_err(|e| XrpcError::internal(e.to_string()))?
        .ok_or_else(|| XrpcError::not_found("Profile not found"))?;

    if q.rkey != "self" {
        return Err(XrpcError::not_found("Profile not found"));
    }
    if let Some((cid, value)) = auxiliary::find(conn, &user.did, &q.collection, &q.rkey)? {
        return Ok(
            json!({"uri": format!("at://{}/{}/{}", user.did, q.collection, q.rkey),
                "cid": cid, "value": value}),
        );
    }

    let mut value = json!({
        "$type": "app.bsky.actor.profile",
    });
    if let Some(dn) = &user.display_name {
        value["displayName"] = json!(dn);
    }
    if let Some(desc) = crate::views::sanitize_profile_description(user.description.as_deref()) {
        value["description"] = json!(desc);
    }
    if let Some(avatar_url) = &user.avatar_url
        && let Some(blob_ref) = blob_ref_from_url(conn, avatar_url)
    {
        value["avatar"] = blob_ref;
    }
    if let Some(banner_url) = &user.banner_url
        && let Some(blob_ref) = blob_ref_from_url(conn, banner_url)
    {
        value["banner"] = blob_ref;
    }

    let uri = format!("at://{}/app.bsky.actor.profile/{}", user.did, q.rkey);
    let cid = cid_from_bytes(&serde_json::to_vec(&value).unwrap_or_default());
    Ok(json!({"uri": uri, "cid": cid, "value": value}))
}

fn read_post_record(conn: &rusqlite::Connection, q: &GetRecordQuery) -> XrpcResult<Value> {
    let uri = format!("at://{}/app.bsky.feed.post/{}", q.repo, q.rkey);
    let post = get_post_by_uri(conn, &uri)
        .map_err(|e| XrpcError::internal(e.to_string()))?
        .ok_or_else(|| XrpcError::not_found("Post not found"))?;

    if let Some(value) = post_features::stored_record(conn, &post.uri)? {
        return Ok(json!({"uri": post.uri, "cid": post.cid, "value": value}));
    }
    let mut value = json!({
        "$type": "app.bsky.feed.post",
        "text": post.text,
        "createdAt": post.created_at
    });
    if let Some(facets_str) = &post.facets_json
        && let Ok(facets_val) = serde_json::from_str::<Value>(facets_str)
    {
        value["facets"] = facets_val;
    }
    if let (Some(root_uri), Some(root_cid), Some(parent_uri), Some(parent_cid)) = (
        &post.reply_root_uri,
        &post.reply_root_cid,
        &post.reply_parent_uri,
        &post.reply_parent_cid,
    ) {
        value["reply"] = json!({
            "root": { "uri": root_uri, "cid": root_cid },
            "parent": { "uri": parent_uri, "cid": parent_cid }
        });
    }

    if let Some(embed) = post_embed(conn, &post.images_json, post.embed_json.as_deref()) {
        value["embed"] = embed;
    }

    Ok(json!({"uri": post.uri, "cid": post.cid, "value": value}))
}

/// Build the `app.bsky.embed.*` value for a stored post, dropping blobs that
/// are no longer present.
fn post_embed(
    conn: &rusqlite::Connection,
    images_json: &str,
    embed_json: Option<&str>,
) -> Option<Value> {
    let images: Vec<StoredImage> = serde_json::from_str(images_json).unwrap_or_default();
    let gallery = is_gallery_embed(embed_json);
    let embed_items: Vec<Value> = images
        .iter()
        .take(if gallery {
            MAX_GALLERY_IMAGES
        } else {
            MAX_EMBED_IMAGES
        })
        .filter_map(|img| {
            let cid = img.cid.as_deref().filter(|cid| blob_exists(conn, cid))?;
            let blob = blob_ref_from_cid(conn, cid);
            if gallery {
                let (w, h) = image_dimensions(conn, img).unwrap_or((1, 1));
                Some(json!({
                    "$type": "app.bsky.embed.gallery#image",
                    "alt": img.alt,
                    "image": blob,
                    "aspectRatio": { "width": w, "height": h }
                }))
            } else {
                let mut item = json!({
                    "alt": img.alt,
                    "image": blob
                });
                if let Some((w, h)) = image_dimensions(conn, img) {
                    item["aspectRatio"] = json!({ "width": w, "height": h });
                }
                Some(item)
            }
        })
        .collect();
    if embed_items.is_empty() {
        return None;
    }
    Some(if gallery {
        json!({
            "$type": EMBED_TYPE_GALLERY,
            "items": embed_items
        })
    } else {
        json!({
            "$type": EMBED_TYPE_IMAGES,
            "images": embed_items
        })
    })
}

fn blob_ref_from_cid(conn: &rusqlite::Connection, cid: &str) -> Value {
    let (mime_type, size): (String, i64) = conn
        .query_row(
            "SELECT mime_type, size FROM blobs WHERE cid = ?1",
            params![cid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or_else(|| ("application/octet-stream".to_string(), 0));
    json!({
        "$type": "blob",
        "ref": { "$link": cid },
        "mimeType": mime_type,
        "size": size
    })
}

fn blob_ref_from_url(conn: &rusqlite::Connection, url: &str) -> Option<Value> {
    let cid = if let Some(cid) = url.strip_prefix("cid:") {
        cid
    } else {
        let (_, rest) = url.rsplit_once("/blobs/")?;
        rest
    };
    let cid = cid.split(['?', '#']).next().unwrap_or(cid);
    if cid.is_empty() || !crate::cid::is_valid_cid_v1_raw(cid) {
        return None;
    }
    Some(blob_ref_from_cid(conn, cid))
}

fn blob_exists(conn: &rusqlite::Connection, cid: &str) -> bool {
    crate::cid::is_valid_cid_v1_raw(cid)
        && conn
            .query_row("SELECT 1 FROM blobs WHERE cid = ?1", params![cid], |r| {
                r.get::<_, i64>(0)
            })
            .optional()
            .ok()
            .flatten()
            .is_some()
}

pub(super) async fn list_records(
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .read(move |conn| list_records_in(conn, q).map(Json))
        .await
}

fn list_records_in(conn: &rusqlite::Connection, q: ListQuery) -> XrpcResult<Value> {
    if let Some(collection) = GraphCollection::from_nsid(&q.collection) {
        return collection.list(conn, q);
    }
    if q.collection == blocks::COLLECTION {
        return blocks::list(conn, q);
    }
    if q.collection == verification::COLLECTION || auxiliary::supports(&q.collection) {
        return auxiliary::list(conn, q);
    }
    records::list(conn, q)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmbedMediaKind {
    Images,
    Gallery,
}

impl EmbedMediaKind {
    /// Persist the gallery discriminator so views and getRecord keep the
    /// author's embed shape. Legacy images embeds stay `NULL`.
    fn metadata(self, images: &[StoredImage]) -> Option<String> {
        (self == Self::Gallery && !images.is_empty()).then(gallery_embed_metadata)
    }
}

/// Extract image media from a post record. Supports both the legacy
/// `app.bsky.embed.images` shape (max 4) and the newer
/// `app.bsky.embed.gallery` shape (max 20), including both as the `media` of
/// an `app.bsky.embed.recordWithMedia` embed.
fn extract_embed_media(
    conn: &rusqlite::Connection,
    record: &Value,
) -> (EmbedMediaKind, Vec<StoredImage>) {
    let mut out = Vec::new();
    let Some(embed) = record.get("embed") else {
        return (EmbedMediaKind::Images, out);
    };
    let media = embed.get("media").unwrap_or(embed);

    let kind = match media.get("$type").and_then(Value::as_str) {
        Some(EMBED_TYPE_GALLERY) => EmbedMediaKind::Gallery,
        Some(EMBED_TYPE_IMAGES) => EmbedMediaKind::Images,
        // Be tolerant of missing `$type` and discriminate on the fields.
        _ if media.get("items").is_some() => EmbedMediaKind::Gallery,
        _ => EmbedMediaKind::Images,
    };
    let (items, max) = match kind {
        EmbedMediaKind::Gallery => (
            media.get("items").and_then(Value::as_array),
            MAX_GALLERY_IMAGES,
        ),
        EmbedMediaKind::Images => (
            media.get("images").and_then(Value::as_array),
            MAX_EMBED_IMAGES,
        ),
    };

    if let Some(arr) = items {
        for item in arr.iter().take(max) {
            let cid = item
                .pointer("/image/ref/$link")
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned);
            let alt = item
                .get("alt")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let width = item
                .pointer("/aspectRatio/width")
                .and_then(|v| v.as_u64())
                .map(|v| v as u32);
            let height = item
                .pointer("/aspectRatio/height")
                .and_then(|v| v.as_u64())
                .map(|v| v as u32);
            if let Some(c) = cid
                && blob_exists(conn, &c)
            {
                out.push(StoredImage {
                    url: String::new(),
                    alt,
                    cid: Some(c),
                    width,
                    height,
                });
            }
        }
    }
    (kind, out)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    fn gallery_items(cids: &[String]) -> Vec<Value> {
        cids.iter()
            .enumerate()
            .map(|(i, cid)| {
                json!({
                    "$type": "app.bsky.embed.gallery#image",
                    "alt": format!("g{i}"),
                    "image": { "$type": "blob", "ref": { "$link": cid } },
                    "aspectRatio": { "width": 100 + i, "height": 100 }
                })
            })
            .collect()
    }

    #[test]
    fn extract_embed_media_handles_gallery_images_and_record_with_media() {
        let db = Db::open_in_memory().unwrap();
        let cids: Vec<String> = (0..6)
            .map(|i| crate::cid::cid_from_bytes(format!("gallery-test-{i}").as_bytes()))
            .collect();
        db.with_conn(|conn| {
            for cid in &cids {
                conn.execute(
                    "INSERT INTO blobs (cid, mime_type, size, file_path, uploader_did, created_at)
                     VALUES (?1, 'image/png', 48, '/tmp/unused', 'did:web:campus.local', '2026-01-01T00:00:00Z')",
                    params![cid],
                )
                .unwrap();
            }

            let gallery = json!({
                "$type": "app.bsky.embed.gallery",
                "items": gallery_items(&cids)
            });
            let (kind, images) = extract_embed_media(conn, &json!({ "embed": gallery }));
            assert_eq!(kind, EmbedMediaKind::Gallery);
            assert_eq!(images.len(), 6);
            assert_eq!(images[2].alt, "g2");
            assert_eq!(images[0].width, Some(100));
            assert_eq!(images[0].height, Some(100));

            let legacy = json!({
                "$type": "app.bsky.embed.images",
                "images": cids.iter().map(|cid| json!({
                    "alt": "legacy",
                    "image": { "$type": "blob", "ref": { "$link": cid } }
                })).collect::<Vec<_>>()
            });
            let (kind, images) = extract_embed_media(conn, &json!({ "embed": legacy }));
            assert_eq!(kind, EmbedMediaKind::Images);
            assert_eq!(images.len(), MAX_EMBED_IMAGES);

            let record_with_media = json!({
                "$type": "app.bsky.embed.recordWithMedia",
                "record": { "$type": "app.bsky.embed.record", "record": {} },
                "media": {
                    "$type": "app.bsky.embed.gallery",
                    "items": gallery_items(&cids)
                }
            });
            let (kind, images) =
                extract_embed_media(conn, &json!({ "embed": record_with_media }));
            assert_eq!(kind, EmbedMediaKind::Gallery);
            assert_eq!(images.len(), 6);
        });
    }
}
