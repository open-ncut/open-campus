mod chat_events;

use super::{candidates_sql, system_notice};
use crate::{
    auth::{extract_bearer, require_primary_session_did},
    security::{limit_write, valid_token},
    state::AppState,
    views::visibility::actors_blocked,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{Next, from_fn_with_state},
    response::Response,
    routing::post,
};
pub(in crate::xrpc) use chat_events::{ChatEventKind, queue_chat_event};
use rusqlite::{Connection, OptionalExtension, named_params, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

pub(super) fn routes(state: &AppState) -> Router<AppState> {
    let devices = Router::new()
        .route("/xrpc/app.bsky.notification.registerPush", post(register))
        .route(
            "/xrpc/app.bsky.notification.unregisterPush",
            post(unregister),
        )
        .route_layer(from_fn_with_state(state.clone(), limit_write));
    let worker = Router::new()
        .route("/internal/push/lease", post(lease))
        .route("/internal/push/finish", post(finish))
        .route_layer(from_fn_with_state(state.clone(), authorize_worker));
    devices.merge(worker)
}

async fn authorize_worker(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> XrpcResult<Response> {
    let expected = worker_token(&state)?;
    if !extract_bearer(req.headers()).is_some_and(|actual| valid_token(expected, actual)) {
        return Err(XrpcError::unauthorized("Push worker token required"));
    }
    Ok(next.run(req).await)
}

fn worker_token(state: &AppState) -> XrpcResult<&str> {
    state
        .config
        .push_worker_token
        .as_deref()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| XrpcError::service_unavailable("Native push is not configured"))
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Platform {
    Ios,
    Android,
}

impl Platform {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ios => "ios",
            Self::Android => "android",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceInput {
    service_did: String,
    app_id: String,
    platform: Platform,
    token: String,
    #[serde(default)]
    age_restricted: bool,
}

impl DeviceInput {
    fn validate(&mut self, state: &AppState) -> XrpcResult<()> {
        if self.service_did != state.config.service_did {
            return Err(XrpcError::bad_request(
                "Push service must be this site's DID",
            ));
        }
        if self.app_id.is_empty()
            || self.app_id.len() > 160
            || !self
                .app_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(XrpcError::bad_request("Invalid push application ID"));
        }
        let valid_token = match self.platform {
            Platform::Ios => {
                (32..=256).contains(&self.token.len())
                    && self.token.len().is_multiple_of(2)
                    && self.token.bytes().all(|b| b.is_ascii_hexdigit())
            }
            Platform::Android => {
                (20..=4096).contains(&self.token.len())
                    && self
                        .token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b))
            }
        };
        if !valid_token {
            return Err(XrpcError::bad_request("Invalid device push token"));
        }
        if matches!(self.platform, Platform::Ios) {
            self.token.make_ascii_lowercase();
        }
        Ok(())
    }
}

fn validate_device(
    state: &AppState,
    headers: &HeaderMap,
    input: &mut DeviceInput,
) -> XrpcResult<String> {
    let did = require_primary_session_did(headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    worker_token(state)?;
    input.validate(state)?;
    Ok(did)
}

async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut input): Json<DeviceInput>,
) -> XrpcResult<StatusCode> {
    let did = validate_device(&state, &headers, &mut input)?;
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "DELETE FROM push_devices WHERE did = ?1 AND registered_at < unixepoch() - 2592000",
                [&did],
            )?;
            tx.execute(
            "INSERT INTO push_devices(did, platform, app_id, token, age_restricted, registered_at)
             VALUES (?1, ?2, ?3, ?4, ?5, unixepoch())
             ON CONFLICT(did, platform, app_id, token) DO UPDATE SET
               age_restricted = excluded.age_restricted, registered_at = excluded.registered_at,
               generation = generation + 1",
            params![did, input.platform.as_str(), input.app_id, input.token, input.age_restricted],
        )?;
            tx.execute(
                "DELETE FROM push_devices WHERE did = ?1 AND id NOT IN (
                SELECT id FROM push_devices WHERE did = ?1
                 ORDER BY registered_at DESC, id DESC LIMIT 32
             )",
                [&did],
            )?;
            tx.commit()?;
            Ok(StatusCode::NO_CONTENT)
        })
        .await
}

