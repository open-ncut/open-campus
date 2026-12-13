use super::{ListQuery, id_cursor, viewer};
use crate::{
    config::Config,
    labels,
    state::AppState,
    views::{get_user_by_actor, try_resolve_at_uri},
    xrpc::{
        XrpcError, XrpcResult,
        auxiliary::parse_record,
        pagination::{Page, next_cursor, sql_limit},
        record_uri,
    },
};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_segmentation::UnicodeSegmentation;

const READ: &str = "COALESCE(julianday(s.subjects_seen_at) >= julianday(n.updated_at), 0)";
const APPEAL: &str =
    "EXISTS(SELECT 1 FROM moderation_inbox_appeals WHERE notice_id = n.id AND resolved_at IS NULL)";

struct Notice {
    id: i64,
    owner_did: String,
    target: String,
    cid: Option<String>,
    created_at: String,
    updated_at: String,
    is_read: bool,
}

impl Notice {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            owner_did: row.get("owner_did")?,
            target: row.get("target")?,
            cid: row.get("cid")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            is_read: row.get("is_read")?,
        })
    }

    fn subject(&self) -> Value {
        if let Some(cid) = &self.cid {
            json!({"$type":"com.atproto.repo.strongRef","uri":self.target,"cid":cid})
        } else {
            json!({"$type":"com.atproto.admin.defs#repoRef","did":self.target})
        }
    }

    fn fetch(conn: &Connection, owner: &str, target: &str) -> XrpcResult<Self> {
        conn.query_row(
            &format!(
                "SELECT n.*, {READ} AS is_read FROM moderation_inbox_notices n
                      LEFT JOIN moderation_inbox_settings s ON s.did = n.owner_did
                      WHERE n.owner_did = ?1 AND n.target = ?2"
            ),
            params![owner, target],
            Self::read,
        )
        .optional()?
        .ok_or_else(|| XrpcError::not_found("Moderation notice not found"))
    }

    fn view(&self, conn: &Connection, cfg: &Config) -> rusqlite::Result<Value> {
        let (count, removed): (i64, bool) = conn.query_row(
            "SELECT count(*), COALESCE(max(action = 'contentRemoved' AND reversed_at IS NULL), 0)
             FROM moderation_inbox_actions WHERE notice_id = ?1",
            [self.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let mut stmt = conn.prepare_cached(
            "SELECT DISTINCT label FROM moderation_inbox_actions
             WHERE notice_id = ?1 AND action = 'labelApplied' AND reversed_at IS NULL
             AND label IS NOT NULL ORDER BY label",
        )?;
        let labels = stmt
            .query_map([self.id], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let latest = conn.query_row(
            "SELECT * FROM moderation_inbox_actions WHERE notice_id = ?1 ORDER BY id DESC LIMIT 1",
            [self.id], Action::read,
        ).optional()?;
        let appeal = conn.query_row(
            "SELECT created_at, resolved_at, outcome FROM moderation_inbox_appeals
             WHERE notice_id = ?1 ORDER BY resolved_at IS NULL DESC, julianday(created_at) DESC, action_id DESC LIMIT 1",
            [self.id], |row| {
                let mut view = json!({"state":"pending","appealedAt":row.get::<_,String>(0)?});
                if let Some(resolved_at) = row.get::<_,Option<String>>(1)? {
                    view["state"] = json!("resolved");
                    view["resolvedAt"] = json!(resolved_at);
                    view["outcome"] = json!(row.get::<_,String>(2)?);
                }
                Ok(view)
            },
        ).optional()?;
        let can_appeal = !matches!(appeal.as_ref(), Some(value) if value["state"] == "pending")
            && eligible(conn, self.id, &self.target, None)?.is_some();
        let mut view = json!({
            "src":cfg.labeler_did(), "subject": self.subject(), "createdAt":self.created_at,
            "updatedAt":self.updated_at,"isRead":self.is_read,"actionCount":count,
            "enforcement":{"scope":if removed {"app"} else {"labelOnly"},
                "state": if removed {"removed"} else if labels.is_empty() {"none"} else {"labeled"},
                "labels":labels},
            "availableActions": if can_appeal {vec!["appeal"]} else {vec![]},
        });
        if let Some(appeal) = appeal {
            view["appeal"] = appeal;
        }
        if let Some(latest) = latest {
            view["latestAction"] =
                serde_json::to_value(latest).map_err(|_| rusqlite::Error::InvalidQuery)?;
        }
        Ok(view)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Action {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
    scope: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    labels: Option<Vec<String>>,
    created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    reversed_at: Option<String>,
}

impl Action {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        let kind: String = row.get("action")?;
        Ok(Self {
            id: row.get("id")?,
            scope: if kind.starts_with("label") {
                "labelOnly"
            } else {
                "app"
            },
            kind,
            labels: row
                .get::<_, Option<String>>("label")?
                .map(|label| vec![label]),
            created_at: row.get("created_at")?,
            reversed_at: row.get("reversed_at")?,
        })
    }
}

fn eligible(
    conn: &Connection,
    notice: i64,
    target: &str,
    reference: Option<&ActionRef>,
) -> rusqlite::Result<Option<Action>> {
    let (id, label, takedown) = match reference {
        Some(ActionRef::Action { id }) => (Some(*id), None, false),
        Some(ActionRef::Label { val }) => (None, Some(val), false),
        Some(ActionRef::Takedown {}) => (None, None, true),
        None => (None, None, false),
    };
    conn.query_row(
        "SELECT * FROM moderation_inbox_actions a WHERE a.notice_id = ?1
         AND a.reversed_at IS NULL AND (?2 IS NULL OR a.id = ?2)
         AND (?3 IS NULL OR a.label = ?3) AND (NOT ?4 OR a.action = 'contentRemoved')
         AND (a.action = 'labelApplied' OR (a.action = 'contentRemoved' AND EXISTS(
             SELECT 1 FROM moderation_inbox_removed_posts WHERE uri = ?5)))
         AND NOT EXISTS(SELECT 1 FROM moderation_inbox_appeals WHERE action_id = a.id)
         ORDER BY a.id DESC LIMIT 1",
        params![notice, id, label, takedown, target],
        Action::read,
    )
    .optional()
}

pub(super) async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, query.did.as_deref())?;
    let limit = Page::checked_limit(query.limit)?;
    state
        .db
        .read(move |conn| {
            let sort = query.sort_column();
            let direction = query.direction();
            let comparison = query.comparison();
            let (at, id) = query.cursor()?;
            let mut stmt = conn.prepare(&format!(
                "SELECT n.*, {READ} AS is_read FROM moderation_inbox_notices n
             LEFT JOIN moderation_inbox_settings s ON s.did = n.owner_did WHERE n.owner_did = :did
             AND CASE :filter WHEN 'pending' THEN {APPEAL}
                  WHEN 'resolved' THEN NOT {APPEAL} WHEN 'unread' THEN NOT {READ} ELSE 1 END
             AND (:at IS NULL OR (julianday(n.{sort}), n.id) {comparison} (julianday(:at), :id))
             ORDER BY julianday(n.{sort}) {direction}, n.id {direction} LIMIT :limit"
            ))?;
            let mut notices = stmt.query_map(named_params!{
            ":did": did, ":filter": query.filter.as_str(), ":at": at, ":id": id, ":limit": sql_limit(limit + 1)
        }, Notice::read)?.collect::<rusqlite::Result<Vec<_>>>()?;
            let cursor = next_cursor(&mut notices, limit, |notice| {
                let at = if sort == "created_at" {
                    &notice.created_at
                } else {
                    &notice.updated_at
                };
                format!("{at}|{}", notice.id)
            });
            let subjects = notices
                .iter()
                .map(|notice| notice.view(conn, &state.config))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Json(crate::xrpc::pagination::page_result(
                "subjects", subjects, cursor,
            )))
        })
        .await
}

