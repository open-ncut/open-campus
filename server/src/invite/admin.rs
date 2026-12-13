use super::model::{
    ActiveLocalDid, AdminListStatus, InviteOrigin, InviteRecord, InviteState, InviteStatus,
    period_for,
};
use super::store::{
    INVITE_SELECT, insert_audit_log, load_record_by_id, record_from_row, revoke_one,
};
use super::token::InviteToken;
use crate::config::Config;
use crate::db::Db;
use chrono::{Duration, Utc};
use rusqlite::{Transaction, TransactionBehavior, params};
use serde::Serialize;
use uuid::Uuid;

const MAX_ADMIN_ISSUE_COUNT: usize = 100;
const MAX_ADMIN_TTL_DAYS: i64 = 365;
const DEFAULT_ADMIN_LIST_LIMIT: usize = 50;
const MAX_ADMIN_LIST_LIMIT: usize = 200;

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

pub fn admin_issue_tx(
    tx: &Transaction<'_>,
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

    if let Some(ref did) = inviter_did
        && ActiveLocalDid::lookup(tx, did)
            .map_err(|e| e.to_string())?
            .is_none()
    {
        return Err(format!(
            "target user DID not found or is not an active local account: {did}"
        ));
    }

    let mut codes = Vec::with_capacity(opts.count);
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
            tx,
            "issue",
            &id,
            "admin_cli",
            Some(&actor),
            inviter_did.as_deref(),
            note.as_deref(),
            &created_at,
        )
        .map_err(|e| e.to_string())?;
        codes.push(AdminIssuedInvite {
            id,
            code,
            prefix,
            expires_at: expires_at.clone(),
        });
    }

    Ok(AdminIssueResult {
        period,
        expires_at,
        inviter_did,
        codes,
    })
}

pub fn admin_issue(
    db: &Db,
    config: &Config,
    opts: AdminIssueOptions,
) -> Result<AdminIssueResult, String> {
    db.with_conn_mut(|conn| {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let res = admin_issue_tx(&tx, config, opts)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(res)
    })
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

pub fn admin_revoke_tx(
    tx: &Transaction<'_>,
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

    let to_revoke: Vec<InviteRecord> = match &target {
        AdminRevokeTarget::ById(id) => {
            let rec = load_record_by_id(tx, id.trim())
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
            tx,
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

    Ok(revoked)
}

pub fn admin_revoke(
    db: &Db,
    target: AdminRevokeTarget,
    reason: Option<String>,
    actor: &str,
) -> Result<usize, String> {
    db.with_conn_mut(|conn| {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let revoked = admin_revoke_tx(&tx, target, reason, actor)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(revoked)
    })
}
