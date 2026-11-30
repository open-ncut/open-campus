pub(super) mod selection;

use super::pagination::{next_cursor, time_key};
use crate::auth::optional_viewer_did;
use crate::state::AppState;
use crate::views::visibility::{BlockedPost, blocked_post};
use crate::views::{
    POST_SELECT_COLS, build_feed_generators_for_db, build_feed_view_post, build_post_view,
    build_profile_basic, get_post_by_uri, get_user_by_actor, resolve_at_uri, row_to_post,
    row_to_user,
};
use crate::xrpc::actor::parse_multi_param;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, RawQuery, State},
    http::HeaderMap,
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
}

pub async fn get_timeline(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FeedPageQuery>,
) -> XrpcResult<Json<FeedResponse>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let filter = if viewer.is_some() {
        FeedFilter::Following
    } else {
        FeedFilter::default_all(&state.config)
    };
    state
        .db
        .read(move |conn| feed_response(conn, &state.config, filter, viewer.as_deref(), q))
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
) -> XrpcResult<Json<FeedResponse>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            let rkey = q.feed.rsplit('/').next().unwrap_or_default();
            let Some(filter) = resolve_feed_filter(conn, &state.config, rkey)? else {
                return Ok(Json(FeedResponse::default()));
            };
            feed_response(
                conn,
                &state.config,
                filter,
                viewer.as_deref(),
                FeedPageQuery {
                    limit: q.limit,
                    cursor: q.cursor,
                },
            )
        })
        .await
}

#[derive(Default, Serialize)]
pub struct FeedResponse {
    feed: Vec<RootFeedItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
}

#[derive(Serialize)]
struct RootFeedItem {
    post: Value,
}

fn feed_response(
    conn: &Connection,
    cfg: &crate::config::Config,
    filter: FeedFilter,
    viewer: Option<&str>,
    query: FeedPageQuery,
) -> XrpcResult<Json<FeedResponse>> {
    let limit = query.limit.unwrap_or(30).min(100);
    let (posts, cursor) = filter.page(conn, viewer, query.cursor.as_deref(), limit)?;
    let feed = posts
        .iter()
        .map(|post| {
            Ok(RootFeedItem {
                post: crate::views::try_build_post_view(conn, cfg, post, viewer)?,
            })
        })
        .collect::<rusqlite::Result<_>>()?;
    Ok(Json(FeedResponse { feed, cursor }))
}

#[derive(Debug, Deserialize)]
pub struct FeedUriQuery {
    pub feed: String,
}

pub async fn get_feed_generator(
    State(state): State<AppState>,
    Query(q): Query<FeedUriQuery>,
) -> XrpcResult<Json<Value>> {
    let gens = state
        .db
        .with_conn(|conn| build_feed_generators_for_db(conn, &state.config));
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
    RawQuery(raw): RawQuery,
) -> Json<Value> {
    let requested = parse_multi_param(raw.as_deref(), "feeds");
    let all = state
        .db
        .with_conn(|conn| build_feed_generators_for_db(conn, &state.config));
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
    Json(json!({ "feeds": feeds }))
}

#[derive(Debug, Deserialize)]
pub struct SuggestedFeedsQuery {
    pub query: Option<String>,
    pub limit: Option<usize>,
}

pub async fn get_suggested_feeds(
    State(state): State<AppState>,
    Query(q): Query<SuggestedFeedsQuery>,
) -> Json<Value> {
    let all = state
        .db
        .with_conn(|conn| build_feed_generators_for_db(conn, &state.config));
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
    Json(json!({ "feeds": feeds }))
}

pub async fn get_actor_feeds(State(state): State<AppState>) -> Json<Value> {
    let feeds = state
        .db
        .with_conn(|conn| build_feed_generators_for_db(conn, &state.config));
    Json(json!({ "feeds": feeds }))
}

#[derive(Debug, Deserialize)]
pub struct AuthorFeedQuery {
    pub actor: String,
    pub filter: Option<String>,
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

pub async fn get_author_feed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AuthorFeedQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(30).min(100);
    let fetch_limit = (limit + 1) as i64;
    let (cursor_ts, cursor_uri) = parse_cursor(q.cursor.as_deref());
    let include_replies = q.filter.as_deref() == Some("posts_with_replies");

