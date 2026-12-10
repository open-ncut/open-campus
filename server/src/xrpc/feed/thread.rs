use crate::auth::optional_viewer_did;
use crate::state::AppState;
use crate::views::visibility::{BlockedPost, blocked_post, visible_to_viewer};
use crate::views::{POST_SELECT_COLS, get_post_by_uri, resolve_at_uri, row_to_post};
use crate::xrpc::pagination::{sql_limit, sql_usize};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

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
            if let Some(gate) = crate::xrpc::post_features::threadgate_view(conn, &root)? {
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
                        threadgate = crate::xrpc::post_features::threadgate_view(conn, &anchor)?;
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
            let gate = crate::xrpc::post_features::threadgate_view(conn, &anchor)?;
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
