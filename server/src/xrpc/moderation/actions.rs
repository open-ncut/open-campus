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

use super::inbox;

const TOKEN_AUDIT_ACTOR: &str = "token";
const LEGACY_TOKEN_RESOLVER: &str = "admin";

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
    #[serde(rename = "resolveAppeal", rename_all = "camelCase")]
    ResolveAppeal {
        action_id: i64,
        approved: bool,
        note: Option<String>,
    },
    #[serde(rename = "setAccountStanding")]
    SetAccountStanding {
        did: String,
        standing: String,
        note: Option<String>,
    },
}

#[derive(Deserialize)]
pub(crate) struct ReportLink {
    #[serde(alias = "reportId")]
    pub(crate) report_id: Option<i64>,
    pub(crate) note: Option<String>,
}

#[derive(Serialize, Default)]
struct Details {
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    action_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    standing: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

struct Outcome {
    action: &'static str,
    target: String,
    report: ReportLink,
    status: Option<&'static str>,
    details: Details,
    changed: bool,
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

fn remove_post(
    conn: &Connection,
    uri: &str,
    actor: &str,
    now: &str,
) -> XrpcResult<(String, String)> {
    if record_uri::collection(uri)? != "app.bsky.feed.post" {
        return Err(XrpcError::bad_request("Expected a post URI"));
    }
    let uri = try_resolve_at_uri(conn, uri)?;
    let cid = inbox::capture_post(conn, &uri)?;
    conn.execute(
        "INSERT INTO suppressed_external_items(external_id, reason, actor_did, created_at)
         SELECT external_id, 'moderation_takedown', ?2, ?3 FROM posts
         WHERE uri = ?1 AND external_id IS NOT NULL
         ON CONFLICT(external_id) DO NOTHING",
        params![uri, actor, now],
    )?;
    if conn.execute("DELETE FROM posts WHERE uri = ?1", [&uri])? == 0 {
        return Err(XrpcError::not_found("Post not found"));
    }
    conn.execute(
        "DELETE FROM notifications WHERE record_uri = ?1 OR reason_subject = ?1",
        [&uri],
    )?;
    Ok((uri, cid))
}

impl Action {
    fn apply(
        self,
        conn: &Connection,
        cfg: &Config,
        audit_actor: &str,
        now: &str,
    ) -> XrpcResult<Outcome> {
        let mut details = Details::default();
        let mut changed = true;
        let (action, target, report, status) = match self {
            Self::EmitLabel {
                target,
                label,
                cid,
                report,
            } => {
                let target = label_target(conn, target, &label)?;
                labels::emit_label(conn, cfg, &target, cid.as_deref(), &label)?;
                changed = conn.changes() > 0;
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
                changed = conn.changes() > 0;
                details.label = Some(label);
                ("negateLabel", target, report, None)
            }
            Self::TakedownPost { uri, report } => {
                let (uri, cid) = remove_post(conn, &uri, audit_actor, now)?;
                details.cid = Some(cid);
                ("takedownPost", uri, report, Some("resolved"))
            }
            Self::DismissReport { report_id, note } => (
                "dismissReport",
                report_id.to_string(),
                ReportLink {
                    report_id: Some(report_id),
                    note,
                },
                Some("dismissed"),
            ),
            Self::ResolveAppeal {
                action_id,
                approved,
                note,
            } => {
                let (target, resolved) =
                    inbox::resolve_appeal(conn, cfg, action_id, approved, now, audit_actor)?;
                changed = resolved;
                details.action_id = Some(action_id);
                (
                    if approved {
                        "approveAppeal"
                    } else {
                        "denyAppeal"
                    },
                    target,
                    ReportLink {
                        report_id: None,
                        note,
                    },
                    None,
                )
            }
            Self::SetAccountStanding {
                did,
                standing,
                note,
            } => {
                inbox::set_standing(conn, &did, &standing, now)?;
                details.standing = Some(standing);
                (
                    "setAccountStanding",
                    did,
                    ReportLink {
                        report_id: None,
                        note,
                    },
                    None,
                )
            }
        };
        Ok(Outcome {
            action,
            target,
            report,
            status,
            details,
            changed,
        })
    }
}

impl Outcome {
    fn record(
        mut self,
        conn: &Connection,
        audit_actor: &str,
        report_resolver: &str,
        now: &str,
    ) -> XrpcResult<()> {
        if !self.changed && matches!(self.action, "approveAppeal" | "denyAppeal") {
            return Ok(());
        }
        if let Some(id) = self.report.report_id {
            if let Some(status) = self.status {
                let updated = conn.execute(
                    "UPDATE moderation_reports
                     SET status = ?1, resolution_note = ?2, resolved_by = ?3, resolved_at = ?4
                     WHERE id = ?5 AND status = 'open'",
                    params![status, self.report.note, report_resolver, now, id],
                )?;
                if updated == 0 {
                    return Err(XrpcError::bad_request(
                        "Report does not exist or is already closed",
                    ));
                }
                inbox::notify_report_resolved(conn, id, now)?;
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
        let id = conn.query_row(
            "INSERT INTO moderation_audit_log(actor, action, target, report_id, details_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) RETURNING id",
            params![
                audit_actor,
                self.action,
                self.target,
                self.report.report_id,
                details,
                now
            ],
            |row| row.get(0),
        )?;
        if self.changed {
            inbox::project_action(
                conn,
                id,
                self.action,
                &self.target,
                self.details.label.as_deref(),
                self.details.cid.as_deref(),
                now,
            )?;
        }
        Ok(())
    }
}

pub(crate) async fn execute_action(
    state: &AppState,
    action: Action,
    audit_actor: &str,
    report_resolver: &str,
) -> XrpcResult<()> {
    let config = state.config.clone();
    let audit_actor = audit_actor.to_owned();
    let report_resolver = report_resolver.to_owned();
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let now = Utc::now().to_rfc3339();
            action.apply(&tx, &config, &audit_actor, &now)?.record(
                &tx,
                &audit_actor,
                &report_resolver,
                &now,
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
}

pub(crate) async fn take_action(
    State(state): State<AppState>,
    body: Result<Json<Action>, JsonRejection>,
) -> XrpcResult<Json<Value>> {
    let Json(action) = body.map_err(|e| XrpcError::bad_request(e.body_text()))?;
    execute_action(&state, action, TOKEN_AUDIT_ACTOR, LEGACY_TOKEN_RESOLVER).await?;
    Ok(Json(json!({})))
}
