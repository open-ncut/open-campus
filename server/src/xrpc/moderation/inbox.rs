mod notices;
mod reports;

use crate::{
    auth::require_primary_session_did,
    security::limit_write,
    state::AppState,
    xrpc::{
        XrpcError, XrpcResult,
        pagination::{Page, sql_limit},
    },
};
use axum::{
    Json, Router,
    extract::{Query, Request, State},
    http::{HeaderMap, HeaderValue, header},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(crate) use notices::{AppealEntry, AppealStatus, list_appeals, load_appeals};
pub(super) use notices::{capture_post, project_action, resolve_appeal};
pub(super) use reports::notify_report_resolved;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PublicModerationAction {
    LabelApplied,
    LabelRemoved,
    ContentRemoved,
    ContentRestored,
}

impl PublicModerationAction {
    pub(super) const AUDIT_TO_PUBLIC_CASE_SQL: &'static str = "CASE action \
        WHEN 'emitLabel' THEN 'labelApplied' \
        WHEN 'negateLabel' THEN 'labelRemoved' \
        WHEN 'takedownPost' THEN 'contentRemoved' \
        WHEN 'restorePost' THEN 'contentRestored' END";

    pub(super) fn from_audit_action(audit_action: &str) -> Option<Self> {
        match audit_action {
            "emitLabel" => Some(Self::LabelApplied),
            "negateLabel" => Some(Self::LabelRemoved),
            "takedownPost" => Some(Self::ContentRemoved),
            "restorePost" => Some(Self::ContentRestored),
            _ => None,
        }
    }

    pub(super) fn from_public_str(raw: &str) -> Option<Self> {
        match raw {
            "labelApplied" => Some(Self::LabelApplied),
            "labelRemoved" => Some(Self::LabelRemoved),
            "contentRemoved" => Some(Self::ContentRemoved),
            "contentRestored" => Some(Self::ContentRestored),
            _ => None,
        }
    }

    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::LabelApplied => "labelApplied",
            Self::LabelRemoved => "labelRemoved",
            Self::ContentRemoved => "contentRemoved",
            Self::ContentRestored => "contentRestored",
        }
    }

    pub(super) const fn scope(self) -> &'static str {
        match self {
            Self::LabelApplied | Self::LabelRemoved => "labelOnly",
            Self::ContentRemoved | Self::ContentRestored => "app",
        }
    }

    pub(super) fn scope_for_public_str(raw: Option<&str>) -> &'static str {
        raw.and_then(Self::from_public_str)
            .map_or("app", Self::scope)
    }

    pub(super) const fn is_reversal(self) -> bool {
        matches!(self, Self::LabelRemoved | Self::ContentRestored)
    }
}

pub(crate) fn routes(state: &AppState) -> Router<AppState> {
    let writes = Router::new()
        .route(
            "/xrpc/tools.ozone.inbox.appealActionedSubject",
            post(notices::appeal),
        )
        .route("/xrpc/tools.ozone.inbox.updateSeen", post(update_seen))
        .route(
            "/xrpc/tools.ozone.inbox.putNotificationPreferences",
            post(put_preferences),
        )
        .route_layer(middleware::from_fn_with_state(state.clone(), limit_write));
    Router::new()
        .route("/xrpc/tools.ozone.inbox.listReports", get(reports::list))
        .route("/xrpc/tools.ozone.inbox.getReport", get(reports::detail))
        .route(
            "/xrpc/tools.ozone.inbox.listActionedSubjects",
            get(notices::list),
        )
        .route(
            "/xrpc/tools.ozone.inbox.getActionedSubject",
            get(notices::detail),
        )
        .route(
            "/xrpc/tools.ozone.inbox.getAccountStatus",
            get(account_status),
        )
        .route("/xrpc/tools.ozone.inbox.getUnreadCount", get(unread_count))
        .route(
            "/xrpc/tools.ozone.inbox.listNotifications",
            get(list_notifications),
        )
        .route(
            "/xrpc/tools.ozone.inbox.getNotificationPreferences",
            get(get_preferences),
        )
        .merge(writes)
        .layer(middleware::from_fn(private_response))
}

