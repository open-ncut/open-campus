mod preferences;
mod push;
mod system_notice;
pub(crate) use preferences::subscription_allowed_sql;
pub(super) use push::{ChatEventKind, queue_chat_event};
pub(super) use system_notice::send_system_notice;
pub(crate) use system_notice::{SystemNoticeRequest, dispatch_system_notice};

use super::{
    XrpcError, XrpcResult,
    actor::parse_multi_param,
    auxiliary,
    pagination::{Page, sql_limit},
};
use crate::{
    auth::AuthViewer,
    state::AppState,
    views::{build_profile_basic, get_post_by_uri, get_user_by_actor, try_build_post_view},
};
use axum::{
    Json, Router,
    extract::{Query, RawQuery, State},
    http::StatusCode,
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) fn routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/xrpc/app.bsky.notification.putPreferencesV2",
            post(preferences::put),
        )
        .route(
            "/xrpc/app.bsky.notification.putActivitySubscription",
            post(preferences::put_subscription),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_write,
        ))
        .route(
            "/xrpc/app.bsky.notification.getPreferences",
            get(preferences::get),
        )
        .route(
            "/xrpc/app.bsky.notification.listActivitySubscriptions",
            get(preferences::list_subscriptions),
        )
        .route("/xrpc/app.bsky.notification.getUnreadCount", get(unread))
        .route("/xrpc/app.bsky.notification.listNotifications", get(list))
        .route("/xrpc/app.bsky.notification.updateSeen", post(update_seen))
        .route(
            "/xrpc/app.bsky.notification.getGroupedNotifications",
            get(grouped),
        )
        .merge(push::routes(state))
}

// Match SQL preference keys to reasons from local and historical notifications.
fn candidates_sql() -> String {
    let excluded = crate::views::visibility::muted_or_blocked_actors_sql(":viewer");
    format!(
        "
    SELECT n.*, k.preferences,
        EXISTS(SELECT 1 FROM follows WHERE follower_did = :viewer
                                     AND followee_did = n.author_did) AS following,
        CASE n.reason
          WHEN 'subscribed-post' THEN 'subscribedPost'
          WHEN 'starterpack-joined' THEN 'starterpackJoined'
          WHEN 'like-via-repost' THEN 'likeViaRepost'
          WHEN 'repost-via-repost' THEN 'repostViaRepost'
          WHEN 'system-notice' THEN 'systemNotice'
          ELSE n.reason END AS channel
    FROM notifications n
    LEFT JOIN users a ON a.did = n.author_did
    LEFT JOIN notification_settings k ON k.user_did = n.recipient_did
    LEFT JOIN posts related ON related.uri = n.reason_subject
    LEFT JOIN posts origin ON origin.uri = n.record_uri
    WHERE n.recipient_did = :viewer
      AND (n.reason = 'system-notice' OR (a.did IS NOT NULL AND a.lifecycle_state <> 'deactivated'))
      AND n.author_did NOT IN ({excluded})
      AND NOT EXISTS (
        SELECT 1 FROM thread_mutes t WHERE t.user_did = :viewer
         AND t.root_uri = COALESCE(related.reply_root_uri, related.uri, origin.reply_root_uri, origin.uri)
      )"
    )
}

const VISIBLE: &str = "
    COALESCE(json_extract(preferences, '$.' || channel || '.list'), 1)
    AND (COALESCE(json_extract(preferences, '$.' || channel || '.include'), 'all') = 'all' OR following)";

fn seen_at(conn: &Connection, viewer: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT seen_at FROM notification_settings WHERE user_did = ?1",
        [viewer],
        |r| r.get(0),
    )
    .optional()
    .map(Option::flatten)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeenAt {
    seen_at: Option<DateTime<Utc>>,
}

