use super::{FeedFilter, GetFeedQuery, RootFeedItem, resolve_feed_filter};
use crate::{
    auth::optional_viewer_did,
    state::AppState,
    views::{
        POST_SELECT_COLS, build_feed_generators_for_db, get_post_by_uri, row_to_post,
        try_build_post_view, try_resolve_at_uri,
        visibility::{VISIBLE_AUTHOR, visible_to_viewer},
    },
    xrpc::{
        XrpcError, XrpcResult,
        pagination::{Page, next_cursor, parse_time_key, sql_limit, time_key},
        record_uri,
    },
};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use rusqlite::named_params;
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) fn seek(raw: Option<&str>) -> XrpcResult<Option<(&str, &str)>> {
    raw.map(|raw| parse_time_key(raw).ok_or_else(|| XrpcError::bad_request("Invalid feed cursor")))
        .transpose()
}

#[derive(Deserialize)]
pub(in crate::xrpc) struct ListFeedQuery {
    list: String,
    cursor: Option<String>,
    since: Option<String>,
    limit: Option<usize>,
}

pub(in crate::xrpc) async fn list_feed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListFeedQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = Page::checked_limit(query.limit)?;
    if record_uri::collection(&query.list)? != "app.bsky.graph.list" {
        return Err(XrpcError::bad_request("Expected a list URI"));
    }
    state
        .db
        .read(move |conn| {
            let (before_at, before_uri) = seek(query.cursor.as_deref())?.unzip();
            let (after_at, after_uri) = seek(query.since.as_deref())?.unzip();
            let list = crate::xrpc::graph::require_list(
                conn,
                &query.list,
                Some(crate::xrpc::graph::ListPurpose::Curation),
            )?;
            let uri = list.uri;
            let mut stmt = conn.prepare(&format!(
                "SELECT {POST_SELECT_COLS} FROM posts p
             WHERE p.reply_parent_uri IS NULL AND {VISIBLE_AUTHOR}
               AND p.author_did IN (SELECT subject_did FROM list_items WHERE list_uri = :list)
               AND (:before_at IS NULL OR (p.created_at, p.uri) < (:before_at, :before_uri))
               AND (:after_at IS NULL OR (p.created_at, p.uri) > (:after_at, :after_uri))
             ORDER BY p.created_at DESC, p.uri DESC LIMIT :limit",
            ))?;
            let mut posts = stmt
                .query_map(
                    named_params! {
                        ":viewer": viewer, ":list": uri, ":limit": sql_limit(limit + 1),
                        ":before_at": before_at, ":before_uri": before_uri,
                        ":after_at": after_at, ":after_uri": after_uri,
                    },
                    row_to_post,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let key = |p: &crate::views::PostRow| time_key(&p.created_at, &p.uri);
            let cursor = next_cursor(&mut posts, limit, key).or(query.since);
            let start = posts.first().map(key);
            let feed = posts
                .iter()
                .map(|p| {
                    Ok(RootFeedItem {
                        post: try_build_post_view(conn, &state.config, p, viewer.as_deref())?,
                    })
                })
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut response = json!({"feed": feed});
            if let Some(cursor) = cursor {
                response["cursor"] = json!(cursor);
            }
            if let Some(start) = start {
                response["startCursor"] = json!(start);
            }
            Ok(Json(response))
        })
        .await
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum QuoteSort {
    #[default]
    Latest,
    Top,
}

#[derive(Deserialize)]
pub(in crate::xrpc) struct QuotesQuery {
    uri: String,
    cid: Option<String>,
    cursor: Option<String>,
    limit: Option<usize>,
    #[serde(default)]
    sort: QuoteSort,
}

pub(in crate::xrpc) async fn quotes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<QuotesQuery>,
) -> XrpcResult<Json<Value>> {
    record_uri::collection(&query.uri)?;
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = Page::checked_limit(query.limit)?;
    state.db.read(move |conn| {
        let uri = try_resolve_at_uri(conn, &query.uri)?;
        if get_post_by_uri(conn, &uri)?
            .is_some_and(|post| !visible_to_viewer(viewer.as_deref(), &post))
        {
            return Err(XrpcError::unauthorized(
                "Login required to view external content",
            ));
        }
        let rank = match query.sort {
            QuoteSort::Latest => "0",
            QuoteSort::Top => "(SELECT count(*) FROM likes WHERE post_uri = p.uri) + p.external_like_count",
        };
        let (rank_after, key) = query.cursor.as_deref().map(|raw| {
            let bad_cursor = || XrpcError::bad_request("Invalid quotes cursor");
            let (rank, key) = raw.split_once('|').ok_or_else(bad_cursor)?;
            let rank = rank.parse::<i64>().map_err(|_| bad_cursor())?;
            Ok::<_, XrpcError>((rank, key))
        }).transpose()?.unzip();
        let (at, after) = seek(key)?.unzip();
        let mut stmt = conn.prepare(&format!(
            "WITH quotes AS (
                SELECT {POST_SELECT_COLS}, {rank} AS rank FROM post_records r JOIN posts p ON p.uri = r.uri
                WHERE r.quote_uri = :uri AND (:cid IS NULL OR r.quote_cid = :cid) AND {VISIBLE_AUTHOR}
             )
             SELECT * FROM quotes WHERE :at IS NULL OR (rank, created_at, uri) < (:rank, :at, :after)
             ORDER BY rank DESC, created_at DESC, uri DESC LIMIT :limit"
        ))?;
        let mut rows = stmt.query_map(named_params! {
            ":viewer": viewer, ":uri": uri, ":cid": query.cid, ":limit": sql_limit(limit + 1),
            ":rank": rank_after, ":at": at, ":after": after,
        }, |r| Ok((row_to_post(r)?, r.get::<_, i64>("rank")?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let cursor = next_cursor(&mut rows, limit, |(p, rank)| format!("{rank}|{}", time_key(&p.created_at, &p.uri)));
        let posts = rows.iter().map(|(p, _)| try_build_post_view(conn, &state.config, p, viewer.as_deref()))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut response = json!({"uri": uri, "posts": posts});
        if let Some(cid) = query.cid {
            response["cid"] = json!(cid);
        }
        if let Some(cursor) = cursor {
            response["cursor"] = json!(cursor);
        }
        Ok(Json(response))
    }).await
}

pub(in crate::xrpc) async fn describe(State(state): State<AppState>) -> XrpcResult<Json<Value>> {
    state
        .db
        .read(move |conn| {
            let feeds: Vec<_> = build_feed_generators_for_db(conn, &state.config)
                .into_iter()
                .map(|feed| json!({"uri": feed.uri}))
                .collect();
            Ok(Json(
                json!({"did": state.config.service_did, "feeds": feeds}),
            ))
        })
        .await
}

pub(in crate::xrpc) async fn skeleton(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<GetFeedQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = Page::checked_limit(query.limit)?;
    let rkey = local_feed_key(&state, &query.feed)?;
    state
        .db
        .read(move |conn| {
            let filter: FeedFilter<'_> =
                resolve_feed_filter(conn, &state.config, &state.discover_snapshots, &rkey)?
                    .ok_or_else(|| {
                        XrpcError::bad_request_with_code("UnknownFeed", "Feed is not registered")
                    })?;
            let (posts, cursor) =
                filter.page(conn, viewer.as_deref(), query.cursor.as_deref(), limit)?;
            let feed: Vec<_> = posts.iter().map(|p| json!({"post": p.uri})).collect();
            let mut response = json!({"feed": feed});
            if let Some(cursor) = cursor {
                response["cursor"] = json!(cursor);
            }
            Ok(Json(response))
        })
        .await
}

fn local_feed_key(state: &AppState, uri: &str) -> XrpcResult<String> {
    let prefix = format!("at://{}/app.bsky.feed.generator/", state.config.service_did);
    let key = uri.strip_prefix(&prefix).ok_or_else(|| {
        XrpcError::bad_request_with_code("UnknownFeed", "Feed is not registered on this service")
    })?;
    super::super::repo::validate_rkey(key).map_err(XrpcError::bad_request)?;
    Ok(key.to_owned())
}

#[derive(Deserialize)]
pub(in crate::xrpc) struct ActorFeeds {
    actor: Option<String>,
    limit: Option<usize>,
    cursor: Option<String>,
}

pub(in crate::xrpc) async fn actor_feeds(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ActorFeeds>,
) -> XrpcResult<Json<Value>> {
    let limit = Page::checked_limit(query.limit)?;
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    if query.actor.as_deref().is_some_and(|actor| {
        actor != state.config.service_did && actor != state.config.service_handle()
    }) {
        return Ok(Json(json!({"feeds": []})));
    }
    state
        .db
        .read(move |conn| {
            let mut feeds = generator_views(conn, &state.config, viewer.as_deref())?;
            feeds.sort_by(|a, b| a["uri"].as_str().cmp(&b["uri"].as_str()));
            if let Some(cursor) = query.cursor {
                feeds.retain(|feed| {
                    feed["uri"]
                        .as_str()
                        .is_some_and(|uri| uri > cursor.as_str())
                });
            }
            let cursor = next_cursor(&mut feeds, limit, |feed| {
                feed["uri"].as_str().unwrap_or_default().to_owned()
            });
            let mut result = json!({"feeds": feeds});
            if let Some(cursor) = cursor {
                result["cursor"] = json!(cursor);
            }
            Ok(Json(result))
        })
        .await
}

pub(in crate::xrpc) fn generator_views(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    viewer: Option<&str>,
) -> rusqlite::Result<Vec<Value>> {
    let mut views = build_feed_generators_for_db(conn, cfg);
    if viewer.is_none() {
        // External source feeds are pointless without a session because their
        // posts are hidden. Keep the mixed feeds, hide the source-only ones.
        let external_rkeys: Vec<String> = conn
            .prepare(
                "SELECT feed_rkey FROM sync_sources
                 WHERE enabled = 1 AND feed_rkey IS NOT NULL
                 UNION SELECT 'campus-wall' UNION SELECT 'xym'",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        views.retain(|view| {
            view.uri
                .rsplit('/')
                .next()
                .is_none_or(|rkey| !external_rkeys.iter().any(|external| external == rkey))
        });
    }
    let mut stmt = conn.prepare_cached(
        "SELECT COUNT(*), MAX(uri) FILTER (WHERE user_did = ?2) FROM feed_likes WHERE feed_uri = ?1",
    )?;
    for view in &mut views {
        let (count, like): (i64, Option<String>) = stmt
            .query_row(rusqlite::params![view.uri.as_str(), viewer], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        view.kind = Some("app.bsky.feed.defs#generatorView");
        view.like_count = count;
        if let Some(like) = like {
            view.viewer = Some(json!({"like": like}));
        }
    }
    Ok(views
        .into_iter()
        .map(|view| serde_json::to_value(view).unwrap_or(Value::Null))
        .collect())
}
