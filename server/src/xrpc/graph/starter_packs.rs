use super::{
    ActorPage,
    lists::ListView,
    records::{Collection, GraphRecord, collection_uri, page_result},
    require_actor,
};
use crate::{
    auth::{optional_viewer_did, require_viewer_did},
    config::Config,
    state::AppState,
    views::{build_feed_generators_for_db, build_profile_basic, get_user_by_actor},
    xrpc::{
        XrpcError, XrpcResult,
        actor::parse_multi_param,
        pagination::{Page, next_cursor, sql_limit},
    },
};
use axum::{
    Json,
    extract::{Query, RawQuery, State},
    http::HeaderMap,
};
use chrono::Utc;
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};

struct PackView<'a> {
    conn: &'a Connection,
    config: &'a Config,
    pack: &'a GraphRecord,
    viewer: Option<&'a str>,
}

impl PackView<'_> {
    fn list(&self) -> rusqlite::Result<Option<GraphRecord>> {
        let uri = self.pack.value["list"]
            .as_str()
            .ok_or(rusqlite::Error::InvalidQuery)?;
        GraphRecord::find(self.conn, Collection::List, uri)
    }

    fn base(&self) -> rusqlite::Result<Value> {
        let creator = get_user_by_actor(self.conn, &self.pack.owner_did)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        let (total, recent): (i64, i64) = self.conn.query_row(
            "SELECT count(*), count(*) FILTER (WHERE julianday(joined_at) >= julianday('now', '-7 days'))
             FROM starter_pack_joins WHERE starter_pack_uri = ?1",
            [&self.pack.uri],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(json!({
            "uri": self.pack.uri,
            "cid": self.pack.cid,
            "record": self.pack.value,
            "creator": build_profile_basic(self.conn, self.config, &creator, self.viewer),
            "indexedAt": self.pack.indexed_at,
            "joinedAllTimeCount": total,
            "joinedWeekCount": recent,
        }))
    }

    fn basic(&self) -> rusqlite::Result<Value> {
        let mut view = self.base()?;
        if let Some(list) = self.list()? {
            let list = ListView {
                conn: self.conn,
                config: self.config,
                list: &list,
                viewer: self.viewer,
            };
            view["listItemCount"] = json!(list.member_count()?);
        }
        Ok(view)
    }

    fn full(&self, list: Option<&GraphRecord>) -> rusqlite::Result<Value> {
        let mut view = self.base()?;
        if let Some(list) = list {
            let list = ListView {
                conn: self.conn,
                config: self.config,
                list,
                viewer: self.viewer,
            };
            view["list"] = list.basic()?;
            view["listItemsSample"] = json!(list.members(None, None, 12, false)?);
        }
        let mut feeds = vec![];
        if let Some(entries) = self.pack.value["feeds"].as_array() {
            let generators = build_feed_generators_for_db(self.conn, self.config);
            feeds.extend(entries.iter().filter_map(|entry| {
                generators
                    .iter()
                    .find(|feed| Some(feed.uri.as_str()) == entry["uri"].as_str())
                    .cloned()
            }));
        }
        view["feeds"] = json!(feeds);
        Ok(view)
    }
}

fn starter_pack_view(
    conn: &Connection,
    config: &Config,
    uri: &str,
    viewer: Option<&str>,
) -> rusqlite::Result<Option<Value>> {
    GraphRecord::find(conn, Collection::StarterPack, uri)?
        .map(|pack| {
            let view = PackView {
                conn,
                config,
                pack: &pack,
                viewer,
            };
            let list = view.list()?;
            view.full(list.as_ref())
        })
        .transpose()
}

pub(crate) fn starter_pack_view_basic(
    conn: &Connection,
    config: &Config,
    uri: &str,
    viewer: Option<&str>,
) -> rusqlite::Result<Option<Value>> {
    GraphRecord::find(conn, Collection::StarterPack, uri)?
        .map(|pack| {
            PackView {
                conn,
                config,
                pack: &pack,
                viewer,
            }
            .basic()
        })
        .transpose()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PackQuery {
    starter_pack: String,
}

pub(super) async fn get_pack(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PackQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            let uri = collection_uri(conn, &query.starter_pack, Collection::StarterPack)?;
            let pack = starter_pack_view(conn, &state.config, &uri, viewer.as_deref())?
                .ok_or_else(|| XrpcError::not_found("Starter pack not found"))?;
            Ok(Json(json!({"starterPack": pack})))
        })
        .await
}