async fn unread(
    State(state): State<AppState>,
    AuthViewer(viewer): AuthViewer,
    Query(query): Query<SeenAt>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .read(move |conn| {
            let since = query.seen_at.map(|d| d.to_rfc3339());
            let candidates = candidates_sql();
            let count: i64 = conn.query_row(
                &format!(
                    "WITH candidates AS ({candidates})
                SELECT count(*) FROM candidates WHERE {VISIBLE} AND is_read = 0
                AND (:since IS NULL OR julianday(created_at) > julianday(:since))"
                ),
                named_params! {":viewer": viewer, ":since": since},
                |r| r.get(0),
            )?;
            Ok(Json(json!({"count": count})))
        })
        .await
}

async fn update_seen(
    State(state): State<AppState>,
    AuthViewer(viewer): AuthViewer,
    Json(input): Json<SeenAt>,
) -> XrpcResult<StatusCode> {
    let seen = input
        .seen_at
        .unwrap_or_else(Utc::now)
        .min(Utc::now())
        .to_rfc3339();
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO notification_settings(user_did, seen_at) VALUES (?1, ?2)
             ON CONFLICT(user_did) DO UPDATE SET seen_at = excluded.seen_at
             WHERE seen_at IS NULL OR julianday(seen_at) < julianday(excluded.seen_at)",
                params![viewer, seen],
            )?;
            tx.execute(
                "UPDATE notifications SET is_read = 1 WHERE recipient_did = ?1 AND is_read = 0
              AND julianday(created_at) <= julianday(?2)",
                params![viewer, seen],
            )?;
            tx.commit()?;
            Ok(StatusCode::NO_CONTENT)
        })
        .await
}

struct Notification {
    id: i64,
    author: String,
    reason: String,
    subject: Option<String>,
    uri: String,
    cid: String,
    record: Value,
    read: bool,
    indexed_at: String,
}

const COLUMNS: &str = "id, author_did, reason, reason_subject, record_uri, record_cid, record_json, is_read, created_at";

impl Notification {
    fn load(row: &Row<'_>) -> rusqlite::Result<Self> {
        let id: i64 = row.get(0)?;
        let reason: String = row.get(2)?;
        let record_raw: String = row.get(6)?;
        let record = match serde_json::from_str(&record_raw) {
            Ok(value) => value,
            Err(err) if reason == system_notice::SYSTEM_NOTICE_REASON => {
                tracing::warn!(
                    notification_id = id,
                    %err,
                    "ignoring malformed system-notice record_json"
                );
                Value::Null
            }
            Err(err) => {
                return Err(rusqlite::Error::FromSqlConversionFailure(
                    6,
                    rusqlite::types::Type::Text,
                    Box::new(err),
                ));
            }
        };
        Ok(Self {
            id,
            author: row.get(1)?,
            reason,
            subject: row.get(3)?,
            uri: row.get(4)?,
            cid: row.get(5)?,
            record,
            read: row.get(7)?,
            indexed_at: row.get(8)?,
        })
    }
}

fn cursor(cursor: Option<&str>) -> XrpcResult<Option<(String, i64)>> {
    cursor
        .map(|raw| {
            let (at, id) = raw.split_once('|').unwrap_or_default();
            if DateTime::parse_from_rfc3339(at).is_ok()
                && let Ok(id) = id.parse()
            {
                return Ok((at.to_owned(), id));
            }
            Err(XrpcError::bad_request("Invalid notification cursor"))
        })
        .transpose()
}