async fn unregister(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut input): Json<DeviceInput>,
) -> XrpcResult<StatusCode> {
    let did = validate_device(&state, &headers, &mut input)?;
    state.db.write(move |conn| {
        conn.execute(
            "DELETE FROM push_devices WHERE did = ?1 AND platform = ?2 AND app_id = ?3 AND token = ?4",
            params![did, input.platform.as_str(), input.app_id, input.token],
        )?;
        Ok(StatusCode::NO_CONTENT)
    }).await
}

#[derive(Deserialize)]
struct LeaseInput {
    platform: Platform,
    app_id: String,
}

#[derive(Serialize)]
struct Job {
    id: i64,
    lease: String,
    token: String,
    data: BTreeMap<&'static str, String>,
}

struct Candidate {
    id: i64,
    token: String,
    did: String,
    notification: Option<i64>,
    message: Option<i64>,
    moderation_event: Option<i64>,
    chat_event: Option<i64>,
    age_restricted: bool,
    generation: i64,
}

async fn lease(
    State(state): State<AppState>,
    Json(input): Json<LeaseInput>,
) -> XrpcResult<Json<Option<Job>>> {
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM push_deliveries WHERE created_at < unixepoch() - 86400 OR (attempts >= 10 AND ready_at <= unixepoch())", [])?;
        tx.execute("DELETE FROM push_devices WHERE registered_at < unixepoch() - 2592000", [])?;
        let candidates = {
            let mut statement = tx.prepare(
                "SELECT q.id, d.token, d.did, q.notification_id, q.message_seq, q.moderation_event_id,
                        q.chat_event_seq, d.age_restricted, d.generation
                 FROM push_deliveries q JOIN push_devices d ON d.id = q.device_id
                 WHERE d.platform = ?1 AND d.app_id = ?2 AND q.ready_at <= unixepoch()
                 ORDER BY q.ready_at, q.id LIMIT 32",
            )?;
            statement.query_map(params![input.platform.as_str(), input.app_id], |r| Ok(Candidate {
                id: r.get(0)?, token: r.get(1)?, did: r.get(2)?, notification: r.get(3)?,
                message: r.get(4)?, moderation_event: r.get(5)?, chat_event: r.get(6)?,
                age_restricted: r.get(7)?, generation: r.get(8)?,
            }))?.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut result = None;
        for candidate in candidates {
            if let Some(data) = payload(&tx, &candidate)? {
                let lease = Uuid::new_v4().to_string();
                tx.execute(
                    "UPDATE push_deliveries SET lease = ?2, lease_generation = ?3,
                        attempts = attempts + 1, ready_at = unixepoch() + 120 WHERE id = ?1",
                    params![candidate.id, lease, candidate.generation],
                )?;
                result = Some(Job { id: candidate.id, lease, token: candidate.token, data });
                break;
            }
            tx.execute("DELETE FROM push_deliveries WHERE id = ?1", [candidate.id])?;
        }
        tx.commit()?;
        Ok(Json(result))
    }).await
}

