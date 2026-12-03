use super::pagination::{MAX_LIMIT, next_cursor, parse_time_key, sql_limit, time_key};
use super::{XrpcError, XrpcResult, record_uri};
use crate::auth::require_viewer_did;
use crate::state::AppState;
use crate::views::{get_post_by_uri, try_build_post_view, try_resolve_at_uri};
use axum::{
    Json,
    extract::{
        Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::HeaderMap,
};
use chrono::Utc;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};

const POST_COLLECTION: &str = "app.bsky.feed.post";

#[derive(Deserialize)]
pub(super) struct CreateBookmark {
    uri: String,
    cid: String,
}

#[derive(Deserialize)]
pub(super) struct DeleteBookmark {
    uri: String,
}

fn validate_post_uri(uri: &str) -> XrpcResult<()> {
    if record_uri::collection(uri)? != POST_COLLECTION {
        return Err(XrpcError::bad_request_with_code(
            "UnsupportedCollection",
            "Only app.bsky.feed.post can be bookmarked",
        ));
    }
    Ok(())
}

/// Resolve aliases and write under the same lock as URI rehoming.
async fn write_bookmark(
    state: &AppState,
    uri: String,
    write: impl FnOnce(&Connection, &str) -> rusqlite::Result<usize> + Send + 'static,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            write(&tx, &try_resolve_at_uri(&tx, &uri)?)?;
            Ok(tx.commit()?)
        })
        .await?;
    Ok(Json(json!({})))
}

pub(super) async fn create_bookmark(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<CreateBookmark>, JsonRejection>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let Json(input) = input.map_err(|e| XrpcError::bad_request(e.body_text()))?;
    validate_post_uri(&input.uri)?;
    if input.cid.trim().is_empty() {
        return Err(XrpcError::bad_request("Bookmark cid is required"));
    }
    write_bookmark(&state, input.uri, move |conn, uri| {
        conn.execute(
            "INSERT INTO bookmarks(user_did, post_uri, post_cid, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(user_did, post_uri) DO UPDATE SET post_cid = excluded.post_cid",
            params![viewer, uri, input.cid, Utc::now().to_rfc3339()],
        )
    })
    .await
}

pub(super) async fn delete_bookmark(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<DeleteBookmark>, JsonRejection>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let Json(input) = input.map_err(|e| XrpcError::bad_request(e.body_text()))?;
    validate_post_uri(&input.uri)?;
    write_bookmark(&state, input.uri, move |conn, uri| {
        conn.execute(
            "DELETE FROM bookmarks WHERE user_did = ?1 AND post_uri = ?2",
            params![viewer, uri],
        )
    })
    .await
}

#[derive(Deserialize)]
pub(super) struct BookmarkQuery {
    limit: Option<usize>,
    cursor: Option<String>,
}

struct Bookmark {
    uri: String,
    cid: String,
    created_at: String,
}

impl Bookmark {
    fn page(
        conn: &Connection,
        viewer: &str,
        after: Option<(&str, &str)>,
        limit: usize,
    ) -> rusqlite::Result<Vec<Self>> {
        let seek = if after.is_some() {
            "AND (created_at, post_uri) < (?3, ?4)"
        } else {
            ""
        };
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT post_uri, post_cid, created_at FROM bookmarks WHERE user_did = ?1 {seek}
             ORDER BY created_at DESC, post_uri DESC LIMIT ?2"
        ))?;
        let read = |row: &rusqlite::Row| {
            Ok(Self {
                uri: row.get(0)?,
                cid: row.get(1)?,
                created_at: row.get(2)?,
            })
        };
        match after {
            Some((ts, uri)) => stmt
                .query_map(params![viewer, sql_limit(limit + 1), ts, uri], read)?
                .collect(),
            None => stmt
                .query_map(params![viewer, sql_limit(limit + 1)], read)?
                .collect(),
        }
    }

    fn view(
        self,
        conn: &Connection,
        config: &crate::config::Config,
        viewer: &str,
    ) -> rusqlite::Result<Value> {
        let item = match get_post_by_uri(conn, &self.uri)? {
            Some(post) => {
                if let Some(blocked) =
                    crate::views::visibility::blocked_post(conn, config, Some(viewer), &post)?
                {
                    json!(blocked)
                } else {
                    let mut view = try_build_post_view(conn, config, &post, Some(viewer))?;
                    view["$type"] = json!("app.bsky.feed.defs#postView");
                    view
                }
            }
            None => {
                json!({"$type": "app.bsky.feed.defs#notFoundPost", "uri": self.uri, "notFound": true})
            }
        };
        Ok(
            json!({"subject": {"uri": self.uri, "cid": self.cid}, "createdAt": self.created_at, "item": item}),
        )
    }
}

pub(super) async fn get_bookmarks(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<BookmarkQuery>, QueryRejection>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let Query(query) = query.map_err(|e| XrpcError::bad_request(e.body_text()))?;
    let limit = query.limit.unwrap_or(50);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(XrpcError::bad_request(
            "Bookmark limit must be between 1 and 100",
        ));
    }
    state
        .db
        .read(move |conn| {
            let after = query
                .cursor
                .as_deref()
                .map(|raw| {
                    parse_time_key(raw)
                        .ok_or_else(|| XrpcError::bad_request("Invalid bookmark cursor"))
                })
                .transpose()?;
            let mut rows = Bookmark::page(conn, &viewer, after, limit)?;
            let cursor = next_cursor(&mut rows, limit, |row| time_key(&row.created_at, &row.uri));
            let bookmarks = rows
                .into_iter()
                .map(|row| row.view(conn, &state.config, &viewer))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut response = json!({ "bookmarks": bookmarks });
            if let Some(cursor) = cursor {
                response["cursor"] = json!(cursor);
            }
            Ok(Json(response))
        })
        .await
}
