//! Invite-only registration codes, monthly per-user quotas, validation, and
//! admin issuance.
//!
//! Plaintext invite codes are generated with 60 bits of cryptographic entropy
//! (`OC-XXXX-XXXX-XXXX`) and returned only once on creation. Only an
//! HMAC-SHA256 digest (`code_hash`) and a short display prefix (`OC-XXXX`) are
//! persisted.

use crate::{
    auth::require_viewer_did,
    config::Config,
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    Json, Router,
    extract::State,
    http::HeaderMap,
    routing::{get, post},
};
use chrono::{DateTime, Duration, FixedOffset, Utc};
use rand_core::{OsRng, RngCore};
use ring::hmac;
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

pub const MONTHLY_QUOTA: i64 = 2;
pub const INVITE_TTL_DAYS: i64 = 30;
const MAX_ADMIN_ISSUE_COUNT: usize = 100;
const UTC_PLUS_8_SECS: i32 = 8 * 3600;
const CROCKFORD_BASE32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_GROUPS: usize = 3;
const CODE_GROUP_LEN: usize = 4;
const MAX_NORMALIZED_CODE_LEN: usize = 64;

pub(crate) fn read_routes() -> Router<AppState> {
    Router::new().route("/xrpc/app.openncut.invite.getStatus", get(get_status))
}

pub(crate) fn write_routes() -> Router<AppState> {
    Router::new()
        .route("/xrpc/app.openncut.invite.create", post(create_invite))
        .route("/xrpc/app.openncut.invite.revoke", post(revoke_invite))
        .route("/xrpc/app.openncut.invite.validate", post(validate_invite))
}

/// Generates a single-use invite code formatted as `OC-XXXX-XXXX-XXXX` (60 bits
/// of Crockford Base32 entropy) together with its display prefix (`OC-XXXX`).
pub(crate) fn generate_code() -> (String, String) {
    let entropy = OsRng.next_u64();
    let mut code = String::with_capacity(3 + CODE_GROUPS * (CODE_GROUP_LEN + 1));
    code.push_str("OC");
    for group in 0..CODE_GROUPS {
        code.push('-');
        for offset in 0..CODE_GROUP_LEN {
            let idx = group * CODE_GROUP_LEN + offset;
            let symbol = CROCKFORD_BASE32[((entropy >> (idx * 5)) & 0x1f) as usize];
            code.push(char::from(symbol));
        }
    }
    let prefix = code[..7].to_owned();
    (code, prefix)
}