fn payload(
    conn: &Connection,
    job: &Candidate,
) -> rusqlite::Result<Option<BTreeMap<&'static str, String>>> {
    let active: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE did = ?1 AND lifecycle_state = 'active' AND account_type = 'active')",
        [&job.did], |r| r.get(0),
    )?;
    if !active {
        return Ok(None);
    }

    if let Some(event) = job.chat_event.filter(|_| !job.age_restricted) {
        return chat_events::payload(conn, event, &job.did);
    }

    if let Some(id) = job.moderation_event {
        let pending: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM moderation_inbox_push_events WHERE id = ?1 AND owner_did = ?2)",
            params![id, job.did],
            |row| row.get(0),
        )?;
        return Ok(pending.then(|| {
            BTreeMap::from([
                ("reason", "moderation-inbox".to_owned()),
                ("recipientDid", job.did.clone()),
            ])
        }));
    }

    if let Some(id) = job.notification {
        // Read the current preference and visibility state at delivery time.
        let candidates = candidates_sql();
        let row = conn
            .prepare_cached(&format!(
                "WITH candidates AS ({candidates})
             SELECT reason, record_uri, COALESCE(reason_subject, record_uri), record_json FROM candidates
             WHERE id = :id AND is_read = 0 AND COALESCE(json_extract(preferences, '$.' || channel || '.push'), 1)
               AND (COALESCE(json_extract(preferences, '$.' || channel || '.include'), 'all') = 'all' OR following)"
            ))?
            .query_row(named_params! {":viewer": job.did, ":id": id}, |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })
            .optional()?;
        let Some((reason, uri, subject, record_json)) = row else {
            return Ok(None);
        };
        if reason == system_notice::SYSTEM_NOTICE_REASON {
            let Some(notice) = serde_json::from_str::<serde_json::Value>(&record_json)
                .ok()
                .and_then(|value| system_notice::parse_record(&value))
            else {
                tracing::warn!(
                    notification_id = id,
                    "skipping system-notice push with malformed record_json"
                );
                return Ok(None);
            };
            let mut data = BTreeMap::from([
                ("reason", reason),
                ("title", notice.title),
                ("body", notice.body),
                ("level", notice.level.as_str().to_owned()),
                ("recipientDid", job.did.clone()),
            ]);
            if let Some(url) = notice.url {
                data.insert("url", url);
            }
            return Ok(Some(data));
        }
        return Ok(Some(BTreeMap::from([
            ("reason", reason),
            ("uri", uri),
            ("subject", subject),
            ("recipientDid", job.did.clone()),
        ])));
    }

    let Some(seq) = job.message.filter(|_| !job.age_restricted) else {
        return Ok(None);
    };
    let message = conn.prepare_cached(
        "SELECT x.convo_id, x.sender_did FROM chat_messages x
         JOIN chat_members m ON m.convo_id = x.convo_id AND m.did = ?1
         JOIN users sender ON sender.did = x.sender_did AND sender.lifecycle_state = 'active'
         LEFT JOIN chat_notification_preferences p ON p.did = m.did
         LEFT JOIN chat_hidden_messages hidden ON hidden.viewer_did = m.did AND hidden.message_seq = x.seq
         WHERE x.seq = ?2 AND x.body IS NOT NULL AND hidden.message_seq IS NULL
           AND m.status IN ('request', 'accepted') AND m.muted = 0 AND x.seq > MAX(m.read_through, m.visible_after)
           AND COALESCE(json_extract(p.value, CASE m.status WHEN 'request' THEN '$.chatRequest.push' ELSE '$.chat.push' END), 1)
           AND (COALESCE(json_extract(p.value, CASE m.status WHEN 'request' THEN '$.chatRequest.include' ELSE '$.chat.include' END), 'all') = 'all'
                OR EXISTS(SELECT 1 FROM follows WHERE follower_did = m.did AND followee_did = x.sender_did))"
    )?.query_row(params![job.did, seq], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional()?;
    let Some((convo_id, sender)) = message else {
        return Ok(None);
    };
    if actors_blocked(conn, Some(&job.did), &sender)? {
        return Ok(None);
    }
    Ok(Some(BTreeMap::from([
        ("reason", "chat-message".to_owned()),
        ("convoId", convo_id),
        ("messageId", seq.to_string()),
        ("recipientDid", job.did.clone()),
    ])))
}

#[derive(Deserialize)]
struct FinishInput {
    id: i64,
    lease: String,
    result: DeliveryResult,
    retry_after: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum DeliveryResult {
    Sent,
    Retry,
    InvalidToken,
}

async fn finish(
    State(state): State<AppState>,
    Json(input): Json<FinishInput>,
) -> XrpcResult<StatusCode> {
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let owned = tx.query_row(
            "SELECT device_id, lease_generation, attempts FROM push_deliveries
             WHERE id = ?1 AND lease = ?2 AND ready_at > unixepoch()",
            params![input.id, input.lease],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, u32>(2)?)),
        ).optional()?;
        if let Some((device, generation, attempts)) = owned {
            if matches!(input.result, DeliveryResult::InvalidToken) {
                tx.execute("DELETE FROM push_devices WHERE id = ?1 AND generation = ?2", params![device, generation])?;
            }
            if matches!(input.result, DeliveryResult::Sent) || attempts >= 10 {
                tx.execute("DELETE FROM push_deliveries WHERE id = ?1", [input.id])?;
            } else {
                let delay = (20_i64 << attempts.min(7)).max(input.retry_after.unwrap_or(0)).min(3600);
                tx.execute("UPDATE push_deliveries SET lease = NULL, lease_generation = NULL, ready_at = unixepoch() + ?2 WHERE id = ?1", params![input.id, delay])?;
            }
        }
        tx.commit()?;
        Ok(StatusCode::NO_CONTENT)
    }).await
}
