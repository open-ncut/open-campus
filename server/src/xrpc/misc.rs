use crate::auth::{optional_viewer_did, require_viewer_did};
use crate::state::AppState;
use crate::views::{build_profile_basic, get_user_by_actor};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "open-campus" }))
}

struct SyncStateRow {
    last_post_id: Option<String>,
    posts_synced: i64,
    last_synced_at: Option<String>,
    last_error: Option<String>,
}

fn sync_status_value(state: &AppState, source: &str) -> Value {
    let row: Option<SyncStateRow> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT last_post_id, posts_synced, last_synced_at, last_error FROM sync_state WHERE source = ?1",
            params![source],
            |r| {
                Ok(SyncStateRow {
                    last_post_id: r.get(0)?,
                    posts_synced: r.get(1)?,
                    last_synced_at: r.get(2)?,
                    last_error: r.get(3)?,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    });
    match row {
        Some(r) => json!({
            "source": source,
            "lastPostId": r.last_post_id,
            "postsSynced": r.posts_synced,
            "lastSyncedAt": r.last_synced_at,
            "lastError": r.last_error
        }),
        None => json!({
            "source": source,
            "postsSynced": 0,
            "lastSyncedAt": null
        }),
    }
}

pub async fn dlxy_sync_status(State(state): State<AppState>) -> Json<Value> {
    Json(sync_status_value(&state, "dlxy"))
}

pub async fn xym_sync_status(State(state): State<AppState>) -> Json<Value> {
    Json(sync_status_value(&state, "xym"))
}

pub async fn all_sync_status(State(state): State<AppState>) -> Json<Value> {
    let sources: Vec<Value> = state.db.with_conn(|conn| {
        let mut stmt = match conn.prepare(
            "SELECT s.source_key, s.driver, s.school_id, s.school_name, s.feed_rkey,
                    s.enabled, s.pinned, st.last_post_id, COALESCE(st.posts_synced, 0),
                    st.last_synced_at, st.last_error
             FROM sync_sources s
             LEFT JOIN sync_state st ON st.source = s.source_key
             ORDER BY s.pinned DESC, s.driver ASC, s.school_id ASC",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map([], |r| {
            Ok(json!({
                "sourceKey": r.get::<_, String>(0)?,
                "driver": r.get::<_, String>(1)?,
                "schoolId": r.get::<_, i64>(2)?,
                "schoolName": r.get::<_, String>(3)?,
                "feedRkey": r.get::<_, String>(4)?,
                "enabled": r.get::<_, i64>(5)? != 0,
                "pinned": r.get::<_, i64>(6)? != 0,
                "lastPostId": r.get::<_, Option<String>>(7)?,
                "postsSynced": r.get::<_, i64>(8)?,
                "lastSyncedAt": r.get::<_, Option<String>>(9)?,
                "lastError": r.get::<_, Option<String>>(10)?,
            }))
        })
        .ok()
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default()
    });
    Json(json!({
        "dlxy": sync_status_value(&state, "dlxy"),
        "xym": sync_status_value(&state, "xym"),
        "sources": sources,
    }))
}

pub async fn serve_blob_path(
    State(state): State<AppState>,
    Path(cid): Path<String>,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, &cid).await
}

#[derive(Debug, Deserialize)]
pub struct GetBlobQuery {
    pub cid: String,
}

pub async fn serve_blob_xrpc(
    State(state): State<AppState>,
    Query(q): Query<GetBlobQuery>,
) -> XrpcResult<Response> {
    serve_blob_inner(&state, &q.cid).await
}

async fn serve_blob_inner(state: &AppState, cid: &str) -> XrpcResult<Response> {
    // Only canonical content-addressed blobs are addressable; this also prevents
    // any path traversal through the fallback filesystem join.
    if !crate::cid::is_valid_cid_v1_raw(cid) {
        return Err(XrpcError::not_found("Blob not found"));
    }
    let meta: Option<(String, String)> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT mime_type, file_path FROM blobs WHERE cid = ?1",
            params![cid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten()
    });
    let Some((mime, path)) = meta else {
        return Err(XrpcError::not_found("Blob not found"));
    };
    let bytes = match tokio::fs::read(&path).await {
        Ok(b) => b,
        Err(_) => {
            let fallback = state.config.blob_dir.join(cid);
            tokio::fs::read(&fallback)
                .await
                .map_err(|_| XrpcError::not_found("Blob file missing"))?
        }
    };
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            (
                header::CACHE_CONTROL,
                "public, max-age=31536000, immutable".into(),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
            (header::CONTENT_SECURITY_POLICY, "sandbox".into()),
        ],
        bytes,
    )
        .into_response())
}