    let (feed, next_cursor) = state.db.with_conn(|conn| {
        let Some(user) = get_user_by_actor(conn, &q.actor).ok().flatten() else {
            return (vec![], None);
        };
        let reply_clause = if include_replies {
            ""
        } else {
            "AND p.reply_parent_uri IS NULL"
        };
        let sql = format!(
            "SELECT {POST_SELECT_COLS} FROM posts p
             WHERE p.author_did = ?1 {reply_clause}
               AND (?2 IS NULL OR p.created_at < ?2 OR (?3 IS NOT NULL AND p.created_at = ?2 AND p.uri < ?3))
             ORDER BY p.created_at DESC, p.uri DESC
             LIMIT ?4"
        );
        let raw_posts: Vec<_> = conn
            .prepare(&sql)
            .ok()
            .and_then(|mut stmt| {
                stmt.query_map(
                    params![user.did, cursor_ts, cursor_uri, fetch_limit],
                    row_to_post,
                )
                .ok()
                .map(|it| it.filter_map(Result::ok).collect())
            })
            .unwrap_or_default();
        let (posts, next) = paginate_posts(raw_posts, limit);
        let items: Vec<Value> = posts
            .iter()
            .filter_map(|p| build_feed_view_post(conn, &state.config, p, viewer.as_deref()))
            .collect();
        (items, next)
    });

    let mut resp = json!({ "feed": feed });
    if let Some(c) = next_cursor {
        resp["cursor"] = json!(c);
    }
    Ok(Json(resp))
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

