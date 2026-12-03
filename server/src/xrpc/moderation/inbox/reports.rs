use super::{ListQuery, viewer};
use crate::{
    state::AppState,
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
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};
use serde::Deserialize;
use serde_json::{Value, json};

const READ: &str = "(r.resolved_at IS NULL OR COALESCE(julianday(s.reports_seen_at) >= julianday(r.resolved_at), 0))";
const ACTION: &str = "(SELECT CASE action WHEN 'emitLabel' THEN 'labelApplied'
    WHEN 'takedownPost' THEN 'contentRemoved' WHEN 'restorePost' THEN 'contentRestored'
    WHEN 'negateLabel' THEN 'labelRemoved' END FROM moderation_audit_log
    WHERE report_id = r.id AND (action IN ('emitLabel', 'takedownPost', 'restorePost')
    OR (action = 'negateLabel' AND json_extract(details_json, '$.appealedActionId') IS NOT NULL))
    ORDER BY id DESC LIMIT 1)";

type PublicReport = (i64, String, Value, Option<Value>);

fn report(row: &Row<'_>, src: &str) -> rusqlite::Result<PublicReport> {
    let id: i64 = row.get("id")?;
    let created: String = row.get("created_at")?;
    let resolved: Option<String> = row.get("resolved_at")?;
    let updated = resolved.as_deref().unwrap_or(&created);
    let action: Option<String> = row.get("last_action")?;
    let status: String = row.get("status")?;
    let mut view = json!({
        "id":id,"src":src,"subject":super::super::Subject::from_row(row)?,
        "status":if resolved.is_some() {"resolved"} else {"pending"},
        "createdAt":created,"updatedAt":updated,"reasonType":row.get::<_,String>("reason_type")?,
        "isRead":row.get::<_,bool>("is_read")?,
    });
    if let Some(reason) = row.get::<_, Option<String>>("reason")? {
        view["reason"] = json!(reason);
    }
    if status == "resolved"
        && let Some(action) = &action
    {
        view["lastActionTaken"] = json!(action);
    }
    let resolution = resolved.as_ref().map(|resolved| {
        let scope = match action.as_deref() {
            Some("labelApplied" | "labelRemoved") => "labelOnly",
            _ => "app",
        };
        let mut value = json!({"resolvedAt": resolved, "scope":scope,
            "outcome": if status == "dismissed" {"noAction"} else if action.is_some() {"actionTaken"} else {"other"}});
        if let Some(action) = action.filter(|_| status == "resolved") {
            value["actionTaken"] = json!(action);
        }
        value
    });
    Ok((id, row.get("sort_at")?, view, resolution))
}

pub(super) async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, query.did.as_deref())?;
    let src = state.config.labeler_did();
    let limit = Page::checked_limit(query.limit)?;
    state.db.read(move |conn| {
        let sort = if query.sort_column() == "created_at" { "r.created_at" } else { "COALESCE(r.resolved_at, r.created_at)" };
        let direction = query.direction();
        let comparison = query.comparison();
        let (at, id) = query.cursor()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT r.*, {sort} AS sort_at, {READ} AS is_read, {ACTION} AS last_action
             FROM moderation_reports r LEFT JOIN moderation_inbox_settings s ON s.did = r.reporter_did
             WHERE r.reporter_did = :did
             AND CASE :filter WHEN 'pending' THEN r.resolved_at IS NULL WHEN 'resolved' THEN r.resolved_at IS NOT NULL
                        WHEN 'unread' THEN NOT {READ} ELSE 1 END
             AND (:at IS NULL OR (julianday({sort}), r.id) {comparison} (julianday(:at), :id))
             ORDER BY julianday({sort}) {direction}, r.id {direction} LIMIT :limit"
        ))?;
        let mut rows = stmt.query_map(named_params!{
            ":did":did, ":filter":query.filter.as_str(), ":at":at, ":id":id, ":limit":sql_limit(limit+1)
        }, |row| report(row, &src))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let cursor = next_cursor(&mut rows, limit, |(id, at, _, _)| format!("{at}|{id}"));
        let mut result = json!({"reports":rows.into_iter().map(|(_, _, report, _)| report).collect::<Vec<_>>()});
        if let Some(cursor) = cursor { result["cursor"] = json!(cursor); }
        Ok(Json(result))
    }).await
}

#[derive(Deserialize)]
pub(super) struct DetailQuery {
    did: Option<String>,
    id: i64,
}

pub(super) async fn detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<DetailQuery>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, query.did.as_deref())?;
    let src = state.config.labeler_did();
    state.db.read(move |conn| {
        let (_, _, report, resolution) = conn.query_row(
            &format!("SELECT r.*, r.created_at AS sort_at, {READ} AS is_read, {ACTION} AS last_action
                      FROM moderation_reports r LEFT JOIN moderation_inbox_settings s ON s.did = r.reporter_did
                      WHERE r.reporter_did = ?1 AND r.id = ?2"),
            params![did, query.id], |row| report(row, &src),
        ).optional()?.ok_or_else(|| XrpcError::not_found("Report not found"))?;
        let mut result = json!({"report":report});
        if let Some(resolution) = resolution { result["resolution"] = resolution; }
        Ok(Json(result))
    }).await
}

pub(crate) fn notify_report_resolved(
    conn: &Connection,
    id: i64,
    now: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO moderation_inbox_events(owner_did, section, reason, target_json, created_at, report_id)
         SELECT reporter_did, 'reports', 'reportResolved', ?2, ?3, id FROM moderation_reports WHERE id = ?1",
        params![id, json!({"$type":"tools.ozone.inbox.defs#reportRef","reportId":id,"status":"resolved"}).to_string(), now],
    )?;
    Ok(())
}
