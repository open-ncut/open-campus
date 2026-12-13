use rusqlite::{Connection, Result, TransactionBehavior};
use std::collections::HashSet;

struct Migration {
    version: i32,
    apply: fn(&Connection) -> Result<()>,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        apply: install_base_schema,
    },
    Migration {
        version: 2,
        apply: install_bookmarks_and_search,
    },
    Migration {
        version: 3,
        apply: |conn| conn.execute_batch(include_str!("v3_moderation.sql")),
    },
    Migration {
        version: 4,
        apply: |conn| conn.execute_batch(include_str!("local_social.sql")),
    },
    Migration {
        version: 5,
        apply: |conn| conn.execute_batch(include_str!("graph.sql")),
    },
    Migration {
        version: 6,
        apply: |conn| conn.execute_batch(include_str!("chat.sql")),
    },
    Migration {
        version: 7,
        apply: |conn| conn.execute_batch(include_str!("account_and_drafts.sql")),
    },
    Migration {
        version: 8,
        apply: |conn| conn.execute_batch(include_str!("push.sql")),
    },
    Migration {
        version: 9,
        apply: |conn| conn.execute_batch(include_str!("moderation_inbox.sql")),
    },
    Migration {
        version: 10,
        apply: |conn| conn.execute_batch(include_str!("video.sql")),
    },
    Migration {
        version: 11,
        apply: |conn| conn.execute_batch(include_str!("polls.sql")),
    },
    Migration {
        version: 12,
        apply: |conn| conn.execute_batch(include_str!("verification.sql")),
    },
    Migration {
        version: 13,
        apply: |conn| conn.execute_batch(include_str!("share_cards.sql")),
    },
    Migration {
        version: 14,
        apply: install_invite_codes,
    },
    Migration {
        version: 15,
        apply: upgrade_invite_codes_v2,
    },
    Migration {
        version: 16,
        apply: |conn| conn.execute_batch(include_str!("admins.sql")),
    },
];

pub(super) fn run(conn: &mut Connection) -> Result<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA recursive_triggers = ON;",
    )?;
    apply_migrations(conn, MIGRATIONS)
}

/// Lock before reading the version so concurrent openers backfill FTS exactly once.
/// DDL, backfill and version changes commit together, including on a fresh database.
fn apply_migrations(conn: &mut Connection, steps: &[Migration]) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: i32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version != 0 && !steps.iter().any(|step| step.version == version) {
        return Err(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_SCHEMA),
            Some(format!("Unsupported database schema version {version}")),
        ));
    }
    for step in steps.iter().filter(|step| step.version > version) {
        (step.apply)(&tx)?;
        tx.pragma_update(None, "user_version", step.version)?;
    }
    tx.commit()
}