/// Normalizes user-provided invite codes by trimming, uppercasing, and keeping
/// only ASCII alphanumeric characters (stripping hyphens, spaces, punctuation).
pub(crate) fn normalize_code(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

pub(crate) fn hash_code(config: &Config, raw_code: &str) -> String {
    let normalized = normalize_code(raw_code);
    let key = hmac::Key::new(hmac::HMAC_SHA256, config.key_secret.as_bytes());
    let tag = hmac::sign(
        &key,
        format!("open-campus:invite:v1:{normalized}").as_bytes(),
    );
    hex::encode(tag.as_ref())
}

/// Calendar month period (`YYYY-MM`) in UTC+8.
pub(crate) fn period_for(now: DateTime<Utc>) -> String {
    let tz = FixedOffset::east_opt(UTC_PLUS_8_SECS).expect("valid UTC+8 offset");
    now.with_timezone(&tz).format("%Y-%m").to_string()
}

fn is_expired(expires_at: &str, now: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(expires_at)
        .map(|dt| dt.with_timezone(&Utc) <= now)
        .unwrap_or(true)
}

pub(crate) fn invalid_invite_code() -> XrpcError {
    XrpcError::bad_request_with_code(
        "InvalidInviteCode",
        "Invite code is invalid or already used",
    )
}

pub(crate) struct ValidatedInvite {
    pub id: String,
    pub inviter_did: Option<String>,
}

/// Looks up an invite code inside an active write transaction and verifies that
/// it is unused, unrevoked, and unexpired.
pub(crate) fn lookup_valid_invite(
    tx: &Transaction<'_>,
    code_hash: &str,
    now: DateTime<Utc>,
) -> XrpcResult<ValidatedInvite> {
    let row = tx
        .query_row(
            "SELECT id, inviter_did, expires_at, used_at, revoked_at
             FROM invite_codes
             WHERE code_hash = ?1",
            params![code_hash],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()?;

    let Some((id, inviter_did, expires_at, used_at, revoked_at)) = row else {
        return Err(invalid_invite_code());
    };
    if used_at.is_some() || revoked_at.is_some() || is_expired(&expires_at, now) {
        return Err(invalid_invite_code());
    }
    Ok(ValidatedInvite { id, inviter_did })
}

/// Marks a previously validated invite code as used atomically within the same
/// transaction as user creation.
pub(crate) fn redeem_invite(
    tx: &Transaction<'_>,
    invite_id: &str,
    used_by_did: &str,
    used_at: &str,
) -> XrpcResult<()> {
    let changed = tx.execute(
        "UPDATE invite_codes
         SET used_at = ?1, used_by_did = ?2
         WHERE id = ?3 AND used_at IS NULL AND revoked_at IS NULL",
        params![used_at, used_by_did, invite_id],
    )?;
    if changed != 1 {
        return Err(invalid_invite_code());
    }
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteCodeSummary {
    pub id: String,
    pub prefix: String,
    pub created_at: String,
    pub expires_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteStatusResponse {
    pub period: String,
    pub limit: i64,
    pub remaining: i64,
    pub codes: Vec<InviteCodeSummary>,
}

pub async fn get_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<InviteStatusResponse>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let period = period_for(Utc::now());
    let period_for_db = period.clone();

    let (remaining, codes) = state
        .db
        .read(move |conn| -> XrpcResult<(i64, Vec<InviteCodeSummary>)> {
            let issued: i64 = conn.query_row(
                "SELECT COUNT(*)
                 FROM invite_codes
                 WHERE inviter_did = ?1 AND period = ?2 AND admin_issued = 0",
                params![viewer_did, period_for_db],
                |row| row.get(0),
            )?;
            let remaining = (MONTHLY_QUOTA - issued).max(0);

            let mut stmt = conn.prepare(
                "SELECT id, code_prefix, created_at, expires_at, used_at, revoked_at
                 FROM invite_codes
                 WHERE inviter_did = ?1
                 ORDER BY created_at DESC, id DESC",
            )?;
            let codes = stmt
                .query_map(params![viewer_did], |row| {
                    Ok(InviteCodeSummary {
                        id: row.get(0)?,
                        prefix: row.get(1)?,
                        created_at: row.get(2)?,
                        expires_at: row.get(3)?,
                        used_at: row.get(4)?,
                        revoked_at: row.get(5)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            Ok((remaining, codes))
        })
        .await?;

    Ok(Json(InviteStatusResponse {
        period,
        limit: MONTHLY_QUOTA,
        remaining,
        codes,
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInviteResponse {
    pub code: String,
    pub id: String,
    pub prefix: String,
    pub expires_at: String,
    pub remaining: i64,
}

pub async fn create_invite(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<CreateInviteResponse>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let now = Utc::now();
    let period = period_for(now);
    let created_at = now.to_rfc3339();
    let expires_at = (now + Duration::days(INVITE_TTL_DAYS)).to_rfc3339();
    let config = state.config.clone();

    let response = state
        .db
        .write(move |conn| -> XrpcResult<CreateInviteResponse> {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

            let user_exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM users WHERE did = ?1)",
                params![viewer_did],
                |row| row.get(0),
            )?;
            if !user_exists {
                return Err(XrpcError::unauthorized("Account not found"));
            }

            let issued: i64 = tx.query_row(
                "SELECT COUNT(*)
                 FROM invite_codes
                 WHERE inviter_did = ?1 AND period = ?2 AND admin_issued = 0",
                params![viewer_did, period],
                |row| row.get(0),
            )?;
            if issued >= MONTHLY_QUOTA {
                return Err(XrpcError::bad_request_with_code(
                    "InviteQuotaExceeded",
                    "Monthly invite quota exceeded",
                ));
            }

            let id = Uuid::new_v4().to_string();
            let (code, prefix) = generate_code();
            let code_hash = hash_code(&config, &code);

            tx.execute(
                "INSERT INTO invite_codes (
                    id, code_hash, code_prefix, inviter_did, period,
                    created_at, expires_at, admin_issued
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
                params![
                    id, code_hash, prefix, viewer_did, period, created_at, expires_at,
                ],
            )?;

            tx.commit()?;
            let remaining = (MONTHLY_QUOTA - (issued + 1)).max(0);
            Ok(CreateInviteResponse {
                code,
                id,
                prefix,
                expires_at,
                remaining,
            })
        })
        .await?;

    Ok(Json(response))
}

#[derive(Debug, Deserialize)]
pub struct RevokeInviteInput {
    pub id: String,
}

pub async fn revoke_invite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RevokeInviteInput>,
) -> XrpcResult<Json<Value>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let id = body.id.trim().to_owned();
    if id.is_empty() {
        return Err(XrpcError::bad_request("Invite code id is required"));
    }
    let now = Utc::now().to_rfc3339();

    state
        .db
        .write(move |conn| -> XrpcResult<()> {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let existing = tx
                .query_row(
                    "SELECT inviter_did, used_at, revoked_at
                     FROM invite_codes
                     WHERE id = ?1",
                    params![id],
                    |row| {
                        Ok((
                            row.get::<_, Option<String>>(0)?,
                            row.get::<_, Option<String>>(1)?,
                            row.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .optional()?;

            let Some((inviter_did, used_at, revoked_at)) = existing else {
                return Err(XrpcError::conflict_with_code(
                    "InviteCannotRevoke",
                    "Invite code not found or cannot be revoked",
                ));
            };
            if inviter_did.as_deref() != Some(viewer_did.as_str()) {
                return Err(XrpcError::conflict_with_code(
                    "InviteCannotRevoke",
                    "Invite code not found or cannot be revoked",
                ));
            }
            if used_at.is_some() {
                return Err(XrpcError::conflict_with_code(
                    "InviteAlreadyUsed",
                    "Used invite code cannot be revoked",
                ));
            }
            if revoked_at.is_some() {
                return Err(XrpcError::conflict_with_code(
                    "InviteAlreadyRevoked",
                    "Invite code is already revoked",
                ));
            }

            let changed = tx.execute(
                "UPDATE invite_codes
                 SET revoked_at = ?1
                 WHERE id = ?2 AND inviter_did = ?3 AND used_at IS NULL AND revoked_at IS NULL",
                params![now, id, viewer_did],
            )?;
            if changed != 1 {
                return Err(XrpcError::conflict_with_code(
                    "InviteCannotRevoke",
                    "Invite code cannot be revoked",
                ));
            }

            tx.commit()?;
            Ok(())
        })
        .await?;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
pub struct ValidateInviteInput {
    pub code: String,
}

#[derive(Debug, Serialize)]
pub struct ValidateInviteResponse {
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

pub async fn validate_invite(
    State(state): State<AppState>,
    Json(body): Json<ValidateInviteInput>,
) -> XrpcResult<Json<ValidateInviteResponse>> {
    let normalized = normalize_code(&body.code);
    if normalized.is_empty() || normalized.len() > MAX_NORMALIZED_CODE_LEN {
        return Ok(Json(ValidateInviteResponse {
            valid: false,
            reason: Some("invalid"),
        }));
    }

    let code_hash = hash_code(&state.config, &body.code);
    let now = Utc::now();

    let response = state
        .db
        .read(move |conn| -> XrpcResult<ValidateInviteResponse> {
            let row = conn
                .query_row(
                    "SELECT expires_at, used_at, revoked_at
                     FROM invite_codes
                     WHERE code_hash = ?1",
                    params![code_hash],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<String>>(1)?,
                            row.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .optional()?;

            let response = match row {
                None => ValidateInviteResponse {
                    valid: false,
                    reason: Some("invalid"),
                },
                Some((_, Some(_), _)) => ValidateInviteResponse {
                    valid: false,
                    reason: Some("used"),
                },
                Some((_, None, Some(_))) => ValidateInviteResponse {
                    valid: false,
                    reason: Some("revoked"),
                },
                Some((expires_at, None, None)) if is_expired(&expires_at, now) => {
                    ValidateInviteResponse {
                        valid: false,
                        reason: Some("expired"),
                    }
                }
                Some((_, None, None)) => ValidateInviteResponse {
                    valid: true,
                    reason: None,
                },
            };
            Ok(response)
        })
        .await?;

    Ok(Json(response))
}

#[derive(Debug, Default, Deserialize)]
pub struct AdminIssueInvitesInput {
    #[serde(default)]
    pub did: Option<String>,
    #[serde(default)]
    pub count: Option<usize>,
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
pub struct AdminIssueInvitesResponse {
    pub period: String,
    pub expires_at: String,
    pub codes: Vec<AdminIssuedInvite>,
}

pub async fn admin_issue(
    State(state): State<AppState>,
    Json(body): Json<AdminIssueInvitesInput>,
) -> XrpcResult<Json<AdminIssueInvitesResponse>> {
    let count = body.count.unwrap_or(1);
    if !(1..=MAX_ADMIN_ISSUE_COUNT).contains(&count) {
        return Err(XrpcError::bad_request("count must be between 1 and 100"));
    }
    let inviter_did = body
        .did
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let now = Utc::now();
    let period = period_for(now);
    let created_at = now.to_rfc3339();
    let expires_at = (now + Duration::days(INVITE_TTL_DAYS)).to_rfc3339();
    let config = state.config.clone();

    let period_for_db = period.clone();
    let expires_for_db = expires_at.clone();
    let codes = state
        .db
        .write(move |conn| -> XrpcResult<Vec<AdminIssuedInvite>> {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

            if let Some(ref did) = inviter_did {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM users WHERE did = ?1)",
                    params![did],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Err(XrpcError::bad_request("Target user DID not found"));
                }
            }

            let mut issued = Vec::with_capacity(count);
            for _ in 0..count {
                let id = Uuid::new_v4().to_string();
                let (code, prefix) = generate_code();
                let code_hash = hash_code(&config, &code);
                tx.execute(
                    "INSERT INTO invite_codes (
                        id, code_hash, code_prefix, inviter_did, period,
                        created_at, expires_at, admin_issued
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1)",
                    params![
                        id,
                        code_hash,
                        prefix,
                        inviter_did,
                        period_for_db,
                        created_at,
                        expires_for_db,
                    ],
                )?;
                issued.push(AdminIssuedInvite {
                    id,
                    code,
                    prefix,
                    expires_at: expires_for_db.clone(),
                });
            }

            tx.commit()?;
            Ok(issued)
        })
        .await?;

    Ok(Json(AdminIssueInvitesResponse {
        period,
        expires_at,
        codes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_code_has_expected_format_and_alphabet() {
        let (code, prefix) = generate_code();
        assert_eq!(code.len(), 17, "code={code}");
        assert!(code.starts_with("OC-"));
        assert_eq!(prefix, &code[..7]);
        let parts: Vec<&str> = code.split('-').collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "OC");
        for group in &parts[1..] {
            assert_eq!(group.len(), 4);
            assert!(
                group.bytes().all(|b| CROCKFORD_BASE32.contains(&b)),
                "unexpected character in {group}"
            );
        }

        let (other, _) = generate_code();
        assert_ne!(code, other);
    }

    #[test]
    fn normalize_and_hash_accept_formatting_variants() {
        let mut cfg = Config::from_env();
        cfg.key_secret = "invite-test-secret".to_owned();
        let canonical = "OC-7K9M-2P4Q-8R3T";
        let expected = hash_code(&cfg, canonical);
        assert_eq!(expected.len(), 64);

        for variant in [
            "oc-7k9m-2p4q-8r3t",
            "  oc 7k9m 2p4q 8r3t  ",
            "OC7K9M2P4Q8R3T",
            "oc_7k9m.2p4q/8r3t",
        ] {
            assert_eq!(
                normalize_code(variant),
                "OC7K9M2P4Q8R3T",
                "variant={variant}"
            );
            assert_eq!(hash_code(&cfg, variant), expected, "variant={variant}");
        }

        let mut other_cfg = cfg.clone();
        other_cfg.key_secret = "different-secret".to_owned();
        assert_ne!(hash_code(&other_cfg, canonical), expected);
    }

    #[test]
    fn period_uses_utc_plus_8_month_boundary() {
        let before = DateTime::parse_from_rfc3339("2026-04-30T15:59:59Z")
            .unwrap()
            .with_timezone(&Utc);
        let at_midnight_cst = DateTime::parse_from_rfc3339("2026-04-30T16:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(period_for(before), "2026-04");
        assert_eq!(period_for(at_midnight_cst), "2026-05");
    }

    #[test]
    fn expiry_check_handles_rfc3339_variants() {
        let now = DateTime::parse_from_rfc3339("2026-12-07T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert!(is_expired("2026-12-07T11:59:59Z", now));
        assert!(is_expired("2026-12-07T12:00:00Z", now));
        assert!(!is_expired("2026-12-07T12:00:01Z", now));
        assert!(!is_expired("2026-12-07T20:00:01+08:00", now));
        assert!(is_expired("2026-12-07T19:59:59+08:00", now));
        assert!(is_expired("not-a-timestamp", now));
    }
}
