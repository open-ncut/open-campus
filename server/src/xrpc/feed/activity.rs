use super::FeedPageQuery;
use crate::{
    auth::optional_viewer_did,
    config::Config,
    state::AppState,
    views::{
        POST_SELECT_COLS, PostRow, build_profile_basic, get_post_by_uri, get_user_by_actor,
        row_to_post, try_build_post_view,
        visibility::{VISIBLE_AUTHOR, blocked_post, visible_to_viewer},
    },
    xrpc::{
        XrpcError, XrpcResult,
        pagination::{Page, next_cursor, sql_limit, time_key},
    },
};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use rusqlite::{Connection, OptionalExtension, named_params};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Default, Deserialize)]
enum AuthorFilter {
    #[default]
    #[serde(rename = "posts_with_replies")]
    WithReplies,
    #[serde(rename = "posts_and_replies_only")]
    AndRepliesOnly,
    #[serde(rename = "posts_no_replies")]
    NoReplies,
    #[serde(rename = "posts_with_media")]
    WithMedia,
    #[serde(rename = "posts_and_author_threads")]
    AndAuthorThreads,
    #[serde(rename = "posts_with_video")]
    WithVideo,
}

impl AuthorFilter {
    fn post_condition(&self) -> &'static str {
        match self {
            Self::WithReplies | Self::AndRepliesOnly => "1",
            Self::NoReplies => "p.reply_parent_uri IS NULL",
            Self::WithMedia => "p.images_json <> '[]' OR json_extract(r.record_json, '$.embed.$type') = 'app.bsky.embed.video'
                OR json_extract(r.record_json, '$.embed.media.$type') = 'app.bsky.embed.video'",
            Self::WithVideo => "json_extract(r.record_json, '$.embed.$type') = 'app.bsky.embed.video'
                OR json_extract(r.record_json, '$.embed.media.$type') = 'app.bsky.embed.video'",
            Self::AndAuthorThreads => "p.reply_parent_uri IS NULL
                OR EXISTS (SELECT 1 FROM posts root WHERE root.uri = p.reply_root_uri AND root.author_did = p.author_did)",
        }
    }

    fn reposts(&self) -> bool {
        matches!(self, Self::WithReplies | Self::NoReplies)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::xrpc) struct AuthorQuery {
    actor: String,
    limit: Option<usize>,
    cursor: Option<String>,
    #[serde(default)]
    filter: AuthorFilter,
    #[serde(default)]
    include_pins: bool,
}

pub(in crate::xrpc) async fn author_feed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuthorQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            let user = get_user_by_actor(conn, &query.actor)?
                .ok_or_else(|| XrpcError::not_found("Actor not found"))?;
            let feed = ActivityFeed {
                viewer: viewer.as_deref(),
                actor: &user.did,
                mode: ActivityMode::Author(&query.filter),
                include_pin: query.include_pins,
            };
            feed.page(
                conn,
                &state.config,
                FeedPageQuery {
                    limit: query.limit,
                    cursor: query.cursor,
                    since: None,
                },
            )
        })
        .await
}

pub(super) fn following(
    conn: &Connection,
    cfg: &Config,
    viewer: &str,
    query: FeedPageQuery,
) -> XrpcResult<Json<Value>> {
    ActivityFeed {
        viewer: Some(viewer),
        actor: viewer,
        mode: ActivityMode::Following,
        include_pin: false,
    }
    .page(conn, cfg, query)
}

enum ActivityMode<'a> {
    Author(&'a AuthorFilter),
    Following,
}

struct ActivityFeed<'a> {
    viewer: Option<&'a str>,
    actor: &'a str,
    mode: ActivityMode<'a>,
    include_pin: bool,
}

struct Entry {
    post: PostRow,
    uri: String,
    created_at: String,
    reposter: Option<String>,
}

impl Entry {
    fn cursor(&self) -> String {
        time_key(&self.created_at, &self.uri)
    }
}