async fn private_response(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    response
}

fn viewer(state: &AppState, headers: &HeaderMap, requested: Option<&str>) -> XrpcResult<String> {
    let did = require_primary_session_did(headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    if requested.is_some_and(|requested| requested != did) {
        return Err(XrpcError::not_found("Inbox not found"));
    }
    Ok(did)
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Filter {
    #[default]
    All,
    Pending,
    Resolved,
    Unread,
}

impl Filter {
    fn as_str(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Pending => "pending",
            Self::Resolved => "resolved",
            Self::Unread => "unread",
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum SortField {
    CreatedAt,
    #[default]
    UpdatedAt,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum SortDirection {
    Asc,
    #[default]
    Desc,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    did: Option<String>,
    limit: Option<usize>,
    cursor: Option<String>,
    #[serde(default)]
    filter: Filter,
    #[serde(default)]
    sort_field: SortField,
    #[serde(default)]
    sort_direction: SortDirection,
}

impl ListQuery {
    fn sort_column(&self) -> &'static str {
        match self.sort_field {
            SortField::CreatedAt => "created_at",
            SortField::UpdatedAt => "updated_at",
        }
    }

    fn direction(&self) -> &'static str {
        match self.sort_direction {
            SortDirection::Asc => "ASC",
            SortDirection::Desc => "DESC",
        }
    }

    fn comparison(&self) -> &'static str {
        match self.sort_direction {
            SortDirection::Asc => ">",
            SortDirection::Desc => "<",
        }
    }

    fn cursor(&self) -> XrpcResult<(Option<&str>, i64)> {
        let Some(cursor) = self.cursor.as_deref() else {
            return Ok((None, 0));
        };
        cursor
            .split_once('|')
            .filter(|(at, _)| DateTime::parse_from_rfc3339(at).is_ok())
            .and_then(|(at, id)| {
                id.parse::<i64>()
                    .ok()
                    .filter(|id| *id > 0)
                    .map(|id| (Some(at), id))
            })
            .ok_or_else(|| XrpcError::bad_request("Invalid inbox cursor"))
    }
}

fn id_cursor(cursor: Option<&str>) -> XrpcResult<Option<i64>> {
    cursor
        .map(|cursor| {
            cursor
                .parse()
                .ok()
                .filter(|id| *id > 0)
                .ok_or_else(|| XrpcError::bad_request("Invalid inbox cursor"))
        })
        .transpose()
}

#[derive(Deserialize)]
struct ViewerQuery {
    did: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Section {
    Reports,
    Subjects,
    AccountStatus,
}

impl Section {
    fn key(self) -> &'static str {
        match self {
            Self::Reports => "reports",
            Self::Subjects => "subjects",
            Self::AccountStatus => "accountStatus",
        }
    }

    fn seen_column(self) -> &'static str {
        match self {
            Self::Reports => "reports_seen_at",
            Self::Subjects => "subjects_seen_at",
            Self::AccountStatus => "account_seen_at",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeenInput {
    sections: Vec<Section>,
    seen_at: Option<String>,
}

async fn update_seen(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<SeenInput>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, None)?;
    if input.sections.is_empty() || input.sections.len() > 3 {
        return Err(XrpcError::bad_request(
            "Provide one to three inbox sections",
        ));
    }
    let now = Utc::now();
    let seen = input
        .seen_at
        .as_deref()
        .map(DateTime::parse_from_rfc3339)
        .transpose()
        .map_err(|_| XrpcError::bad_request("Invalid inbox timestamp"))?
        .map_or(now, |seen| seen.with_timezone(&Utc).min(now))
        .to_rfc3339_opts(SecondsFormat::Nanos, true);
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            ensure_settings(&tx, &did)?;
            for section in input.sections {
                let column = section.seen_column();
                tx.execute(
                    &format!(
                        "UPDATE moderation_inbox_settings SET {column} = ?2
                 WHERE did = ?1 AND ({column} IS NULL OR julianday({column}) < julianday(?2))"
                    ),
                    params![did, seen],
                )?;
            }
            tx.commit()?;
            Ok(Json(json!({"seenAt": seen})))
        })
        .await
}

#[derive(Default, Deserialize)]
struct PreferenceInput {
    labels: Option<bool>,
    account: Option<bool>,
    reports: Option<bool>,
}

#[derive(Serialize)]
struct Preferences {
    labels: bool,
    account: bool,
    reports: bool,
}

fn ensure_settings(conn: &Connection, did: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO moderation_inbox_settings(did) VALUES (?1) ON CONFLICT(did) DO NOTHING",
        [did],
    )?;
    Ok(())
}