#[derive(Deserialize)]
pub(super) struct DetailQuery {
    did: Option<String>,
    subject: String,
    cursor: Option<String>,
    limit: Option<usize>,
}

pub(super) async fn detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<DetailQuery>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, query.did.as_deref())?;
    let before = id_cursor(query.cursor.as_deref())?;
    let limit = Page::checked_limit(query.limit)?;
    state
        .db
        .read(move |conn| {
            let target = normalize_target(conn, &query.subject)?;
            let notice = Notice::fetch(conn, &did, &target)?;
            let mut stmt = conn.prepare_cached(
            "SELECT * FROM moderation_inbox_actions WHERE notice_id = ?1 AND (?2 IS NULL OR id < ?2)
             ORDER BY id DESC LIMIT ?3",
        )?;
            let mut actions = stmt
                .query_map(
                    params![notice.id, before, sql_limit(limit + 1)],
                    Action::read,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let cursor = next_cursor(&mut actions, limit, |action| action.id.to_string());
            let mut view = notice.view(conn, &state.config)?;
            if let Some(cursor) = cursor {
                view["cursor"] = json!(cursor);
            }
            if let Some(reports) = reports_summary(conn, &notice)? {
                view["reports"] = reports;
            }
            if notice.cid.is_some()
                && let Some(record) = conn
                    .query_row(
                        "SELECT record_json FROM post_records WHERE uri = ?1
                         UNION ALL SELECT record_json FROM moderation_inbox_removed_posts
                         WHERE uri = ?1 AND record_json IS NOT NULL LIMIT 1",
                        [&notice.target],
                        |row| {
                            parse_record(
                                row.get_ref(0)?
                                    .as_str()
                                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
                            )
                        },
                    )
                    .optional()?
            {
                view["record"] = record;
            }
            view["actions"] = json!(actions);
            Ok(Json(view))
        })
        .await
}

