use super::{
    ActorPage,
    records::{Collection, GraphRecord, ListPurpose, collection_uri, page_result, require_list},
    require_actor,
};
use crate::{
    auth::{optional_viewer_did, require_viewer_did},
    config::Config,
    state::AppState,
    views::{build_profile_basic, get_user_by_actor},
    xrpc::{
        XrpcError, XrpcResult,
        actor::parse_multi_param,
        pagination::{Page, next_cursor, sql_limit},
    },
};
use axum::{
    Json,
    extract::{Query, RawQuery, State},
    http::{HeaderMap, StatusCode},
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) struct ListView<'a> {
    pub(super) conn: &'a Connection,
    pub(super) config: &'a Config,
    pub(super) list: &'a GraphRecord,
    pub(super) viewer: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListMember {
    uri: String,
    subject: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject_opted_out: Option<bool>,
}

impl ListView<'_> {
    fn is_reference_list(&self) -> bool {
        self.list.value["purpose"] == ListPurpose::Reference.nsid()
    }

    pub(super) fn basic(&self) -> rusqlite::Result<Value> {
        let mut view = json!({
            "uri": self.list.uri,
            "cid": self.list.cid,
            "name": self.list.value["name"],
            "purpose": self.list.value["purpose"],
            "indexedAt": self.list.indexed_at,
            "listItemCount": self.member_count()?,
        });
        if let Some(cid) = self
            .list
            .value
            .pointer("/avatar/ref/$link")
            .and_then(Value::as_str)
        {
            view["avatar"] = json!(self.config.blob_url(cid));
        }
        if let Some(viewer) = self.viewer {
            let moderation = self.list.value["purpose"] == ListPurpose::Moderation.nsid();
            let (muted, blocked, opted_out) = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM list_mutes WHERE user_did = ?1 AND list_uri = ?2 AND ?4),
                        (SELECT min(uri) FROM list_blocks WHERE owner_did = ?1 AND list_uri = ?2 AND ?4),
                        (SELECT min(uri) FROM reference_list_opt_outs WHERE owner_did = ?1 AND list_uri = ?2 AND ?3)",
                params![viewer, self.list.uri, self.is_reference_list(), moderation],
                |row| Ok((row.get::<_, bool>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<String>>(2)?)),
            )?;
            let mut state = json!({"muted": muted});
            if let Some(blocked) = blocked {
                state["blocked"] = json!(blocked);
            }
            if let Some(opted_out) = opted_out {
                state["referenceListOptOut"] = json!(opted_out);
            }
            view["viewer"] = state;
        }
        Ok(view)
    }

    fn full(&self) -> rusqlite::Result<Value> {
        let mut view = self.basic()?;
        let creator = get_user_by_actor(self.conn, &self.list.owner_did)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        view["creator"] = json!(build_profile_basic(
            self.conn,
            self.config,
            &creator,
            self.viewer
        ));
        for field in ["description", "descriptionFacets"] {
            if let Some(value) = self.list.value.get(field) {
                view[field] = value.clone();
            }
        }
        Ok(view)
    }

    pub(super) fn member_count(&self) -> rusqlite::Result<i64> {
        self.conn.query_row(
            "SELECT count(DISTINCT i.subject_did) FROM list_items i WHERE i.list_uri = ?1
             AND NOT EXISTS (SELECT 1 FROM reference_list_opt_outs o
                 WHERE ?2 AND o.list_uri = i.list_uri AND o.owner_did = i.subject_did)",
            params![self.list.uri, self.is_reference_list()],
            |row| row.get(0),
        )
    }

    pub(super) fn members(
        &self,
        subject: Option<&str>,
        cursor: Option<&str>,
        limit: usize,
        show_opted_out: bool,
    ) -> rusqlite::Result<Vec<ListMember>> {
        let mut statement = self.conn.prepare_cached(
            "WITH members AS (
                 SELECT min(uri) AS uri, subject_did,
                        EXISTS(SELECT 1 FROM reference_list_opt_outs o
                            WHERE ?5 AND o.list_uri = ?1 AND o.owner_did = i.subject_did) AS opted_out
                 FROM list_items i WHERE list_uri = ?1 AND (?2 IS NULL OR subject_did = ?2)
                 GROUP BY subject_did
             )
             SELECT uri, subject_did, opted_out FROM members
             WHERE (?3 IS NULL OR uri < ?3) AND (?6 OR NOT opted_out)
             ORDER BY uri DESC LIMIT ?4",
        )?;
        let rows = statement.query_map(
            params![
                self.list.uri,
                subject,
                cursor,
                sql_limit(limit),
                self.is_reference_list(),
                show_opted_out
            ],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            },
        )?;
        rows.map(|row| {
            let (uri, subject, opted_out) = row?;
            let actor = get_user_by_actor(self.conn, &subject)?
                .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
            Ok(ListMember {
                uri,
                subject: json!(build_profile_basic(
                    self.conn,
                    self.config,
                    &actor,
                    self.viewer
                )),
                subject_opted_out: opted_out.then_some(true),
            })
        })
        .collect()
    }
}