async fn list(
    State(state): State<AppState>,
    AuthViewer(viewer): AuthViewer,
    Query(page): Query<Page>,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let limit = Page::checked_limit(page.limit)?;
    let after = cursor(page.cursor.as_deref())?;
    let reasons = parse_multi_param(raw.as_deref(), "reasons");
    state
        .db
        .read(move |conn| {
            let candidates = candidates_sql();
            let mut stmt = conn.prepare(&format!(
                "WITH candidates AS ({candidates})
             SELECT {COLUMNS} FROM candidates WHERE {VISIBLE}
               AND (:at IS NULL OR (julianday(created_at), id) < (julianday(:at), :id))
               AND (:reasons = '[]' OR reason IN (SELECT value FROM json_each(:reasons)))
             ORDER BY julianday(created_at) DESC, id DESC LIMIT :limit"
            ))?;
            let (at, id) = after.unzip();
            let mut rows = stmt.query_map(named_params! {
            ":viewer": viewer, ":at": at, ":id": id, ":reasons": json!(reasons).to_string(),
            ":limit": sql_limit(limit + 1),
        }, Notification::load)?.collect::<rusqlite::Result<Vec<_>>>()?;
            let next = super::pagination::next_cursor(&mut rows, limit, |r| {
                format!("{}|{}", r.indexed_at, r.id)
            });
            let mut notifications = Vec::with_capacity(rows.len());
            for row in rows {
                let author = match get_user_by_actor(conn, &row.author)? {
                    Some(user) => json!(build_profile_basic(
                        conn,
                        &state.config,
                        &user,
                        Some(&viewer),
                    )),
                    None if row.reason == system_notice::SYSTEM_NOTICE_REASON => json!({
                        "did": row.author,
                        "handle": state.config.service_handle(),
                        "labels": [],
                    }),
                    None => return Err(rusqlite::Error::QueryReturnedNoRows.into()),
                };
                let mut view = json!({
                    "uri": row.uri, "cid": row.cid,
                    "author": author,
                    "reason": row.reason, "record": row.record, "isRead": row.read,
                    "indexedAt": row.indexed_at, "labels": [],
                });
                if let Some(subject) = row.subject {
                    view["reasonSubject"] = json!(subject);
                }
                notifications.push(view);
            }
            Ok(Json(page_response(
                conn,
                &viewer,
                json!({"notifications": notifications}),
                next,
            )?))
        })
        .await
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Feed {
    #[default]
    All,
    PeopleIFollow,
    Conversations,
    Followers,
    Activity,
}

impl Feed {
    fn condition(&self) -> &'static str {
        match self {
            Self::All => "1",
            Self::PeopleIFollow => "following",
            Self::Conversations => "reason IN ('reply', 'quote', 'mention')",
            Self::Followers => "reason = 'follow'",
            Self::Activity => "reason = 'subscribed-post'",
        }
    }
}

#[derive(Deserialize)]
struct GroupQuery {
    limit: Option<usize>,
    cursor: Option<String>,
    #[serde(default)]
    feed: Feed,
}

