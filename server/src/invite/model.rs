pub use crate::account_state::{
    ActiveLocalDid, ensure_active_local_user as require_active_local_user,
};
use crate::xrpc::XrpcError;
use chrono::{DateTime, FixedOffset, Utc};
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

    /// 4-state precedence: `Used > Revoked > Expired > Active`.
    /// Must stay in sync with [`AdminListStatus::sql_clause`].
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

    /// SQLite filter predicate matching [`InviteRecord::state`] 4-state precedence
    /// (`Used > Revoked > Expired > Active`), where `?2` is bound to `now` in RFC 3339.
    pub(super) fn sql_clause(self) -> &'static str {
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
    use crate::db::Db;
    use rusqlite::params;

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

    #[test]
    fn admin_list_status_sql_matches_invite_record_status() {
        let db = Db::open_in_memory().unwrap();
        let now = DateTime::parse_from_rfc3339("2026-12-10T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let now_str = now.to_rfc3339();

        let fixtures: Vec<InviteRecord> = vec![
            InviteRecord {
                id: "active-z".into(),
                expires_at: "2026-12-31T00:00:00Z".into(),
                ..sample_record()
            },
            InviteRecord {
                id: "active-tz".into(),
                expires_at: "2026-12-10T20:05:00+08:00".into(),
                ..sample_record()
            },
            InviteRecord {
                id: "expired-past".into(),
                expires_at: "2026-12-01T00:00:00Z".into(),
                ..sample_record()
            },
            InviteRecord {
                id: "expired-exact-now".into(),
                expires_at: "2026-12-10T12:00:00Z".into(),
                ..sample_record()
            },
            InviteRecord {
                id: "expired-tz".into(),
                expires_at: "2026-12-10T19:55:00+08:00".into(),
                ..sample_record()
            },
            InviteRecord {
                id: "expired-malformed".into(),
                expires_at: "not-a-timestamp".into(),
                ..sample_record()
            },
            InviteRecord {
                id: "revoked-active-ttl".into(),
                revoked_at: Some("2026-12-05T00:00:00Z".into()),
                ..sample_record()
            },
            InviteRecord {
                id: "revoked-expired-ttl".into(),
                expires_at: "2026-12-02T00:00:00Z".into(),
                revoked_at: Some("2026-12-01T12:00:00Z".into()),
                ..sample_record()
            },
            InviteRecord {
                id: "used-active-ttl".into(),
                used_at: Some("2026-12-04T00:00:00Z".into()),
                ..sample_record()
            },
            InviteRecord {
                id: "used-expired-ttl".into(),
                expires_at: "2026-12-02T00:00:00Z".into(),
                used_at: Some("2026-12-01T06:00:00Z".into()),
                ..sample_record()
            },
            InviteRecord {
                id: "used-and-revoked".into(),
                expires_at: "2026-12-02T00:00:00Z".into(),
                used_at: Some("2026-12-01T06:00:00Z".into()),
                revoked_at: Some("2026-12-01T12:00:00Z".into()),
                ..sample_record()
            },
        ];

        db.with_conn(|conn| {
            for (idx, rec) in fixtures.iter().enumerate() {
                conn.execute(
                    "INSERT INTO invite_codes (
                        id, code_hash, code_prefix, inviter_did, period,
                        created_at, expires_at, used_at, revoked_at, admin_issued
                     ) VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, ?7, ?8, 1)",
                    params![
                        rec.id,
                        format!("hash-{idx}"),
                        rec.code_prefix,
                        rec.period,
                        rec.created_at,
                        rec.expires_at,
                        rec.used_at,
                        rec.revoked_at,
                    ],
                )
                .unwrap();
            }

            let checks = [
                (AdminListStatus::All, None),
                (AdminListStatus::Active, Some(InviteStatus::Active)),
                (AdminListStatus::Used, Some(InviteStatus::Used)),
                (AdminListStatus::Revoked, Some(InviteStatus::Revoked)),
                (AdminListStatus::Expired, Some(InviteStatus::Expired)),
            ];

            for (filter_status, expected_status) in checks {
                let mut expected_ids: Vec<String> = fixtures
                    .iter()
                    .filter(|r| expected_status.is_none_or(|s| r.status(now) == s))
                    .map(|r| r.id.clone())
                    .collect();
                expected_ids.sort();

                let sql = format!(
                    "SELECT id FROM invite_codes WHERE (?1 IS NULL OR inviter_did = ?1) AND ({}) ORDER BY id LIMIT ?3",
                    filter_status.sql_clause()
                );
                let mut stmt = conn.prepare(&sql).unwrap();
                let sql_ids: Vec<String> = stmt
                    .query_map(params![Option::<String>::None, now_str, 100i64], |row| {
                        row.get(0)
                    })
                    .unwrap()
                    .map(Result::unwrap)
                    .collect();

                assert_eq!(
                    sql_ids, expected_ids,
                    "SQL mismatch for {filter_status:?}"
                );
            }
        });
    }
}