pub(crate) fn list_view_basic(
    conn: &Connection,
    config: &Config,
    uri: &str,
    viewer: Option<&str>,
) -> rusqlite::Result<Option<Value>> {
    GraphRecord::find(conn, Collection::List, uri)?
        .map(|list| {
            ListView {
                conn,
                config,
                list: &list,
                viewer,
            }
            .basic()
        })
        .transpose()
}

pub(crate) fn list_view(
    conn: &Connection,
    config: &Config,
    uri: &str,
    viewer: Option<&str>,
) -> rusqlite::Result<Option<Value>> {
    GraphRecord::find(conn, Collection::List, uri)?
        .map(|list| {
            ListView {
                conn,
                config,
                list: &list,
                viewer,
            }
            .full()
        })
        .transpose()
}

#[derive(Deserialize)]
pub(super) struct ListQuery {
    list: String,
    limit: Option<usize>,
    cursor: Option<String>,
}

pub(super) async fn get_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = Page::checked_limit(query.limit)?;
    state
        .db
        .read(move |conn| {
            let list = require_list(conn, &query.list, None)?;
            let after = query
                .cursor
                .as_deref()
                .map(|cursor| collection_uri(conn, cursor, Collection::Item))
                .transpose()?;
            let view = ListView {
                conn,
                config: &state.config,
                list: &list,
                viewer: viewer.as_deref(),
            };
            let mut members = view.members(
                None,
                after.as_deref(),
                limit + 1,
                viewer.as_deref() == Some(&list.owner_did),
            )?;
            let cursor = next_cursor(&mut members, limit, |item| item.uri.clone());
            let mut response = page_result("items", members, cursor);
            response["list"] = view.full()?;
            Ok(Json(response))
        })
        .await
}

#[derive(Clone, Copy)]
struct ListPurposes {
    moderation: bool,
    curation: bool,
}

fn list_purposes(raw: Option<&str>) -> ListPurposes {
    let requested = parse_multi_param(raw, "purposes");
    let accepts = |purpose: ListPurpose, short| {
        requested.is_empty()
            || requested
                .iter()
                .any(|entry| entry == short || entry == purpose.nsid())
    };
    ListPurposes {
        moderation: accepts(ListPurpose::Moderation, "modlist"),
        curation: accepts(ListPurpose::Curation, "curatelist"),
    }
}