fn preferences(conn: &Connection, did: &str) -> rusqlite::Result<Preferences> {
    Ok(conn.query_row(
        "SELECT labels_enabled, account_enabled, reports_enabled FROM moderation_inbox_settings WHERE did = ?1",
        [did], |row| Ok(Preferences { labels: row.get(0)?, account: row.get(1)?, reports: row.get(2)? }),
    ).optional()?.unwrap_or(Preferences { labels: true, account: true, reports: true }))
}

async fn get_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ViewerQuery>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, query.did.as_deref())?;
    state
        .db
        .read(move |conn| Ok(Json(json!({"preferences": preferences(conn, &did)?}))))
        .await
}

async fn put_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PreferenceInput>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, None)?;
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        ensure_settings(&tx, &did)?;
        tx.execute(
            "UPDATE moderation_inbox_settings
             SET labels_enabled = COALESCE(?2, labels_enabled), account_enabled = COALESCE(?3, account_enabled),
                 reports_enabled = COALESCE(?4, reports_enabled)
             WHERE did = ?1",
            params![did, input.labels, input.account, input.reports],
        )?;
        let preferences = preferences(&tx, &did)?;
        tx.commit()?;
        Ok(Json(json!({"preferences": preferences})))
    }).await
}

async fn account_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ViewerQuery>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, query.did.as_deref())?;
    let src = state.config.labeler_did();
    state
        .db
        .read(move |conn| {
            let (standing, at): (String, String) = conn
                .query_row(
                    "SELECT COALESCE(s.standing, 'good'), COALESCE(s.updated_at, u.created_at)
             FROM users u LEFT JOIN moderation_inbox_standing s ON s.did = u.did WHERE u.did = ?1",
                    [did],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or_else(|| XrpcError::not_found("Account not found"))?;
            Ok(Json(
                json!({"src":src,"standing": standing,"updatedAt": at}),
            ))
        })
        .await
}

pub(super) fn set_standing(
    conn: &Connection,
    did: &str,
    standing: &str,
    now: &str,
) -> XrpcResult<()> {
    if !matches!(standing, "good" | "warning" | "atRisk") {
        return Err(XrpcError::bad_request("Unknown account standing"));
    }
    let previous: String = conn
        .query_row(
            "SELECT COALESCE(s.standing, 'good') FROM users u
         LEFT JOIN moderation_inbox_standing s ON s.did = u.did WHERE u.did = ?1",
            [did],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| XrpcError::not_found("Account not found"))?;
    if previous != standing {
        conn.execute(
            "INSERT INTO moderation_inbox_standing(did, standing, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(did) DO UPDATE SET standing = excluded.standing, updated_at = excluded.updated_at",
            params![did, standing, now],
        )?;
        conn.execute(
            "INSERT INTO moderation_inbox_events(owner_did, section, reason, target_json, created_at)
             VALUES (?1, 'accountStatus', 'standingChanged', ?2, ?3)",
            params![did, json!({"$type":"tools.ozone.inbox.defs#standingRef",
                "standing": standing, "previousStanding": previous}).to_string(), now],
        )?;
    }
    Ok(())
}

#[derive(Deserialize)]
struct CountQuery {
    did: Option<String>,
    section: Option<Section>,
}

