use crate::config::Config;
use crate::labels::{LABEL_ANON_MIRROR, emit_label, mirror_label_for_platform};
use crate::plc::create_plc_identity;
use chrono::Utc;
use rusqlite::{Connection, params};
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

const SCHEMA_SQL: &str = include_str!("schema.sql");

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA_SQL)?;
        ensure_v2_columns(&conn)?;
        crate::auth::load_revoked_tokens(&conn);
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA_SQL)?;
        ensure_v2_columns(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn with_conn<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&Connection) -> R,
    {
        let guard = self.conn.lock().expect("sqlite mutex poisoned");
        f(&guard)
    }

    pub fn with_conn_mut<F, R>(&self, f: F) -> R
    where
        F: FnOnce(&mut Connection) -> R,
    {
        let mut guard = self.conn.lock().expect("sqlite mutex poisoned");
        f(&mut guard)
    }

    /// Upgrade any legacy v1 path-based `did:web:*:dlxy:*` / `did:web:*:xym:*` shadow accounts
    /// into spec-compliant `did:plc:<24-base32>` identities with `external_identities`,
    /// `plc_operations`, labels, and URI/DID redirects.
    pub fn migrate_legacy_identities(&self, cfg: &Config) {
        self.with_conn_mut(|conn| {
            if let Err(e) = migrate_legacy_identities_inner(conn, cfg) {
                tracing::warn!("Legacy identity migration encountered an error: {e}");
            }
        });
    }
}

fn ensure_v2_columns(conn: &Connection) -> rusqlite::Result<()> {
    let mut existing: HashSet<String> = HashSet::new();
    let mut stmt = conn.prepare("PRAGMA table_info(users)")?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for name in rows.flatten() {
        existing.insert(name);
    }

    let additions: &[(&str, &str)] = &[
        (
            "email_confirmed",
            "ALTER TABLE users ADD COLUMN email_confirmed INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "account_type",
            "ALTER TABLE users ADD COLUMN account_type TEXT NOT NULL DEFAULT 'active'",
        ),
        (
            "lifecycle_state",
            "ALTER TABLE users ADD COLUMN lifecycle_state TEXT NOT NULL DEFAULT 'active'",
        ),
        (
            "merged_into_did",
            "ALTER TABLE users ADD COLUMN merged_into_did TEXT REFERENCES users(did)",
        ),
        (
            "persona_owner_did",
            "ALTER TABLE users ADD COLUMN persona_owner_did TEXT REFERENCES users(did)",
        ),
        (
            "federation_opt_in",
            "ALTER TABLE users ADD COLUMN federation_opt_in INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "signing_key_enc",
            "ALTER TABLE users ADD COLUMN signing_key_enc BLOB",
        ),
        (
            "rotation_key_enc",
            "ALTER TABLE users ADD COLUMN rotation_key_enc BLOB",
        ),
        ("claimed_at", "ALTER TABLE users ADD COLUMN claimed_at TEXT"),
    ];

    for (col, ddl) in additions {
        if !existing.contains(*col) {
            conn.execute(ddl, [])?;
        }
    }

    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_users_lifecycle ON users(account_type, lifecycle_state)",
        [],
    )?;

    // Backfill legacy external rows that were created before `account_type` / `lifecycle_state`.
    conn.execute(
        "UPDATE users
         SET account_type = 'shadow', lifecycle_state = 'shadow'
         WHERE is_external = 1 AND account_type = 'active' AND lifecycle_state = 'active'",
        [],
    )?;

    // Ensure multi-school columns exist on `posts` for existing databases.
    let mut post_cols: HashSet<String> = HashSet::new();
    let mut post_stmt = conn.prepare("PRAGMA table_info(posts)")?;
    for name in post_stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .flatten()
    {
        post_cols.insert(name);
    }
    if !post_cols.contains("school_id") {
        conn.execute("ALTER TABLE posts ADD COLUMN school_id INTEGER", [])?;
    }
    if !post_cols.contains("source_key") {
        conn.execute("ALTER TABLE posts ADD COLUMN source_key TEXT", [])?;
    }
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_posts_source_school ON posts(source, school_id, created_at DESC)",
        [],
    )?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_posts_source_key ON posts(source_key, created_at DESC)",
        [],
    )?;

    Ok(())
}

struct LegacyUserRow {
    did: String,
    handle: String,
    display_name: Option<String>,
    description: Option<String>,
    avatar_url: Option<String>,
    banner_url: Option<String>,
    created_at: String,
}

