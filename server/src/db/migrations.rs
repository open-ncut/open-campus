use campus_core::db::{
    add_missing_columns, apply_pragmas, install_base_schema, install_bookmarks_schema,
};
use rusqlite::{Connection, Result, TransactionBehavior};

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
    Migration {
        version: 17,
        apply: install_labelers,
    },
    Migration {
        version: 18,
        apply: |conn| conn.execute_batch(include_str!("user_token_refreshes.sql")),
    },
    Migration {
        version: 19,
        apply: |conn| conn.execute_batch(include_str!("user_token_refreshes_login.sql")),
    },
    Migration {
        version: 20,
        apply: |conn| conn.execute_batch(include_str!("post_tag_cache.sql")),
    },
];

pub(super) fn run(conn: &mut Connection) -> Result<()> {
    apply_pragmas(conn)?;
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

fn install_bookmarks_and_search(conn: &Connection) -> Result<()> {
    install_bookmarks_schema(conn)?;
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

fn install_labelers(conn: &Connection) -> Result<()> {
    conn.execute_batch(include_str!("labelers.sql"))?;
    let has_labels: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'labels')",
        [],
        |row| row.get(0),
    )?;
    if has_labels {
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_labels_uri_src_seq ON labels(uri, src_did, seq DESC);
             CREATE INDEX IF NOT EXISTS idx_labels_src_seq ON labels(src_did, seq ASC);",
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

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
            follows blobs user_preferences notifications sync_state sync_migrations revoked_tokens
            sync_sources media_cache media_failures sync_runs";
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
        assert_eq!(version, 20);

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
        assert_eq!(version, 20);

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
        assert_eq!(version, 20);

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
        assert_eq!(after, 20);

        let has_table: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'admins')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_table);

        Ok(())
    }

    #[test]
    fn labelers_migration_creates_tables_and_indexes_idempotently() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        apply_migrations(&mut conn, &MIGRATIONS[..16])?;
        let before: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(before, 16);

        apply_migrations(&mut conn, MIGRATIONS)?;
        apply_migrations(&mut conn, MIGRATIONS)?;

        let after: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(after, 20);

        for table in ["trusted_labelers", "labeler_audit_log"] {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
                [table],
                |row| row.get(0),
            )?;
            assert!(exists, "missing table {table}");
        }
        for index in ["idx_labels_uri_src_seq", "idx_labels_src_seq"] {
            let exists: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'index' AND name = ?1)",
                [index],
                |row| row.get(0),
            )?;
            assert!(exists, "missing index {index}");
        }

        Ok(())
    }

    #[test]
    fn token_refresh_migration_creates_table_idempotently() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        apply_migrations(&mut conn, &MIGRATIONS[..17])?;
        let before: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(before, 17);

        apply_migrations(&mut conn, MIGRATIONS)?;
        apply_migrations(&mut conn, MIGRATIONS)?;

        let after: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(after, 20);

        let has_table: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'user_token_refreshes')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_table);

        let has_index: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'index' AND name = 'idx_user_token_refreshes_refreshed_at')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_index);

        let has_login_index: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'index' AND name = 'idx_user_token_refreshes_last_login_at')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_login_index);

        let has_last_login: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('user_token_refreshes') WHERE name = 'last_login_at')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_last_login);

        let refreshed_at_not_null: i64 = conn.query_row(
            "SELECT \"notnull\" FROM pragma_table_info('user_token_refreshes') WHERE name = 'refreshed_at'",
            [],
            |row| row.get(0),
        )?;
        assert_eq!(refreshed_at_not_null, 0);

        Ok(())
    }

    #[test]
    fn token_login_migration_upgrades_existing_refresh_rows() -> Result<()> {
        let mut conn = Connection::open_in_memory()?;
        apply_migrations(&mut conn, &MIGRATIONS[..17])?;
        conn.execute_batch(
            "CREATE TABLE user_token_refreshes (
                user_did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
                refreshed_at INTEGER NOT NULL
            );
            CREATE INDEX idx_user_token_refreshes_refreshed_at
                ON user_token_refreshes(refreshed_at DESC);
            INSERT INTO users(did, handle, created_at)
                VALUES ('did:test:token', 'token.test', '2026-01-01T00:00:00Z');
            INSERT INTO user_token_refreshes(user_did, refreshed_at)
                VALUES ('did:test:token', 12345);
            PRAGMA user_version = 18;",
        )?;

        apply_migrations(&mut conn, MIGRATIONS)?;
        apply_migrations(&mut conn, MIGRATIONS)?;

        let version: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, 20);

        let (refreshed_at, last_login_at): (Option<i64>, Option<i64>) = conn.query_row(
            "SELECT refreshed_at, last_login_at FROM user_token_refreshes WHERE user_did = 'did:test:token'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(refreshed_at, Some(12345));
        assert_eq!(last_login_at, None);

        let has_login_index: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'index' AND name = 'idx_user_token_refreshes_last_login_at')",
            [],
            |row| row.get(0),
        )?;
        assert!(has_login_index);

        Ok(())
    }
}
