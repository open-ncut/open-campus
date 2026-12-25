mod actions;
mod inbox;
pub(super) use actions::take_action;
pub(crate) use actions::{Action, ReportLink, execute_action};
pub(crate) use inbox::{AppealEntry, AppealStatus, load_appeals};
pub(super) use inbox::{list_appeals, routes as inbox_routes};

use super::{
    XrpcError, XrpcResult,
    pagination::{Page, next_cursor, sql_limit},
    record_uri,
};
use crate::{
    auth::{AuthViewer, require_primary_session_did},
    state::AppState,
    views::try_resolve_at_uri,
};
use axum::{
    Json,
    extract::{Query, State, rejection::JsonRejection},
    http::HeaderMap,
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, Row, params};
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
pub(crate) enum Subject {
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
pub(crate) struct ReportContent {
    pub(crate) reason_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
    pub(crate) subject: Subject,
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
pub(crate) struct Report {
    pub(crate) id: i64,
    pub(crate) reported_by: String,
    pub(crate) created_at: String,
    #[serde(flatten)]
    pub(crate) content: ReportContent,
}

pub(super) async fn create_report(
    State(state): State<AppState>,
    AuthViewer(reported_by): AuthViewer,
    headers: HeaderMap,
    body: Result<Json<ReportInput>, JsonRejection>,
) -> XrpcResult<Json<Report>> {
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

#[derive(Deserialize, Serialize, Default, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    #[default]
    Open,
    Resolved,
    Dismissed,
    All,
}

impl Status {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resolved => "resolved",
            Self::Dismissed => "dismissed",
            Self::All => "all",
        }
    }

