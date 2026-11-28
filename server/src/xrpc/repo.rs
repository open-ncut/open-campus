use crate::auth::require_viewer_did;
use crate::cid::{cid_from_bytes, next_tid};
use crate::state::AppState;
use crate::views::{StoredImage, get_post_by_uri};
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
        .to_string();

    let cid = cid_from_bytes(&body);
    let size = body.len() as i64;

    std::fs::create_dir_all(&state.config.blob_dir)
        .map_err(|e| XrpcError::internal(format!("create blob dir failed: {e}")))?;
    let file_path = state.config.blob_dir.join(&cid);
    std::fs::write(&file_path, &body)
        .map_err(|e| XrpcError::internal(format!("write blob failed: {e}")))?;

    let now = Utc::now().to_rfc3339();
    let path_str = file_path.to_string_lossy().to_string();

    state.db.with_conn(|conn| {
        let _ = conn.execute(
            "INSERT OR IGNORE INTO blobs (cid, mime_type, size, file_path, uploader_did, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![cid, mime_type, size, path_str, viewer_did, now],
        );
    });

    Ok(Json(json!({
        "blob": {
            "$type": "blob",
            "ref": { "$link": cid },
            "mimeType": mime_type,
            "size": size
        }
    })))
}

#[derive(Debug, Deserialize)]
pub struct CreateRecordInput {
    #[allow(dead_code)]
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
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;

    let rkey = body.rkey.unwrap_or_else(next_tid);
    let uri = format!("at://{}/{}/{}", viewer_did, body.collection, rkey);
    let record_bytes = serde_json::to_vec(&body.record).unwrap_or_default();
    let cid = cid_from_bytes(&record_bytes);
    let created_at = body
        .record
        .get("createdAt")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| Utc::now().to_rfc3339());

    match body.collection.as_str() {
        "app.bsky.feed.post" => {
            let text = body
                .record
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let facets_json = body
                .record
                .get("facets")
                .map(|f| serde_json::to_string(f).unwrap_or_default());
            let images = extract_embed_images(&body.record, &state);
            let images_json = serde_json::to_string(&images).unwrap_or_else(|_| "[]".into());

            let reply = body.record.get("reply");
            let reply_root_uri = reply
                .and_then(|r| r.pointer("/root/uri"))
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned);
            let reply_root_cid = reply
                .and_then(|r| r.pointer("/root/cid"))
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned);
            let reply_parent_uri = reply
                .and_then(|r| r.pointer("/parent/uri"))
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned);
            let reply_parent_cid = reply
                .and_then(|r| r.pointer("/parent/cid"))
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned);

            state
                .db
                .with_conn(|conn| {
                    conn.execute(
                        "INSERT INTO posts (
                        uri, rkey, cid, author_did, text, images_json, facets_json,
                        reply_root_uri, reply_root_cid, reply_parent_uri, reply_parent_cid,
                        source, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 'local', ?12)",
                        params![
                            uri,
                            rkey,
                            cid,
                            viewer_did,
                            text,
                            images_json,
                            facets_json,
                            reply_root_uri,
                            reply_root_cid,
                            reply_parent_uri,
                            reply_parent_cid,
                            created_at,
                        ],
                    )
                })
                .map_err(|e| XrpcError::internal(format!("insert post failed: {e}")))?;

            if let Some(parent_uri) = reply_parent_uri {
                create_notification_for_post(
                    &state,
                    &parent_uri,
                    &viewer_did,
                    "reply",
                    &uri,
                    &cid,
                    &body.record,
                    &created_at,
                );
            }
        }
        "app.bsky.feed.like" => {
            let subject_uri = body
                .record
                .pointer("/subject/uri")
                .and_then(|v| v.as_str())
                .ok_or_else(|| XrpcError::bad_request("Missing subject.uri"))?
                .to_string();

            state
                .db
                .with_conn(|conn| {
                    conn.execute(
                        "INSERT OR REPLACE INTO likes (uri, rkey, user_did, post_uri, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![uri, rkey, viewer_did, subject_uri, created_at],
                    )
                })
                .map_err(|e| XrpcError::bad_request(format!("like failed: {e}")))?;

            create_notification_for_post(
                &state,
                &subject_uri,
                &viewer_did,
                "like",
                &uri,
                &cid,
                &body.record,
                &created_at,
            );
        }
        "app.bsky.feed.repost" => {
            let subject_uri = body
                .record
                .pointer("/subject/uri")
                .and_then(|v| v.as_str())
                .ok_or_else(|| XrpcError::bad_request("Missing subject.uri"))?
                .to_string();

            state
                .db
                .with_conn(|conn| {
                    conn.execute(
                        "INSERT OR REPLACE INTO reposts (uri, rkey, user_did, post_uri, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![uri, rkey, viewer_did, subject_uri, created_at],
                    )
                })
                .map_err(|e| XrpcError::bad_request(format!("repost failed: {e}")))?;

            create_notification_for_post(
                &state,
                &subject_uri,
                &viewer_did,
                "repost",
                &uri,
                &cid,
                &body.record,
                &created_at,
            );
        }
        "app.bsky.graph.follow" => {
            let subject_did = body
                .record
                .get("subject")
                .and_then(|v| v.as_str())
                .ok_or_else(|| XrpcError::bad_request("Missing subject DID"))?
                .to_string();

            state.db.with_conn(|conn| {
                conn.execute(
                    "INSERT OR REPLACE INTO follows (uri, rkey, follower_did, followee_did, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![uri, rkey, viewer_did, subject_did, created_at],
                )
            })
            .map_err(|e| XrpcError::bad_request(format!("follow failed: {e}")))?;

            if subject_did != viewer_did {
                let rec_json = serde_json::to_string(&body.record).unwrap_or_else(|_| "{}".into());
                state.db.with_conn(|conn| {
                    let _ = conn.execute(
                        "INSERT INTO notifications (recipient_did, author_did, reason, reason_subject, record_uri, record_cid, record_json, created_at)
                         VALUES (?1, ?2, 'follow', NULL, ?3, ?4, ?5, ?6)",
                        params![subject_did, viewer_did, uri, cid, rec_json, created_at],
                    );
                });
            }
        }
        _ => {
            // Gracefully accept auxiliary collections (e.g. threadgate, postgate)
        }
    }

    Ok(Json(json!({
        "uri": uri,
        "cid": cid,
        "validationStatus": "valid"
    })))
}

