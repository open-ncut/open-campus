use super::model::{
    ActiveLocalDid, CreateInviteResponse, INVITE_TTL_DAYS, InviteCodeSummary, InviteOrigin,
    InviteRecord, InviteState, InviteStatus, InviteStatusResponse, MONTHLY_QUOTA,
    ValidateInviteResponse, period_for,
};
use super::token::InviteToken;
use crate::config::Config;
use crate::db::Db;
use crate::xrpc::{XrpcError, XrpcResult};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use serde::Serialize;
use uuid::Uuid;

const DEFAULT_STATUS_LIMIT: usize = 50;
const MAX_STATUS_LIMIT: usize = 100;
const MAX_ADMIN_ISSUE_COUNT: usize = 100;
const MAX_ADMIN_TTL_DAYS: i64 = 365;
const DEFAULT_ADMIN_LIST_LIMIT: usize = 50;
const MAX_ADMIN_LIST_LIMIT: usize = 200;

const INVITE_SELECT: &str = "SELECT
    id, code_prefix, inviter_did, period, created_at, expires_at,
    used_at, used_by_did, revoked_at, revoked_by, revoke_reason,
    admin_issued, note
 FROM invite_codes";

fn record_from_row(row: &Row<'_>) -> rusqlite::Result<InviteRecord> {
    Ok(InviteRecord {
        id: row.get(0)?,
        code_prefix: row.get(1)?,
        inviter_did: row.get(2)?,
        period: row.get(3)?,
        created_at: row.get(4)?,
        expires_at: row.get(5)?,
        used_at: row.get(6)?,
        used_by_did: row.get(7)?,
        revoked_at: row.get(8)?,
        revoked_by: row.get(9)?,
        revoke_reason: row.get(10)?,
        admin_issued: row.get::<_, i64>(11)? != 0,
        note: row.get(12)?,
    })
}

pub(super) fn load_record_by_hash(
    conn: &Connection,
    code_hash: &str,
) -> rusqlite::Result<Option<InviteRecord>> {
    conn.query_row(
        &format!("{INVITE_SELECT} WHERE code_hash = ?1"),
        params![code_hash],
        record_from_row,
    )
    .optional()
}