    pub(crate) fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "resolved" => Self::Resolved,
            "dismissed" => Self::Dismissed,
            "all" => Self::All,
            _ => Self::Open,
        }
    }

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
pub(crate) struct AdminReport {
    #[serde(flatten)]
    pub(crate) report: Report,
    pub(crate) status: String,
    mod_tool: Option<ModTool>,
    pub(crate) resolution_note: Option<String>,
    pub(crate) resolved_by: Option<String>,
    pub(crate) resolved_at: Option<String>,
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
pub(crate) struct ReportPage {
    pub(crate) reports: Vec<AdminReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cursor: Option<String>,
}

pub(crate) struct ReportedPostPreview {
    pub(crate) author_did: String,
    pub(crate) author_handle: String,
    pub(crate) text: String,
    pub(crate) created_at: String,
}

pub(crate) struct ReportDetail {
    pub(crate) report: AdminReport,
    pub(crate) post_preview: Option<ReportedPostPreview>,
    pub(crate) active_labels: Vec<String>,
    pub(crate) audit_entries: Vec<AuditEntry>,
}

pub(crate) async fn load_reports(
    state: &AppState,
    status: Status,
    limit: usize,
    cursor: Option<i64>,
) -> XrpcResult<ReportPage> {
    if cursor.is_some_and(|id| id <= 0) {
        return Err(XrpcError::bad_request("Invalid report cursor"));
    }
    state
        .db
        .read(move |conn| {
            let status_filter = status.filter();
            let filter = if status_filter.is_some() {
                "AND status = ?3"
            } else {
                ""
            };
            let mut stmt = conn.prepare(&format!(
                "SELECT * FROM moderation_reports WHERE id <= ?1 {filter}
                 ORDER BY id DESC LIMIT ?2"
            ))?;
            let upper = cursor.map_or(i64::MAX, |id| id - 1);
            let rows = match status_filter {
                Some(status) => stmt.query_map(
                    params![upper, sql_limit(limit + 1), status],
                    AdminReport::read,
                )?,
                None => stmt.query_map(params![upper, sql_limit(limit + 1)], AdminReport::read)?,
            };
            let mut reports = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            let cursor = next_cursor(&mut reports, limit, |r| r.report.id.to_string());
            Ok(ReportPage { reports, cursor })
        })
        .await
}

pub(crate) async fn load_report_detail(
    state: &AppState,
    report_id: i64,
) -> XrpcResult<Option<ReportDetail>> {
    if report_id <= 0 {
        return Ok(None);
    }
    let labeler_did = state.config.labeler_did();
    state
        .db
        .read(move |conn| {
            let Some(report) = conn
                .query_row(
                    "SELECT * FROM moderation_reports WHERE id = ?1",
                    [report_id],
                    AdminReport::read,
                )
                .optional()?
            else {
                return Ok(None);
            };

            let target_key = match &report.report.content.subject {
                Subject::Repo { did } => Some(did.clone()),
                Subject::Record { uri, .. } => Some(uri.clone()),
                Subject::Conversation { did, .. } | Subject::Message { did, .. } => {
                    Some(did.clone())
                }
            };

            let post_preview = match &report.report.content.subject {
                Subject::Record { uri, .. } => conn
                    .query_row(
                        "SELECT p.author_did, COALESCE(u.handle, ''), p.text, p.created_at
                         FROM posts p
                         LEFT JOIN users u ON u.did = p.author_did
                         WHERE p.uri = ?1",
                        [uri],
                        |r| {
                            Ok(ReportedPostPreview {
                                author_did: r.get(0)?,
                                author_handle: r.get(1)?,
                                text: r.get(2)?,
                                created_at: r.get(3)?,
                            })
                        },
                    )
                    .optional()?,
                _ => None,
            };

            let active_labels = target_key
                .as_deref()
                .map(|uri| {
                    crate::labels::get_labeler_active_labels(conn, uri, &labeler_did)
                        .into_iter()
                        .filter_map(|v| v.get("val").and_then(Value::as_str).map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();

            let mut stmt = conn.prepare(
                "SELECT * FROM moderation_audit_log WHERE report_id = ?1 ORDER BY id DESC LIMIT 50",
            )?;
            let audit_entries = stmt
                .query_map([report_id], AuditEntry::read)?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            Ok(Some(ReportDetail {
                report,
                post_preview,
                active_labels,
                audit_entries,
            }))
        })
        .await
}

pub(super) async fn list_reports(
    State(state): State<AppState>,
    Query(q): Query<ReportQuery>,
) -> XrpcResult<Json<ReportPage>> {
    let limit = Page::checked_limit(q.limit)?;
    Ok(Json(load_reports(&state, q.status, limit, q.cursor).await?))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuditEntry {
    pub(crate) id: i64,
    pub(crate) actor: String,
    pub(crate) action: String,
    pub(crate) target: String,
    pub(crate) report_id: Option<i64>,
    pub(crate) details: Option<Value>,
    pub(crate) created_at: String,
}

impl AuditEntry {
    fn read(r: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: r.get("id")?,
            actor: r.get("actor")?,
            action: r.get("action")?,
            target: r.get("target")?,
            report_id: r.get("report_id")?,
            details: json_column(r, "details_json")?,
            created_at: r.get("created_at")?,
        })
    }
}

#[derive(Serialize)]
pub(crate) struct AuditPage {
    pub(crate) audit: Vec<AuditEntry>,
}

pub(crate) async fn load_audit(state: &AppState, limit: usize) -> XrpcResult<AuditPage> {
    state
        .db
        .read(move |conn| {
            let mut stmt =
                conn.prepare("SELECT * FROM moderation_audit_log ORDER BY id DESC LIMIT ?1")?;
            let audit = stmt
                .query_map([sql_limit(limit)], AuditEntry::read)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(AuditPage { audit })
        })
        .await
}

pub(super) async fn audit(
    State(state): State<AppState>,
    Query(q): Query<Page>,
) -> XrpcResult<Json<AuditPage>> {
    let limit = Page::checked_limit(q.limit)?;
    Ok(Json(load_audit(&state, limit).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::Config, db::Db, labels};

    #[tokio::test]
    async fn load_report_detail_isolates_platform_labeler_from_community_labelers() {
        let cfg = Config::from_env();
        let db = Db::open_in_memory().unwrap();
        let state = AppState::new(cfg.clone(), db.clone());

        let report_id: i64 = db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO users (did, handle, created_at)
                 VALUES ('did:plc:bob', 'bob.local', '2026-12-25T00:00:00Z')",
                [],
            )
            .unwrap();
            labels::set_label_with_exp(
                conn,
                "did:plc:community-labeler",
                "did:plc:bob",
                None,
                "campus-verified-seller",
                false,
                None,
                "2026-12-25T00:00:00Z",
            )
            .unwrap();
            labels::emit_label(conn, &cfg, "did:plc:bob", None, labels::LABEL_SPAM).unwrap();
            conn.query_row(
                "INSERT INTO moderation_reports
                    (reporter_did, subject_type, subject_did, reason_type, created_at)
                 VALUES ('did:plc:bob', 'repoRef', 'did:plc:bob', 'com.atproto.moderation.defs#reasonSpam', '2026-12-25T00:00:00Z')
                 RETURNING id",
                [],
                |r| r.get(0),
            )
            .unwrap()
        });

        let detail = load_report_detail(&state, report_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(detail.active_labels, vec!["spam"]);
    }
}
