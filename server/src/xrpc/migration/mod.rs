//! Claim, merge, and opt-out migration flow.
//!
//! Organized into submodules: `search` (shadow search & suggested posts),
//! `challenge` (challenge creation & verification), `apply` (claim upgrade,
//! merge & opt-out state transitions), and `bindings` (binding settings).

mod apply;
mod bindings;
mod challenge;
mod search;

pub use apply::{ApplyCredentials, ChallengeRow, apply_verified_challenge};
pub use bindings::{UpdateSyncModeInput, list_bindings, update_sync_mode};
pub use challenge::{
    CreateChallengeInput, VerifyAndApplyInput, create_challenge, verify_and_apply,
};
pub use search::{SearchShadowQuery, search_shadow};

use crate::xrpc::{XrpcError, XrpcResult};
use rusqlite::{OptionalExtension, params};

pub(super) fn validate_platform(raw: &str) -> Result<&'static str, XrpcError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dlxy" => Ok("dlxy"),
        "xym" => Ok("xym"),
        _ => Err(XrpcError::bad_request(
            "Unsupported platform (expected 'dlxy' or 'xym')",
        )),
    }
}

pub(super) fn validate_external_uid(raw: &str) -> Result<String, XrpcError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(XrpcError::bad_request(
            "externalUid must be a positive numeric string",
        ));
    }
    let parsed: u64 = trimmed
        .parse()
        .map_err(|_| XrpcError::bad_request("Invalid externalUid"))?;
    if parsed == 0 {
        return Err(XrpcError::bad_request("externalUid must be positive"));
    }
    Ok(parsed.to_string())
}

pub(super) fn validate_action(raw: &str) -> Result<&'static str, XrpcError> {
    match raw.trim() {
        "claim_upgrade" => Ok("claim_upgrade"),
        "claim_merge" => Ok("claim_merge"),
        "claim_separate" => Ok("claim_separate"),
        "opt_out" => Ok("opt_out"),
        _ => Err(XrpcError::bad_request(
            "Unsupported action (expected claim_upgrade, claim_merge, claim_separate, or opt_out)",
        )),
    }
}

pub(super) fn load_unclaimed_shadow_did(
    conn: &rusqlite::Connection,
    platform: &str,
    external_uid: &str,
    not_found_msg: &str,
    claimed_msg: &str,
) -> XrpcResult<String> {
    let row: Option<(String, String)> = conn
        .query_row(
            "SELECT shadow_did, claim_status FROM external_identities
             WHERE platform = ?1 AND external_uid = ?2",
            params![platform, external_uid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((shadow_did, claim_status)) = row else {
        return Err(XrpcError::not_found(not_found_msg));
    };
    if claim_status != "unclaimed" {
        return Err(XrpcError::bad_request(claimed_msg));
    }
    Ok(shadow_did)
}

#[cfg(test)]
mod tests {
    use super::challenge::challenge_is_expired;
    use super::*;
    use chrono::{Duration, Utc};

    fn challenge(expires_at: String) -> ChallengeRow {
        ChallengeRow {
            id: "challenge".to_owned(),
            requester_did: None,
            platform: "dlxy".to_owned(),
            external_uid: "42".to_owned(),
            action: "opt_out".to_owned(),
            status: "pending".to_owned(),
            expires_at,
        }
    }

    #[test]
    fn platform_filter_is_normalized_and_closed() {
        assert_eq!(validate_platform(" DLXY ").unwrap(), "dlxy");
        assert_eq!(validate_platform("xym").unwrap(), "xym");
        assert!(validate_platform("threads").is_err());
    }

    #[test]
    fn external_uid_must_be_a_positive_integer() {
        assert_eq!(validate_external_uid(" 42 ").unwrap(), "42");
        assert!(validate_external_uid("").is_err());
        assert!(validate_external_uid("0").is_err());
        assert!(validate_external_uid("4x").is_err());
    }

    #[test]
    fn challenge_expiry_uses_the_stored_timestamp() {
        let past = (Utc::now() - Duration::minutes(1)).to_rfc3339();
        let future = (Utc::now() + Duration::minutes(1)).to_rfc3339();
        assert!(challenge_is_expired(&challenge(past)));
        assert!(!challenge_is_expired(&challenge(future)));
    }
}
