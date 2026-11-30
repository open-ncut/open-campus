mod migrations;
mod pool;

pub use pool::Db;

use crate::config::Config;
use crate::labels::{LABEL_ANON_MIRROR, emit_label, mirror_label_for_platform};
use crate::plc::create_plc_identity;
use chrono::Utc;
use rusqlite::{Connection, params};

impl Db {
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
            )
            .map_err(|e| e.to_string())?;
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
            emit_label(&tx, cfg, &new_did, None, LABEL_ANON_MIRROR).map_err(|e| e.to_string())?;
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
        tx.execute(
            "UPDATE post_records SET quote_uri = ?1 WHERE quote_uri = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| e.to_string())?;

        // Redirected bookmarks retain their original timestamp. A bookmark already at
        // the destination wins if both URIs had been saved by the same viewer.
        tx.execute(
            "UPDATE OR IGNORE bookmarks SET post_uri = ?1 WHERE post_uri = ?2",
            params![new_uri, old_uri],
        )
        .map_err(|e| format!("rehome bookmarks for {old_uri}: {e}"))?;
        tx.execute("DELETE FROM bookmarks WHERE post_uri = ?1", [old_uri])
            .map_err(|e| format!("deduplicate redirected bookmarks for {old_uri}: {e}"))?;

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

    let memberships = {
        let mut stmt = tx
            .prepare(
                "SELECT uri, json_set(record_json, '$.subject', ?1)
                      FROM list_items WHERE subject_did = ?2",
            )
            .map_err(|e| e.to_string())?;
        stmt.query_map(params![to_did, from_did], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?
    };
    for (uri, record) in memberships {
        let cid = crate::cid::cid_from_bytes(record.as_bytes());
        tx.execute(
            "UPDATE list_items SET record_json = ?1, cid = ?2 WHERE uri = ?3",
            params![record, cid, uri],
        )
        .map_err(|e| e.to_string())?;
    }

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
