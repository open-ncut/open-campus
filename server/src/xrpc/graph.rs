mod lists;
mod records;
mod starter_packs;

pub(crate) use lists::{list_view, list_view_basic};
pub(super) use records::{
    Collection as GraphCollection, ListPurpose, WriteMode as GraphWrite, require_list,
};
pub(super) use starter_packs::record_join as record_starter_pack_join;
pub(crate) use starter_packs::starter_pack_view_basic;

use super::pagination::{Page, next_cursor, parse_time_key, sql_limit, time_key};
use crate::auth::{optional_viewer_did, require_viewer_did};
use crate::state::AppState;
use crate::views::{UserRow, build_profile_basic, get_post_by_uri, get_user_by_actor, row_to_user};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json, Router,
    extract::{Query, RawQuery, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use chrono::Utc;
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/xrpc/app.bsky.graph.getFollows", get(get_follows))
        .route("/xrpc/app.bsky.graph.getFollowers", get(get_followers))
        .route(
            "/xrpc/app.bsky.graph.getKnownFollowers",
            get(get_known_followers),
        )
        .route(
            "/xrpc/app.bsky.graph.getRelationships",
            get(get_relationships),
        )
        .route(
            "/xrpc/app.bsky.graph.getSuggestedFollowsByActor",
            get(get_suggested_follows),
        )
        .route("/xrpc/app.bsky.graph.getMutes", get(get_mutes))
        .route("/xrpc/app.bsky.graph.unmuteActor", post(unmute_actor))
        .route("/xrpc/app.bsky.graph.getBlocks", get(get_blocks))
        .route("/xrpc/app.bsky.graph.getList", get(lists::get_list))
        .route("/xrpc/app.bsky.graph.getLists", get(lists::get_lists))
        .route(
            "/xrpc/app.bsky.graph.getListsWithMembership",
            get(lists::get_lists_with_membership),
        )
        .route(
            "/xrpc/app.bsky.graph.getListMutes",
            get(lists::get_list_mutes),
        )
        .route(
            "/xrpc/app.bsky.graph.getListBlocks",
            get(lists::get_list_blocks),
        )
        .route(
            "/xrpc/app.bsky.graph.getStarterPack",
            get(starter_packs::get_pack),
        )
        .route(
            "/xrpc/app.bsky.graph.getStarterPacks",
            get(starter_packs::get_packs),
        )
        .route(
            "/xrpc/app.bsky.graph.getActorStarterPacks",
            get(starter_packs::get_actor_packs),
        )
        .route(
            "/xrpc/app.bsky.graph.getStarterPacksWithMembership",
            get(starter_packs::get_packs_with_membership),
        )
        .route(
            "/xrpc/app.bsky.graph.searchStarterPacks",
            get(starter_packs::search_packs),
        )
        .route(
            "/xrpc/app.bsky.graph.searchStarterPacksV2",
            get(starter_packs::search_packs_v2),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getSuggestedStarterPacks",
            get(starter_packs::suggested_packs),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getOnboardingSuggestedStarterPacks",
            get(starter_packs::suggested_packs),
        )
}

pub(super) fn write_routes() -> Router<AppState> {
    Router::new()
        .route("/xrpc/app.bsky.graph.muteActor", post(mute_actor))
        .route("/xrpc/app.bsky.graph.muteActorList", post(lists::mute_list))
        .route(
            "/xrpc/app.bsky.graph.unmuteActorList",
            post(lists::unmute_list),
        )
        .route("/xrpc/app.bsky.graph.muteThread", post(mute_thread))
        .route("/xrpc/app.bsky.graph.unmuteThread", post(unmute_thread))
}

fn require_actor(conn: &Connection, actor: &str) -> XrpcResult<UserRow> {
    get_user_by_actor(conn, actor)?.ok_or_else(|| XrpcError::not_found("Actor not found"))
}