/// Existing v0 tables need their columns before schema.sql can create dependent indexes.
/// A missing table is created with all columns by the schema install.
fn add_missing_columns(conn: &Connection, table: &str, columns: &[(&str, &str)]) -> Result<bool> {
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

fn install_base_schema(conn: &Connection) -> Result<()> {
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
    conn.execute_batch(include_str!("schema.sql"))
}

fn install_bookmarks_and_search(conn: &Connection) -> Result<()> {
    conn.execute_batch(include_str!("v2_bookmarks.sql"))?;
    conn.execute_batch(include_str!("posts_fts.sql"))
}

fn install_invite_codes(conn: &Connection) -> Result<()> {
    add_missing_columns(
        conn,
        "users",
        &[(
            "invited_by_did",
            "TEXT REFERENCES users(did) ON DELETE SET NULL",
        )],
    )?;
    conn.execute_batch(include_str!("invite_codes.sql"))
}

fn upgrade_invite_codes_v2(conn: &Connection) -> Result<()> {
    add_missing_columns(
        conn,
        "invite_codes",
        &[
            ("revoked_by", "TEXT"),
            ("revoke_reason", "TEXT"),
            ("note", "TEXT"),
        ],
    )?;
    conn.execute_batch(include_str!("invite_codes_v2.sql"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_one_is_complete_before_the_search_migration() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        apply_migrations(&mut conn, &MIGRATIONS[..1])?;
        let version = |conn: &Connection| {
            conn.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))
        };
        assert_eq!(version(&conn)?, 1);
        let tables = conn
            .prepare(
                "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT GLOB 'sqlite_*'",
            )?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<HashSet<_>>>()?;
        let expected = "users external_identities anonymous_mirror_actors claim_challenges
            claim_verifications plc_operations handle_aliases did_aliases uri_redirects
            suppressed_external_items app_passwords labels verifications posts likes reposts
            follows blobs user_preferences notifications sync_state revoked_tokens sync_sources
            media_cache media_failures sync_runs";
        assert_eq!(
            tables,
            expected.split_whitespace().map(str::to_owned).collect()
        );

        conn.execute_batch(
            "INSERT INTO users(did, handle, created_at)
             VALUES ('did:test:a', 'a.test', '2025-03-01T00:00:00Z');
             INSERT INTO posts(uri, rkey, cid, author_did, text, created_at)
             VALUES ('at://did:test:a/app.bsky.feed.post/one', 'one', 'cid', 'did:test:a',
                     '校园图书馆', '2025-03-01T00:00:00Z');",
        )?;
        apply_migrations(&mut conn, &MIGRATIONS[..2])?;
        assert_eq!(version(&conn)?, 2);
        let hits: i64 = conn.query_row(
            "SELECT count(*) FROM posts_fts WHERE posts_fts MATCH '图书馆'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(hits, 1);
        conn.execute(
            "INSERT INTO bookmarks(user_did, post_uri, post_cid, created_at)
             SELECT author_did, uri, cid, created_at FROM posts",
            [],
        )?;
        Ok(())
    }

    #[test]
    fn share_card_migration_is_idempotent_and_deduplicates() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        apply_migrations(&mut conn, MIGRATIONS)?;
        apply_migrations(&mut conn, MIGRATIONS)?;

        let version: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, 16);

        let table_count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_schema
             WHERE type = 'table'
               AND name IN ('share_cards', 'share_scans', 'share_conversions', 'post_views')",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(table_count, 4);

        conn.execute(
            "INSERT INTO share_cards (id, post_uri, author_did, created_at)
             VALUES ('card-1', 'at://did:test:author/app.bsky.feed.post/one',
                     'did:test:author', '2026-12-05T00:00:00Z')",
            [],
        )?;
        conn.execute(
            "INSERT INTO share_scans (card_id, day, ip_hash, created_at)
             VALUES ('card-1', '2026-12-05', 'ip-hash-1', '2026-12-05T00:00:00Z')",
            [],
        )?;
        assert!(
            conn.execute(
                "INSERT INTO share_scans (card_id, day, ip_hash, created_at)
                 VALUES ('card-1', '2026-12-05', 'ip-hash-1', '2026-12-05T00:00:01Z')",
                [],
            )
            .is_err()
        );

        conn.execute(
            "INSERT INTO share_conversions (card_id, user_did, created_at)
             VALUES ('card-1', 'did:test:user', '2026-12-05T00:00:00Z')",
            [],
        )?;
        assert!(
            conn.execute(
                "INSERT INTO share_conversions (card_id, user_did, created_at)
                 VALUES ('card-1', 'did:test:user', '2026-12-05T00:00:01Z')",
                [],
            )
            .is_err()
        );

        Ok(())
    }

    #[test]
    fn invite_codes_migration_creates_table_and_upgrades_users_without_column() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "CREATE TABLE users (
                did TEXT PRIMARY KEY,
                handle TEXT NOT NULL UNIQUE,
                created_at TEXT NOT NULL
            );
            PRAGMA user_version = 13;",
        )?;

        apply_migrations(&mut conn, MIGRATIONS)?;
        apply_migrations(&mut conn, MIGRATIONS)?;

        let version: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, 16);

        let has_invited_by: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('users') WHERE name = 'invited_by_did')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_invited_by);

        let has_table: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'invite_codes')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_table);

        let has_index: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'index' AND name = 'idx_invite_codes_inviter_period')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_index);

        Ok(())
    }

    #[test]
    fn invite_codes_v2_migration_upgrades_v14_idempotently() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "CREATE TABLE users (
                did TEXT PRIMARY KEY,
                handle TEXT NOT NULL UNIQUE,
                created_at TEXT NOT NULL,
                invited_by_did TEXT REFERENCES users(did) ON DELETE SET NULL
            );",
        )?;
        conn.execute_batch(include_str!("invite_codes.sql"))?;
        conn.pragma_update(None, "user_version", 14)?;

        apply_migrations(&mut conn, MIGRATIONS)?;
        apply_migrations(&mut conn, MIGRATIONS)?;

        let version: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, 16);

        for col in ["revoked_by", "revoke_reason", "note"] {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('invite_codes') WHERE name = ?1)",
                [col],
                |row| row.get(0),
            )?;
            assert!(exists, "missing column {col}");
        }

        let has_audit_table: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'invite_audit_log')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_audit_table);

        let has_v2_index: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'index' AND name = 'idx_invite_codes_inviter_created')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_v2_index);

        Ok(())
    }

    #[test]
    fn admins_migration_creates_table_idempotently() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        apply_migrations(&mut conn, &MIGRATIONS[..15])?;
        let before: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(before, 15);

        apply_migrations(&mut conn, MIGRATIONS)?;
        apply_migrations(&mut conn, MIGRATIONS)?;

        let after: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(after, 16);

        let has_table: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'admins')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_table);

        Ok(())
    }
}