pub(super) async fn get_packs(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let uris = parse_multi_param(raw.as_deref(), "uris");
    if uris.len() > 25 {
        return Err(XrpcError::bad_request(
            "At most 25 starter pack URIs are allowed",
        ));
    }
    state
        .db
        .read(move |conn| {
            let mut packs = Vec::new();
            for uri in uris {
                let uri = collection_uri(conn, &uri, Collection::StarterPack)?;
                if let Some(pack) =
                    starter_pack_view_basic(conn, &state.config, &uri, viewer.as_deref())?
                {
                    packs.push(pack);
                }
            }
            Ok(Json(json!({"starterPacks": packs})))
        })
        .await
}

fn pack_page(
    conn: &Connection,
    owner: Option<&str>,
    term: Option<&str>,
    cursor: Option<&str>,
    limit: usize,
) -> XrpcResult<(Vec<GraphRecord>, Option<String>)> {
    let after = cursor
        .map(|cursor| collection_uri(conn, cursor, Collection::StarterPack))
        .transpose()?;
    let sql = format!(
        "SELECT {} FROM starter_packs WHERE (?1 IS NULL OR owner_did = ?1)
         AND (?2 IS NULL OR instr(lower(json_extract(record_json, '$.name')), lower(?2)) > 0
                         OR instr(lower(json_extract(record_json, '$.description')), lower(?2)) > 0)
         AND (?3 IS NULL OR uri < ?3) ORDER BY uri DESC LIMIT ?4",
        GraphRecord::COLUMNS,
    );
    let mut rows = conn
        .prepare_cached(&sql)?
        .query_map(
            params![owner, term, after, sql_limit(limit + 1)],
            GraphRecord::read,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cursor = next_cursor(&mut rows, limit, |pack| pack.uri.clone());
    Ok((rows, cursor))
}

pub(super) async fn get_actor_packs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ActorPage>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = Page::checked_limit(query.limit)?;
    state
        .db
        .read(move |conn| {
            let actor = require_actor(conn, &query.actor)?;
            let (packs, cursor) =
                pack_page(conn, Some(&actor.did), None, query.cursor.as_deref(), limit)?;
            let packs = packs
                .iter()
                .map(|pack| {
                    PackView {
                        conn,
                        config: &state.config,
                        pack,
                        viewer: viewer.as_deref(),
                    }
                    .basic()
                })
                .collect::<rusqlite::Result<_>>()?;
            Ok(Json(page_result("starterPacks", packs, cursor)))
        })
        .await
}

pub(super) async fn get_packs_with_membership(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ActorPage>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let limit = Page::checked_limit(query.limit)?;
    state
        .db
        .read(move |conn| {
            let actor = require_actor(conn, &query.actor)?;
            let (packs, cursor) =
                pack_page(conn, Some(&viewer), None, query.cursor.as_deref(), limit)?;
            let packs = packs
                .iter()
                .map(|pack| {
                    let view = PackView {
                        conn,
                        config: &state.config,
                        pack,
                        viewer: Some(&viewer),
                    };
                    let list = view.list()?;
                    let mut item = json!({"starterPack": view.full(list.as_ref())?});
                    if let Some(list) = list.as_ref() {
                        let list = ListView {
                            conn,
                            config: &state.config,
                            list,
                            viewer: Some(&viewer),
                        };
                        if let Some(membership) =
                            list.members(Some(&actor.did), None, 1, false)?.pop()
                        {
                            item["listItem"] = json!(membership);
                        }
                    }
                    Ok(item)
                })
                .collect::<rusqlite::Result<_>>()?;
            Ok(Json(page_result(
                "starterPacksWithMembership",
                packs,
                cursor,
            )))
        })
        .await
}

#[derive(Deserialize)]
pub(super) struct SearchQuery {
    q: String,
    limit: Option<usize>,
    cursor: Option<String>,
}