fn parse_legacy_external_did(did: &str) -> Option<(&'static str, Option<&str>)> {
    if let Some(key) = did.split(":dlxy:").nth(1) {
        if let Some(uid) = key.strip_prefix('u')
            && uid.chars().all(|c| c.is_ascii_digit())
            && !uid.is_empty()
        {
            return Some(("dlxy", Some(uid)));
        }
        return Some(("dlxy", None));
    }
    if let Some(key) = did.split(":xym:").nth(1) {
        if let Some(uid) = key.strip_prefix('u')
            && uid.chars().all(|c| c.is_ascii_digit())
            && !uid.is_empty()
        {
            return Some(("xym", Some(uid)));
        }
        return Some(("xym", None));
    }
    None
}

fn migrate_legacy_identities_inner(conn: &mut Connection, cfg: &Config) -> Result<(), String> {
    let legacy_users: Vec<LegacyUserRow> = {
        let mut stmt = conn
            .prepare(
                "SELECT did, handle, display_name, description, avatar_url, banner_url, created_at
                 FROM users
                 WHERE did LIKE 'did:web:%:dlxy:%' OR did LIKE 'did:web:%:xym:%'",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_map([], |r| {
            Ok(LegacyUserRow {
                did: r.get(0)?,
                handle: r.get(1)?,
                display_name: r.get(2)?,
                description: r.get(3)?,
                avatar_url: r.get(4)?,
                banner_url: r.get(5)?,
                created_at: r.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect()
    };

    if legacy_users.is_empty() {
        return Ok(());
    }

    let total = legacy_users.len();
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let now = Utc::now().to_rfc3339();

    for old in legacy_users {
        let Some((platform, maybe_uid)) = parse_legacy_external_did(&old.did) else {
            continue;
        };

        let (account_type, lifecycle_state, new_handle) = match maybe_uid {
            Some(uid) => (
                "shadow",
                "shadow",
                format!("u{uid}.{platform}.{}", cfg.domain),
            ),
            None => {
                let short = old
                    .did
                    .rsplit(':')
                    .next()
                    .unwrap_or("anon")
                    .chars()
                    .take(12)
                    .collect::<String>();
                (
                    "anonymous_mirror",
                    "shadow",
                    format!("anon-{short}.{platform}.{}", cfg.domain),
                )
            }
        };

        let plc = create_plc_identity(&tx, cfg, &new_handle)?;
        let new_did = plc.did;

        // Free up the old handle temporarily if needed (old handles were `dlxy-*` / `xym-*` so no collision).
        tx.execute(
            "INSERT INTO users (
                did, handle, display_name, description, avatar_url, banner_url,
                is_external, account_type, lifecycle_state,
                signing_key_enc, rotation_key_enc, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8, ?9, ?10, ?11)",
            params![
                new_did,
                new_handle,
                old.display_name,
                old.description,
                old.avatar_url,
                old.banner_url,
                account_type,
                lifecycle_state,
                plc.signing_key_enc,
                plc.rotation_key_enc,
                old.created_at,
            ],
        )
        .map_err(|e| format!("insert migrated user {}: {e}", old.did))?;

        rehome_user_data_tx(&tx, &old.did, &new_did, &now)?;

        // Register handle & DID aliases so any legacy links still resolve cleanly.
        let _ = tx.execute(
            "INSERT OR IGNORE INTO handle_aliases (old_handle, did, reserved_until, created_at)
             VALUES (?1, ?2, NULL, ?3)",
            params![old.handle, new_did, now],
        );
        let _ = tx.execute(
            "INSERT OR REPLACE INTO did_aliases (old_did, canonical_did, created_at)
             VALUES (?1, ?2, ?3)",
            params![old.did, new_did, now],
        );

        if let Some(uid) = maybe_uid {
            let _ = tx.execute(
                "INSERT OR IGNORE INTO external_identities (
                    platform, external_uid, shadow_did, claim_status, sync_mode,
                    last_ext_nickname, last_ext_avatar, last_ext_profile_at
                 ) VALUES (?1, ?2, ?3, 'unclaimed', 'mirror_to_shadow', ?4, ?5, ?6)",
                params![
                    platform,
                    uid,
                    new_did,
                    old.display_name,
                    old.avatar_url,
                    old.created_at,
                ],
            );
            emit_label(
                &tx,
                cfg,
                &new_did,
                None,
                mirror_label_for_platform(platform),
            );
        } else {
            let scope_key = format!(
                "{platform}:legacy:{}",
                old.display_name.as_deref().unwrap_or(&old.did)
            );
            let _ = tx.execute(
                "INSERT OR IGNORE INTO anonymous_mirror_actors (scope_key, did, created_at)
                 VALUES (?1, ?2, ?3)",
                params![scope_key, new_did, now],
            );
            emit_label(&tx, cfg, &new_did, None, LABEL_ANON_MIRROR);
        }

        tx.execute("DELETE FROM users WHERE did = ?1", params![old.did])
            .map_err(|e| format!("delete legacy user {}: {e}", old.did))?;
    }

    tx.commit().map_err(|e| e.to_string())?;
    tracing::info!("Migrated {total} legacy path-based did:web shadow accounts to did:plc");
    Ok(())
}

/// Atomically re-home all posts, replies, likes, reposts, follows, and notifications from
/// `from_did` to `to_did`, preserving `AtUri(post.uri).host === post.author.did` and recording
/// every URI mapping in `uri_redirects`.
///
/// Must be called inside an open transaction.
pub fn rehome_user_data_tx(
    tx: &rusqlite::Transaction<'_>,
    from_did: &str,
    to_did: &str,
    now: &str,
) -> Result<usize, String> {
    if from_did == to_did {
        return Ok(0);
    }

    // 1. Collect all posts authored by `from_did`.
    let owned_posts: Vec<(String, String)> = {
        let mut stmt = tx
            .prepare("SELECT uri, rkey FROM posts WHERE author_did = ?1")
            .map_err(|e| e.to_string())?;
        stmt.query_map(params![from_did], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .collect()
    };

    // Temporarily defer FK checks inside this transaction while re-keying post primary keys.
    tx.execute_batch("PRAGMA defer_foreign_keys = ON;")
        .map_err(|e| e.to_string())?;

    let mut moved_posts = 0usize;
    for (old_uri, rkey) in &owned_posts {
        let new_uri = format!("at://{to_did}/app.bsky.feed.post/{rkey}");
        if old_uri == &new_uri {
            continue;
        }
        tx.execute(
            "UPDATE posts SET uri = ?1, author_did = ?2 WHERE uri = ?3",
            params![new_uri, to_did, old_uri],
        )
        .map_err(|e| format!("rehome post {old_uri} -> {new_uri}: {e}"))?;

        tx.execute(
            "UPDATE posts SET reply_root_uri = ?1 WHERE reply_root_uri = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE posts SET reply_parent_uri = ?1 WHERE reply_parent_uri = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| e.to_string())?;

        // Update likes & reposts pointing to this post.
        tx.execute(
            "UPDATE likes SET post_uri = ?1 WHERE post_uri = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE reposts SET post_uri = ?1 WHERE post_uri = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| e.to_string())?;

        // Update notifications & labels referencing this post URI.
        tx.execute(
            "UPDATE notifications SET reason_subject = ?1 WHERE reason_subject = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE notifications SET record_uri = ?1 WHERE record_uri = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "UPDATE labels SET uri = ?1 WHERE uri = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| e.to_string())?;

        // Record redirect (and update any prior redirect chains pointing to old_uri).
        tx.execute(
            "UPDATE uri_redirects SET new_uri = ?1 WHERE new_uri = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR REPLACE INTO uri_redirects (old_uri, new_uri, created_at)
             VALUES (?1, ?2, ?3)",
            params![old_uri, new_uri, now],
        )
        .map_err(|e| e.to_string())?;

        moved_posts += 1;
    }

    // 2. Migrate followers (`followee_did = from_did -> to_did`), deduplicating existing follows & self-follows.
    tx.execute(
        "DELETE FROM follows
         WHERE followee_did = ?1
           AND (follower_did = ?2
                OR follower_did IN (SELECT follower_did FROM follows WHERE followee_did = ?2))",
        params![from_did, to_did],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE follows SET followee_did = ?1 WHERE followee_did = ?2",
        params![to_did, from_did],
    )
    .map_err(|e| e.to_string())?;

    // 3. Migrate incoming & outgoing notifications.
    tx.execute(
        "UPDATE notifications SET recipient_did = ?1 WHERE recipient_did = ?2 AND author_did != ?1",
        params![to_did, from_did],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM notifications WHERE recipient_did = ?1",
        params![from_did],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE notifications SET author_did = ?1 WHERE author_did = ?2",
        params![to_did, from_did],
    )
    .map_err(|e| e.to_string())?;

    // 4. Migrate blobs uploaded by `from_did` if any.
    tx.execute(
        "UPDATE blobs SET uploader_did = ?1 WHERE uploader_did = ?2",
        params![to_did, from_did],
    )
    .map_err(|e| e.to_string())?;

    Ok(moved_posts)
}