#[derive(Debug, Deserialize)]
pub struct DeleteRecordInput {
    #[allow(dead_code)]
    pub repo: String,
    pub collection: String,
    pub rkey: String,
}

pub async fn delete_record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<DeleteRecordInput>,
) -> XrpcResult<Json<Value>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let uri = format!("at://{}/{}/{}", viewer_did, body.collection, body.rkey);

    state.db.with_conn(|conn| match body.collection.as_str() {
        "app.bsky.feed.post" => {
            let _ = conn.execute(
                "DELETE FROM posts WHERE uri = ?1 AND author_did = ?2",
                params![uri, viewer_did],
            );
        }
        "app.bsky.feed.like" => {
            let _ = conn.execute(
                "DELETE FROM likes WHERE uri = ?1 AND user_did = ?2",
                params![uri, viewer_did],
            );
        }
        "app.bsky.feed.repost" => {
            let _ = conn.execute(
                "DELETE FROM reposts WHERE uri = ?1 AND user_did = ?2",
                params![uri, viewer_did],
            );
        }
        "app.bsky.graph.follow" => {
            let _ = conn.execute(
                "DELETE FROM follows WHERE uri = ?1 AND follower_did = ?2",
                params![uri, viewer_did],
            );
        }
        _ => {}
    });

    Ok(Json(json!({})))
}

#[derive(Debug, Deserialize)]
pub struct PutRecordInput {
    #[allow(dead_code)]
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

    let uri = format!("at://{}/{}/{}", viewer_did, body.collection, body.rkey);
    let cid = cid_from_bytes(&serde_json::to_vec(&body.record).unwrap_or_default());

