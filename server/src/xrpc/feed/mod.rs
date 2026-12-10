pub(super) mod activity;
pub(super) mod extras;
mod interactions;
pub(super) mod selection;
mod thread;

pub use interactions::{
    ActorLikesQuery, UriQuery, get_actor_likes, get_likes, get_posts, get_reposted_by,
};
pub use thread::{
    ThreadOtherV2Query, ThreadQuery, ThreadV2Query, get_post_thread, get_post_thread_other_v2,
    get_post_thread_v2,
};

use super::pagination::{next_cursor, time_key};
use crate::auth::optional_viewer_did;
use crate::config::DiscoverMode;
use crate::state::AppState;
use crate::xrpc::actor::parse_multi_param;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, RawQuery, State},
    http::{HeaderMap, HeaderValue, header::CACHE_CONTROL},
    response::IntoResponse,
};
use rusqlite::Connection;
use selection::{FeedFilter, resolve_feed_filter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
pub struct FeedPageQuery {
    pub limit: Option<usize>,
    pub cursor: Option<String>,
    pub since: Option<String>,
}

pub async fn get_timeline(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FeedPageQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            if let Some(viewer) = viewer.as_deref() {
                activity::following(conn, &state.config, viewer, q)
            } else {
                feed_response(
                    conn,
                    &state.config,
                    FeedFilter::default_all(&state.config),
                    None,
                    q,
                )
                .map(|Json(response)| Json(json!(response)))
            }
        })
        .await
}

#[derive(Debug, Deserialize)]
pub struct GetFeedQuery {
    pub feed: String,
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

pub async fn get_feed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<GetFeedQuery>,
) -> XrpcResult<impl IntoResponse> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            let rkey = q.feed.rsplit('/').next().unwrap_or_default();
            let mut response_headers = HeaderMap::new();
            let Some(filter) =
                resolve_feed_filter(conn, &state.config, &state.discover_snapshots, rkey)?
            else {
                return Ok((response_headers, Json(FeedResponse::default())));
            };
            if matches!(
                &filter,
                FeedFilter::Discover(cfg, _) if cfg.discover_mode == DiscoverMode::Ranked
            ) {
                response_headers
                    .insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
            }
            let body = feed_response(
                conn,
                &state.config,
                filter,
                viewer.as_deref(),
                FeedPageQuery {
                    limit: q.limit,
                    cursor: q.cursor,
                    since: None,
                },
            )?;
            Ok((response_headers, body))
        })
        .await
}

#[derive(Default, Serialize)]
pub struct FeedResponse {
    feed: Vec<RootFeedItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none", rename = "startCursor")]
    start_cursor: Option<String>,
}

#[derive(Serialize)]
struct RootFeedItem {
    post: Value,
}

fn feed_response(
    conn: &Connection,
    cfg: &crate::config::Config,
    filter: FeedFilter<'_>,
    viewer: Option<&str>,
    query: FeedPageQuery,
) -> XrpcResult<Json<FeedResponse>> {
    let limit = query.limit.unwrap_or(30).min(100);
    let (posts, cursor) = filter.page(conn, viewer, query.cursor.as_deref(), limit)?;
    let start_cursor = posts.first().map(|p| time_key(&p.created_at, &p.uri));
    let feed = posts
        .iter()
        .map(|post| {
            Ok(RootFeedItem {
                post: crate::views::try_build_post_view(conn, cfg, post, viewer)?,
            })
        })
        .collect::<rusqlite::Result<_>>()?;
    Ok(Json(FeedResponse {
        feed,
        cursor,
        start_cursor,
    }))
}

#[derive(Debug, Deserialize)]
pub struct FeedUriQuery {
    pub feed: String,
}

async fn load_generator_views(state: &AppState, headers: &HeaderMap) -> XrpcResult<Vec<Value>> {
    let viewer = optional_viewer_did(headers, &state.config.jwt_secret);
    let cfg = state.config.clone();
    state
        .db
        .read(move |conn| Ok(extras::generator_views(conn, &cfg, viewer.as_deref())?))
        .await
}

pub async fn get_feed_generator(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FeedUriQuery>,
) -> XrpcResult<Json<Value>> {
    let found = load_generator_views(&state, &headers)
        .await?
        .into_iter()
        .find(|g| g["uri"].as_str() == Some(q.feed.as_str()));
    match found {
        Some(view) => Ok(Json(json!({
            "view": view,
            "isOnline": true,
            "isValid": true
        }))),
        None => Err(XrpcError::not_found("Feed generator not found")),
    }
}

pub async fn get_feed_generators(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let requested = parse_multi_param(raw.as_deref(), "feeds");
    let all = load_generator_views(&state, &headers).await?;
    let feeds: Vec<Value> = if requested.is_empty() {
        all
    } else {
        all.into_iter()
            .filter(|g| {
                g["uri"]
                    .as_str()
                    .is_some_and(|u| requested.iter().any(|r| r == u))
            })
            .collect()
    };
    Ok(Json(json!({ "feeds": feeds })))
}

#[derive(Debug, Deserialize)]
pub struct SuggestedFeedsQuery {
    pub query: Option<String>,
    pub limit: Option<usize>,
}

pub async fn get_suggested_feeds(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SuggestedFeedsQuery>,
) -> XrpcResult<Json<Value>> {
    let all = load_generator_views(&state, &headers).await?;
    let needle = q
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let mut feeds: Vec<Value> = match needle {
        Some(term) => all
            .into_iter()
            .filter(|g| {
                ["displayName", "description", "uri"].into_iter().any(|k| {
                    g[k].as_str()
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(&term)
                })
            })
            .collect(),
        None => all,
    };
    if let Some(limit) = q.limit {
        feeds.truncate(limit.min(100));
    }
    Ok(Json(json!({ "feeds": feeds })))
}

fn parse_cursor(cursor: Option<&str>) -> (Option<&str>, Option<&str>) {
    cursor
        .filter(|c| !c.is_empty())
        .map_or((None, None), |c| match c.split_once('|') {
            Some((ts, uri)) => (Some(ts), Some(uri)),
            None => (Some(c), None),
        })
}

fn paginate_posts(
    mut posts: Vec<crate::views::PostRow>,
    limit: usize,
) -> (Vec<crate::views::PostRow>, Option<String>) {
    let cursor = next_cursor(&mut posts, limit, |post| {
        time_key(&post.created_at, &post.uri)
    });
    (posts, cursor)
}
