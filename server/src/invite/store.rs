pub use super::admin::{
    AdminInviteRow, AdminIssueOptions, AdminIssueResult, AdminIssuedInvite, AdminListFilter,
    AdminRevokeTarget, admin_issue, admin_issue_tx, admin_list, admin_revoke, admin_revoke_tx,
};
pub use super::model::AdminListStatus;
use super::model::{
    ActiveLocalDid, CreateInviteResponse, INVITE_TTL_DAYS, InviteCodeSummary, InviteRecord,
    InviteState, InviteStatusResponse, MONTHLY_QUOTA, ValidateInviteResponse, period_for,
};
use super::token::InviteToken;
use crate::config::Config;
use crate::xrpc::{XrpcError, XrpcResult};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use uuid::Uuid;

const DEFAULT_STATUS_LIMIT: usize = 50;
const MAX_STATUS_LIMIT: usize = 100;

pub(super) const INVITE_SELECT: &str = "SELECT
    id, code_prefix, inviter_did, period, created_at, expires_at,
    used_at, used_by_did, revoked_at, revoked_by, revoke_reason,
    admin_issued, note
 FROM invite_codes";

pub(super) fn record_from_row(row: &Row<'_>) -> rusqlite::Result<InviteRecord> {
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
pub(super) fn revoke_one(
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
