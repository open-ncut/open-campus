mod actions;
mod inbox;
pub(super) use actions::take_action;
pub(super) use inbox::{list_appeals, routes as inbox_routes};

use super::{
    XrpcError, XrpcResult,
    pagination::{Page, next_cursor, sql_limit},
    record_uri,
};
use crate::{
    auth::{require_primary_session_did, require_viewer_did},
    state::AppState,
    views::try_resolve_at_uri,
};
use axum::{
    Json,
    extract::{Query, State, rejection::JsonRejection},
    http::HeaderMap,
};
use chrono::Utc;
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

pub(super) fn ensure_post_not_removed(conn: &Connection, uri: &str) -> XrpcResult<()> {
    let removed: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM moderation_inbox_removed_posts WHERE uri = ?1)",
        [uri],
        |row| row.get(0),
    )?;
    if removed {
        return Err(XrpcError::bad_request("Post was removed by moderation"));
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "$type")]
enum Subject {
    #[serde(rename = "com.atproto.admin.defs#repoRef")]
    Repo { did: String },
    #[serde(rename = "com.atproto.repo.strongRef")]
    Record { uri: String, cid: String },
    #[serde(rename = "chat.bsky.convo.defs#convoRef", rename_all = "camelCase")]
    Conversation { did: String, convo_id: String },
    #[serde(rename = "chat.bsky.convo.defs#messageRef", rename_all = "camelCase")]
    Message {
        did: String,
        convo_id: String,
        message_id: String,
    },
}

impl Subject {
    fn normalize(&mut self, conn: &Connection, viewer: &str) -> XrpcResult<()> {
        match self {
            Self::Repo { did } if !record_uri::valid_did(did) => {
                return Err(XrpcError::bad_request("Invalid subject DID"));
            }
            Self::Record { uri, cid } => {
                record_uri::collection(uri)?;
                if cid.trim().is_empty() {
                    return Err(XrpcError::bad_request("Subject CID is required"));
                }
                *uri = try_resolve_at_uri(conn, uri)?;
            }
            Self::Conversation { did, convo_id } => {
                super::chat::validate_report_subject(conn, viewer, convo_id, did, None)?;
            }
            Self::Message {
                did,
                convo_id,
                message_id,
            } => {
                super::chat::validate_report_subject(
                    conn,
                    viewer,
                    convo_id,
                    did,
                    Some(message_id),
                )?;
            }
            _ => {}
        }
        Ok(())
    }

    fn from_row(r: &Row<'_>) -> rusqlite::Result<Self> {
        match r.get::<_, String>("subject_type")?.as_str() {
            "repoRef" => Ok(Self::Repo {
                did: r.get("subject_did")?,
            }),
            "strongRef" => Ok(Self::Record {
                uri: r.get("subject_uri")?,
                cid: r.get("subject_cid")?,
            }),
            "convoRef" => Ok(Self::Conversation {
                did: r.get("subject_did")?,
                convo_id: r.get("subject_convo_id")?,
            }),
            "messageRef" => Ok(Self::Message {
                did: r.get("subject_did")?,
                convo_id: r.get("subject_convo_id")?,
                message_id: r.get("subject_message_id")?,
            }),
            _ => Err(rusqlite::Error::InvalidQuery),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModTool {
    name: String,
    #[serde(rename = "$type", skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    meta: Option<Map<String, Value>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportContent {
    reason_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    subject: Subject,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReportInput {
    #[serde(flatten)]
    content: ReportContent,
    mod_tool: Option<ModTool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report {
    id: i64,
    reported_by: String,
    created_at: String,
    #[serde(flatten)]
    content: ReportContent,
}

pub(super) async fn create_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<ReportInput>, JsonRejection>,
) -> XrpcResult<Json<Report>> {
    let reported_by =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let Json(mut input) = body.map_err(|e| XrpcError::bad_request(e.body_text()))?;
    if matches!(
        input.content.subject,
        Subject::Conversation { .. } | Subject::Message { .. }
    ) {
        require_primary_session_did(&headers, &state.config.jwt_secret)
            .map_err(XrpcError::unauthorized)?;
    }
    if input.content.reason_type.trim().is_empty() {
        return Err(XrpcError::bad_request("reasonType is required"));
    }
    if input
        .content
        .reason
        .as_ref()
        .is_some_and(|s| s.chars().count() > 2000)
    {
        return Err(XrpcError::bad_request("Reason exceeds 2000 characters"));
    }
    let tool = input
        .mod_tool
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| XrpcError::internal(e.to_string()))?;
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        input.content.subject.normalize(&tx, &reported_by)?;
        let (kind, did, uri, cid, convo, message) = match &input.content.subject {
            Subject::Repo { did } => ("repoRef", Some(did), None, None, None, None),
            Subject::Record { uri, cid } => ("strongRef", None, Some(uri), Some(cid), None, None),
            Subject::Conversation { did, convo_id } => ("convoRef", Some(did), None, None, Some(convo_id), None),
            Subject::Message { did, convo_id, message_id } => ("messageRef", Some(did), None, None, Some(convo_id), Some(message_id)),
        };
        let created_at = Utc::now().to_rfc3339();
        let id = tx.query_row(
            "INSERT INTO moderation_reports(reporter_did, subject_type, subject_did, subject_uri,
            subject_cid, reason_type, reason, mod_tool_json, created_at, subject_convo_id, subject_message_id)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) RETURNING id",
            params![
                reported_by,
                kind,
                did,
                uri,
                cid,
                input.content.reason_type,
                input.content.reason,
                tool,
                created_at,
                convo,
                message,
            ],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(Json(Report {
            id,
            reported_by,
            created_at,
            content: input.content,
        }))
    }).await
}

