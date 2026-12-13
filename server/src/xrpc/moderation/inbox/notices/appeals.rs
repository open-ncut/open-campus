use super::{
    super::{PublicModerationAction, id_cursor, reports},
    Action, Notice, emit_event, project_action,
};
use crate::{
    config::Config,
    labels,
    state::AppState,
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
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const POST_COLUMNS: &str = "uri,rkey,cid,author_did,text,images_json,facets_json,embed_json,reply_root_uri,reply_root_cid,reply_parent_uri,reply_parent_cid,source,school_id,source_key,external_id,topic_id,external_like_count,created_at";

pub(crate) fn capture_post(conn: &Connection, uri: &str) -> XrpcResult<String> {
    let fields = POST_COLUMNS
        .split(',')
        .map(|column| format!("'{column}',p.{column}"))
        .collect::<Vec<_>>()
        .join(", ");
    let cid = conn
        .query_row(
            &format!(
                "INSERT INTO moderation_inbox_removed_posts(uri,owner_did,post_json,record_json,quote_uri,quote_cid)
                  SELECT p.uri, p.author_did, json_object({fields}), r.record_json, r.quote_uri, r.quote_cid
                  FROM posts p LEFT JOIN post_records r ON r.uri = p.uri WHERE p.uri = ?1
                  RETURNING json_extract(post_json, '$.cid')"
            ),
            [uri],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| XrpcError::not_found("Post not found"))?;
    Ok(cid)
}

fn restore_post(conn: &Connection, uri: &str) -> XrpcResult<()> {
    let fields = POST_COLUMNS
        .split(',')
        .map(|column| format!("json_extract(post_json, '$.{column}')"))
        .collect::<Vec<_>>()
        .join(", ");
    let count = conn.execute(
        &format!(
            "INSERT INTO posts({POST_COLUMNS}) SELECT {fields}
                  FROM moderation_inbox_removed_posts WHERE uri = ?1"
        ),
        [uri],
    )?;
    if count == 0 {
        return Err(XrpcError::bad_request("No recoverable post is available"));
    }
    let external: Option<String> =
        conn.query_row("SELECT external_id FROM posts WHERE uri = ?1", [uri], |r| {
            r.get(0)
        })?;
    if let Some(external) = external {
        let still_suppressed: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM suppressed_external_items WHERE external_id = ?1 AND reason != 'moderation_takedown')",
            [&external],
            |row| row.get(0),
        )?;
        if still_suppressed {
            return Err(XrpcError::bad_request(
                "Post is subject to a separate suppression",
            ));
        }
        conn.execute(
            "DELETE FROM suppressed_external_items WHERE external_id = ?1 AND reason = 'moderation_takedown'",
            [&external],
        )?;
    }
    conn.execute(
        "INSERT INTO post_records(uri,record_json,quote_uri,quote_cid)
         SELECT uri,record_json,quote_uri,quote_cid FROM moderation_inbox_removed_posts
         WHERE uri = ?1 AND record_json IS NOT NULL",
        [uri],
    )?;
    conn.execute(
        "DELETE FROM moderation_inbox_removed_posts WHERE uri = ?1",
        [uri],
    )?;
    Ok(())
}

