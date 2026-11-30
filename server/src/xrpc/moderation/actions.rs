use crate::{
    config::Config,
    labels,
    state::AppState,
    views::try_resolve_at_uri,
    xrpc::{XrpcError, XrpcResult, record_uri},
};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
};
use chrono::Utc;
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const ADMIN: &str = "admin";

#[derive(Deserialize)]
#[serde(tag = "action")]
pub(crate) enum Action {
    #[serde(rename = "emitLabel", alias = "EmitLabel", alias = "emit_label")]
    EmitLabel {
        target: String,
        label: String,
        cid: Option<String>,
        #[serde(flatten)]
        report: ReportLink,
    },
    #[serde(rename = "negateLabel", alias = "NegateLabel", alias = "negate_label")]
    NegateLabel {
        target: String,
        label: String,
        #[serde(flatten)]
        report: ReportLink,
    },
    #[serde(
        rename = "takedownPost",
        alias = "TakedownPost",
        alias = "takedown_post"
    )]
    TakedownPost {
        uri: String,
        #[serde(flatten)]
        report: ReportLink,
    },
    #[serde(
        rename = "dismissReport",
        alias = "DismissReport",
        alias = "dismiss_report"
    )]
    DismissReport {
        #[serde(alias = "reportId")]
        report_id: i64,
        note: Option<String>,
    },
}

#[derive(Deserialize)]
pub(crate) struct ReportLink {
    #[serde(alias = "reportId")]
    report_id: Option<i64>,
    note: Option<String>,
}

#[derive(Serialize, Default)]
struct Details {
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

struct Outcome {
    action: &'static str,
    target: String,
    report: ReportLink,
    status: Option<&'static str>,
    details: Details,
}

fn label_target(conn: &Connection, target: String, label: &str) -> XrpcResult<String> {
    if !labels::is_known_label(label) {
        return Err(XrpcError::bad_request("Unknown label"));
    }
    if record_uri::valid_did(&target) {
        return Ok(target);
    }
    record_uri::collection(&target)?;
    Ok(try_resolve_at_uri(conn, &target)?)
}

fn remove_post(conn: &Connection, uri: &str, now: &str) -> XrpcResult<String> {
    if record_uri::collection(uri)? != "app.bsky.feed.post" {
        return Err(XrpcError::bad_request("Expected a post URI"));
    }
    let uri = try_resolve_at_uri(conn, uri)?;
    conn.execute(
        "INSERT INTO suppressed_external_items(external_id, reason, actor_did, created_at)
         SELECT external_id, 'moderation_takedown', ?2, ?3 FROM posts
         WHERE uri = ?1 AND external_id IS NOT NULL
         ON CONFLICT(external_id) DO UPDATE SET reason = excluded.reason,
             actor_did = excluded.actor_did, created_at = excluded.created_at",
        params![uri, ADMIN, now],
    )?;
    if conn.execute("DELETE FROM posts WHERE uri = ?1", [&uri])? == 0 {
        return Err(XrpcError::not_found("Post not found"));
    }
    conn.execute(
        "DELETE FROM notifications WHERE record_uri = ?1 OR reason_subject = ?1",
        [&uri],
    )?;
    Ok(uri)
}

impl Action {
    fn apply(self, conn: &Connection, cfg: &Config, now: &str) -> XrpcResult<Outcome> {
        let mut details = Details::default();
        let (action, target, report, status) = match self {
            Self::EmitLabel {
                target,
                label,
                cid,
                report,
            } => {
                let target = label_target(conn, target, &label)?;
                labels::emit_label(conn, cfg, &target, cid.as_deref(), &label)?;
                details.label = Some(label);
                details.cid = cid;
                ("emitLabel", target, report, Some("resolved"))
            }
            Self::NegateLabel {
                target,
                label,
                report,
            } => {
                let target = label_target(conn, target, &label)?;
                labels::negate_label(conn, cfg, &target, &label)?;
                details.label = Some(label);
                ("negateLabel", target, report, None)
            }
            Self::TakedownPost { uri, report } => (
                "takedownPost",
                remove_post(conn, &uri, now)?,
                report,
                Some("resolved"),
            ),
            Self::DismissReport { report_id, note } => (
                "dismissReport",
                report_id.to_string(),
                ReportLink {
                    report_id: Some(report_id),
                    note,
                },
                Some("dismissed"),
            ),
        };
        Ok(Outcome {
            action,
            target,
            report,
            status,
            details,
        })
    }
}

impl Outcome {
    fn record(mut self, conn: &Connection, now: &str) -> XrpcResult<()> {
        if let Some(id) = self.report.report_id {
            if let Some(status) = self.status {
                let updated = conn.execute(
                    "UPDATE moderation_reports
                     SET status = ?1, resolution_note = ?2, resolved_by = ?3, resolved_at = ?4
                     WHERE id = ?5 AND status = 'open'",
                    params![status, self.report.note, ADMIN, now, id],
                )?;
                if updated == 0 {
                    return Err(XrpcError::bad_request(
                        "Report does not exist or is already closed",
                    ));
                }
            } else {
                let exists = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM moderation_reports WHERE id = ?1)",
                    [id],
                    |r| r.get::<_, bool>(0),
                )?;
                if !exists {
                    return Err(XrpcError::bad_request("Unknown report"));
                }
            }
        }
        self.details.note = self.report.note;
        let details =
            serde_json::to_string(&self.details).map_err(|e| XrpcError::internal(e.to_string()))?;
        conn.execute(
            "INSERT INTO moderation_audit_log(actor, action, target, report_id, details_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![ADMIN, self.action, self.target, self.report.report_id, details, now],
        )?;
        Ok(())
    }
}

pub(crate) async fn take_action(
    State(state): State<AppState>,
    body: Result<Json<Action>, JsonRejection>,
) -> XrpcResult<Json<Value>> {
    let Json(action) = body.map_err(|e| XrpcError::bad_request(e.body_text()))?;
    state.db.with_conn_mut(|conn| {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = Utc::now().to_rfc3339();
        action.apply(&tx, &state.config, &now)?.record(&tx, &now)?;
        tx.commit()?;
        Ok(Json(json!({})))
    })
}