impl ActivityFeed<'_> {
    fn page(
        &self,
        conn: &Connection,
        cfg: &Config,
        query: FeedPageQuery,
    ) -> XrpcResult<Json<Value>> {
        let limit = Page::checked_limit(query.limit)?;
        let (older_at, older_uri) = super::extras::seek(query.cursor.as_deref())?.unzip();
        let (newer_at, newer_uri) = super::extras::seek(query.since.as_deref())?.unzip();
        let pinned = if self.include_pin {
            self.pinned_post(conn, cfg)?
        } else {
            None
        };
        let pinned_uri = pinned
            .as_ref()
            .and_then(|item| item["post"]["uri"].as_str());
        let (actor_condition, post_condition, reposts) = match self.mode {
            ActivityMode::Author(filter) => ("= :actor", filter.post_condition(), filter.reposts()),
            ActivityMode::Following => (
                "IN (SELECT :actor UNION ALL SELECT followee_did FROM follows WHERE follower_did = :actor)",
                "p.reply_parent_uri IS NULL",
                true,
            ),
        };
        let sql = format!(
            "WITH entries (post_uri, activity_uri, activity_at, reposter) AS (
                 SELECT p.uri, p.uri, p.created_at, NULL
                 FROM posts p LEFT JOIN post_records r ON r.uri = p.uri
                 WHERE p.author_did {actor_condition} AND ({post_condition})
                 UNION ALL
                 SELECT r.post_uri, r.uri, r.created_at, r.user_did
                 FROM reposts r WHERE :reposts AND r.user_did {actor_condition}
                   AND r.user_did NOT IN (
                       SELECT subject_did FROM mutes WHERE user_did = :viewer
                         AND (only_reposts = 1 OR (only_reposts = 0 AND only_quoteposts = 0))
                       UNION ALL SELECT subject_did FROM list_muted_actors WHERE user_did = :viewer
                       UNION ALL SELECT blocked_did FROM blocks WHERE blocker_did = :viewer
                       UNION ALL SELECT blocker_did FROM blocks WHERE blocked_did = :viewer
                       UNION ALL SELECT subject_did FROM list_blocked_actors WHERE user_did = :viewer
                       UNION ALL SELECT user_did FROM list_blocked_actors WHERE subject_did = :viewer
                       UNION ALL SELECT did FROM users WHERE lifecycle_state = 'deactivated'
                   )
             )
             SELECT {POST_SELECT_COLS}, e.activity_uri, e.activity_at, e.reposter
             FROM entries e JOIN posts p ON p.uri = e.post_uri WHERE {VISIBLE_AUTHOR}
               AND (:pinned IS NULL OR e.activity_uri <> :pinned)
               AND (:older_at IS NULL OR (e.activity_at, e.activity_uri) < (:older_at, :older_uri))
               AND (:newer_at IS NULL OR (e.activity_at, e.activity_uri) > (:newer_at, :newer_uri))
             ORDER BY e.activity_at DESC, e.activity_uri DESC LIMIT :limit",
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query_map(named_params! {
            ":viewer": self.viewer, ":actor": self.actor, ":limit": sql_limit(limit + 1), ":reposts": reposts, ":pinned": pinned_uri,
            ":older_at": older_at, ":older_uri": older_uri, ":newer_at": newer_at, ":newer_uri": newer_uri,
        }, |row| Ok(Entry {
            post: row_to_post(row)?,
            uri: row.get("activity_uri")?,
            created_at: row.get("activity_at")?,
            reposter: row.get("reposter")?,
        }))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let cursor = next_cursor(&mut rows, limit, |row| row.cursor()).or(query.since);
        let start = rows.first().map(Entry::cursor);
        let mut feed = Vec::with_capacity(rows.len());
        if query.cursor.is_none() {
            feed.extend(pinned);
        }
        for row in rows {
            let mut item =
                crate::views::try_build_feed_view_post(conn, cfg, &row.post, self.viewer)?;
            if let Some(did) = row.reposter
                && let Some(user) = get_user_by_actor(conn, &did)?
            {
                item["reason"] = json!({
                    "$type": "app.bsky.feed.defs#reasonRepost",
                    "by": build_profile_basic(conn, cfg, &user, self.viewer),
                    "indexedAt": row.created_at,
                    "uri": row.uri,
                });
            }
            feed.push(item);
        }
        let mut response = json!({"feed": feed});
        if let Some(cursor) = cursor {
            response["cursor"] = json!(cursor);
        }
        if let Some(cursor) = start {
            response["startCursor"] = json!(cursor);
        }
        Ok(Json(response))
    }

    fn pinned_post(&self, conn: &Connection, cfg: &Config) -> XrpcResult<Option<Value>> {
        let uri: Option<String> = conn
            .query_row(
                "SELECT json_extract(record_json, '$.pinnedPost.uri') FROM aux_records
             WHERE author_did = ?1 AND collection = 'app.bsky.actor.profile' AND rkey = 'self'",
                [self.actor],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let Some(uri) = uri else {
            return Ok(None);
        };
        let Some(post) = get_post_by_uri(conn, &uri)? else {
            return Ok(None);
        };
        if post.author_did != self.actor
            || !visible_to_viewer(self.viewer, &post)
            || blocked_post(conn, cfg, self.viewer, &post)?.is_some()
        {
            return Ok(None);
        }
        Ok(Some(json!({
            "post": try_build_post_view(conn, cfg, &post, self.viewer)?,
            "reason": {"$type": "app.bsky.feed.defs#reasonPin"},
        })))
    }
}
