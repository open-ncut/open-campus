pub(super) mod activity;
pub(super) mod extras;
pub(super) mod selection;

use super::pagination::{next_cursor, sql_limit, sql_usize, time_key};
use crate::auth::optional_viewer_did;
use crate::config::DiscoverMode;
use crate::state::AppState;
use crate::views::visibility::{BlockedPost, blocked_post, visible_to_viewer};
use crate::views::{
    POST_SELECT_COLS, build_feed_view_post, build_post_view, build_profile_basic, get_post_by_uri,
    get_user_by_actor, resolve_at_uri, row_to_post, row_to_user,
};
use crate::xrpc::actor::parse_multi_param;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, RawQuery, State},
    http::{HeaderMap, HeaderValue, header::CACHE_CONTROL},
    response::IntoResponse,
};
use rusqlite::{Connection, params};
use selection::{FeedFilter, resolve_feed_filter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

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

pub async fn get_feed_generator(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FeedUriQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let gens = state
        .db
        .read(move |conn| {
            Ok(extras::generator_views(
                conn,
                &state.config,
                viewer.as_deref(),
            )?)
        })
        .await?;
    let found = gens
        .into_iter()
        .find(|g| g.get("uri").and_then(|v| v.as_str()) == Some(q.feed.as_str()));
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
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let all = state
        .db
        .read(move |conn| {
            Ok(extras::generator_views(
                conn,
                &state.config,
                viewer.as_deref(),
            )?)
        })
        .await?;
    let feeds: Vec<Value> = if requested.is_empty() {
        all
    } else {
        all.into_iter()
            .filter(|g| {
                g.get("uri")
                    .and_then(|v| v.as_str())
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
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let all = state
        .db
        .read(move |conn| {
            Ok(extras::generator_views(
                conn,
                &state.config,
                viewer.as_deref(),
            )?)
        })
        .await?;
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
                let name = g
                    .get("displayName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                let desc = g
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                let uri = g
                    .get("uri")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                name.contains(&term) || desc.contains(&term) || uri.contains(&term)
            })
            .collect(),
        None => all,
    };
    if let Some(limit) = q.limit {
        feeds.truncate(limit.min(100));
    }
    Ok(Json(json!({ "feeds": feeds })))
}

#[derive(Debug, Deserialize)]
pub struct ThreadQuery {
    pub uri: String,
    pub depth: Option<usize>,
}

pub async fn get_post_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ThreadQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let max_depth = q.depth.unwrap_or(6).min(10);
    let config = state.config.clone();

    state
        .db
        .read(move |conn| {
            let root = get_post_by_uri(conn, &q.uri)?
                .ok_or_else(|| XrpcError::not_found("Post not found"))?;
            if !visible_to_viewer(viewer.as_deref(), &root) {
                return Err(XrpcError::unauthorized(
                    "Login required to view external content",
                ));
            }
            let mut visited = HashSet::from([root.uri.clone()]);
            let node = build_thread_node(
                conn,
                &config,
                &root,
                viewer.as_deref(),
                max_depth,
                20,
                &mut visited,
            )?;
            let mut response = json!({ "thread": node });
            if let Some(gate) = super::post_features::threadgate_view(conn, &root)? {
                response["threadgate"] = gate;
            }
            Ok(Json(response))
        })
        .await
}

fn build_thread_node(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    post: &crate::views::PostRow,
    viewer: Option<&str>,
    reply_depth: usize,
    parent_height: usize,
    visited: &mut HashSet<String>,
) -> rusqlite::Result<Value> {
    if !visible_to_viewer(viewer, post) {
        return Ok(
            json!({"$type": "app.bsky.feed.defs#notFoundPost", "uri": post.uri, "notFound": true}),
        );
    }
    if let Some(blocked) = blocked_post(conn, cfg, viewer, post)? {
        return Ok(json!(blocked));
    }
    let post_view = crate::views::try_build_post_view(conn, cfg, post, viewer)?;
    let mut replies = Vec::new();
    if reply_depth > 0 {
        let sql = format!(
            "SELECT {POST_SELECT_COLS} FROM posts p WHERE p.reply_parent_uri = ?1
              AND NOT EXISTS (SELECT 1 FROM users WHERE did = p.author_did AND lifecycle_state = 'deactivated')
            ORDER BY p.created_at ASC LIMIT 100"
        );
        let mut stmt = conn.prepare(&sql)?;
        for child in stmt.query_map([&post.uri], row_to_post)? {
            let child = child?;
            if visited.insert(child.uri.clone()) {
                replies.push(build_thread_node(
                    conn,
                    cfg,
                    &child,
                    viewer,
                    reply_depth - 1,
                    0,
                    visited,
                )?);
            }
        }
    }
    let mut node = json!({
        "$type": "app.bsky.feed.defs#threadViewPost",
        "post": post_view,
        "replies": replies
    });
    if parent_height > 0
        && let Some(uri) = &post.reply_parent_uri
        && let Some(parent) = get_post_by_uri(conn, uri)?
        && visited.insert(parent.uri.clone())
    {
        node["parent"] =
            build_thread_node(conn, cfg, &parent, viewer, 0, parent_height - 1, visited)?;
    }
    Ok(node)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadV2Query {
    pub anchor: String,
    pub above: Option<bool>,
    pub below: Option<usize>,
    pub branching_factor: Option<usize>,
    pub sort: Option<String>,
}

pub async fn get_post_thread_v2(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ThreadV2Query>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let config = state.config.clone();
    state
        .db
        .read(move |conn| {
            let mut thread = ThreadV2 {
                conn,
                cfg: &config,
                viewer: viewer.as_deref(),
                query: &q,
                visited: HashSet::new(),
                items: Vec::new(),
                hidden: HashSet::new(),
                has_other: false,
            };
            let mut threadgate = None;
            match get_post_by_uri(conn, &q.anchor)? {
                Some(anchor) => {
                    if !visible_to_viewer(thread.viewer, &anchor) {
                        return Err(XrpcError::unauthorized(
                            "Login required to view external content",
                        ));
                    }
                    let above = q.above.unwrap_or(true);
                    thread.visited.insert(anchor.uri.clone());
                    let blocked = blocked_post(conn, thread.cfg, thread.viewer, &anchor)?;
                    if let Some(blocked) = blocked {
                        thread.push_blocked(0, blocked);
                    } else {
                        threadgate = super::post_features::threadgate_view(conn, &anchor)?;
                        thread.hidden = hidden_replies(threadgate.as_ref());
                        if above {
                            thread.parents(anchor.reply_parent_uri.clone())?;
                        }
                        thread.subtree(&anchor, 0, !above && anchor.reply_parent_uri.is_some())?;
                    }
                }
                None => thread.push_missing(&resolve_at_uri(conn, &q.anchor), 0),
            }
            let mut result = json!({"thread": thread.items, "hasOtherReplies": thread.has_other});
            if let Some(gate) = threadgate {
                result["threadgate"] = gate;
            }
            Ok(Json(result))
        })
        .await
}

struct ThreadV2<'a> {
    conn: &'a rusqlite::Connection,
    cfg: &'a crate::config::Config,
    viewer: Option<&'a str>,
    query: &'a ThreadV2Query,
    visited: HashSet<String>,
    items: Vec<Value>,
    hidden: HashSet<String>,
    has_other: bool,
}

fn hidden_replies(gate: Option<&Value>) -> HashSet<String> {
    gate.and_then(|gate| gate.pointer("/record/hiddenReplies"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

impl ThreadV2<'_> {
    fn push(&mut self, uri: &str, depth: i64, value: Value) {
        self.items.push(json!({
            "$type": "app.bsky.unspecced.getPostThreadV2#threadItem", "uri": uri, "depth": depth, "value": value
        }));
    }

    fn push_blocked(&mut self, depth: i64, blocked: BlockedPost<'_>) {
        self.push(
            blocked.uri,
            depth,
            json!({"$type": "app.bsky.unspecced.defs#threadItemBlocked",
            "author": blocked.author, "post": blocked}),
        );
    }

    fn push_missing(&mut self, uri: &str, depth: i64) {
        self.push(
            uri,
            depth,
            json!({"$type": "app.bsky.unspecced.defs#threadItemNotFound"}),
        );
    }

    fn push_post(
        &mut self,
        post: &crate::views::PostRow,
        depth: i64,
        more_parents: bool,
        more_replies: usize,
    ) -> rusqlite::Result<()> {
        let view = crate::views::try_build_post_view(self.conn, self.cfg, post, self.viewer)?;
        self.push(
            &post.uri,
            depth,
            json!({
                "$type": "app.bsky.unspecced.defs#threadItemPost", "post": view,
                "moreParents": more_parents, "moreReplies": more_replies, "opThread": false,
                "hiddenByThreadgate": self.hidden.contains(&post.uri), "mutedByViewer": view["author"]["viewer"]["muted"]
            }),
        );
        Ok(())
    }

    fn parents(&mut self, mut next: Option<String>) -> rusqlite::Result<()> {
        const MAX_PARENTS: i64 = 20;
        for level in 1..=MAX_PARENTS {
            let Some(uri) = next.take() else { break };
            if !self.visited.insert(uri.clone()) {
                break;
            }
            let Some(post) = get_post_by_uri(self.conn, &uri)? else {
                self.push_missing(&uri, -level);
                break;
            };
            if !visible_to_viewer(self.viewer, &post) {
                self.push_missing(&uri, -level);
                break;
            }
            if let Some(blocked) = blocked_post(self.conn, self.cfg, self.viewer, &post)? {
                self.push_blocked(-level, blocked);
                break;
            }
            next = post.reply_parent_uri.clone();
            self.push_post(&post, -level, level == MAX_PARENTS && next.is_some(), 0)?;
        }
        self.items.reverse();
        Ok(())
    }

    fn children(&self, uri: &str, depth: usize) -> rusqlite::Result<Vec<crate::views::PostRow>> {
        if depth >= self.query.below.unwrap_or(6).min(20) {
            return Ok(Vec::new());
        }
        let limit = if depth == 0 {
            500
        } else {
            self.query.branching_factor.unwrap_or(10).min(100)
        };
        let order = match self.query.sort.as_deref() {
            Some("newest") => "p.created_at DESC",
            Some("top") => {
                "(p.external_like_count + (SELECT COUNT(*) FROM likes l WHERE l.post_uri = p.uri)) DESC, p.created_at ASC"
            }
            _ => "p.created_at ASC",
        };
        let children = self.conn.prepare(&format!("SELECT {POST_SELECT_COLS} FROM posts p WHERE p.reply_parent_uri = ?1
            AND NOT EXISTS (SELECT 1 FROM users WHERE did = p.author_did AND lifecycle_state = 'deactivated')
            ORDER BY {order}, p.uri LIMIT ?2"))?
            .query_map(params![uri, sql_limit(limit)], row_to_post)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(children
            .into_iter()
            .filter(|post| visible_to_viewer(self.viewer, post))
            .collect())
    }

    fn subtree(
        &mut self,
        post: &crate::views::PostRow,
        depth: usize,
        more_parents: bool,
    ) -> rusqlite::Result<()> {
        if !visible_to_viewer(self.viewer, post) {
            self.push_missing(&post.uri, depth as i64);
            return Ok(());
        }
        if depth > 0
            && let Some(blocked) = blocked_post(self.conn, self.cfg, self.viewer, post)?
        {
            self.push_blocked(depth as i64, blocked);
            return Ok(());
        }
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM posts WHERE reply_parent_uri = ?1",
            [&post.uri],
            |r| r.get(0),
        )?;
        let count = sql_usize(count, 0)?;
        let mut children = self.children(&post.uri, depth)?;
        let before = children.len();
        children.retain(|child| !self.hidden.contains(&child.uri));
        if depth == 0 {
            self.has_other = before != children.len();
        }
        self.push_post(
            post,
            depth as i64,
            more_parents,
            count.saturating_sub(children.len()),
        )?;
        for child in children {
            if self.visited.insert(child.uri.clone()) {
                self.subtree(&child, depth + 1, false)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
pub struct ThreadOtherV2Query {
    pub anchor: String,
}

pub async fn get_post_thread_other_v2(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ThreadOtherV2Query>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            let anchor = get_post_by_uri(conn, &q.anchor)?
                .ok_or_else(|| XrpcError::not_found("Post not found"))?;
            let viewer = viewer.as_deref();
            if !visible_to_viewer(viewer, &anchor) {
                return Err(XrpcError::unauthorized(
                    "Login required to view external content",
                ));
            }
            if blocked_post(conn, &state.config, viewer, &anchor)?.is_some() {
                return Ok(Json(json!({"thread": []})));
            }
            let gate = super::post_features::threadgate_view(conn, &anchor)?;
            let hidden = hidden_replies(gate.as_ref());
            let mut posts = Vec::new();
            for uri in hidden {
                if let Some(post) = get_post_by_uri(conn, &uri)?
                    && post.reply_parent_uri.as_deref() == Some(anchor.uri.as_str())
                    && visible_to_viewer(viewer, &post)
                    && blocked_post(conn, &state.config, viewer, &post)?.is_none()
                {
                    posts.push(post);
                }
            }
            posts.sort_by(|a, b| (&a.created_at, &a.uri).cmp(&(&b.created_at, &b.uri)));
            let thread = posts.iter().map(|post| {
            let view = crate::views::try_build_post_view(conn, &state.config, post, viewer)?;
            Ok(json!({
                "$type": "app.bsky.unspecced.getPostThreadOtherV2#threadItem",
                "uri": post.uri, "depth": 1,
                "value": {
                    "$type": "app.bsky.unspecced.defs#threadItemPost", "post": view,
                    "moreParents": false, "moreReplies": view["replyCount"], "opThread": false,
                    "hiddenByThreadgate": true, "mutedByViewer": view["author"]["viewer"]["muted"],
                },
            }))
        }).collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Json(json!({"thread": thread})))
        })
        .await
}

pub async fn get_posts(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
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

pub async fn get_likes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<UriQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(50).min(100) as i64;
    let config = state.config.clone();
    let (resolved_uri, likes): (String, Vec<Value>) = state
        .db
        .read(move |conn| {
            let resolved_uri = resolve_at_uri(conn, &q.uri);
            if get_post_by_uri(conn, &resolved_uri)?
                .is_some_and(|post| !visible_to_viewer(viewer.as_deref(), &post))
            {
                return Ok((resolved_uri, Vec::new()));
            }
            let mut stmt = match conn.prepare(
                "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url, u.banner_url, u.created_at, l.created_at
                 FROM likes l JOIN users u ON u.did = l.user_did
                 WHERE l.post_uri = ?1
                 ORDER BY l.created_at DESC
                 LIMIT ?2",
            ) {
                Ok(s) => s,
                Err(_) => return Ok((resolved_uri, vec![])),
            };
            let list = stmt
                .query_map(params![resolved_uri, limit], |row| {
                    let user = row_to_user(row)?;
                    let liked_at: String = row.get(8)?;
                    Ok((user, liked_at))
                })
                .ok()
                .map(|it| {
                    it.filter_map(Result::ok)
                        .map(|(u, liked_at)| {
                            json!({
                                "actor": build_profile_basic(conn, &config, &u, viewer.as_deref()),
                                "createdAt": liked_at,
                                "indexedAt": liked_at,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Ok((resolved_uri, list))
        })
        .await?;
    Ok(Json(json!({ "uri": resolved_uri, "likes": likes })))
}

pub async fn get_reposted_by(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<UriQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(50).min(100) as i64;
    let config = state.config.clone();
    let (resolved_uri, reposted_by): (String, Vec<Value>) = state
        .db
        .read(move |conn| {
            let resolved_uri = resolve_at_uri(conn, &q.uri);
            if get_post_by_uri(conn, &resolved_uri)?
                .is_some_and(|post| !visible_to_viewer(viewer.as_deref(), &post))
            {
                return Ok((resolved_uri, Vec::new()));
            }
            let mut stmt = match conn.prepare(
                "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url, u.banner_url, u.created_at
                 FROM reposts r JOIN users u ON u.did = r.user_did
                 WHERE r.post_uri = ?1
                 ORDER BY r.created_at DESC
                 LIMIT ?2",
            ) {
                Ok(s) => s,
                Err(_) => return Ok((resolved_uri, vec![])),
            };
            let list = stmt
                .query_map(params![resolved_uri, limit], row_to_user)
                .ok()
                .map(|it| {
                    it.filter_map(Result::ok)
                        .map(|u| json!(build_profile_basic(conn, &config, &u, viewer.as_deref())))
                        .collect()
                })
                .unwrap_or_default();
            Ok((resolved_uri, list))
        })
        .await?;
    Ok(Json(
        json!({ "uri": resolved_uri, "repostedBy": reposted_by }),
    ))
}

#[derive(Deserialize)]
pub struct ActorLikesQuery {
    actor: String,
    limit: Option<usize>,
    cursor: Option<String>,
}

pub async fn get_actor_likes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ActorLikesQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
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
                 WHERE l.user_did = ?1
                   AND (?2 IS NULL OR l.created_at < ?2 OR (?3 IS NOT NULL AND l.created_at = ?2 AND l.post_uri < ?3))
                   AND (?5 IS NOT NULL OR p.source = 'local')
                 ORDER BY l.created_at DESC, l.post_uri DESC
                 LIMIT ?4"
            );
            let mut raw_rows: Vec<(crate::views::PostRow, String)> = conn
                .prepare(&sql)
                .ok()
                .and_then(|mut stmt| {
                    stmt.query_map(
                        params![user.did, cursor_ts, cursor_uri, fetch_limit, viewer.as_deref()],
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
            let next = if raw_rows.len() > limit {
                raw_rows.truncate(limit);
                raw_rows
                    .last()
                    .map(|(p, liked_at)| format!("{liked_at}|{}", p.uri))
            } else {
                None
            };
            let items: Vec<Value> = raw_rows
                .iter()
                .filter_map(|(p, _)| build_feed_view_post(conn, &config, p, viewer.as_deref()))
                .collect();
            Ok((items, next))
        })
        .await?;
    let mut resp = json!({ "feed": feed });
    if let Some(c) = next_cursor {
        resp["cursor"] = json!(c);
    }
    Ok(Json(resp))
}

fn parse_cursor(cursor: Option<&str>) -> (Option<&str>, Option<&str>) {
    match cursor {
        Some(c) if !c.is_empty() => match c.split_once('|') {
            Some((ts, uri)) => (Some(ts), Some(uri)),
            None => (Some(c), None),
        },
        _ => (None, None),
    }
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