const EVENT_SEEN: &str = "COALESCE(julianday(CASE e.section WHEN 'reports' THEN s.reports_seen_at
    WHEN 'subjects' THEN s.subjects_seen_at ELSE s.account_seen_at END) >= julianday(e.created_at), 0)";

async fn unread_count(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CountQuery>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, query.did.as_deref())?;
    state.db.read(move |conn| {
        let reports: i64 = conn.query_row(
            "SELECT count(*) FROM moderation_reports r
             LEFT JOIN moderation_inbox_settings s ON s.did = r.reporter_did
             WHERE r.reporter_did = ?1 AND r.resolved_at IS NOT NULL
             AND NOT COALESCE(julianday(s.reports_seen_at) >= julianday(r.resolved_at), 0)",
            [&did], |r| r.get(0),
        )?;
        let subjects: i64 = conn.query_row(
            "SELECT count(*) FROM moderation_inbox_notices n
             LEFT JOIN moderation_inbox_settings s ON s.did = n.owner_did
             WHERE n.owner_did = ?1 AND NOT COALESCE(julianday(s.subjects_seen_at) >= julianday(n.updated_at), 0)",
            [&did], |r| r.get(0),
        )?;
        let account: i64 = conn.query_row(
            "SELECT count(*) FROM moderation_inbox_standing a
             LEFT JOIN moderation_inbox_settings s ON s.did = a.did
             WHERE a.did = ?1 AND NOT COALESCE(julianday(s.account_seen_at) >= julianday(a.updated_at), 0)",
            [&did], |r| r.get(0),
        )?;
        let total = match query.section {
            Some(Section::Reports) => reports,
            Some(Section::Subjects) => subjects,
            Some(Section::AccountStatus) => account,
            None => reports + subjects + account,
        };
        Ok(Json(json!({"unreadCounts":{"total":total,"reports":reports,"subjects":subjects,"accountStatus":account}})))
    }).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotificationsQuery {
    did: Option<String>,
    limit: Option<usize>,
    cursor: Option<String>,
    section: Option<Section>,
    #[serde(default)]
    unread_only: bool,
}

async fn list_notifications(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
    Query(query): Query<NotificationsQuery>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, query.did.as_deref())?;
    let before = id_cursor(query.cursor.as_deref())?;
    let limit = Page::checked_limit(query.limit)?;
    let reasons = super::super::actor::parse_multi_param(raw.as_deref(), "reasons");
    state.db.read(move |conn| {
        let mut stmt = conn.prepare(&format!(
            "SELECT e.id, e.reason, e.target_json, e.created_at, {EVENT_SEEN}
             FROM moderation_inbox_events e LEFT JOIN moderation_inbox_settings s ON s.did = e.owner_did
             WHERE e.owner_did = ?1 AND (?2 IS NULL OR e.id < ?2) AND (?3 IS NULL OR e.section = ?3)
             AND (NOT ?4 OR NOT {EVENT_SEEN})
             AND (json_array_length(?5) = 0 OR e.reason IN (SELECT value FROM json_each(?5)))
             ORDER BY e.id DESC LIMIT ?6"
        ))?;
        let mut rows = stmt.query(params![
            did, before, query.section.map(Section::key), query.unread_only, json!(reasons).to_string(), sql_limit(limit + 1)
        ])?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            let target: Value = super::super::auxiliary::parse_record(row.get_ref(2)?.as_str().map_err(|_| rusqlite::Error::InvalidQuery)?)?;
            let id: i64 = row.get(0)?;
            entries.push((id, json!({"id":id,"reason":row.get::<_,String>(1)?,"target":target,
                "createdAt":row.get::<_,String>(3)?,"isRead":row.get::<_,bool>(4)?})));
        }
        let cursor = super::super::pagination::next_cursor(&mut entries, limit, |entry| entry.0.to_string());
        let notifications = entries.into_iter().map(|(_, view)| view).collect();
        Ok(Json(super::super::pagination::page_result(
            "notifications",
            notifications,
            cursor,
        )))
    }).await
}