enum ListScope<'a> {
    Owned(&'a str, ListPurposes),
    Muted(&'a str),
    Blocked(&'a str),
}

fn list_page(
    conn: &Connection,
    scope: ListScope<'_>,
    cursor: Option<&str>,
    limit: usize,
) -> XrpcResult<(Vec<GraphRecord>, Option<String>)> {
    let (actor, predicate, moderation, curation) = match scope {
        ListScope::Owned(actor, purposes) => (
            actor,
            "owner_did = ?1",
            purposes.moderation,
            purposes.curation,
        ),
        ListScope::Muted(actor) => (
            actor,
            "uri IN (SELECT list_uri FROM list_mutes WHERE user_did = ?1)",
            true,
            false,
        ),
        ListScope::Blocked(actor) => (
            actor,
            "uri IN (SELECT list_uri FROM list_blocks WHERE owner_did = ?1)",
            true,
            false,
        ),
    };
    let after = cursor
        .map(|cursor| collection_uri(conn, cursor, Collection::List))
        .transpose()?;
    let sql = format!(
        "SELECT {} FROM actor_lists WHERE {predicate}
         AND ((?4 AND purpose = 'app.bsky.graph.defs#modlist') OR
              (?5 AND purpose = 'app.bsky.graph.defs#curatelist'))
         AND (?2 IS NULL OR uri < ?2) ORDER BY uri DESC LIMIT ?3",
        GraphRecord::COLUMNS,
    );
    let mut rows = conn
        .prepare_cached(&sql)?
        .query_map(
            params![actor, after, sql_limit(limit + 1), moderation, curation],
            GraphRecord::read,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cursor = next_cursor(&mut rows, limit, |record| record.uri.clone());
    Ok((rows, cursor))
}

pub(super) async fn get_lists(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ActorPage>,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let purposes = list_purposes(raw.as_deref());
    let limit = Page::checked_limit(query.limit)?;
    state
        .db
        .read(move |conn| {
            let actor = require_actor(conn, &query.actor)?;
            let (lists, cursor) = list_page(
                conn,
                ListScope::Owned(&actor.did, purposes),
                query.cursor.as_deref(),
                limit,
            )?;
            let items = lists
                .iter()
                .map(|list| {
                    ListView {
                        conn,
                        config: &state.config,
                        list,
                        viewer: viewer.as_deref(),
                    }
                    .full()
                })
                .collect::<rusqlite::Result<_>>()?;
            Ok(Json(page_result("lists", items, cursor)))
        })
        .await
}

pub(super) async fn get_lists_with_membership(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ActorPage>,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let purposes = list_purposes(raw.as_deref());
    let limit = Page::checked_limit(query.limit)?;
    state
        .db
        .read(move |conn| {
            let subject = require_actor(conn, &query.actor)?;
            let (lists, cursor) = list_page(
                conn,
                ListScope::Owned(&viewer, purposes),
                query.cursor.as_deref(),
                limit,
            )?;
            let items = lists
                .iter()
                .map(|list| {
                    let view = ListView {
                        conn,
                        config: &state.config,
                        list,
                        viewer: Some(&viewer),
                    };
                    let mut item = json!({"list": view.full()?});
                    if let Some(membership) =
                        view.members(Some(&subject.did), None, 1, false)?.pop()
                    {
                        item["listItem"] = json!(membership);
                    }
                    Ok(item)
                })
                .collect::<rusqlite::Result<_>>()?;
            Ok(Json(page_result("listsWithMembership", items, cursor)))
        })
        .await
}

async fn moderated_lists(
    state: AppState,
    headers: HeaderMap,
    page: Page,
    muted: bool,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let limit = Page::checked_limit(page.limit)?;
    state
        .db
        .read(move |conn| {
            let scope = if muted {
                ListScope::Muted(&viewer)
            } else {
                ListScope::Blocked(&viewer)
            };
            let (lists, cursor) = list_page(conn, scope, page.cursor.as_deref(), limit)?;
            let items = lists
                .iter()
                .map(|list| {
                    ListView {
                        conn,
                        config: &state.config,
                        list,
                        viewer: Some(&viewer),
                    }
                    .full()
                })
                .collect::<rusqlite::Result<_>>()?;
            Ok(Json(page_result("lists", items, cursor)))
        })
        .await
}

pub(super) async fn get_list_mutes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> XrpcResult<Json<Value>> {
    moderated_lists(state, headers, page, true).await
}

pub(super) async fn get_list_blocks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> XrpcResult<Json<Value>> {
    moderated_lists(state, headers, page, false).await
}

#[derive(Deserialize)]
pub(super) struct ListInput {
    list: String,
}

pub(super) async fn mute_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ListInput>,
) -> XrpcResult<StatusCode> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    state
        .db
        .write(move |conn| {
            let list = require_list(conn, &input.list, Some(ListPurpose::Moderation))?;
            conn.execute(
                "INSERT INTO list_mutes(user_did, list_uri) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
                params![viewer, list.uri],
            )?;
            Ok(StatusCode::OK)
        })
        .await
}

pub(super) async fn unmute_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<ListInput>,
) -> XrpcResult<StatusCode> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    state
        .db
        .write(move |conn| {
            let list = collection_uri(conn, &input.list, Collection::List)?;
            conn.execute(
                "DELETE FROM list_mutes WHERE user_did = ?1 AND list_uri = ?2",
                params![viewer, list],
            )?;
            Ok(StatusCode::OK)
        })
        .await
}