pub(super) fn load_record_by_id(
    conn: &Connection,
    id: &str,
) -> rusqlite::Result<Option<InviteRecord>> {
    conn.query_row(
        &format!("{INVITE_SELECT} WHERE id = ?1"),
        params![id],
        record_from_row,
    )
    .optional()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn insert_audit_log(
    conn: &Connection,
    action: &str,
    invite_id: &str,
    actor_type: &str,
    actor_id: Option<&str>,
    target_did: Option<&str>,
    reason: Option<&str>,
    created_at: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO invite_audit_log (
            action, invite_id, actor_type, actor_id, target_did, reason, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            action, invite_id, actor_type, actor_id, target_did, reason, created_at
        ],
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn revoke_one(
    conn: &Connection,
    invite_id: &str,
    revoked_by: &str,
    actor_type: &str,
    actor_id: &str,
    target_did: Option<&str>,
    reason: &str,
    now_str: &str,
    user_owner_did: Option<&str>,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE invite_codes
         SET revoked_at = ?1, revoked_by = ?2, revoke_reason = ?3
         WHERE id = ?4
           AND used_at IS NULL
           AND revoked_at IS NULL
           AND (?5 IS NULL OR (inviter_did = ?5 AND admin_issued = 0))",
        params![now_str, revoked_by, reason, invite_id, user_owner_did],
    )?;
    if changed != 1 {
        return Ok(false);
    }
    insert_audit_log(
        conn,
        "revoke",
        invite_id,
        actor_type,
        Some(actor_id),
        target_did,
        Some(reason),
        now_str,
    )?;
    Ok(true)
}

fn encode_status_cursor(created_at: &str, id: &str) -> String {
    URL_SAFE_NO_PAD.encode(format!("{created_at}|{id}").as_bytes())
}

fn parse_status_cursor(raw: Option<&str>) -> XrpcResult<Option<(String, String)>> {
    let Some(cursor) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let bytes = URL_SAFE_NO_PAD
        .decode(cursor)
        .map_err(|_| XrpcError::bad_request("Invalid invite cursor"))?;
    let decoded =
        String::from_utf8(bytes).map_err(|_| XrpcError::bad_request("Invalid invite cursor"))?;
    let Some((created_at, id)) = decoded.split_once('|') else {
        return Err(XrpcError::bad_request("Invalid invite cursor"));
    };
    if DateTime::parse_from_rfc3339(created_at).is_err() || id.trim().is_empty() {
        return Err(XrpcError::bad_request("Invalid invite cursor"));
    }
    Ok(Some((created_at.to_owned(), id.to_owned())))
}

pub fn get_user_status(
    conn: &Connection,
    actor: &ActiveLocalDid,
    now: DateTime<Utc>,
    limit: Option<usize>,
    cursor: Option<&str>,
) -> XrpcResult<InviteStatusResponse> {
    let period = period_for(now);
    let page_limit = limit.unwrap_or(DEFAULT_STATUS_LIMIT);
    if !(1..=MAX_STATUS_LIMIT).contains(&page_limit) {
        return Err(XrpcError::bad_request("limit must be between 1 and 100"));
    }
    let parsed_cursor = parse_status_cursor(cursor)?;
    let (cursor_created, cursor_id) = match parsed_cursor {
        Some((c, id)) => (Some(c), Some(id)),
        None => (None, None),
    };

    let issued: i64 = conn.query_row(
        "SELECT COUNT(*)
         FROM invite_codes
         WHERE inviter_did = ?1 AND period = ?2 AND admin_issued = 0",
        params![actor.as_str(), period],
        |row| row.get(0),
    )?;
    let remaining = (MONTHLY_QUOTA - issued).max(0);

    let mut stmt = conn.prepare(&format!(
        "{INVITE_SELECT}
         WHERE inviter_did = ?1
           AND (?2 IS NULL OR created_at < ?2 OR (created_at = ?2 AND id < ?3))
         ORDER BY created_at DESC, id DESC
         LIMIT ?4"
    ))?;
    let mut records = stmt
        .query_map(
            params![
                actor.as_str(),
                cursor_created,
                cursor_id,
                (page_limit + 1) as i64
            ],
            record_from_row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let next_cursor = if records.len() > page_limit {
        records.truncate(page_limit);
        records
            .last()
            .map(|rec| encode_status_cursor(&rec.created_at, &rec.id))
    } else {
        None
    };

    let codes: Vec<InviteCodeSummary> = records
        .iter()
        .map(|rec| rec.to_summary(actor.as_str(), now))
        .collect();

    Ok(InviteStatusResponse {
        period,
        limit: MONTHLY_QUOTA,
        remaining,
        codes,
        cursor: next_cursor,
    })
}

pub fn create_user_invite(
    tx: &Transaction<'_>,
    config: &Config,
    actor: &ActiveLocalDid,
    now: DateTime<Utc>,
) -> XrpcResult<CreateInviteResponse> {
    let period = period_for(now);
    let created_at = now.to_rfc3339();
    let expires_at = (now + Duration::days(INVITE_TTL_DAYS)).to_rfc3339();

    let issued: i64 = tx.query_row(
        "SELECT COUNT(*)
         FROM invite_codes
         WHERE inviter_did = ?1 AND period = ?2 AND admin_issued = 0",
        params![actor.as_str(), period],
        |row| row.get(0),
    )?;
    if issued >= MONTHLY_QUOTA {
        return Err(XrpcError::bad_request_with_code(
            "InviteQuotaExceeded",
            "Monthly invite quota exceeded",
        ));
    }

    let id = Uuid::new_v4().to_string();
    let (code, prefix) = InviteToken::generate();
    let code_hash = InviteToken::hash(config, &code)
        .ok_or_else(|| XrpcError::internal("Generated invite code failed normalization"))?;

    tx.execute(
        "INSERT INTO invite_codes (
            id, code_hash, code_prefix, inviter_did, period,
            created_at, expires_at, admin_issued
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
        params![
            id,
            code_hash,
            prefix,
            actor.as_str(),
            period,
            created_at,
            expires_at,
        ],
    )?;
    insert_audit_log(
        tx,
        "issue",
        &id,
        "user",
        Some(actor.as_str()),
        Some(actor.as_str()),
        None,
        &created_at,
    )?;

    let remaining = (MONTHLY_QUOTA - (issued + 1)).max(0);
    Ok(CreateInviteResponse {
        code,
        id,
        prefix,
        expires_at,
        remaining,
    })
}

pub fn revoke_user_invite(
    tx: &Transaction<'_>,
    actor: &ActiveLocalDid,
    id: &str,
    now: DateTime<Utc>,
) -> XrpcResult<()> {
    let Some(record) = load_record_by_id(tx, id)? else {
        return Err(XrpcError::conflict_with_code(
            "InviteCannotRevoke",
            "Invite code not found or cannot be revoked",
        ));
    };
    if record.admin_issued || record.inviter_did.as_deref() != Some(actor.as_str()) {
        return Err(XrpcError::conflict_with_code(
            "InviteCannotRevoke",
            "Invite code not found or cannot be revoked",
        ));
    }

    match record.state(now) {
        InviteState::Active => {
            let now_str = now.to_rfc3339();
            let revoked = revoke_one(
                tx,
                id,
                actor.as_str(),
                "user",
                actor.as_str(),
                Some(actor.as_str()),
                "user_revoked",
                &now_str,
                Some(actor.as_str()),
            )?;
            if !revoked {
                return Err(XrpcError::conflict_with_code(
                    "InviteCannotRevoke",
                    "Invite code cannot be revoked",
                ));
            }
            Ok(())
        }
        InviteState::Used { .. } => Err(XrpcError::conflict_with_code(
            "InviteAlreadyUsed",
            "Used invite code cannot be revoked",
        )),
        InviteState::Revoked { .. } => Err(XrpcError::conflict_with_code(
            "InviteAlreadyRevoked",
            "Invite code is already revoked",
        )),
        InviteState::Expired { .. } => Err(XrpcError::conflict_with_code(
            "InviteExpired",
            "Expired invite code cannot be revoked",
        )),
    }
}

pub fn validate_code(
    conn: &Connection,
    config: &Config,
    raw_code: &str,
    now: DateTime<Utc>,
) -> XrpcResult<ValidateInviteResponse> {
    let Some(code_hash) = InviteToken::hash(config, raw_code) else {
        return Ok(ValidateInviteResponse {
            valid: false,
            reason: Some("invalid"),
        });
    };
    let Some(record) = load_record_by_hash(conn, &code_hash)? else {
        return Ok(ValidateInviteResponse {
            valid: false,
            reason: Some("invalid"),
        });
    };

    let response = match record.state(now) {
        InviteState::Active => ValidateInviteResponse {
            valid: true,
            reason: None,
        },
        InviteState::Used { .. } => ValidateInviteResponse {
            valid: false,
            reason: Some("used"),
        },
        InviteState::Revoked { .. } => ValidateInviteResponse {
            valid: false,
            reason: Some("revoked"),
        },
        InviteState::Expired { .. } => ValidateInviteResponse {
            valid: false,
            reason: Some("expired"),
        },
    };
    Ok(response)
}

/// Revokes all active, unused invite codes owned by a deleted user inside the
/// account deletion transaction before the `users` row is removed.
pub fn on_user_deleted(conn: &Connection, did: &str, now: DateTime<Utc>) -> XrpcResult<usize> {
    // Intentionally revokes all active codes attributed to this inviter, including admin-issued ones.
    let candidates: Vec<InviteRecord> = {
        let mut stmt = conn.prepare(&format!(
            "{INVITE_SELECT}
             WHERE inviter_did = ?1 AND used_at IS NULL AND revoked_at IS NULL"
        ))?;
        stmt.query_map(params![did], record_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };

    let now_str = now.to_rfc3339();
    let mut revoked_count = 0usize;
    for rec in candidates {
        if !matches!(rec.state(now), InviteState::Active) {
            continue;
        }
        if revoke_one(
            conn,
            &rec.id,
            "system",
            "system",
            "system",
            Some(did),
            "inviter_deleted",
            &now_str,
            None,
        )? {
            revoked_count += 1;
        }
    }
    Ok(revoked_count)
}

#[derive(Debug, Clone)]
pub struct AdminIssueOptions {
    pub did: Option<String>,
    pub count: usize,
    pub ttl_days: i64,
    pub note: Option<String>,
    pub actor: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminIssuedInvite {
    pub id: String,
    pub code: String,
    pub prefix: String,
    pub expires_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminIssueResult {
    pub period: String,
    pub expires_at: String,
    pub inviter_did: Option<String>,
    pub codes: Vec<AdminIssuedInvite>,
}

pub fn admin_issue(
    db: &Db,
    config: &Config,
    opts: AdminIssueOptions,
) -> Result<AdminIssueResult, String> {
    if !(1..=MAX_ADMIN_ISSUE_COUNT).contains(&opts.count) {
        return Err(format!(
            "--count must be between 1 and {MAX_ADMIN_ISSUE_COUNT}"
        ));
    }
    if !(1..=MAX_ADMIN_TTL_DAYS).contains(&opts.ttl_days) {
        return Err(format!(
            "--ttl-days must be between 1 and {MAX_ADMIN_TTL_DAYS}"
        ));
    }
    let actor = opts.actor.trim().to_owned();
    if actor.is_empty() {
        return Err("--actor must not be empty".into());
    }
    let inviter_did = opts
        .did
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let note = opts
        .note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let now = Utc::now();
    let period = period_for(now);
    let created_at = now.to_rfc3339();
    let expires_at = (now + Duration::days(opts.ttl_days)).to_rfc3339();

    let codes = db.with_conn_mut(|conn| -> Result<Vec<AdminIssuedInvite>, String> {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;

        if let Some(ref did) = inviter_did
            && ActiveLocalDid::lookup(&tx, did)
                .map_err(|e| e.to_string())?
                .is_none()
        {
            return Err(format!(
                "target user DID not found or is not an active local account: {did}"
            ));
        }

        let mut issued = Vec::with_capacity(opts.count);
        for _ in 0..opts.count {
            let id = Uuid::new_v4().to_string();
            let (code, prefix) = InviteToken::generate();
            let code_hash = InviteToken::hash(config, &code)
                .ok_or_else(|| "generated invite code failed normalization".to_string())?;
            tx.execute(
                "INSERT INTO invite_codes (
                    id, code_hash, code_prefix, inviter_did, period,
                    created_at, expires_at, admin_issued, note
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8)",
                params![
                    id,
                    code_hash,
                    prefix,
                    inviter_did,
                    period,
                    created_at,
                    expires_at,
                    note,
                ],
            )
            .map_err(|e| e.to_string())?;
            insert_audit_log(
                &tx,
                "issue",
                &id,
                "admin_cli",
                Some(&actor),
                inviter_did.as_deref(),
                note.as_deref(),
                &created_at,
            )
            .map_err(|e| e.to_string())?;
            issued.push(AdminIssuedInvite {
                id,
                code,
                prefix,
                expires_at: expires_at.clone(),
            });
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok(issued)
    })?;

    Ok(AdminIssueResult {
        period,
        expires_at,
        inviter_did,
        codes,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminListStatus {
    All,
    Active,
    Used,
    Revoked,
    Expired,
}

impl AdminListStatus {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "all" => Ok(Self::All),
            "active" => Ok(Self::Active),
            "used" => Ok(Self::Used),
            "revoked" => Ok(Self::Revoked),
            "expired" => Ok(Self::Expired),
            other => Err(format!(
                "unknown --status '{other}' (expected active, used, revoked, expired, or all)"
            )),
        }
    }

    fn sql_clause(self) -> &'static str {
        match self {
            Self::All => "1 = 1",
            Self::Active => {
                "used_at IS NULL AND revoked_at IS NULL AND julianday(expires_at) IS NOT NULL AND julianday(expires_at) > julianday(?2)"
            }
            Self::Used => "used_at IS NOT NULL",
            Self::Revoked => "used_at IS NULL AND revoked_at IS NOT NULL",
            Self::Expired => {
                "used_at IS NULL AND revoked_at IS NULL AND (julianday(expires_at) IS NULL OR julianday(expires_at) <= julianday(?2))"
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct AdminListFilter {
    pub status: AdminListStatus,
    pub did: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminInviteRow {
    pub id: String,
    pub prefix: String,
    pub inviter_did: Option<String>,
    pub period: String,
    pub origin: InviteOrigin,
    pub status: InviteStatus,
    pub created_at: String,
    pub expires_at: String,
    pub used_at: Option<String>,
    pub used_by_did: Option<String>,
    pub revoked_at: Option<String>,
    pub revoked_by: Option<String>,
    pub revoke_reason: Option<String>,
    pub note: Option<String>,
}

pub fn admin_list(db: &Db, filter: AdminListFilter) -> Result<Vec<AdminInviteRow>, String> {
    let limit = if filter.limit == 0 {
        DEFAULT_ADMIN_LIST_LIMIT
    } else {
        filter.limit
    };
    if !(1..=MAX_ADMIN_LIST_LIMIT).contains(&limit) {
        return Err(format!(
            "--limit must be between 1 and {MAX_ADMIN_LIST_LIMIT}"
        ));
    }
    let did = filter
        .did
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let now = Utc::now();
    let now_str = now.to_rfc3339();
    let status_clause = filter.status.sql_clause();

    db.with_conn(|conn| {
        let mut stmt = conn
            .prepare(&format!(
                "{INVITE_SELECT}
                 WHERE (?1 IS NULL OR inviter_did = ?1)
                   AND ({status_clause})
                 ORDER BY created_at DESC, id DESC
                 LIMIT ?3"
            ))
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![did, now_str, limit as i64], record_from_row)
            .map_err(|e| e.to_string())?;

        let mut out = Vec::new();
        for row in rows {
            let rec = row.map_err(|e| e.to_string())?;
            let status = rec.status(now);
            out.push(AdminInviteRow {
                origin: rec.origin(),
                status,
                id: rec.id,
                prefix: rec.code_prefix,
                inviter_did: rec.inviter_did,
                period: rec.period,
                created_at: rec.created_at,
                expires_at: rec.expires_at,
                used_at: rec.used_at,
                used_by_did: rec.used_by_did,
                revoked_at: rec.revoked_at,
                revoked_by: rec.revoked_by,
                revoke_reason: rec.revoke_reason,
                note: rec.note,
            });
        }
        Ok(out)
    })
}

#[derive(Debug, Clone)]
pub enum AdminRevokeTarget {
    ById(String),
    ByPrefix(String),
    ByDid(String),
}

pub fn admin_revoke(
    db: &Db,
    target: AdminRevokeTarget,
    reason: Option<String>,
    actor: &str,
) -> Result<usize, String> {
    let actor = actor.trim();
    if actor.is_empty() {
        return Err("--actor must not be empty".into());
    }
    let reason = reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("admin_revoked")
        .to_owned();
    let now = Utc::now();
    let now_str = now.to_rfc3339();

    db.with_conn_mut(|conn| {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;

        let to_revoke: Vec<InviteRecord> = match &target {
            AdminRevokeTarget::ById(id) => {
                let rec = load_record_by_id(&tx, id.trim())
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("invite code not found: {id}"))?;
                match rec.state(now) {
                    InviteState::Active => vec![rec],
                    InviteState::Used { .. } => {
                        return Err(format!("invite code {id} is already used"));
                    }
                    InviteState::Revoked { .. } => {
                        return Err(format!("invite code {id} is already revoked"));
                    }
                    InviteState::Expired { .. } => {
                        return Err(format!("invite code {id} is already expired"));
                    }
                }
            }
            AdminRevokeTarget::ByPrefix(raw_prefix) => {
                let prefix = raw_prefix.trim().to_ascii_uppercase();
                let mut stmt = tx
                    .prepare(&format!("{INVITE_SELECT} WHERE code_prefix = ?1"))
                    .map_err(|e| e.to_string())?;
                let matches: Vec<InviteRecord> = stmt
                    .query_map(params![prefix], record_from_row)
                    .map_err(|e| e.to_string())?
                    .collect::<rusqlite::Result<_>>()
                    .map_err(|e| e.to_string())?;
                let active: Vec<InviteRecord> = matches
                    .into_iter()
                    .filter(|rec| matches!(rec.state(now), InviteState::Active))
                    .collect();
                if active.is_empty() {
                    return Err(format!("no active invite code found with prefix: {prefix}"));
                }
                if active.len() > 1 {
                    return Err(format!(
                        "multiple active invite codes match prefix {prefix}; specify --id instead"
                    ));
                }
                active
            }
            AdminRevokeTarget::ByDid(did) => {
                let did = did.trim();
                let mut stmt = tx
                    .prepare(&format!(
                        "{INVITE_SELECT}
                         WHERE inviter_did = ?1 AND used_at IS NULL AND revoked_at IS NULL"
                    ))
                    .map_err(|e| e.to_string())?;
                let rows: Vec<InviteRecord> = stmt
                    .query_map(params![did], record_from_row)
                    .map_err(|e| e.to_string())?
                    .collect::<rusqlite::Result<_>>()
                    .map_err(|e| e.to_string())?;
                rows.into_iter()
                    .filter(|rec| matches!(rec.state(now), InviteState::Active))
                    .collect()
            }
        };

        let mut revoked = 0usize;
        for rec in to_revoke {
            if revoke_one(
                &tx,
                &rec.id,
                actor,
                "admin_cli",
                actor,
                rec.inviter_did.as_deref(),
                &reason,
                &now_str,
                None,
            )
            .map_err(|e| e.to_string())?
            {
                revoked += 1;
            }
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok(revoked)
    })
}
