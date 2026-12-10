use super::model::{InviteRecord, InviteState, invalid_invite_code};
use super::store::{insert_audit_log, load_record_by_hash};
use super::token::InviteToken;
use crate::config::Config;
use crate::db::Db;
use crate::xrpc::XrpcResult;
use chrono::{DateTime, Utc};
use rusqlite::{Transaction, params};

/// Result of preflight invite admission checks before CPU-intensive work.
#[derive(Debug, Clone)]
pub enum CheckedAdmission {
    Open,
    Reserved {
        invite_id: String,
        code_hash: String,
    },
}

impl CheckedAdmission {
    pub fn open() -> Self {
        Self::Open
    }

    /// Re-validates the reserved invite inside the write transaction before
    /// generating PLC identities or inserting user rows.
    pub fn verify_in_tx(
        self,
        tx: &Transaction<'_>,
        config: &Config,
        now: DateTime<Utc>,
    ) -> XrpcResult<VerifiedTxAdmission> {
        match self {
            Self::Open => {
                if config.invite_required {
                    return Err(invalid_invite_code());
                }
                Ok(VerifiedTxAdmission {
                    invite_id: None,
                    invited_by_did: None,
                })
            }
            Self::Reserved {
                invite_id,
                code_hash,
            } => {
                let Some(record) = load_record_by_hash(tx, &code_hash)? else {
                    return Err(invalid_invite_code());
                };
                if record.id != invite_id || !matches!(record.state(now), InviteState::Active) {
                    return Err(invalid_invite_code());
                }
                Ok(VerifiedTxAdmission {
                    invite_id: Some(record.id),
                    invited_by_did: record.inviter_did,
                })
            }
        }
    }
}

/// Invite verified inside the active write transaction; call
/// [`finalize_redemption`] once the `users` row exists to satisfy foreign keys.
pub struct VerifiedTxAdmission {
    invite_id: Option<String>,
    invited_by_did: Option<String>,
}

impl VerifiedTxAdmission {
    pub fn invited_by_did(&self) -> Option<&str> {
        self.invited_by_did.as_deref()
    }

    pub fn finalize_redemption(
        self,
        tx: &Transaction<'_>,
        used_by_did: &str,
        now: DateTime<Utc>,
    ) -> XrpcResult<()> {
        if let Some(invite_id) = self.invite_id {
            let used_at = now.to_rfc3339();
            let changed = tx.execute(
                "UPDATE invite_codes
                 SET used_at = ?1, used_by_did = ?2
                 WHERE id = ?3 AND used_at IS NULL AND revoked_at IS NULL",
                params![used_at, used_by_did, invite_id],
            )?;
            if changed != 1 {
                return Err(invalid_invite_code());
            }
            insert_audit_log(
                tx,
                "redeem",
                &invite_id,
                "system",
                None,
                Some(used_by_did),
                None,
                &used_at,
            )?;
        }
        Ok(())
    }
}

pub struct AdmissionGate;

impl AdmissionGate {
    /// Phase-1 preflight check executed before Argon2 password hashing.
    pub async fn preflight(
        db: &Db,
        config: &Config,
        raw_invite: Option<&str>,
    ) -> XrpcResult<CheckedAdmission> {
        let trimmed = raw_invite.map(str::trim).filter(|s| !s.is_empty());
        let Some(raw) = trimmed else {
            if config.invite_required {
                return Err(invalid_invite_code());
            }
            return Ok(CheckedAdmission::Open);
        };

        let Some(code_hash) = InviteToken::hash(config, raw) else {
            return Err(invalid_invite_code());
        };
        let now = Utc::now();
        let hash_for_db = code_hash.clone();
        let record: Option<InviteRecord> = db
            .read(move |conn| Ok(load_record_by_hash(conn, &hash_for_db)?))
            .await?;

        let Some(rec) = record else {
            return Err(invalid_invite_code());
        };
        if !matches!(rec.state(now), InviteState::Active) {
            return Err(invalid_invite_code());
        }

        Ok(CheckedAdmission::Reserved {
            invite_id: rec.id,
            code_hash,
        })
    }
}