    state.db.with_conn(|conn| {
        let root =
            get_post_by_uri(conn, &q.uri)?.ok_or_else(|| XrpcError::not_found("Post not found"))?;
        let mut visited = HashSet::from([root.uri.clone()]);
        let node = build_thread_node(
            conn,
            &state.config,
            &root,
            viewer.as_deref(),
            max_depth,
            20,
            &mut visited,
        )?;
        Ok(Json(json!({ "thread": node })))
    })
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
    if let Some(blocked) = blocked_post(conn, viewer, post)? {
        return Ok(json!(blocked));
    }
    let post_view = crate::views::try_build_post_view(conn, cfg, post, viewer)?;
    let mut replies = Vec::new();
    if reply_depth > 0 {
        let sql = format!(
            "SELECT {POST_SELECT_COLS} FROM posts p WHERE p.reply_parent_uri = ?1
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
    state.db.with_conn(|conn| {
        let mut thread = ThreadV2 {
            conn,
            cfg: &state.config,
            viewer: viewer.as_deref(),
            query: &q,
            visited: HashSet::new(),
            items: Vec::new(),
        };
        match get_post_by_uri(conn, &q.anchor)? {
            Some(anchor) => {
                let above = q.above.unwrap_or(true);
                thread.visited.insert(anchor.uri.clone());
                let blocked = blocked_post(conn, thread.viewer, &anchor)?;
                if let Some(blocked) = blocked {
                    thread.push_blocked(0, blocked);
                } else {
                    if above {
                        thread.parents(anchor.reply_parent_uri.clone())?;
                    }
                    thread.subtree(&anchor, 0, !above && anchor.reply_parent_uri.is_some())?;
                }
            }
            None => thread.push_missing(&resolve_at_uri(conn, &q.anchor), 0),
        }
        Ok(Json(
            json!({"thread": thread.items, "hasOtherReplies": false}),
        ))
    })
}

struct ThreadV2<'a> {
    conn: &'a rusqlite::Connection,
    cfg: &'a crate::config::Config,
    viewer: Option<&'a str>,
    query: &'a ThreadV2Query,
    visited: HashSet<String>,
    items: Vec<Value>,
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
                "hiddenByThreadgate": false, "mutedByViewer": view["author"]["viewer"]["muted"]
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
            if let Some(blocked) = blocked_post(self.conn, self.viewer, &post)? {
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
        self.conn.prepare(&format!("SELECT {POST_SELECT_COLS} FROM posts p WHERE p.reply_parent_uri = ?1 ORDER BY {order} LIMIT ?2"))?
            .query_map(params![uri, limit], row_to_post)?.collect()
    }

    fn subtree(
        &mut self,
        post: &crate::views::PostRow,
        depth: usize,
        more_parents: bool,
    ) -> rusqlite::Result<()> {
        if depth > 0
            && let Some(blocked) = blocked_post(self.conn, self.viewer, post)?
        {
            self.push_blocked(depth as i64, blocked);
            return Ok(());
        }
        let count: usize = self.conn.query_row(
            "SELECT COUNT(*) FROM posts WHERE reply_parent_uri = ?1",
            [&post.uri],
            |r| r.get(0),
        )?;
        let children = self.children(&post.uri, depth)?;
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
    #[allow(dead_code)]
    pub anchor: String,
}

pub async fn get_post_thread_other_v2(Query(_q): Query<ThreadOtherV2Query>) -> Json<Value> {
    Json(json!({ "thread": [] }))
}

pub async fn get_posts(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let uris = parse_multi_param(raw.as_deref(), "uris");
    let posts: Vec<Value> = state.db.with_conn(|conn| {
        uris.iter()
            .filter_map(|u| {
                let p = get_post_by_uri(conn, u).ok()??;
                build_post_view(conn, &state.config, &p, viewer.as_deref())
            })
            .collect()
    });
    Json(json!({ "posts": posts }))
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
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(50).min(100) as i64;
    let (resolved_uri, likes): (String, Vec<Value>) = state.db.with_conn(|conn| {
        let resolved_uri = resolve_at_uri(conn, &q.uri);
        let mut stmt = match conn.prepare(
            "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url, u.banner_url, u.created_at, l.created_at
             FROM likes l JOIN users u ON u.did = l.user_did
             WHERE l.post_uri = ?1
             ORDER BY l.created_at DESC
             LIMIT ?2",
        ) {
            Ok(s) => s,
            Err(_) => return (resolved_uri, vec![]),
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
                            "actor": build_profile_basic(conn, &state.config, &u, viewer.as_deref()),
                            "createdAt": liked_at,
                            "indexedAt": liked_at,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        (resolved_uri, list)
    });
    Json(json!({ "uri": resolved_uri, "likes": likes }))
}

pub async fn get_reposted_by(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<UriQuery>,
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(50).min(100) as i64;
    let (resolved_uri, reposted_by): (String, Vec<Value>) = state.db.with_conn(|conn| {
        let resolved_uri = resolve_at_uri(conn, &q.uri);
        let mut stmt = match conn.prepare(
            "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url, u.banner_url, u.created_at
             FROM reposts r JOIN users u ON u.did = r.user_did
             WHERE r.post_uri = ?1
             ORDER BY r.created_at DESC
             LIMIT ?2",
        ) {
            Ok(s) => s,
            Err(_) => return (resolved_uri, vec![]),
        };
        let list = stmt
            .query_map(params![resolved_uri, limit], row_to_user)
            .ok()
            .map(|it| {
                it.filter_map(Result::ok)
                    .map(|u| build_profile_basic(conn, &state.config, &u, viewer.as_deref()))
                    .collect()
            })
            .unwrap_or_default();
        (resolved_uri, list)
    });
    Json(json!({ "uri": resolved_uri, "repostedBy": reposted_by }))
}

pub async fn get_actor_likes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AuthorFeedQuery>,
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(30).min(100);
    let fetch_limit = (limit + 1) as i64;
    let (cursor_ts, cursor_uri) = parse_cursor(q.cursor.as_deref());
    let (feed, next_cursor) = state.db.with_conn(|conn| {
        let Some(user) = get_user_by_actor(conn, &q.actor).ok().flatten() else {
            return (vec![], None);
        };
        let sql = format!(
            "SELECT {POST_SELECT_COLS}, l.created_at FROM likes l
             JOIN posts p ON p.uri = l.post_uri
             WHERE l.user_did = ?1
               AND (?2 IS NULL OR l.created_at < ?2 OR (?3 IS NOT NULL AND l.created_at = ?2 AND l.post_uri < ?3))
             ORDER BY l.created_at DESC, l.post_uri DESC
             LIMIT ?4"
        );
        let mut raw_rows: Vec<(crate::views::PostRow, String)> = conn
            .prepare(&sql)
            .ok()
            .and_then(|mut stmt| {
                stmt.query_map(
                    params![user.did, cursor_ts, cursor_uri, fetch_limit],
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
            .filter_map(|(p, _)| build_feed_view_post(conn, &state.config, p, viewer.as_deref()))
            .collect();
        (items, next)
    });
    let mut resp = json!({ "feed": feed });
    if let Some(c) = next_cursor {
        resp["cursor"] = json!(c);
    }
    Json(resp)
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
