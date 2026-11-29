use crate::auth::optional_viewer_did;
use crate::state::AppState;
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
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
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
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(30).min(100);
    let fetch_limit = (limit + 1) as i64;
    let cursor = q.cursor.as_deref();
    let (cursor_ts, cursor_uri) = parse_cursor(cursor);

    let (feed, next_cursor) = state.db.with_conn(|conn| {
        let raw_posts = if let Some(ref v_did) = viewer {
            let sql = format!(
                "SELECT {POST_SELECT_COLS} FROM posts p
                 WHERE p.reply_parent_uri IS NULL
                   AND (p.author_did = ?1 OR p.author_did IN (SELECT followee_did FROM follows WHERE follower_did = ?1))
                   AND (?2 IS NULL OR p.created_at < ?2 OR (?3 IS NOT NULL AND p.created_at = ?2 AND p.uri < ?3))
                 ORDER BY p.created_at DESC, p.uri DESC
                 LIMIT ?4"
            );
            conn.prepare(&sql)
                .ok()
                .and_then(|mut stmt| {
                    stmt.query_map(
                        params![v_did, cursor_ts, cursor_uri, fetch_limit],
                        row_to_post,
                    )
                    .ok()
                    .map(|it| it.filter_map(Result::ok).collect::<Vec<_>>())
                })
                .unwrap_or_default()
        } else {
            query_root_posts(
                conn,
                &FeedFilter::DefaultAll {
                    dlxy_school_id: state.config.dlxy_school_id as i64,
                    xym_school_id: state.config.xym_school_id as i64,
                },
                cursor,
                fetch_limit,
            )
        };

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
    Json(resp)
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
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(30).min(100);
    let fetch_limit = (limit + 1) as i64;
    let cursor = q.cursor.as_deref();
    let rkey = q.feed.rsplit('/').next().unwrap_or("");

    let (feed, next_cursor) = state.db.with_conn(|conn| {
        let filter = resolve_feed_filter(conn, &state.config, rkey);
        let raw_posts = match filter {
            Some(f) => query_root_posts(conn, &f, cursor, fetch_limit),
            None => vec![],
        };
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
    Json(resp)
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

    let thread = state.db.with_conn(|conn| {
        let root_post = get_post_by_uri(conn, &q.uri).ok()??;
        let mut visited: HashSet<String> = HashSet::new();
        visited.insert(root_post.uri.clone());
        let mut node = build_thread_node(
            conn,
            &state.config,
            &root_post,
            viewer.as_deref(),
            max_depth,
            &mut visited,
        )?;

        // Walk full parent chain upward (up to MAX_PARENTS) with cycle guard
        const MAX_PARENTS: usize = 20;
        let mut ancestors: Vec<Value> = Vec::new();
        let mut current_parent_uri = root_post.reply_parent_uri.clone();

        while let Some(parent_uri) = current_parent_uri {
            if ancestors.len() >= MAX_PARENTS || !visited.insert(parent_uri.clone()) {
                break;
            }
            let Some(parent_post) = get_post_by_uri(conn, &parent_uri).ok().flatten() else {
                break;
            };
            let next_parent = parent_post.reply_parent_uri.clone();
            if let Some(parent_view) =
                build_post_view(conn, &state.config, &parent_post, viewer.as_deref())
            {
                ancestors.push(json!({
                    "$type": "app.bsky.feed.defs#threadViewPost",
                    "post": parent_view,
                    "replies": []
                }));
            }
            current_parent_uri = next_parent;
        }

        if let Some(mut parent_chain) = ancestors.pop() {
            while let Some(mut closer_parent) = ancestors.pop() {
                closer_parent["parent"] = parent_chain;
                parent_chain = closer_parent;
            }
            node["parent"] = parent_chain;
        }

        Some(node)
    });

    match thread {
        Some(t) => Ok(Json(json!({ "thread": t }))),
        None => Err(XrpcError::not_found("Post not found")),
    }
}

fn build_thread_node(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    post: &crate::views::PostRow,
    viewer: Option<&str>,
    depth: usize,
    visited: &mut HashSet<String>,
) -> Option<Value> {
    let post_view = build_post_view(conn, cfg, post, viewer)?;
    let replies: Vec<Value> = if depth > 0 {
        let sql = format!(
            "SELECT {POST_SELECT_COLS} FROM posts p
             WHERE p.reply_parent_uri = ?1
             ORDER BY p.created_at ASC
             LIMIT 100"
        );
        let mut stmt = conn.prepare(&sql).ok()?;
        let child_posts: Vec<_> = stmt
            .query_map(params![post.uri], row_to_post)
            .ok()?
            .filter_map(Result::ok)
            .collect();
        child_posts
            .iter()
            .filter_map(|c| {
                if visited.insert(c.uri.clone()) {
                    build_thread_node(conn, cfg, c, viewer, depth - 1, visited)
                } else {
                    None
                }
            })
            .collect()
    } else {
        vec![]
    };

    Some(json!({
        "$type": "app.bsky.feed.defs#threadViewPost",
        "post": post_view,
        "replies": replies
    }))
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
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let include_above = q.above.unwrap_or(true);
    let below = q.below.unwrap_or(6).min(20);
    let branching_factor = q.branching_factor.unwrap_or(10).min(100);
    let sort = q.sort.as_deref().unwrap_or("oldest");

    let items: Vec<Value> = state.db.with_conn(|conn| {
        let Some(anchor_post) = get_post_by_uri(conn, &q.anchor).ok().flatten() else {
            let resolved_uri = resolve_at_uri(conn, &q.anchor);
            return vec![json!({
                "$type": "app.bsky.unspecced.getPostThreadV2#threadItem",
                "uri": resolved_uri,
                "depth": 0,
                "value": {
                    "$type": "app.bsky.unspecced.defs#threadItemNotFound"
                }
            })];
        };

        let mut thread_items: Vec<Value> = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        visited.insert(anchor_post.uri.clone());

        // 1. Walk parent chain upward if requested
        if include_above {
            const MAX_PARENTS: usize = 20;
            let mut parents: Vec<Value> = Vec::new();
            let mut current_parent_uri = anchor_post.reply_parent_uri.clone();
            let mut depth: i64 = -1;

            while let Some(parent_uri) = current_parent_uri {
                if parents.len() >= MAX_PARENTS || !visited.insert(parent_uri.clone()) {
                    break;
                }
                match get_post_by_uri(conn, &parent_uri).ok().flatten() {
                    Some(parent_post) => {
                        let has_more_parents = parents.len() + 1 >= MAX_PARENTS
                            && parent_post.reply_parent_uri.is_some();
                        let next_parent = parent_post.reply_parent_uri.clone();
                        if let Some(post_view) =
                            build_post_view(conn, &state.config, &parent_post, viewer.as_deref())
                        {
                            parents.push(json!({
                                "$type": "app.bsky.unspecced.getPostThreadV2#threadItem",
                                "uri": parent_post.uri,
                                "depth": depth,
                                "value": {
                                    "$type": "app.bsky.unspecced.defs#threadItemPost",
                                    "post": post_view,
                                    "moreParents": has_more_parents,
                                    "moreReplies": 0,
                                    "opThread": false,
                                    "hiddenByThreadgate": false,
                                    "mutedByViewer": false
                                }
                            }));
                        }
                        current_parent_uri = next_parent;
                        depth -= 1;
                    }
                    None => {
                        parents.push(json!({
                            "$type": "app.bsky.unspecced.getPostThreadV2#threadItem",
                            "uri": parent_uri,
                            "depth": depth,
                            "value": {
                                "$type": "app.bsky.unspecced.defs#threadItemNotFound"
                            }
                        }));
                        break;
                    }
                }
            }

            parents.reverse();
            thread_items.extend(parents);
        }

        // 2. Anchor and recursive replies in DFS pre-order
        append_thread_v2_subtree(
            conn,
            &state.config,
            &anchor_post,
            viewer.as_deref(),
            0,
            below,
            branching_factor,
            sort,
            !include_above && anchor_post.reply_parent_uri.is_some(),
            &mut visited,
            &mut thread_items,
        );

        thread_items
    });

    Json(json!({
        "thread": items,
        "hasOtherReplies": false
    }))
}

#[allow(clippy::too_many_arguments)]
fn append_thread_v2_subtree(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    post: &crate::views::PostRow,
    viewer: Option<&str>,
    depth: usize,
    max_below: usize,
    branching_factor: usize,
    sort: &str,
    more_parents: bool,
    visited: &mut HashSet<String>,
    out: &mut Vec<Value>,
) {
    let Some(post_view) = build_post_view(conn, cfg, post, viewer) else {
        return;
    };

    let total_replies: usize = conn
        .query_row(
            "SELECT COUNT(*) FROM posts WHERE reply_parent_uri = ?1",
            params![post.uri],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as usize;

    // In ATProto getPostThreadV2, `branchingFactor` limits sub-branches (depth >= 1),
    // not direct top-level replies to the anchor post (depth == 0).
    let child_limit: usize = if depth == 0 { 500 } else { branching_factor };
    let child_posts: Vec<crate::views::PostRow> = if depth < max_below && child_limit > 0 {
        let order_clause = match sort {
            "newest" => "p.created_at DESC",
            "top" => {
                "(p.external_like_count + (SELECT COUNT(*) FROM likes l WHERE l.post_uri = p.uri)) DESC, p.created_at ASC"
            }
            _ => "p.created_at ASC",
        };
        let sql = format!(
            "SELECT {POST_SELECT_COLS} FROM posts p
             WHERE p.reply_parent_uri = ?1
             ORDER BY {order_clause}
             LIMIT ?2"
        );
        conn.prepare(&sql)
            .ok()
            .and_then(|mut stmt| {
                stmt.query_map(params![post.uri, child_limit as i64], row_to_post)
                    .ok()
                    .map(|it| it.filter_map(Result::ok).collect())
            })
            .unwrap_or_default()
    } else {
        vec![]
    };

    let more_replies = total_replies.saturating_sub(child_posts.len());

    out.push(json!({
        "$type": "app.bsky.unspecced.getPostThreadV2#threadItem",
        "uri": post.uri,
        "depth": depth,
        "value": {
            "$type": "app.bsky.unspecced.defs#threadItemPost",
            "post": post_view,
            "moreParents": more_parents,
            "moreReplies": more_replies,
            "opThread": false,
            "hiddenByThreadgate": false,
            "mutedByViewer": false
        }
    }));

    for child in &child_posts {
        if visited.insert(child.uri.clone()) {
            append_thread_v2_subtree(
                conn,
                cfg,
                child,
                viewer,
                depth + 1,
                max_below,
                branching_factor,
                sort,
                false,
                visited,
                out,
            );
        }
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

#[derive(Debug, Deserialize)]
pub struct SearchPostsQuery {
    pub q: String,
    pub limit: Option<usize>,
}

pub async fn search_posts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SearchPostsQuery>,
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let trimmed = q.q.trim();
    if trimmed.is_empty() {
        return Json(json!({ "posts": [] }));
    }
    let escaped = trimmed
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{escaped}%");
    let limit = q.limit.unwrap_or(25).min(50) as i64;
    let posts: Vec<Value> = state.db.with_conn(|conn| {
        let sql = format!(
            "SELECT {POST_SELECT_COLS} FROM posts p
             WHERE p.text LIKE ?1 ESCAPE '\\'
             ORDER BY p.created_at DESC
             LIMIT ?2"
        );
        let mut stmt = match conn.prepare(&sql) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map(params![pattern, limit], row_to_post)
            .ok()
            .map(|it| {
                it.filter_map(Result::ok)
                    .filter_map(|p| build_post_view(conn, &state.config, &p, viewer.as_deref()))
                    .collect()
            })
            .unwrap_or_default()
    });
    Json(json!({ "posts": posts }))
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
    if posts.len() > limit {
        posts.truncate(limit);
        let next = posts.last().map(|p| format!("{}|{}", p.created_at, p.uri));
        (posts, next)
    } else {
        (posts, None)
    }
}

enum FeedFilter {
    DefaultAll {
        dlxy_school_id: i64,
        xym_school_id: i64,
    },
    Local,
    SourceSchool {
        source: String,
        school_id: i64,
        source_key: Option<String>,
        include_legacy_null: bool,
    },
}

fn resolve_feed_filter(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    rkey: &str,
) -> Option<FeedFilter> {
    match rkey {
        "all" => Some(FeedFilter::DefaultAll {
            dlxy_school_id: cfg.dlxy_school_id as i64,
            xym_school_id: cfg.xym_school_id as i64,
        }),
        "local" => Some(FeedFilter::Local),
        "campus-wall" => Some(FeedFilter::SourceSchool {
            source: "dlxy".to_string(),
            school_id: cfg.dlxy_school_id as i64,
            source_key: None,
            include_legacy_null: true,
        }),
        "xym" => Some(FeedFilter::SourceSchool {
            source: "xym".to_string(),
            school_id: cfg.xym_school_id as i64,
            source_key: None,
            include_legacy_null: true,
        }),
        other if !other.is_empty() => conn
            .query_row(
                "SELECT source_key, driver, school_id
                 FROM sync_sources
                 WHERE feed_rkey = ?1 AND enabled = 1",
                params![other],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten()
            .map(|(source_key, driver, school_id)| FeedFilter::SourceSchool {
                source: driver,
                school_id,
                source_key: Some(source_key),
                include_legacy_null: false,
            }),
        _ => None,
    }
}

fn query_root_posts(
    conn: &rusqlite::Connection,
    filter: &FeedFilter,
    cursor: Option<&str>,
    fetch_limit: i64,
) -> Vec<crate::views::PostRow> {
    let (cursor_ts, cursor_uri) = parse_cursor(cursor);
    match filter {
        FeedFilter::Local => {
            let sql = format!(
                "SELECT {POST_SELECT_COLS} FROM posts p
                 WHERE p.reply_parent_uri IS NULL
                   AND p.source = 'local'
                   AND (?1 IS NULL OR p.created_at < ?1 OR (?2 IS NOT NULL AND p.created_at = ?1 AND p.uri < ?2))
                 ORDER BY p.created_at DESC, p.uri DESC
                 LIMIT ?3"
            );
            conn.prepare(&sql)
                .ok()
                .and_then(|mut stmt| {
                    stmt.query_map(params![cursor_ts, cursor_uri, fetch_limit], row_to_post)
                        .ok()
                        .map(|it| it.filter_map(Result::ok).collect())
                })
                .unwrap_or_default()
        }
        FeedFilter::DefaultAll {
            dlxy_school_id,
            xym_school_id,
        } => {
            let sql = format!(
                "SELECT {POST_SELECT_COLS} FROM posts p
                 LEFT JOIN sync_sources s ON s.source_key = p.source_key
                 WHERE p.reply_parent_uri IS NULL
                   AND (
                        p.source = 'local'
                        OR (s.source_key IS NOT NULL AND s.enabled = 1 AND s.pinned = 1)
                        OR (s.source_key IS NULL AND p.source = 'dlxy' AND (p.school_id = ?1 OR p.school_id IS NULL))
                        OR (s.source_key IS NULL AND p.source = 'xym' AND (p.school_id = ?2 OR p.school_id IS NULL))
                   )
                   AND (?3 IS NULL OR p.created_at < ?3 OR (?4 IS NOT NULL AND p.created_at = ?3 AND p.uri < ?4))
                 ORDER BY p.created_at DESC, p.uri DESC
                 LIMIT ?5"
            );
            conn.prepare(&sql)
                .ok()
                .and_then(|mut stmt| {
                    stmt.query_map(
                        params![
                            dlxy_school_id,
                            xym_school_id,
                            cursor_ts,
                            cursor_uri,
                            fetch_limit
                        ],
                        row_to_post,
                    )
                    .ok()
                    .map(|it| it.filter_map(Result::ok).collect())
                })
                .unwrap_or_default()
        }
        FeedFilter::SourceSchool {
            source,
            school_id,
            source_key,
            include_legacy_null,
        } => {
            let sql = format!(
                "SELECT {POST_SELECT_COLS} FROM posts p
                 WHERE p.reply_parent_uri IS NULL
                   AND (
                        (?1 IS NOT NULL AND p.source_key = ?1)
                        OR (p.source = ?2 AND (p.school_id = ?3 OR (?4 = 1 AND p.school_id IS NULL)))
                   )
                   AND (?5 IS NULL OR p.created_at < ?5 OR (?6 IS NOT NULL AND p.created_at = ?5 AND p.uri < ?6))
                 ORDER BY p.created_at DESC, p.uri DESC
                 LIMIT ?7"
            );
            conn.prepare(&sql)
                .ok()
                .and_then(|mut stmt| {
                    stmt.query_map(
                        params![
                            source_key.as_deref(),
                            source,
                            school_id,
                            i64::from(*include_legacy_null),
                            cursor_ts,
                            cursor_uri,
                            fetch_limit
                        ],
                        row_to_post,
                    )
                    .ok()
                    .map(|it| it.filter_map(Result::ok).collect())
                })
                .unwrap_or_default()
        }
    }
}