fn reports_summary(conn: &Connection, notice: &Notice) -> rusqlite::Result<Option<Value>> {
    let (first, last, reasons): (Option<String>, Option<String>, String) = conn.query_row(
        "SELECT strftime('%Y-%m-%dT00:00:00Z', min(julianday(created_at))),
                strftime('%Y-%m-%dT00:00:00Z', max(julianday(created_at))),
                json_group_array(DISTINCT reason_type)
         FROM moderation_reports
         WHERE ((subject_type = 'strongRef' AND subject_uri = ?1)
             OR (subject_type = 'repoRef' AND subject_did = ?1))
           AND reason_type NOT LIKE '%#reasonAppeal'",
        [&notice.target],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let Some((first, last)) = first.zip(last) else {
        return Ok(None);
    };
    Ok(Some(json!({
        "firstReportedOn":first, "lastReportedOn":last, "reasonTypes":parse_record(&reasons)?,
    })))
}

fn normalize_target(conn: &Connection, target: &str) -> XrpcResult<String> {
    if record_uri::valid_did(target) {
        return Ok(
            get_user_by_actor(conn, target)?.map_or_else(|| target.to_owned(), |user| user.did)
        );
    }
    record_uri::collection(target)?;
    Ok(try_resolve_at_uri(conn, target)?)
}

#[derive(Deserialize)]
#[serde(tag = "$type")]
enum ActionRef {
    #[serde(rename = "tools.ozone.inbox.appealActionedSubject#actionRef")]
    Action { id: i64 },
    #[serde(rename = "tools.ozone.inbox.appealActionedSubject#labelRef")]
    Label { val: String },
    #[serde(rename = "tools.ozone.inbox.appealActionedSubject#takedownRef")]
    Takedown {},
}

#[derive(Deserialize)]
pub(super) struct AppealInput {
    subject: super::super::Subject,
    reason: Option<String>,
    action: Option<ActionRef>,
}

pub(super) async fn appeal(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AppealInput>,
) -> XrpcResult<Json<Value>> {
    let did = viewer(&state, &headers, None)?;
    let reason = input
        .reason
        .as_deref()
        .unwrap_or_default()
        .trim()
        .to_owned();
    if reason.is_empty() || reason.len() > 20_000 || reason.graphemes(true).count() > 2000 {
        return Err(XrpcError::bad_request(
            "Enter an appeal reason between 1 and 2000 characters",
        ));
    }
    state.db.write(move |conn| {
        let tx = conn.transaction()?;
        let (target, cid) = match input.subject {
            super::super::Subject::Repo { did } => (did, None),
            super::super::Subject::Record { uri, cid } => (uri, Some(cid)),
            _ => return Err(XrpcError::bad_request_with_code("InvalidAppealSubject", "This subject cannot be appealed")),
        };
        let target = normalize_target(&tx, &target)?;
        let notice = Notice::fetch(&tx, &did, &target)?;
        if notice.cid != cid {
            return Err(XrpcError::bad_request_with_code("InvalidAppealSubject", "Reload the current notice and try again"));
        }
        if let Some(ActionRef::Action { id }) = input.action.as_ref() {
            let prior: Option<String> = tx.query_row(
                "SELECT reason FROM moderation_inbox_appeals WHERE notice_id = ?1 AND action_id = ?2",
                params![notice.id, id],
                |row| row.get(0),
            ).optional()?;
            if let Some(prior) = prior {
                if prior == reason {
                    return Ok(Json(notice.view(&tx, &state.config)?));
                }
                return Err(XrpcError::bad_request_with_code("AlreadyAppealed", "This action has already been appealed"));
            }
        }
        let in_review: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM moderation_inbox_appeals WHERE notice_id = ?1 AND resolved_at IS NULL)",
            [notice.id], |r| r.get(0),
        )?;
        if in_review {
            return Err(XrpcError::bad_request_with_code("AlreadyAppealed", "An appeal is already pending"));
        }
        let action = eligible(&tx, notice.id, &notice.target, input.action.as_ref())?
            .ok_or_else(|| XrpcError::bad_request_with_code("NotAppealable", "No active reversible action matches the appeal"))?;
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO moderation_inbox_appeals(action_id, notice_id, reason, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![action.id, notice.id, reason, now],
        )?;
        let notice = Notice::fetch(&tx, &did, &target)?;
        let view = notice.view(&tx, &state.config)?;
        tx.commit()?;
        Ok(Json(view))
    }).await
}

