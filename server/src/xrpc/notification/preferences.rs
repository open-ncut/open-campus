use super::viewer;
use crate::{
    state::AppState,
    views::{build_profile_basic, get_user_by_actor, row_to_user},
    xrpc::{
        XrpcError, XrpcResult,
        pagination::{Page, next_cursor, sql_limit},
    },
};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Include {
    #[default]
    All,
    Follows,
}

#[derive(Deserialize, Serialize)]
struct Channels {
    list: bool,
    push: bool,
}

impl Default for Channels {
    fn default() -> Self {
        Self {
            list: true,
            push: true,
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
struct Filterable {
    include: Include,
    #[serde(flatten)]
    channels: Channels,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Preferences {
    like: Filterable,
    quote: Filterable,
    reply: Filterable,
    follow: Filterable,
    repost: Filterable,
    mention: Filterable,
    like_via_repost: Filterable,
    repost_via_repost: Filterable,
    verified: Channels,
    unverified: Channels,
    subscribed_post: Channels,
    starterpack_joined: Channels,
}

fn apply_preferences(conn: &Connection, viewer: &str) -> XrpcResult<Value> {
    let stored: Option<String> = conn
        .query_row(
            "SELECT preferences FROM notification_settings WHERE user_did = ?1",
            [viewer],
            |r| r.get(0),
        )
        .optional()?;
    let mut defaults =
        serde_json::to_value(Preferences::default()).expect("preferences are serializable");
    if let Some(stored) = stored {
        let values: serde_json::Map<String, Value> =
            serde_json::from_str(&stored).map_err(|err| XrpcError::internal(err.to_string()))?;
        for (key, value) in values {
            defaults[key] = value;
        }
    }
    defaults["chat"] = json!({"include": "all", "push": true});
    Ok(json!({"preferences": defaults}))
}

pub(super) async fn get(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer = viewer(&state, &headers)?;
    state
        .db
        .read(move |conn| apply_preferences(conn, &viewer).map(Json))
        .await
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PreferencesPatch {
    like: Option<Filterable>,
    quote: Option<Filterable>,
    reply: Option<Filterable>,
    follow: Option<Filterable>,
    repost: Option<Filterable>,
    mention: Option<Filterable>,
    like_via_repost: Option<Filterable>,
    repost_via_repost: Option<Filterable>,
    verified: Option<Channels>,
    unverified: Option<Channels>,
    subscribed_post: Option<Channels>,
    starterpack_joined: Option<Channels>,
}

pub(super) async fn put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(patch): Json<PreferencesPatch>,
) -> XrpcResult<Json<Value>> {
    let viewer = viewer(&state, &headers)?;
    let mut patch = serde_json::to_value(patch).expect("preferences are serializable");
    patch
        .as_object_mut()
        .expect("preferences are an object")
        .retain(|_, value| !value.is_null());
    state.db.write(move |conn| {
        conn.execute(
            "INSERT INTO notification_settings(user_did, preferences) VALUES (?1, ?2)
             ON CONFLICT(user_did) DO UPDATE SET preferences = json_patch(preferences, excluded.preferences)",
            params![viewer, patch.to_string()],
        )?;
        apply_preferences(conn, &viewer).map(Json)
    }).await
}

#[derive(Deserialize, Serialize)]
struct Activity {
    post: bool,
    reply: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SubscriptionInput {
    subject: String,
    activity_subscription: Activity,
}

pub(crate) fn subscription_allowed_sql(subscriber: &str, subject: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM follows WHERE follower_did = {subscriber} AND followee_did = {subject})
         AND CASE (SELECT json_extract(record_json, '$.allowSubscriptions') FROM aux_records
                   WHERE author_did = {subject} AND collection = 'app.bsky.notification.declaration' AND rkey = 'self')
                WHEN 'none' THEN 0
                WHEN 'mutuals' THEN EXISTS (SELECT 1 FROM follows WHERE follower_did = {subject} AND followee_did = {subscriber})
                ELSE 1 END"
    )
}

pub(super) async fn put_subscription(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SubscriptionInput>,
) -> XrpcResult<Json<Value>> {
    let viewer = viewer(&state, &headers)?;
    state.db.write(move |conn| {
        let did = get_user_by_actor(conn, &input.subject)?
            .ok_or_else(|| XrpcError::not_found("Actor not found"))?.did;
        let activity = input.activity_subscription;
        if !activity.post && !activity.reply {
            conn.execute(
                "DELETE FROM activity_subscriptions WHERE user_did = ?1 AND subject_did = ?2",
                params![viewer, did],
            )?;
            return Ok(Json(json!({"subject": did})));
        }
        let allow = subscription_allowed_sql("?1", "?2");
        let can_subscribe: bool = conn.query_row(
            &format!(
                "SELECT {allow}
                 AND NOT EXISTS (SELECT 1 FROM blocks WHERE
                     (blocker_did = ?2 AND blocked_did = ?1) OR (blocker_did = ?1 AND blocked_did = ?2))
                 AND NOT EXISTS (SELECT 1 FROM list_blocked_actors WHERE
                     (user_did = ?2 AND subject_did = ?1) OR (user_did = ?1 AND subject_did = ?2))"
            ),
            params![viewer, did],
            |r| r.get(0),
        )?;
        if !can_subscribe || viewer == did {
            return Err(XrpcError::bad_request("Actor does not allow this subscription"));
        }
        conn.execute(
            "INSERT INTO activity_subscriptions(user_did, subject_did, post, reply) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(user_did, subject_did) DO UPDATE SET post = excluded.post, reply = excluded.reply",
            params![viewer, did, activity.post, activity.reply],
        )?;
        Ok(Json(json!({"subject": did, "activitySubscription": activity})))
    }).await
}

pub(super) async fn list_subscriptions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> XrpcResult<Json<Value>> {
    let viewer = viewer(&state, &headers)?;
    let limit = Page::checked_limit(page.limit)?;
    state.db.read(move |conn| {
        let mut stmt = conn.prepare(
            "SELECT u.did, u.handle, u.email, u.display_name, u.description, u.avatar_url, u.banner_url, u.created_at
             FROM activity_subscriptions s JOIN users u ON u.did = s.subject_did
             WHERE s.user_did = ?1 AND (?2 IS NULL OR s.subject_did > ?2)
             ORDER BY s.subject_did LIMIT ?3",
        )?;
        let mut users = stmt.query_map(params![viewer, page.cursor, sql_limit(limit + 1)], row_to_user)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let cursor = next_cursor(&mut users, limit, |u| u.did.clone());
        let mut response = json!({
            "subscriptions": users.iter().map(|u| build_profile_basic(conn, &state.config, u, Some(&viewer))).collect::<Vec<_>>()
        });
        if let Some(cursor) = cursor {
            response["cursor"] = json!(cursor);
        }
        Ok(Json(response))
    }).await
}
