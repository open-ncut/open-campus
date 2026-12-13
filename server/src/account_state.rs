use crate::xrpc::{XrpcError, XrpcResult};
use rusqlite::{Connection, OptionalExtension, params};

/// Canonical SQL predicate on `users` identifying an eligible active local account
/// (non-external, `account_type = 'active'`, `lifecycle_state = 'active'`, not merged).
pub const ACTIVE_LOCAL_USER_SQL: &str = "is_external = 0 AND account_type = 'active' AND lifecycle_state = 'active' AND merged_into_did IS NULL";

/// Table-aliased form of [`ACTIVE_LOCAL_USER_SQL`], e.g. `active_local_user_sql("u")`.
#[must_use]
pub fn active_local_user_sql(alias: &str) -> String {
    if alias.is_empty() {
        ACTIVE_LOCAL_USER_SQL.to_owned()
    } else {
        format!(
            "{alias}.is_external = 0 AND {alias}.account_type = 'active' AND {alias}.lifecycle_state = 'active' AND {alias}.merged_into_did IS NULL"
        )
    }
}

/// Verified DID belonging to an active local (non-external, non-shadow, non-merged) user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveLocalDid(String);

impl ActiveLocalDid {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn lookup(conn: &Connection, did: &str) -> rusqlite::Result<Option<Self>> {
        let active: bool = conn.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM users WHERE did = ?1 AND {ACTIVE_LOCAL_USER_SQL})"
            ),
            params![did],
            |row| row.get(0),
        )?;
        Ok(active.then(|| Self(did.to_owned())))
    }
}

pub fn is_active_local_user(conn: &Connection, did: &str) -> rusqlite::Result<bool> {
    Ok(ActiveLocalDid::lookup(conn, did)?.is_some())
}

pub fn ensure_active_local_user(conn: &Connection, did: &str) -> XrpcResult<ActiveLocalDid> {
    ActiveLocalDid::lookup(conn, did)?
        .ok_or_else(|| XrpcError::unauthorized("Account not found or inactive"))
}

/// Verify that `did` exists in `users` and satisfies [`ACTIVE_LOCAL_USER_SQL`], returning its handle.
/// Distinguishes missing DIDs (`"user not found: ..."`) from ineligible external/shadow/deactivated/merged accounts.
pub fn ensure_active_local_user_handle(
    conn: &Connection,
    did: &str,
    role: &str,
) -> Result<String, String> {
    let row: Option<(String, bool)> = conn
        .query_row(
            &format!("SELECT handle, ({ACTIVE_LOCAL_USER_SQL}) FROM users WHERE did = ?1"),
            params![did],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;

    let Some((handle, eligible)) = row else {
        return Err(format!("user not found: {did}"));
    };
    if !eligible {
        return Err(format!(
            "cannot add external or non-local user as {role}: {did} ({handle})"
        ));
    }
    Ok(handle)
}
