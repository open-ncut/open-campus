use super::parse_cursor;
use crate::auth::OptionalViewer;
use crate::state::AppState;
use crate::views::visibility::{VISIBLE_AUTHOR, blocked_post, visible_to_viewer};
use crate::views::{
    POST_SELECT_COLS, build_feed_view_post, build_post_view, build_profile_basic, get_post_by_uri,
    get_user_by_actor, resolve_at_uri, row_to_post, row_to_user,
};
use crate::xrpc::XrpcResult;
use crate::xrpc::actor::parse_multi_param;
use crate::xrpc::pagination::{next_cursor, page_result, time_key};
use axum::{
    Json,
    extract::{Query, RawQuery, State},
};
use rusqlite::{named_params, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub async fn get_posts(
    State(state): State<AppState>,
    OptionalViewer(viewer): OptionalViewer,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let uris = parse_multi_param(raw.as_deref(), "uris");
    let config = state.config.clone();
    let posts = state
        .db
        .read(move |conn| {
            let posts: Vec<Value> = uris
                .iter()
                .filter_map(|u| {
                    let p = get_post_by_uri(conn, u).ok()??;
                    if !visible_to_viewer(viewer.as_deref(), &p) {
                        return None;
                    }
                    if blocked_post(conn, &config, viewer.as_deref(), &p)
                        .ok()?
                        .is_some()
                    {
                        return None;
                    }
                    build_post_view(conn, &config, &p, viewer.as_deref())
                })
                .collect();
            Ok(posts)
        })
        .await?;
    Ok(Json(json!({ "posts": posts })))
}

#[derive(Debug, Deserialize)]
pub struct UriQuery {
    pub uri: String,
    pub limit: Option<usize>,
}

async fn post_reactors(
    state: AppState,
    viewer: Option<String>,
    q: UriQuery,
    table: &'static str,
    response_key: &'static str,
    include_timestamps: bool,
) -> XrpcResult<Json<Value>> {
    let limit = q.limit.unwrap_or(50).min(100) as i64;
    let config = state.config.clone();
    let (resolved_uri, items): (String, Vec<Value>) = state
        .db
        .read(move |conn| {
            let resolved_uri = resolve_at_uri(conn, &q.uri);
            if get_post_by_uri(conn, &resolved_uri)?
                .is_some_and(|post| !visible_to_viewer(viewer.as_deref(), &post))
            {
                return Ok((resolved_uri, Vec::new()));
            }
            let (source_table, uri_col) = if table == "likes"
                && matches!(
                    crate::xrpc::record_uri::collection(&resolved_uri).ok(),
                    Some("app.bsky.feed.generator" | crate::labels::LABELER_SERVICE_COLLECTION)
                ) {
                ("feed_likes", "feed_uri")
            } else {
                (table, "post_uri")
            };
            let Ok(mut stmt) = conn.prepare(&format!(
                "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url, u.banner_url, u.created_at, t.created_at
                 FROM {source_table} t JOIN users u ON u.did = t.user_did
                 WHERE t.{uri_col} = ?1
                 ORDER BY t.created_at DESC
                 LIMIT ?2"
            )) else {
                return Ok((resolved_uri, Vec::new()));
            };
            let list = stmt
                .query_map(params![resolved_uri, limit], |row| {
                    Ok((row_to_user(row)?, row.get::<_, String>(8)?))
                })
                .ok()
                .map(|it| {
                    it.filter_map(Result::ok)
                        .map(|(u, reacted_at)| {
                            let actor = build_profile_basic(conn, &config, &u, viewer.as_deref());
                            if include_timestamps {
                                json!({
                                    "actor": actor,
                                    "createdAt": reacted_at,
                                    "indexedAt": reacted_at,
                                })
                            } else {
                                json!(actor)
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok((resolved_uri, list))
        })
        .await?;
    Ok(Json(json!({ "uri": resolved_uri, (response_key): items })))
}

pub async fn get_likes(
    State(state): State<AppState>,
    OptionalViewer(viewer): OptionalViewer,
    Query(q): Query<UriQuery>,
) -> XrpcResult<Json<Value>> {
    post_reactors(state, viewer, q, "likes", "likes", true).await
}

pub async fn get_reposted_by(
    State(state): State<AppState>,
    OptionalViewer(viewer): OptionalViewer,
    Query(q): Query<UriQuery>,
) -> XrpcResult<Json<Value>> {
    post_reactors(state, viewer, q, "reposts", "repostedBy", false).await
}

#[derive(Deserialize)]
pub struct ActorLikesQuery {
    actor: String,
    limit: Option<usize>,
    cursor: Option<String>,
}

pub async fn get_actor_likes(
    State(state): State<AppState>,
    OptionalViewer(viewer): OptionalViewer,
    Query(q): Query<ActorLikesQuery>,
) -> XrpcResult<Json<Value>> {
    let limit = q.limit.unwrap_or(30).min(100);
    let fetch_limit = (limit + 1) as i64;
    let actor = q.actor;
    let (cursor_ts, cursor_uri) = parse_cursor(q.cursor.as_deref());
    let cursor_ts = cursor_ts.map(str::to_owned);
    let cursor_uri = cursor_uri.map(str::to_owned);
    let config = state.config.clone();
    let (feed, next_cursor) = state
        .db
        .read(move |conn| {
            let Some(user) = get_user_by_actor(conn, &actor).ok().flatten() else {
                return Ok((vec![], None));
            };
            let sql = format!(
                "SELECT {POST_SELECT_COLS}, l.created_at FROM likes l
                 JOIN posts p ON p.uri = l.post_uri
                 WHERE l.user_did = :user_did
                   AND (:cursor_ts IS NULL OR l.created_at < :cursor_ts OR (:cursor_uri IS NOT NULL AND l.created_at = :cursor_ts AND l.post_uri < :cursor_uri))
                   AND {VISIBLE_AUTHOR}
                 ORDER BY l.created_at DESC, l.post_uri DESC
                 LIMIT :limit"
            );
            let mut raw_rows: Vec<(crate::views::PostRow, String)> = conn
                .prepare(&sql)
                .ok()
                .and_then(|mut stmt| {
                    stmt.query_map(
                        named_params! {
                            ":user_did": user.did,
                            ":cursor_ts": cursor_ts,
                            ":cursor_uri": cursor_uri,
                            ":limit": fetch_limit,
                            ":viewer": viewer.as_deref(),
                        },
                        |row| {
                            let post = row_to_post(row)?;
                            let liked_at: String = row.get(15)?;
                            Ok((post, liked_at))
                        },
                    )
                    .ok()
                    .map(|it| it.filter_map(Result::ok).collect())
                })
                .unwrap_or_default();
            let next = next_cursor(&mut raw_rows, limit, |(p, liked_at)| {
                time_key(liked_at, &p.uri)
            });
            let items: Vec<Value> = raw_rows
                .iter()
                .filter_map(|(p, _)| build_feed_view_post(conn, &config, p, viewer.as_deref()))
                .collect();
            Ok((items, next))
        })
        .await?;
    Ok(Json(page_result("feed", feed, next_cursor)))
}