async fn grouped(
    State(state): State<AppState>,
    AuthViewer(viewer): AuthViewer,
    Query(query): Query<GroupQuery>,
) -> XrpcResult<Json<Value>> {
    let limit = query.limit.unwrap_or(30);
    if !(1..=50).contains(&limit) {
        return Err(XrpcError::bad_request("Limit must be between 1 and 50"));
    }
    let (at, id) = cursor(query.cursor.as_deref())?.unzip();
    let group_follows = !matches!(query.feed, Feed::Followers);
    state.db.read(move |conn| {
        // Partition by day and subject, so a group does not grow forever or span pages.
        let candidates = candidates_sql();
        let mut stmt = conn.prepare(&format!(
            "WITH candidates AS ({candidates}),
             visible AS (
                 SELECT *, CASE
                    WHEN reason IN ('like','repost') THEN reason || '|' || date(created_at) || '|' || reason_subject
                    WHEN reason = 'follow' AND :group_follows THEN reason || '|' || date(created_at)
                    ELSE CAST(id AS TEXT) END AS group_key
                 FROM candidates
                 WHERE {VISIBLE} AND ({})
                    AND reason IN ('like','repost','follow','reply','mention','quote','subscribed-post','starterpack-joined','verified','unverified','system-notice')
             ),
             ranked AS (
                 SELECT *, row_number() OVER newest AS pos, first_value(id) OVER newest AS group_id,
                     count(*) OVER (PARTITION BY group_key) AS total,
                     min(is_read) OVER (PARTITION BY group_key) AS group_read
                 FROM visible WINDOW newest AS (
                    PARTITION BY group_key ORDER BY julianday(created_at) DESC, id DESC
                 )
             ), page AS (
                 SELECT group_id, created_at AS newest_at FROM ranked WHERE pos = 1
                   AND (:at IS NULL OR (julianday(created_at), id) < (julianday(:at), :id))
                 ORDER BY julianday(created_at) DESC, id DESC LIMIT :limit
             )
             SELECT {COLUMNS}, ranked.group_id, total, group_read
             FROM ranked JOIN page USING (group_id) WHERE pos <= 10
             ORDER BY julianday(page.newest_at) DESC, ranked.group_id DESC, pos",
            query.feed.condition(),
        ))?;
        let mut rows = stmt.query(named_params! {
            ":viewer": viewer, ":at": at, ":id": id, ":limit": sql_limit(limit + 1),
            ":group_follows": group_follows,
        })?;
        let mut groups: Vec<Group> = Vec::new();
        while let Some(row) = rows.next()? {
            let id = row.get(9)?;
            let item = Notification::load(row)?;
            if let Some(group) = groups.last_mut().filter(|g| g.id == id) {
                group.items.push(item);
            } else {
                groups.push(Group { id, count: row.get(10)?, read: row.get(11)?, items: vec![item] });
            }
        }
        let next = super::pagination::next_cursor(&mut groups, limit, |g| {
            format!("{}|{}", g.items[0].indexed_at, g.id)
        });
        let mut views = RelatedViews { conn, cfg: &state.config, viewer: &viewer, items: BTreeMap::new() };
        let mut rendered = Vec::with_capacity(groups.len());
        for group in &groups {
            if let Some(view) = group.render(&mut views)? {
                rendered.push(view);
            }
        }
        Ok(Json(page_response(conn, &viewer, json!({
            "groups": rendered, "relatedViews": views.items.into_values().collect::<Vec<_>>(),
        }), next)?))
    }).await
}

fn page_response(
    conn: &Connection,
    viewer: &str,
    mut response: Value,
    cursor: Option<String>,
) -> rusqlite::Result<Value> {
    if let Some(cursor) = cursor {
        response["cursor"] = json!(cursor);
    }
    if let Some(seen) = seen_at(conn, viewer)? {
        response["seenAt"] = json!(seen);
    }
    Ok(response)
}

struct Group {
    id: i64,
    count: i64,
    read: bool,
    items: Vec<Notification>,
}

impl Group {
    fn render(&self, views: &mut RelatedViews<'_>) -> XrpcResult<Option<Value>> {
        let first = &self.items[0];
        let namespace = "app.bsky.notification.getGroupedNotifications";
        let kind = match first.reason.as_str() {
            "like" | "repost" | "follow" => {
                let mut items = Vec::new();
                for item in &self.items {
                    views.profile(&item.author)?;
                    items.push(json!({"actor": item.author}));
                }
                let mut kind =
                    json!({"$type": format!("{namespace}#{}Group", first.reason), "items": items});
                if let Some(subject) = &first.subject {
                    views.post(subject)?;
                    kind["post"] = json!(subject);
                }
                kind
            }
            "starterpack-joined" => {
                views.profile(&first.author)?;
                let pack = first.subject.as_deref().unwrap_or_default();
                views.starter_pack(pack)?;
                json!({"$type": format!("{namespace}#starterPackJoinedNotification"),
                       "actor": first.author, "starterPack": pack})
            }
            "subscribed-post" => {
                views.profile(&first.author)?;
                views.post(&first.uri)?;
                let mut item = json!({"actor": first.author, "post": first.uri});
                if let Some(subject) = &first.subject {
                    views.post(subject)?;
                    item["parent"] = json!(subject);
                }
                json!({"$type": format!("{namespace}#subscribedPostGroup"), "items": [item]})
            }
            reason @ ("verified" | "unverified") => {
                views.profile(&first.author)?;
                json!({
                    "$type": format!("{namespace}#{reason}Notification"),
                    "actor": first.author,
                })
            }
            "system-notice" => {
                let Some(notice) = system_notice::parse_record(&first.record) else {
                    tracing::warn!(
                        notification_id = first.id,
                        "skipping system-notice with invalid record_json"
                    );
                    return Ok(None);
                };
                let mut kind = json!({
                    "$type": format!("{namespace}#systemNoticeNotification"),
                    "title": notice.title,
                    "body": notice.body,
                    "level": notice.level.as_str(),
                });
                if let Some(url) = notice.url {
                    kind["url"] = json!(url);
                }
                kind
            }
            reason => {
                views.post(&first.uri)?;
                let mut kind = json!({"$type": format!("{namespace}#{reason}Notification"), "post": first.uri});
                if let Some(subject) = &first.subject {
                    views.post(subject)?;
                    kind["parent"] = json!(subject);
                }
                kind
            }
        };
        Ok(Some(json!({
            "id": self.id.to_string(), "isRead": self.read, "count": self.count,
            "indexedAt": first.indexed_at, "kind": kind,
        })))
    }
}

