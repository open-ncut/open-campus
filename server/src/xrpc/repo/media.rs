use crate::auth::require_viewer_did;
use crate::cid::cid_from_bytes;
use crate::state::AppState;
use crate::views::{
    EMBED_TYPE_GALLERY, EMBED_TYPE_IMAGES, MAX_EMBED_IMAGES, MAX_GALLERY_IMAGES, StoredImage,
    gallery_embed_metadata, image_dimensions, is_gallery_embed,
};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, header},
};
use chrono::Utc;
use rusqlite::{OptionalExtension, params};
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
        crate::xrpc::video::validate_caption_file(&body)?;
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

pub(super) fn post_embed(
    conn: &rusqlite::Connection,
    images_json: &str,
    embed_json: Option<&str>,
) -> Option<Value> {
    let images: Vec<StoredImage> = serde_json::from_str(images_json).unwrap_or_default();
    let gallery = is_gallery_embed(embed_json);
    let max = if gallery {
        MAX_GALLERY_IMAGES
    } else {
        MAX_EMBED_IMAGES
    };
    let embed_items: Vec<Value> = images
        .iter()
        .take(max)
        .filter_map(|img| {
            let cid = img.cid.as_deref().filter(|cid| blob_exists(conn, cid))?;
            let mut item = json!({ "alt": img.alt, "image": blob_ref_from_cid(conn, cid) });
            if gallery {
                item["$type"] = json!("app.bsky.embed.gallery#image");
            }
            if let Some((w, h)) = image_dimensions(conn, img).or(gallery.then_some((1, 1))) {
                item["aspectRatio"] = json!({ "width": w, "height": h });
            }
            Some(item)
        })
        .collect();
    if embed_items.is_empty() {
        return None;
    }
    let (embed_type, key) = if gallery {
        (EMBED_TYPE_GALLERY, "items")
    } else {
        (EMBED_TYPE_IMAGES, "images")
    };
    Some(json!({ "$type": embed_type, (key): embed_items }))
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

pub(super) fn blob_ref_from_url(conn: &rusqlite::Connection, url: &str) -> Option<Value> {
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

pub(super) fn blob_exists(conn: &rusqlite::Connection, cid: &str) -> bool {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EmbedMediaKind {
    Images,
    Gallery,
}

impl EmbedMediaKind {
    /// Persist the gallery discriminator so views and getRecord keep the
    /// author's embed shape. Legacy images embeds stay `NULL`.
    pub(super) fn metadata(self, images: &[StoredImage]) -> Option<String> {
        (self == Self::Gallery && !images.is_empty()).then(gallery_embed_metadata)
    }
}

/// Extract image media from a post record. Supports both the legacy
/// `app.bsky.embed.images` shape (max 4) and the newer
/// `app.bsky.embed.gallery` shape (max 20), including both as the `media` of
/// an `app.bsky.embed.recordWithMedia` embed.
pub(super) fn extract_embed_media(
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
