mod queries;

pub use queries::*;

use rusqlite::{Connection, Result};
use std::collections::HashSet;

pub const PRAGMAS_SQL: &str = "
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA recursive_triggers = ON;
";

pub const CORE_SCHEMA_SQL: &str = include_str!("schema_core.sql");
pub const SYNC_SCHEMA_SQL: &str = include_str!("schema_sync.sql");
pub const BOOKMARKS_SCHEMA_SQL: &str = include_str!("schema_bookmarks.sql");

pub fn apply_pragmas(conn: &Connection) -> Result<()> {
    conn.execute_batch(PRAGMAS_SQL)
}

/// Add missing columns to an already-existing table before creating dependent indexes.
/// Returns `Ok(false)` when `table` does not exist yet.
pub fn add_missing_columns(
    conn: &Connection,
    table: &str,
    columns: &[(&str, &str)],
) -> Result<bool> {
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let existing = stmt
        .query_map([table], |row| row.get::<_, String>(0))?
        .collect::<Result<HashSet<_>>>()?;
    if existing.is_empty() {
        return Ok(false);
    }
    for &(name, definition) in columns {
        if !existing.contains(name) {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {name} {definition}"
            ))?;
        }
    }
    Ok(true)
}

/// Upgrade pre-v1 tables (if present) and install the canonical shared base schema.
pub fn install_base_schema(conn: &Connection) -> Result<()> {
    let had_users = add_missing_columns(
        conn,
        "users",
        &[
            ("email_confirmed", "INTEGER NOT NULL DEFAULT 0"),
            ("account_type", "TEXT NOT NULL DEFAULT 'active'"),
            ("lifecycle_state", "TEXT NOT NULL DEFAULT 'active'"),
            ("merged_into_did", "TEXT REFERENCES users(did)"),
            ("persona_owner_did", "TEXT REFERENCES users(did)"),
            ("federation_opt_in", "INTEGER NOT NULL DEFAULT 0"),
            ("signing_key_enc", "BLOB"),
            ("rotation_key_enc", "BLOB"),
            ("claimed_at", "TEXT"),
            (
                "invited_by_did",
                "TEXT REFERENCES users(did) ON DELETE SET NULL",
            ),
        ],
    )?;
    if had_users {
        conn.execute_batch(
            "UPDATE users SET account_type = 'shadow', lifecycle_state = 'shadow'
             WHERE is_external = 1 AND account_type = 'active' AND lifecycle_state = 'active'",
        )?;
    }
    add_missing_columns(
        conn,
        "posts",
        &[("school_id", "INTEGER"), ("source_key", "TEXT")],
    )?;
    add_missing_columns(
        conn,
        "sync_runs",
        &[
            ("media_failed", "INTEGER NOT NULL DEFAULT 0"),
            ("media_cooldown", "INTEGER NOT NULL DEFAULT 0"),
            ("warnings_json", "TEXT"),
        ],
    )?;
    conn.execute_batch(CORE_SCHEMA_SQL)?;
    conn.execute_batch(SYNC_SCHEMA_SQL)
}

/// Install the shared `bookmarks` table and its indexes.
pub fn install_bookmarks_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(BOOKMARKS_SCHEMA_SQL)
}

/// Initialize a connection opened by `campus-sync` without clobbering `PRAGMA user_version`
/// managed by `open-campus-server`.
pub fn init_sync_schema(conn: &Connection) -> Result<()> {
    apply_pragmas(conn)?;
    install_base_schema(conn)?;
    install_bookmarks_schema(conn)
}