async fn search(
    state: AppState,
    headers: HeaderMap,
    query: SearchQuery,
    full: bool,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = Page::checked_limit(Some(query.limit.unwrap_or(25)))?;
    state
        .db
        .read(move |conn| {
            let term = query.q.trim();
            let (packs, cursor) =
                pack_page(conn, None, Some(term), query.cursor.as_deref(), limit)?;
            let packs = packs
                .iter()
                .map(|pack| {
                    let view = PackView {
                        conn,
                        config: &state.config,
                        pack,
                        viewer: viewer.as_deref(),
                    };
                    if full {
                        let list = view.list()?;
                        view.full(list.as_ref())
                    } else {
                        view.basic()
                    }
                })
                .collect::<rusqlite::Result<_>>()?;
            Ok(Json(page_result("starterPacks", packs, cursor)))
        })
        .await
}

pub(super) async fn search_packs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> XrpcResult<Json<Value>> {
    search(state, headers, query, false).await
}

pub(super) async fn search_packs_v2(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> XrpcResult<Json<Value>> {
    search(state, headers, query, true).await
}

#[derive(Deserialize)]
pub(super) struct SuggestedQuery {
    limit: Option<usize>,
}

pub(super) async fn suggested_packs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SuggestedQuery>,
) -> XrpcResult<Json<Value>> {
    let limit = query.limit.unwrap_or(10);
    if !(1..=25).contains(&limit) {
        return Err(XrpcError::bad_request("Limit must be between 1 and 25"));
    }
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            let sql = format!(
                "SELECT {} FROM starter_packs p
             WHERE EXISTS(SELECT 1 FROM actor_lists WHERE uri = p.list_uri)
               AND p.owner_did NOT IN (
                   SELECT blocked_did FROM blocks WHERE blocker_did = ?1
                   UNION ALL SELECT blocker_did FROM blocks WHERE blocked_did = ?1
                   UNION ALL SELECT subject_did FROM list_blocked_actors WHERE user_did = ?1
                   UNION ALL SELECT user_did FROM list_blocked_actors WHERE subject_did = ?1
               )
             ORDER BY (SELECT count(*) FROM starter_pack_joins WHERE starter_pack_uri = p.uri) DESC,
                      p.indexed_at DESC, p.uri DESC LIMIT ?2",
                GraphRecord::COLUMNS,
            );
            let packs = conn
                .prepare_cached(&sql)?
                .query_map(params![viewer, sql_limit(limit)], GraphRecord::read)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let views = packs
                .iter()
                .map(|pack| {
                    let view = PackView {
                        conn,
                        config: &state.config,
                        pack,
                        viewer: viewer.as_deref(),
                    };
                    let list = view.list()?;
                    view.full(list.as_ref())
                })
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Json(json!({"starterPacks": views})))
        })
        .await
}

pub(in crate::xrpc) fn record_join(
    conn: &Connection,
    viewer: &str,
    profile_uri: &str,
    profile_cid: &str,
    profile: &Value,
) -> rusqlite::Result<()> {
    let reference = &profile["joinedViaStarterPack"];
    let (Some(uri), Some(cid)) = (reference["uri"].as_str(), reference["cid"].as_str()) else {
        return Ok(());
    };
    let now = Utc::now().to_rfc3339();
    let joined = conn.execute(
        "INSERT INTO starter_pack_joins(user_did, starter_pack_uri, joined_at)
         SELECT ?1, uri, ?4 FROM starter_packs WHERE uri = ?2 AND cid = ?3 AND owner_did <> ?1
         ON CONFLICT(user_did) DO NOTHING",
        params![viewer, uri, cid, now],
    )?;
    if joined != 0 {
        let mut profile = profile.clone();
        profile["$type"] = json!("app.bsky.actor.profile");
        conn.execute(
            "INSERT INTO notifications(recipient_did, author_did, reason, reason_subject,
                                       record_uri, record_cid, record_json, created_at)
             SELECT owner_did, ?1, 'starterpack-joined', uri, ?3, ?4, ?5, ?6
             FROM starter_packs WHERE uri = ?2",
            params![
                viewer,
                uri,
                profile_uri,
                profile_cid,
                profile.to_string(),
                now
            ],
        )?;
    }
    Ok(())
}
