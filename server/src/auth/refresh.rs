use rusqlite::{Connection, params};

/// Persist the DID and time of that user's latest successful token refresh.
pub(crate) fn record_token_refresh(
    conn: &Connection,
    user_did: &str,
    refreshed_at: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO user_token_refreshes (user_did, refreshed_at)
         VALUES (?1, ?2)
         ON CONFLICT(user_did) DO UPDATE SET refreshed_at = excluded.refreshed_at",
        params![user_did, refreshed_at],
    )?;
    Ok(())
}

/// Persist the DID and time of that user's latest login or token issuance.
pub(crate) fn record_token_login(
    conn: &Connection,
    user_did: &str,
    logged_in_at: i64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO user_token_refreshes (user_did, last_login_at)
         VALUES (?1, ?2)
         ON CONFLICT(user_did) DO UPDATE SET last_login_at = excluded.last_login_at",
        params![user_did, logged_in_at],
    )?;
    Ok(())
}