pub async fn get_unread_count(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    let Some(viewer) = optional_viewer_did(&headers, &state.config.jwt_secret) else {
        return Json(json!({ "count": 0 }));
    };
    let count: i64 = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM notifications WHERE recipient_did = ?1 AND is_read = 0",
            params![viewer],
            |r| r.get(0),
        )
        .unwrap_or(0)
    });
    Json(json!({ "count": count }))
}

struct NotificationRow {
    author_did: String,
    reason: String,
    reason_subject: Option<String>,
    uri: String,
    cid: String,
    rec_json: String,
    is_read: i64,
    created_at: String,
}

pub async fn list_notifications(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;

    let notifications: Vec<Value> = state.db.with_conn(|conn| {
        let mut stmt = match conn.prepare(
            "SELECT author_did, reason, reason_subject, record_uri, record_cid, record_json, is_read, created_at
             FROM notifications
             WHERE recipient_did = ?1
             ORDER BY created_at DESC
             LIMIT 50",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows: Vec<NotificationRow> = stmt
            .query_map(params![viewer], |r| {
                Ok(NotificationRow {
                    author_did: r.get(0)?,
                    reason: r.get(1)?,
                    reason_subject: r.get(2)?,
                    uri: r.get(3)?,
                    cid: r.get(4)?,
                    rec_json: r.get(5)?,
                    is_read: r.get(6)?,
                    created_at: r.get(7)?,
                })
            })
            .ok()
            .map(|it| it.filter_map(Result::ok).collect())
            .unwrap_or_default();

        rows.into_iter()
            .filter_map(|row| {
                let author = get_user_by_actor(conn, &row.author_did).ok()??;
                let record: Value = serde_json::from_str(&row.rec_json).unwrap_or(json!({}));
                let mut n = json!({
                    "uri": row.uri,
                    "cid": row.cid,
                    "author": build_profile_basic(conn, &state.config, &author, Some(&viewer)),
                    "reason": row.reason,
                    "record": record,
                    "isRead": row.is_read != 0,
                    "indexedAt": row.created_at,
                    "labels": []
                });
                if let Some(subj) = row.reason_subject {
                    n["reasonSubject"] = json!(subj);
                }
                Some(n)
            })
            .collect()
    });

    Ok(Json(json!({ "notifications": notifications })))
}

#[derive(Debug, Deserialize)]
pub struct UpdateSeenInput {
    #[serde(rename = "seenAt")]
    pub seen_at: Option<String>,
}

pub async fn update_seen(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let seen_at = if body.iter().all(|b| b.is_ascii_whitespace()) {
        None
    } else {
        let parsed: UpdateSeenInput = serde_json::from_slice(&body)
            .map_err(|_| XrpcError::bad_request("Invalid JSON body"))?;
        parsed.seen_at.filter(|s| !s.trim().is_empty())
    };
    state.db.with_conn(|conn| {
        if let Some(seen_at) = seen_at {
            let _ = conn.execute(
                "UPDATE notifications SET is_read = 1 WHERE recipient_did = ?1 AND created_at <= ?2",
                params![viewer, seen_at],
            );
        } else {
            let _ = conn.execute(
                "UPDATE notifications SET is_read = 1 WHERE recipient_did = ?1",
                params![viewer],
            );
        }
    });
    Ok(Json(json!({})))
}

fn default_notification_preferences() -> Value {
    let filterable = json!({ "include": "all", "list": true, "push": true });
    let simple = json!({ "list": true, "push": true });
    json!({
        "chat": { "include": "all", "push": true },
        "like": filterable,
        "quote": filterable,
        "reply": filterable,
        "follow": filterable,
        "repost": filterable,
        "mention": filterable,
        "verified": simple,
        "unverified": simple,
        "likeViaRepost": filterable,
        "subscribedPost": simple,
        "repostViaRepost": filterable,
        "starterpackJoined": simple
    })
}

pub async fn notification_preferences() -> Json<Value> {
    Json(json!({ "preferences": default_notification_preferences() }))
}

pub async fn get_grouped_notifications() -> Json<Value> {
    Json(json!({
        "groups": [],
        "relatedViews": []
    }))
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

pub async fn empty_drafts() -> Json<Value> {
    Json(json!({ "drafts": [] }))
}

pub async fn empty_bookmarks() -> Json<Value> {
    Json(json!({ "bookmarks": [] }))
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

pub async fn unspecced_trending() -> Json<Value> {
    Json(json!({ "topics": [], "suggested": [] }))
}

pub async fn unspecced_trends() -> Json<Value> {
    Json(json!({ "trends": [] }))
}

pub async fn unspecced_age_assurance() -> Json<Value> {
    Json(json!({ "status": "assured", "access": "full" }))
}
