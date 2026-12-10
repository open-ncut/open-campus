use super::{GetRecordQuery, read_record, validate_rkey};
use crate::{
    cid::cid_from_bytes,
    state::AppState,
    views::{UserRow, get_user_by_actor},
    xrpc::server::{local_did_doc, verified_handle},
    xrpc::{
        XrpcError, XrpcResult,
        pagination::{Page, next_cursor, sql_limit},
    },
};
use axum::{
    Json,
    extract::{Query, State},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

const POST: &str = "app.bsky.feed.post";
const PROFILE: &str = "app.bsky.actor.profile";

#[derive(Clone, Copy)]
pub(super) enum Interaction {
    Like,
    Repost,
    Follow,
}

impl Interaction {
    pub(super) fn for_collection(collection: &str) -> Option<Self> {
        match collection {
            "app.bsky.feed.like" => Some(Self::Like),
            "app.bsky.feed.repost" => Some(Self::Repost),
            "app.bsky.graph.follow" => Some(Self::Follow),
            _ => None,
        }
    }

    fn table(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Like => (
                "(SELECT uri, rkey, user_did, post_uri, created_at, cid, record_json FROM likes
                  UNION ALL SELECT uri, rkey, user_did, feed_uri, created_at, cid, record_json FROM feed_likes)",
                "user_did", "post_uri",
            ),
            Self::Repost => ("reposts", "user_did", "post_uri"),
            Self::Follow => ("follows", "follower_did", "followee_did"),
        }
    }

    pub(super) fn has_subject(
        self,
        conn: &Connection,
        did: &str,
        subject: &str,
    ) -> rusqlite::Result<bool> {
        let (table, actor, subject_column) = self.table();
        conn.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM {table} WHERE {actor} = ?1 AND {subject_column} = ?2)"
            ),
            params![did, subject],
            |row| row.get(0),
        )
    }

    pub(super) fn record(
        self,
        conn: &Connection,
        repo: &str,
        collection: &str,
        rkey: &str,
    ) -> XrpcResult<Value> {
        let user = require_repo(conn, repo)?;
        let (table, actor, subject) = self.table();
        let (uri, target, created_at, cid, record) = conn.query_row(
            &format!("SELECT uri, {subject}, created_at, cid, record_json FROM {table} WHERE {actor} = ?1 AND rkey = ?2"),
            params![user.did, rkey],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
                     r.get::<_, Option<String>>(3)?, r.get::<_, Option<String>>(4)?)),
        ).optional()?.ok_or_else(|| XrpcError::not_found("Record not found"))?;
        if let (Some(cid), Some(record)) = (cid, record) {
            let value = crate::xrpc::auxiliary::parse_record(&record)?;
            return Ok(json!({"uri": uri, "cid": cid, "value": value}));
        }

        let subject = match self {
            Self::Follow => json!(target),
            _ => {
                let cid: String =
                    conn.query_row("SELECT cid FROM posts WHERE uri = ?1", [&target], |r| {
                        r.get(0)
                    })?;
                json!({"uri": target, "cid": cid})
            }
        };
        let value = json!({"$type": collection, "subject": subject, "createdAt": created_at});
        let cid = cid_from_bytes(value.to_string().as_bytes());
        Ok(json!({"uri": uri, "cid": cid, "value": value}))
    }
}

#[derive(Deserialize)]
pub(in crate::xrpc) struct ListQuery {
    pub(in crate::xrpc) repo: String,
    pub(in crate::xrpc) collection: String,
    #[serde(default)]
    pub(in crate::xrpc) reverse: bool,
    pub(in crate::xrpc) limit: Option<usize>,
    pub(in crate::xrpc) cursor: Option<String>,
}

pub(in crate::xrpc) struct ListContext {
    pub(in crate::xrpc) owner_did: String,
    pub(in crate::xrpc) collection: String,
    pub(in crate::xrpc) cursor: Option<String>,
    pub(in crate::xrpc) fetch_limit: i64,
    pub(in crate::xrpc) op: &'static str,
    pub(in crate::xrpc) order: &'static str,
}

pub(in crate::xrpc) fn require_repo(conn: &Connection, repo: &str) -> XrpcResult<UserRow> {
    get_user_by_actor(conn, repo)?.ok_or_else(|| XrpcError::not_found("Repo not found"))
}