fn emit_event(
    conn: &Connection,
    notice: &Notice,
    reason: &str,
    target: Value,
    now: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO moderation_inbox_events(owner_did, section, reason, target_json, created_at, notice_id)
         VALUES (?1, 'subjects', ?2, ?3, ?4, ?5)",
        params![notice.owner_did, reason, target.to_string(), now, notice.id],
    )?;
    Ok(())
}

pub(crate) fn project_action(
    conn: &Connection,
    audit_id: i64,
    kind: &str,
    target: &str,
    label: Option<&str>,
    cid: Option<&str>,
    now: &str,
) -> XrpcResult<()> {
    let action = match kind {
        "emitLabel" => "labelApplied",
        "negateLabel" => "labelRemoved",
        "takedownPost" => "contentRemoved",
        "restorePost" => "contentRestored",
        _ => return Ok(()),
    };
    let owner = if let Some(at) = target.strip_prefix("at://") {
        at.split_once('/').map_or("", |(owner, _)| owner)
    } else {
        target
    };
    let is_owner: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE did = ?1 AND account_type != 'anonymous_mirror')",
        [owner],
        |row| row.get(0),
    )?;
    if !is_owner {
        return Ok(());
    }
    if action == "labelRemoved" {
        let previous_notice = conn
            .query_row(
                "SELECT id FROM moderation_inbox_notices WHERE target = ?1",
                [target],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        if previous_notice.is_none() {
            return Ok(());
        }
    }
    let cid = if owner == target {
        None
    } else {
        conn.query_row(
            "SELECT cid FROM posts WHERE uri = ?1
             UNION ALL SELECT json_extract(post_json, '$.cid') FROM moderation_inbox_removed_posts
             WHERE uri = ?1
             UNION ALL SELECT cid FROM moderation_inbox_notices WHERE target = ?1 LIMIT 1",
            [target],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .or_else(|| cid.map(str::to_owned))
    };
    if owner != target && cid.is_none() {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO moderation_inbox_notices(owner_did, target, cid, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4) ON CONFLICT(target) DO UPDATE SET
         cid = excluded.cid, updated_at = excluded.updated_at",
        params![owner, target, cid, now],
    )?;
    let notice = Notice::fetch(conn, owner, target)?;
    if action == "labelRemoved" {
        conn.execute(
            "UPDATE moderation_inbox_actions SET reversed_at = ?2 WHERE notice_id = ?1
             AND action = 'labelApplied' AND label = ?3 AND reversed_at IS NULL",
            params![notice.id, now, label],
        )?;
    }
    conn.execute(
        "INSERT INTO moderation_inbox_actions(id, notice_id, action, label, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![audit_id, notice.id, action, label, now],
    )?;
    emit_event(
        conn,
        &notice,
        if matches!(action, "labelRemoved" | "contentRestored") {
            "actionReversed"
        } else {
            "actionTaken"
        },
        json!({"$type":"tools.ozone.inbox.defs#subjectRef","subject":notice.subject(),"actionId":audit_id,"actionType":action}),
        now,
    )?;
    Ok(())
}

const POST_COLUMNS: &str = "uri,rkey,cid,author_did,text,images_json,facets_json,embed_json,reply_root_uri,reply_root_cid,reply_parent_uri,reply_parent_cid,source,school_id,source_key,external_id,topic_id,external_like_count,created_at";

pub(crate) fn capture_post(conn: &Connection, uri: &str) -> XrpcResult<String> {
    let fields = POST_COLUMNS
        .split(',')
        .map(|column| format!("'{column}',p.{column}"))
        .collect::<Vec<_>>()
        .join(", ");
    let cid = conn.query_row(
        &format!("INSERT INTO moderation_inbox_removed_posts(uri,owner_did,post_json,record_json,quote_uri,quote_cid)
                  SELECT p.uri, p.author_did, json_object({fields}), r.record_json, r.quote_uri, r.quote_cid
                  FROM posts p LEFT JOIN post_records r ON r.uri = p.uri WHERE p.uri = ?1
                  RETURNING json_extract(post_json, '$.cid')"),
        [uri], |r| r.get(0),
    ).optional()?.ok_or_else(|| XrpcError::not_found("Post not found"))?;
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
            [&external], |row| row.get(0),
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
        let (kind, label) = match action.kind.as_str() {
            "labelApplied" => {
                let label = action
                    .labels
                    .as_ref()
                    .and_then(|labels| labels.first())
                    .ok_or_else(|| XrpcError::bad_request("Appealed action has no label"))?;
                labels::negate_label(conn, cfg, &target, label)?;
                ("negateLabel", Some(label.as_str()))
            }
            "contentRemoved" => {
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
                super::reports::notify_report_resolved(conn, report_id, now)?;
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