pub(crate) fn resolve_appeal(
    conn: &Connection,
    cfg: &Config,
    action_id: i64,
    approved: bool,
    now: &str,
    actor: &str,
) -> XrpcResult<(String, bool)> {
    let outcome = if approved { "approved" } else { "denied" };
    let (owner, target, previous): (String, String, Option<String>) = conn
        .query_row(
            "SELECT n.owner_did, n.target, a.outcome FROM moderation_inbox_appeals a
         JOIN moderation_inbox_notices n ON n.id = a.notice_id
         WHERE a.action_id = ?1",
            [action_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| XrpcError::not_found("Appeal not found"))?;
    if let Some(previous) = previous {
        if previous == outcome {
            return Ok((target, false));
        }
        return Err(XrpcError::bad_request("Appeal has already been resolved"));
    }
    let notice = Notice::fetch(conn, &owner, &target)?;
    let action = conn.query_row(
        "SELECT * FROM moderation_inbox_actions WHERE id = ?1",
        [action_id],
        Action::read,
    )?;
    if approved && action.reversed_at.is_none() {
        let (kind, label) = match PublicModerationAction::from_public_str(&action.kind) {
            Some(PublicModerationAction::LabelApplied) => {
                let label = action
                    .labels
                    .as_ref()
                    .and_then(|labels| labels.first())
                    .ok_or_else(|| XrpcError::bad_request("Appealed action has no label"))?;
                labels::negate_label(conn, cfg, &target, label)?;
                ("negateLabel", Some(label.as_str()))
            }
            Some(PublicModerationAction::ContentRemoved) => {
                restore_post(conn, &target)?;
                ("restorePost", None)
            }
            _ => return Err(XrpcError::bad_request("Appealed action is not reversible")),
        };
        let (audit_id, report_id) = conn.query_row(
            "INSERT INTO moderation_audit_log(actor, action, target, details_json, created_at, report_id)
             SELECT ?6, ?1, ?2, ?3, ?4, report_id FROM moderation_audit_log WHERE id = ?5
             RETURNING id, report_id",
            params![
                kind,
                target,
                json!({"appealedActionId":action_id,"label":label}).to_string(),
                now,
                action_id,
                actor,
            ],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)),
        )?;
        project_action(
            conn,
            audit_id,
            kind,
            &target,
            label,
            notice.cid.as_deref(),
            now,
        )?;
        conn.execute(
            "UPDATE moderation_inbox_actions SET reversed_at = ?2 WHERE id = ?1",
            params![action_id, now],
        )?;
        if let Some(report_id) = report_id {
            let updated = conn.execute(
                "UPDATE moderation_reports SET resolved_at = ?2 WHERE id = ?1 AND status = 'resolved'",
                params![report_id, now],
            )?;
            if updated > 0 {
                reports::notify_report_resolved(conn, report_id, now)?;
            }
        }
    }
    conn.execute(
        "UPDATE moderation_inbox_appeals SET resolved_at = ?2, outcome = ?3 WHERE action_id = ?1",
        params![action_id, now, outcome],
    )?;
    conn.execute(
        "UPDATE moderation_inbox_notices SET updated_at = ?2 WHERE id = ?1",
        params![notice.id, now],
    )?;
    emit_event(
        conn,
        &notice,
        "appealResolved",
        json!({"$type":"tools.ozone.inbox.defs#subjectRef",
        "subject":notice.subject(),"actionId":action_id,"actionType":action.kind,"appealOutcome":outcome}),
        now,
    )?;
    Ok((target, true))
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum AppealStatus {
    Pending,
    Resolved,
}

impl AppealStatus {
    pub(crate) fn parse_opt(raw: Option<&str>) -> Option<Self> {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("pending") => Some(Self::Pending),
            Some("resolved") => Some(Self::Resolved),
            _ => None,
        }
    }

    pub(crate) fn as_str(opt: Option<Self>) -> &'static str {
        match opt {
            Some(Self::Pending) => "pending",
            Some(Self::Resolved) => "resolved",
            None => "all",
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct AppealsQuery {
    limit: Option<usize>,
    cursor: Option<String>,
    status: Option<AppealStatus>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppealEntry {
    pub(crate) action_id: i64,
    pub(crate) owner_did: String,
    pub(crate) subject: String,
    pub(crate) reason: String,
    pub(crate) created_at: String,
    pub(crate) resolved_at: Option<String>,
    pub(crate) outcome: Option<String>,
}

pub(crate) struct AppealsPage {
    pub(crate) appeals: Vec<AppealEntry>,
    pub(crate) cursor: Option<String>,
}

pub(crate) async fn load_appeals(
    state: &AppState,
    status: Option<AppealStatus>,
    limit: usize,
    cursor: Option<&str>,
) -> XrpcResult<AppealsPage> {
    let before = id_cursor(cursor)?;
    let pending = status.map(|status| matches!(status, AppealStatus::Pending));
    state
        .db
        .read(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT a.action_id,n.owner_did,n.target,a.reason,a.created_at,a.resolved_at,a.outcome
                 FROM moderation_inbox_appeals a JOIN moderation_inbox_notices n ON n.id = a.notice_id
                 WHERE (?1 IS NULL OR a.action_id < ?1) AND (?2 IS NULL OR (a.resolved_at IS NULL) = ?2)
                 ORDER BY a.action_id DESC LIMIT ?3",
            )?;
            let mut entries = stmt
                .query_map(params![before, pending, sql_limit(limit + 1)], |row| {
                    Ok(AppealEntry {
                        action_id: row.get(0)?,
                        owner_did: row.get(1)?,
                        subject: row.get(2)?,
                        reason: row.get(3)?,
                        created_at: row.get(4)?,
                        resolved_at: row.get(5)?,
                        outcome: row.get(6)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let cursor = next_cursor(&mut entries, limit, |entry| entry.action_id.to_string());
            Ok(AppealsPage {
                appeals: entries,
                cursor,
            })
        })
        .await
}

pub(crate) async fn list_appeals(
    State(state): State<AppState>,
    Query(page): Query<AppealsQuery>,
) -> XrpcResult<([(axum::http::HeaderName, &'static str); 1], Json<Value>)> {
    let limit = Page::checked_limit(page.limit)?;
    let loaded = load_appeals(&state, page.status, limit, page.cursor.as_deref()).await?;
    let appeals = loaded
        .appeals
        .into_iter()
        .map(|entry| serde_json::to_value(entry).map_err(|e| XrpcError::internal(e.to_string())))
        .collect::<XrpcResult<Vec<_>>>()?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(crate::xrpc::pagination::page_result(
            "appeals",
            appeals,
            loaded.cursor,
        )),
    ))
}