pub(in crate::xrpc) fn list_records_page<T>(
    conn: &Connection,
    query: ListQuery,
    validate_cursor: bool,
    fetch: impl FnOnce(&ListContext) -> XrpcResult<Vec<T>>,
    cursor_key: impl FnOnce(&T) -> String,
    mut view: impl FnMut(&ListContext, T) -> XrpcResult<Value>,
) -> XrpcResult<Value> {
    let limit = Page::checked_limit(query.limit)?;
    if validate_cursor && let Some(cursor) = &query.cursor {
        validate_rkey(cursor).map_err(XrpcError::bad_request)?;
    }
    let owner = require_repo(conn, &query.repo)?;
    let (op, order) = if query.reverse {
        (">", "ASC")
    } else {
        ("<", "DESC")
    };
    let ctx = ListContext {
        owner_did: owner.did,
        collection: query.collection,
        cursor: query.cursor,
        fetch_limit: sql_limit(limit + 1),
        op,
        order,
    };
    let mut rows = fetch(&ctx)?;
    let cursor = next_cursor(&mut rows, limit, cursor_key);
    let records = rows
        .into_iter()
        .map(|row| view(&ctx, row))
        .collect::<XrpcResult<Vec<_>>>()?;
    let mut response = json!({ "records": records });
    if let Some(cursor) = cursor {
        response["cursor"] = json!(cursor);
    }
    Ok(response)
}

pub(super) fn list(conn: &Connection, query: ListQuery) -> XrpcResult<Value> {
    list_records_page(
        conn,
        query,
        true,
        |ctx| {
            if ctx.collection == PROFILE {
                return Ok(if ctx.cursor.is_some() {
                    Vec::new()
                } else {
                    vec!["self".into()]
                });
            }
            let (table, owner_column) = match (
                ctx.collection.as_str(),
                Interaction::for_collection(&ctx.collection),
            ) {
                (POST, _) => ("posts", "author_did"),
                (_, Some(interaction)) => {
                    let (table, owner, _) = interaction.table();
                    (table, owner)
                }
                _ => return Ok(Vec::new()),
            };
            Ok(conn
                .prepare(&format!(
                    "SELECT rkey FROM {table} WHERE {owner_column} = ?1 AND (?2 IS NULL OR rkey {} ?2)
                     ORDER BY rkey {} LIMIT ?3",
                    ctx.op, ctx.order
                ))?
                .query_map(params![ctx.owner_did, ctx.cursor, ctx.fetch_limit], |r| {
                    r.get(0)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        },
        Clone::clone,
        |ctx, rkey| {
            read_record(
                conn,
                &GetRecordQuery {
                    repo: ctx.owner_did.clone(),
                    collection: ctx.collection.clone(),
                    rkey,
                    cid: None,
                },
            )
        },
    )
}

#[derive(Deserialize)]
pub(in crate::xrpc) struct DescribeRepoQuery {
    repo: String,
}

pub(in crate::xrpc) async fn describe_repo(
    State(state): State<AppState>,
    Query(query): Query<DescribeRepoQuery>,
) -> XrpcResult<Json<Value>> {
    state.db.read(move |conn| {
        let user = require_repo(conn, &query.repo)?;
        let doc = local_did_doc(conn, &state.config, &user.did)
            .ok_or_else(|| XrpcError::not_found("DID document not found"))?;
        let collections = collections(conn, &user.did)?;
        let handle_is_correct = verified_handle(conn, &state.config, &user.did, &doc)?.as_deref() == Some(&user.handle);
        Ok(Json(json!({"handle": user.handle, "did": user.did, "didDoc": doc, "collections": collections,
            "handleIsCorrect": handle_is_correct})))
    }).await
}

pub(super) fn collections(conn: &Connection, did: &str) -> rusqlite::Result<Vec<String>> {
    conn.prepare(
            "SELECT collection FROM aux_records WHERE author_did = ?1
             UNION SELECT 'app.bsky.actor.profile' FROM users WHERE did = ?1
             UNION SELECT 'app.bsky.feed.post' WHERE EXISTS (SELECT 1 FROM posts WHERE author_did = ?1)
             UNION SELECT 'app.bsky.feed.like' WHERE EXISTS (SELECT 1 FROM likes WHERE user_did = ?1 UNION ALL SELECT 1 FROM feed_likes WHERE user_did = ?1)
             UNION SELECT 'app.bsky.feed.repost' WHERE EXISTS (SELECT 1 FROM reposts WHERE user_did = ?1)
             UNION SELECT 'app.bsky.graph.follow' WHERE EXISTS (SELECT 1 FROM follows WHERE follower_did = ?1)
             UNION SELECT 'app.bsky.graph.block' WHERE EXISTS (SELECT 1 FROM blocks WHERE blocker_did = ?1)
             UNION SELECT 'app.bsky.graph.list' WHERE EXISTS (SELECT 1 FROM actor_lists WHERE owner_did = ?1)
             UNION SELECT 'app.bsky.graph.listitem' WHERE EXISTS (SELECT 1 FROM list_items WHERE owner_did = ?1)
             UNION SELECT 'app.bsky.graph.listblock' WHERE EXISTS (SELECT 1 FROM list_blocks WHERE owner_did = ?1)
             UNION SELECT 'app.bsky.graph.referencelistoptout' WHERE EXISTS (SELECT 1 FROM reference_list_opt_outs WHERE owner_did = ?1)
             UNION SELECT 'app.bsky.graph.starterpack' WHERE EXISTS (SELECT 1 FROM starter_packs WHERE owner_did = ?1)
             ORDER BY collection",
        )?.query_map([did], |r| r.get::<_, String>(0))?.collect()
}