#[derive(Deserialize)]
struct ActorPage {
    actor: String,
    limit: Option<usize>,
    cursor: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum FollowSort {
    #[default]
    Latest,
    Top,
}

#[derive(Deserialize)]
struct FollowQuery {
    actor: String,
    limit: Option<usize>,
    cursor: Option<String>,
    #[serde(default)]
    sort: FollowSort,
}

enum FollowScope {
    Follows,
    Followers,
    KnownFollowers,
}

async fn follow_page(
    state: AppState,
    headers: HeaderMap,
    query: FollowQuery,
    scope: FollowScope,
) -> XrpcResult<Json<Value>> {
    let viewer = match scope {
        FollowScope::KnownFollowers => Some(
            require_viewer_did(&headers, &state.config.jwt_secret)
                .map_err(XrpcError::unauthorized)?,
        ),
        _ => optional_viewer_did(&headers, &state.config.jwt_secret),
    };
    let limit = Page::checked_limit(query.limit)?;
    let parse = |cursor: &str| {
        let (score, cursor) = cursor.split_once('|')?;
        let score = score.parse::<i64>().ok().filter(|&score| score >= 0)?;
        let (ts, uri) = parse_time_key(cursor)?;
        (super::record_uri::collection(uri).ok()? == "app.bsky.graph.follow")
            .then(|| (score, ts.to_owned(), uri.to_owned()))
    };
    let cursor = query
        .cursor
        .as_deref()
        .map(|cursor| parse(cursor).ok_or_else(|| XrpcError::bad_request("Invalid follow cursor")))
        .transpose()?;
    state.db.read(move |conn| {
        let actor = require_actor(conn, &query.actor)?;
        let (subject, owner, key, known) = match scope {
            FollowScope::Follows => ("followee_did", "follower_did", "follows", false),
            FollowScope::Followers => ("follower_did", "followee_did", "followers", false),
            FollowScope::KnownFollowers => ("follower_did", "followee_did", "followers", true),
        };
        let score = match query.sort {
            FollowSort::Latest => "0",
            FollowSort::Top => "(SELECT count(*) FROM follows AS fans WHERE fans.followee_did = u.did)",
        };
        let sql = format!(
            "WITH edges AS (
                 SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url, u.banner_url,
                        u.created_at, f.created_at AS followed_at, f.uri AS follow_uri, {score} AS rank
                 FROM follows f JOIN users u ON u.did = f.{subject}
                 WHERE f.{owner} = ?1 AND (?3 IS NOT NULL OR u.is_external = 0)
                   AND (NOT ?2 OR EXISTS (
                     SELECT 1 FROM follows AS known WHERE known.follower_did = ?3 AND known.followee_did = u.did
                 ))
             )
             SELECT * FROM edges WHERE (?4 IS NULL OR (rank, followed_at, follow_uri) < (?4, ?5, ?6))
             ORDER BY rank DESC, followed_at DESC, follow_uri DESC LIMIT ?7",
        );
        let mut rows = conn.prepare_cached(&sql)?
            .query_map(params![actor.did, known, viewer, cursor.as_ref().map(|key| key.0),
                cursor.as_ref().map(|key| &key.1), cursor.as_ref().map(|key| &key.2), sql_limit(limit + 1)], |row| {
                Ok((row_to_user(row)?, row.get::<_, String>(8)?, row.get::<_, String>(9)?, row.get::<_, i64>(10)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let cursor = next_cursor(&mut rows, limit, |(_, ts, uri, score)| format!("{score}|{}", time_key(ts, uri)));
        let items = rows.iter().map(|(user, ..)| build_profile_basic(conn, &state.config, user, viewer.as_deref())).collect();
        let mut response = records::page_result(key, items, cursor);
        response["subject"] = json!(build_profile_basic(conn, &state.config, &actor, viewer.as_deref()));
        Ok(Json(response))
    }).await
}

async fn get_follows(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<FollowQuery>,
) -> XrpcResult<Json<Value>> {
    follow_page(state, headers, query, FollowScope::Follows).await
}

async fn get_followers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<FollowQuery>,
) -> XrpcResult<Json<Value>> {
    follow_page(state, headers, query, FollowScope::Followers).await
}

async fn get_known_followers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<FollowQuery>,
) -> XrpcResult<Json<Value>> {
    follow_page(state, headers, query, FollowScope::KnownFollowers).await
}

#[derive(Deserialize)]
struct ActorInput {
    actor: String,
}

async fn get_relationships(
    State(state): State<AppState>,
    Query(input): Query<ActorInput>,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let others = super::actor::parse_multi_param(raw.as_deref(), "others");
    if others.len() > 30 {
        return Err(XrpcError::bad_request("At most 30 actors are allowed"));
    }
    state.db.read(move |conn| {
        let actor = require_actor(conn, &input.actor)?;
        let mut stmt = conn.prepare_cached(
            "SELECT (SELECT uri FROM follows WHERE follower_did = ?1 AND followee_did = ?2),
                    (SELECT uri FROM follows WHERE follower_did = ?2 AND followee_did = ?1),
                    (SELECT uri FROM blocks WHERE blocker_did = ?1 AND blocked_did = ?2),
                    (SELECT uri FROM blocks WHERE blocker_did = ?2 AND blocked_did = ?1),
                    (SELECT min(list_uri) FROM list_blocked_actors WHERE user_did = ?1 AND subject_did = ?2),
                    (SELECT min(list_uri) FROM list_blocked_actors WHERE user_did = ?2 AND subject_did = ?1)"
        )?;
        let mut relationships = Vec::with_capacity(others.len());
        for other in others {
            let Some(target) = get_user_by_actor(conn, &other)? else {
                relationships.push(json!({"$type": "app.bsky.graph.defs#notFoundActor", "actor": other, "notFound": true}));
                continue;
            };
            let relationship = stmt.query_row(params![actor.did, target.did], |row| {
                let mut value = json!({"$type": "app.bsky.graph.defs#relationship", "did": target.did});
                for (index, key) in ["following", "followedBy", "blocking", "blockedBy", "blockingByList", "blockedByList"]
                    .into_iter().enumerate()
                {
                    if let Some(uri) = row.get::<_, Option<String>>(index)? {
                        value[key] = json!(uri);
                    }
                }
                Ok(value)
            })?;
            relationships.push(relationship);
        }
        Ok(Json(json!({"actor": actor.did, "relationships": relationships})))
    }).await
}

async fn get_suggested_follows(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(input): Query<ActorInput>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state.db.read(move |conn| {
        let actor = require_actor(conn, &input.actor)?;
        let mut stmt = conn.prepare_cached(
            "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url,
                    u.banner_url, u.created_at,
                    EXISTS(SELECT 1 FROM follows WHERE follower_did = ?1 AND followee_did = u.did)
                    OR EXISTS(SELECT 1 FROM follows WHERE follower_did = u.did AND followee_did = ?1) AS adjacent
             FROM users u
             WHERE u.did <> ?1 AND u.did <> COALESCE(?2, '') AND u.merged_into_did IS NULL
               AND u.lifecycle_state = 'active'
               AND (?2 IS NOT NULL OR u.is_external = 0)
               AND u.did NOT IN (
                 SELECT followee_did FROM follows WHERE follower_did = ?2
                 UNION ALL SELECT subject_did FROM mutes WHERE user_did = ?2 AND only_reposts = 0 AND only_quoteposts = 0
                 UNION ALL SELECT blocked_did FROM blocks WHERE blocker_did = ?2
                 UNION ALL SELECT blocker_did FROM blocks WHERE blocked_did = ?2
                 UNION ALL SELECT subject_did FROM list_muted_actors WHERE user_did = ?2
                 UNION ALL SELECT subject_did FROM list_blocked_actors WHERE user_did = ?2
                 UNION ALL SELECT user_did FROM list_blocked_actors WHERE subject_did = ?2
               )
             ORDER BY adjacent DESC,
                     (SELECT count(*) FROM follows WHERE followee_did = u.did) DESC, u.did
             LIMIT 10",
        )?;
        let matches = stmt.query_map(params![actor.did, viewer], |row| {
            Ok((row_to_user(row)?, row.get::<_, bool>(8)?))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        let is_fallback = matches.first().is_some_and(|(_, adjacent)| !adjacent);
        let suggestions: Vec<_> = matches.iter().map(|(user, _)| build_profile_basic(conn, &state.config, user, viewer.as_deref())).collect();
        Ok(Json(json!({"suggestions": suggestions, "isFallback": is_fallback})))
    }).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MuteInput {
    actor: String,
    #[serde(default)]
    only_reposts: bool,
    #[serde(default)]
    only_quoteposts: bool,
}

async fn mute_actor(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<MuteInput>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    state.db.write(move |conn| {
        let subject = require_actor(conn, &input.actor)?;
        if subject.did == viewer {
            return Err(XrpcError::bad_request("Cannot mute yourself"));
        }
        conn.execute(
            "INSERT INTO mutes(user_did, subject_did, only_reposts, only_quoteposts, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(user_did, subject_did) DO UPDATE SET
            only_reposts = excluded.only_reposts, only_quoteposts = excluded.only_quoteposts",
            params![viewer, subject.did, input.only_reposts, input.only_quoteposts, Utc::now().to_rfc3339()],
        )?;
        Ok(Json(json!({})))
    }).await
}

async fn unmute_actor(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ActorInput>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    state
        .db
        .write(move |conn| {
            if let Some(subject) = get_user_by_actor(conn, &input.actor)? {
                conn.execute(
                    "DELETE FROM mutes WHERE user_did = ?1 AND subject_did = ?2",
                    params![viewer, subject.did],
                )?;
            }
            Ok(Json(json!({})))
        })
        .await
}

enum RelationList {
    Mutes,
    Blocks,
}

async fn relation_page(
    state: AppState,
    headers: HeaderMap,
    page: Page,
    list: RelationList,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let limit = Page::checked_limit(page.limit)?;
    state
        .db
        .read(move |conn| {
            let after = page
                .cursor
                .as_deref()
                .map(|key| {
                    key.split_once('|')
                        .filter(|(ts, did)| {
                            chrono::DateTime::parse_from_rfc3339(ts).is_ok()
                                && super::record_uri::valid_did(did)
                        })
                        .ok_or_else(|| XrpcError::bad_request("Invalid graph cursor"))
                })
                .transpose()?;
            let (name, subject, owner, scope) = match list {
                RelationList::Mutes => (
                    "mutes",
                    "subject_did",
                    "user_did",
                    "AND r.only_reposts = 0 AND r.only_quoteposts = 0",
                ),
                RelationList::Blocks => ("blocks", "blocked_did", "blocker_did", ""),
            };
            let sql = format!(
                "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url,
                    u.banner_url, u.created_at, r.created_at
             FROM {name} r JOIN users u ON u.did = r.{subject}
             WHERE r.{owner} = ?1 {scope} AND (?3 IS NULL OR (r.created_at, r.{subject}) < (?3, ?4))
             ORDER BY r.created_at DESC, r.{subject} DESC LIMIT ?2"
            );
            let mut rows = conn
                .prepare_cached(&sql)?
                .query_map(
                    params![
                        viewer,
                        sql_limit(limit + 1),
                        after.map(|key| key.0),
                        after.map(|key| key.1)
                    ],
                    |row| Ok((row_to_user(row)?, row.get::<_, String>(8)?)),
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let cursor = next_cursor(&mut rows, limit, |(user, ts)| time_key(ts, &user.did));
            let profiles = rows
                .iter()
                .map(|(user, _)| build_profile_basic(conn, &state.config, user, Some(&viewer)))
                .collect();
            Ok(Json(records::page_result(name, profiles, cursor)))
        })
        .await
}

async fn get_mutes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> XrpcResult<Json<Value>> {
    relation_page(state, headers, page, RelationList::Mutes).await
}

async fn get_blocks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> XrpcResult<Json<Value>> {
    relation_page(state, headers, page, RelationList::Blocks).await
}

#[derive(Deserialize)]
struct ThreadInput {
    root: String,
}

async fn set_thread_mute(
    state: AppState,
    headers: HeaderMap,
    input: ThreadInput,
    muted: bool,
) -> XrpcResult<StatusCode> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    if super::record_uri::collection(&input.root)? != "app.bsky.feed.post" {
        return Err(XrpcError::bad_request("Expected a post URI"));
    }
    state.db.write(move |conn| {
        let Some(post) = get_post_by_uri(conn, &input.root)? else {
            return if muted { Err(XrpcError::not_found("Thread not found")) } else { Ok(StatusCode::OK) };
        };
        let root = match post.reply_root_uri {
            Some(root) => get_post_by_uri(conn, &root)?.map(|post| post.uri),
            None => Some(post.uri),
        };
        if muted {
            let root = root.ok_or_else(|| XrpcError::not_found("Thread root not found"))?;
            conn.execute(
                "INSERT INTO thread_mutes(user_did, root_uri) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
                params![viewer, root],
            )?;
        } else if let Some(root) = root {
            conn.execute("DELETE FROM thread_mutes WHERE user_did = ?1 AND root_uri = ?2", params![viewer, root])?;
        }
        Ok(StatusCode::OK)
    }).await
}

async fn mute_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ThreadInput>,
) -> XrpcResult<StatusCode> {
    set_thread_mute(state, headers, input, true).await
}

async fn unmute_thread(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ThreadInput>,
) -> XrpcResult<StatusCode> {
    set_thread_mute(state, headers, input, false).await
}
