use crate::xrpc::{XrpcError, XrpcResult};
use chrono::{DateTime, FixedOffset, Utc};
use rusqlite::{Connection, params};
use serde::Serialize;

pub const MONTHLY_QUOTA: i64 = 2;
pub const INVITE_TTL_DAYS: i64 = 30;
const UTC_PLUS_8_SECS: i32 = 8 * 3600;

pub fn invalid_invite_code() -> XrpcError {
    XrpcError::bad_request_with_code(
        "InvalidInviteCode",
        "Invite code is invalid or already used",
    )
}

/// Calendar month period (`YYYY-MM`) in UTC+8.
pub fn period_for(now: DateTime<Utc>) -> String {
    let tz = FixedOffset::east_opt(UTC_PLUS_8_SECS).expect("valid UTC+8 offset");
    now.with_timezone(&tz).format("%Y-%m").to_string()
}

pub fn is_expired(expires_at: &str, now: DateTime<Utc>) -> bool {
    DateTime::parse_from_rfc3339(expires_at)
        .map(|dt| dt.with_timezone(&Utc) <= now)
        .unwrap_or(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InviteStatus {
    Active,
    Used,
    Revoked,
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InviteOrigin {
    User,
    Admin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InviteState {
    Active,
    Used {
        at: String,
        by: Option<String>,
    },
    Revoked {
        at: String,
        by: Option<String>,
        reason: Option<String>,
    },
    Expired {
        at: String,
    },
}

#[derive(Debug, Clone)]
pub struct InviteRecord {
    pub id: String,
    pub code_prefix: String,
    pub inviter_did: Option<String>,
    pub period: String,
    pub created_at: String,
    pub expires_at: String,
    pub used_at: Option<String>,
    pub used_by_did: Option<String>,
    pub revoked_at: Option<String>,
    pub revoked_by: Option<String>,
    pub revoke_reason: Option<String>,
    pub admin_issued: bool,
    pub note: Option<String>,
}

impl InviteRecord {
    pub fn origin(&self) -> InviteOrigin {
        if self.admin_issued {
            InviteOrigin::Admin
        } else {
            InviteOrigin::User
        }
    }

    pub fn state(&self, now: DateTime<Utc>) -> InviteState {
        if let Some(ref at) = self.used_at {
            return InviteState::Used {
                at: at.clone(),
                by: self.used_by_did.clone(),
            };
        }
        if let Some(ref at) = self.revoked_at {
            return InviteState::Revoked {
                at: at.clone(),
                by: self.revoked_by.clone(),
                reason: self.revoke_reason.clone(),
            };
        }
        if is_expired(&self.expires_at, now) {
            return InviteState::Expired {
                at: self.expires_at.clone(),
            };
        }
        InviteState::Active
    }

    pub fn status(&self, now: DateTime<Utc>) -> InviteStatus {
        match self.state(now) {
            InviteState::Active => InviteStatus::Active,
            InviteState::Used { .. } => InviteStatus::Used,
            InviteState::Revoked { .. } => InviteStatus::Revoked,
            InviteState::Expired { .. } => InviteStatus::Expired,
        }
    }

    pub fn can_user_revoke(&self, viewer_did: &str, now: DateTime<Utc>) -> bool {
        self.origin() == InviteOrigin::User
            && self.inviter_did.as_deref() == Some(viewer_did)
            && matches!(self.state(now), InviteState::Active)
    }

    pub fn to_summary(&self, viewer_did: &str, now: DateTime<Utc>) -> InviteCodeSummary {
        InviteCodeSummary {
            id: self.id.clone(),
            prefix: self.code_prefix.clone(),
            period: self.period.clone(),
            origin: self.origin(),
            status: self.status(now),
            can_revoke: self.can_user_revoke(viewer_did, now),
            created_at: self.created_at.clone(),
            expires_at: self.expires_at.clone(),
            used_at: self.used_at.clone(),
            revoked_at: self.revoked_at.clone(),
        }
    }
}

/// Verified DID belonging to an active local (non-external, non-shadow) user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveLocalDid(String);

impl ActiveLocalDid {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_string(self) -> String {
        self.0
    }

    pub fn lookup(conn: &Connection, did: &str) -> rusqlite::Result<Option<Self>> {
        let active: bool = conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM users
                WHERE did = ?1
                  AND is_external = 0
                  AND account_type = 'active'
                  AND lifecycle_state = 'active'
             )",
            params![did],
            |row| row.get(0),
        )?;
        Ok(active.then(|| Self(did.to_owned())))
    }
}

pub fn require_active_local_user(conn: &Connection, did: &str) -> XrpcResult<ActiveLocalDid> {
    ActiveLocalDid::lookup(conn, did)?
        .ok_or_else(|| XrpcError::unauthorized("Account not found or inactive"))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteCodeSummary {
    pub id: String,
    pub prefix: String,
    pub period: String,
    pub origin: InviteOrigin,
    pub status: InviteStatus,
    pub can_revoke: bool,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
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

#[derive(Debug, Serialize)]
pub struct ValidateInviteResponse {
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_record() -> InviteRecord {
        InviteRecord {
            id: "inv-1".into(),
            code_prefix: "OC-ABCD".into(),
            inviter_did: Some("did:web:alice.test".into()),
            period: "2026-12".into(),
            created_at: "2026-12-01T00:00:00Z".into(),
            expires_at: "2026-12-31T00:00:00Z".into(),
            used_at: None,
            used_by_did: None,
            revoked_at: None,
            revoked_by: None,
            revoke_reason: None,
            admin_issued: false,
            note: None,
        }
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

    #[test]
    fn state_precedence_and_can_revoke_enforce_invariants() {
        let now = DateTime::parse_from_rfc3339("2026-12-10T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let after_expiry = DateTime::parse_from_rfc3339("2027-01-02T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let mut rec = sample_record();
        assert_eq!(rec.status(now), InviteStatus::Active);
        assert!(rec.can_user_revoke("did:web:alice.test", now));
        assert!(!rec.can_user_revoke("did:web:bob.test", now));
        assert_eq!(rec.status(after_expiry), InviteStatus::Expired);
        assert!(!rec.can_user_revoke("did:web:alice.test", after_expiry));

        rec.admin_issued = true;
        assert!(!rec.can_user_revoke("did:web:alice.test", now));

        rec.admin_issued = false;
        rec.revoked_at = Some("2026-12-05T00:00:00Z".into());
        assert_eq!(rec.status(after_expiry), InviteStatus::Revoked);

        rec.used_at = Some("2026-12-04T00:00:00Z".into());
        assert_eq!(rec.status(after_expiry), InviteStatus::Used);
    }
}