#[derive(Deserialize, Serialize, Default, Copy, Clone)]
#[serde(rename_all = "lowercase")]
enum Status {
    #[default]
    Open,
    Resolved,
    Dismissed,
    All,
}

impl Status {
    fn filter(self) -> Option<&'static str> {
        match self {
            Self::Open => Some("open"),
            Self::Resolved => Some("resolved"),
            Self::Dismissed => Some("dismissed"),
            Self::All => None,
        }
    }
}

#[derive(Deserialize)]
pub(super) struct ReportQuery {
    #[serde(default)]
    status: Status,
    limit: Option<usize>,
    cursor: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AdminReport {
    #[serde(flatten)]
    report: Report,
    status: String,
    mod_tool: Option<ModTool>,
    resolution_note: Option<String>,
    resolved_by: Option<String>,
    resolved_at: Option<String>,
}

fn json_column<T: DeserializeOwned>(row: &Row<'_>, col: &str) -> rusqlite::Result<Option<T>> {
    let index = row.as_ref().column_index(col)?;
    row.get::<_, Option<String>>(index)?
        .map(|raw| {
            serde_json::from_str(&raw).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    index,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })
        })
        .transpose()
}

impl AdminReport {
    fn read(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            report: Report {
                id: r.get("id")?,
                reported_by: r.get("reporter_did")?,
                created_at: r.get("created_at")?,
                content: ReportContent {
                    reason_type: r.get("reason_type")?,
                    reason: r.get("reason")?,
                    subject: Subject::from_row(r)?,
                },
            },
            status: r.get("status")?,
            mod_tool: json_column(r, "mod_tool_json")?,
            resolution_note: r.get("resolution_note")?,
            resolved_by: r.get("resolved_by")?,
            resolved_at: r.get("resolved_at")?,
        })
    }
}

#[derive(Serialize)]
pub(super) struct ReportPage {
    reports: Vec<AdminReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
}

pub(super) async fn list_reports(
    State(state): State<AppState>,
    Query(q): Query<ReportQuery>,
) -> XrpcResult<Json<ReportPage>> {
    let limit = Page::checked_limit(q.limit)?;
    if q.cursor.is_some_and(|id| id <= 0) {
        return Err(XrpcError::bad_request("Invalid report cursor"));
    }
    state
        .db
        .read(move |conn| {
            let status = q.status.filter();
            let filter = if status.is_some() {
                "AND status = ?3"
            } else {
                ""
            };
            let mut stmt = conn.prepare(&format!(
                "SELECT * FROM moderation_reports WHERE id <= ?1 {filter}
                 ORDER BY id DESC LIMIT ?2"
            ))?;
            let upper = q.cursor.map_or(i64::MAX, |id| id - 1);
            let rows = match status {
                Some(status) => stmt.query_map(
                    params![upper, sql_limit(limit + 1), status],
                    AdminReport::read,
                )?,
                None => stmt.query_map(params![upper, sql_limit(limit + 1)], AdminReport::read)?,
            };
            let mut reports = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            let cursor = next_cursor(&mut reports, limit, |r| r.report.id.to_string());
            Ok(Json(ReportPage { reports, cursor }))
        })
        .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuditEntry {
    id: i64,
    actor: String,
    action: String,
    target: String,
    report_id: Option<i64>,
    details: Option<Value>,
    created_at: String,
}

#[derive(Serialize)]
pub(super) struct AuditPage {
    audit: Vec<AuditEntry>,
}

pub(super) async fn audit(
    State(state): State<AppState>,
    Query(q): Query<Page>,
) -> XrpcResult<Json<AuditPage>> {
    let limit = Page::checked_limit(q.limit)?;
    state
        .db
        .read(move |conn| {
            let mut stmt =
                conn.prepare("SELECT * FROM moderation_audit_log ORDER BY id DESC LIMIT ?1")?;
            let audit = stmt
                .query_map([sql_limit(limit)], |r| {
                    Ok(AuditEntry {
                        id: r.get("id")?,
                        actor: r.get("actor")?,
                        action: r.get("action")?,
                        target: r.get("target")?,
                        report_id: r.get("report_id")?,
                        details: json_column(r, "details_json")?,
                        created_at: r.get("created_at")?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Json(AuditPage { audit }))
        })
        .await
}