    if body.collection == "app.bsky.actor.profile" {
        let display_name = body
            .record
            .get("displayName")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let description = body
            .record
            .get("description")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let avatar_url = body
            .record
            .pointer("/avatar/ref/$link")
            .and_then(|v| v.as_str())
            .map(|c| state.config.blob_url(c));
        let banner_url = body
            .record
            .pointer("/banner/ref/$link")
            .and_then(|v| v.as_str())
            .map(|c| state.config.blob_url(c));

        state.db.with_conn(|conn| {
            let _ = conn.execute(
                "UPDATE users SET
                   display_name = COALESCE(?1, display_name),
                   description = COALESCE(?2, description),
                   avatar_url = COALESCE(?3, avatar_url),
                   banner_url = COALESCE(?4, banner_url)
                 WHERE did = ?5",
                params![
                    display_name,
                    description,
                    avatar_url,
                    banner_url,
                    viewer_did
                ],
            );
        });
    }

    Ok(Json(json!({
        "uri": uri,
        "cid": cid,
        "validationStatus": "valid"
    })))
}

#[derive(Debug, Deserialize)]
pub struct GetRecordQuery {
    pub repo: String,
    pub collection: String,
    pub rkey: String,
}

pub async fn get_record(
    State(state): State<AppState>,
    Query(q): Query<GetRecordQuery>,
) -> XrpcResult<Json<Value>> {
    if q.collection == "app.bsky.actor.profile" {
        let user = state
            .db
            .with_conn(|conn| crate::views::get_user_by_actor(conn, &q.repo))
            .map_err(|e| XrpcError::internal(e.to_string()))?
            .ok_or_else(|| XrpcError::not_found("Profile not found"))?;

        let value = json!({
            "$type": "app.bsky.actor.profile",
            "displayName": user.display_name.unwrap_or_default(),
            "description": user.description.unwrap_or_default(),
        });
        let uri = format!("at://{}/app.bsky.actor.profile/{}", user.did, q.rkey);
        let cid = cid_from_bytes(&serde_json::to_vec(&value).unwrap_or_default());
        return Ok(Json(json!({
            "uri": uri,
            "cid": cid,
            "value": value
        })));
    }

    if q.collection == "app.bsky.feed.post" {
        let uri = format!("at://{}/app.bsky.feed.post/{}", q.repo, q.rkey);
        let post = state
            .db
            .with_conn(|conn| get_post_by_uri(conn, &uri))
            .map_err(|e| XrpcError::internal(e.to_string()))?
            .ok_or_else(|| XrpcError::not_found("Post not found"))?;
        return Ok(Json(json!({
            "uri": post.uri,
            "cid": post.cid,
            "value": {
                "$type": "app.bsky.feed.post",
                "text": post.text,
                "createdAt": post.created_at
            }
        })));
    }

    Err(XrpcError::not_found("Record not found"))
}

pub async fn list_records() -> Json<Value> {
    Json(json!({ "records": [] }))
}

fn extract_embed_images(record: &Value, state: &AppState) -> Vec<StoredImage> {
    let mut out = Vec::new();
    let Some(embed) = record.get("embed") else {
        return out;
    };
    let images_arr = embed
        .get("images")
        .or_else(|| embed.pointer("/media/images"))
        .and_then(|v| v.as_array());

    if let Some(arr) = images_arr {
        for item in arr {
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
            if let Some(c) = cid {
                out.push(StoredImage {
                    url: state.config.blob_url(&c),
                    alt,
                    cid: Some(c),
                    width,
                    height,
                });
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn create_notification_for_post(
    state: &AppState,
    post_uri: &str,
    actor_did: &str,
    reason: &str,
    record_uri: &str,
    record_cid: &str,
    record: &Value,
    created_at: &str,
) {
    let author_did: Option<String> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT author_did FROM posts WHERE uri = ?1",
            params![post_uri],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    });
    if let Some(recipient) = author_did
        && recipient != actor_did
    {
        let rec_json = serde_json::to_string(record).unwrap_or_else(|_| "{}".into());
        state.db.with_conn(|conn| {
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
        });
    }
}
