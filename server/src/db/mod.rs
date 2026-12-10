mod migrations;
mod pool;

pub use pool::Db;

use rusqlite::params;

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

/// Escape SQL `LIKE` wildcards (`\`, `%`, `_`) and wrap in `%...%` for
/// substring queries using `ESCAPE '\'`.
pub(crate) fn escape_like_contains(term: &str) -> String {
    let escaped = term
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}