struct RelatedViews<'a> {
    conn: &'a Connection,
    cfg: &'a crate::config::Config,
    viewer: &'a str,
    items: BTreeMap<String, Value>,
}

impl RelatedViews<'_> {
    fn profile(&mut self, did: &str) -> XrpcResult<()> {
        if !self.items.contains_key(did)
            && let Some(user) = get_user_by_actor(self.conn, did)?
        {
            let mut view = json!(build_profile_basic(
                self.conn,
                self.cfg,
                &user,
                Some(self.viewer)
            ));
            view["$type"] = json!("app.bsky.actor.defs#profileViewBasic");
            self.items.insert(did.to_owned(), view);
        }
        Ok(())
    }

    fn starter_pack(&mut self, uri: &str) -> XrpcResult<()> {
        if !self.items.contains_key(uri)
            && let Some(view) =
                super::graph::starter_pack_view_basic(self.conn, self.cfg, uri, Some(self.viewer))?
        {
            self.items.insert(uri.to_owned(), view);
        }
        Ok(())
    }

    fn post(&mut self, uri: &str) -> XrpcResult<()> {
        if self.items.contains_key(uri) {
            return Ok(());
        }
        let view = if let Some(post) = get_post_by_uri(self.conn, uri)? {
            if let Some(blocked) = crate::views::visibility::blocked_post(
                self.conn,
                self.cfg,
                Some(self.viewer),
                &post,
            )? {
                json!(blocked)
            } else {
                let mut view = try_build_post_view(self.conn, self.cfg, &post, Some(self.viewer))?;
                view["$type"] = json!("app.bsky.feed.defs#postView");
                view
            }
        } else {
            json!({"$type": "app.bsky.feed.defs#notFoundPost", "uri": uri, "notFound": true})
        };
        self.items.insert(uri.to_owned(), view);
        Ok(())
    }
}

pub(crate) fn add_subscription_state(
    conn: &Connection,
    did: &str,
    viewer: Option<&str>,
    view: &mut crate::views::ProfileView,
) -> rusqlite::Result<()> {
    let allow = auxiliary::find(conn, did, auxiliary::NOTIFICATION_DECLARATION, "self")?;
    let policy = allow
        .as_ref()
        .and_then(|(_, record)| record["allowSubscriptions"].as_str())
        .unwrap_or("followers");
    view.associated.get_or_insert_with(|| json!({}))["activitySubscription"] =
        json!({"allowSubscriptions": policy});
    if let Some(viewer) = viewer {
        let activity = conn.query_row(
            "SELECT post, reply FROM activity_subscriptions WHERE user_did = ?1 AND subject_did = ?2",
            params![viewer, did], |row| Ok(json!({"post": row.get::<_, bool>(0)?, "reply": row.get::<_, bool>(1)?})),
        ).optional()?;
        if let Some(activity) = activity {
            view.viewer["activitySubscription"] = activity;
        }
    }
    Ok(())
}
