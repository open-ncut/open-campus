use super::{XrpcResult, auxiliary};
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SuppressionReason {
    ModerationTakedown,
    UserDeleted,
    UserOptedOut,
}

impl SuppressionReason {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::ModerationTakedown => "moderation_takedown",
            Self::UserDeleted => "user_deleted",
            Self::UserOptedOut => "user_opted_out",
        }
    }
}

/// Tombstone an `external_id` so periodic sync will never re-ingest it.
///
/// Precedence rules:
/// - `moderation_takedown` is never overwritten by `user_deleted` or `user_opted_out`.
/// - `ModerationTakedown` uses `DO NOTHING` on conflict so any pre-existing
///   `user_deleted`/`user_opted_out` tombstone remains intact (preventing appeal
///   restoration from resurrecting user-suppressed items) while keeping existing
///   `moderation_takedown` timestamps untouched.
pub(crate) fn suppress_external_item(
    conn: &Connection,
    external_id: &str,
    reason: SuppressionReason,
    actor_did: &str,
    now: &str,
) -> rusqlite::Result<()> {
    match reason {
        SuppressionReason::ModerationTakedown => {
            conn.execute(
                "INSERT INTO suppressed_external_items (external_id, reason, actor_did, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(external_id) DO NOTHING",
                params![external_id, reason.as_str(), actor_did, now],
            )?;
        }
        SuppressionReason::UserDeleted | SuppressionReason::UserOptedOut => {
            conn.execute(
                "INSERT INTO suppressed_external_items (external_id, reason, actor_did, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(external_id) DO UPDATE SET
                    reason = excluded.reason,
                    actor_did = excluded.actor_did,
                    created_at = excluded.created_at
                 WHERE suppressed_external_items.reason != 'moderation_takedown'",
                params![external_id, reason.as_str(), actor_did, now],
            )?;
        }
    }
    Ok(())
}

/// Look up `posts.external_id` for `uri` (optionally scoped to `author_did_filter`) and
/// record a suppression tombstone if present.
pub(crate) fn suppress_post_external_id(
    conn: &Connection,
    uri: &str,
    author_did_filter: Option<&str>,
    reason: SuppressionReason,
    actor_did: &str,
    now: &str,
) -> rusqlite::Result<()> {
    let ext_id: Option<String> = conn
        .query_row(
            "SELECT external_id FROM posts
             WHERE uri = ?1 AND (?2 IS NULL OR author_did = ?2) AND external_id IS NOT NULL",
            params![uri, author_did_filter],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(ext_id) = ext_id {
        suppress_external_item(conn, &ext_id, reason, actor_did, now)?;
    }
    Ok(())
}

/// Clear a `user_opted_out` tombstone when an owner re-enables sync, without ever
/// clearing a `moderation_takedown` or `user_deleted` tombstone.
pub(crate) fn clear_user_opt_out_suppression(
    conn: &Connection,
    external_id: &str,
    actor_did: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM suppressed_external_items
         WHERE external_id = ?1 AND actor_did = ?2 AND reason = 'user_opted_out'",
        params![external_id, actor_did],
    )?;
    Ok(())
}

/// Remove notifications created by or pointing to `uri`.
pub(crate) fn purge_record_notifications(conn: &Connection, uri: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM notifications WHERE record_uri = ?1 OR reason_subject = ?1",
        params![uri],
    )?;
    Ok(())
}

/// Clean dependent notifications and (for permanent post deletion) auxiliary
/// `threadgate`/`postgate` records belonging to a deleted post.
pub(crate) fn purge_deleted_post_dependents(
    conn: &Connection,
    author_did: &str,
    uri: &str,
    rkey: &str,
    remove_gates: bool,
) -> XrpcResult<()> {
    if remove_gates {
        auxiliary::remove(conn, author_did, auxiliary::THREADGATE, rkey)?;
        auxiliary::remove(conn, author_did, auxiliary::POSTGATE, rkey)?;
    }
    purge_record_notifications(conn, uri)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    fn read_reason(conn: &Connection, external_id: &str) -> Option<String> {
        conn.query_row(
            "SELECT reason FROM suppressed_external_items WHERE external_id = ?1",
            params![external_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
    }

    #[test]
    fn moderation_takedown_is_preserved_against_user_overrides_and_opt_in() {
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            suppress_external_item(
                conn,
                "dlxy:post:1",
                SuppressionReason::ModerationTakedown,
                "admin",
                "2026-12-01T00:00:00Z",
            )
            .unwrap();
            assert_eq!(
                read_reason(conn, "dlxy:post:1").as_deref(),
                Some("moderation_takedown")
            );

            suppress_external_item(
                conn,
                "dlxy:post:1",
                SuppressionReason::UserDeleted,
                "did:plc:alice",
                "2026-12-02T00:00:00Z",
            )
            .unwrap();
            suppress_external_item(
                conn,
                "dlxy:post:1",
                SuppressionReason::UserOptedOut,
                "did:plc:alice",
                "2026-12-03T00:00:00Z",
            )
            .unwrap();
            clear_user_opt_out_suppression(conn, "dlxy:post:1", "admin").unwrap();
            assert_eq!(
                read_reason(conn, "dlxy:post:1").as_deref(),
                Some("moderation_takedown")
            );
        });
    }

    #[test]
    fn user_opt_out_can_be_cleared_without_affecting_user_deleted() {
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            suppress_external_item(
                conn,
                "dlxy:user:42",
                SuppressionReason::UserOptedOut,
                "did:plc:alice",
                "2026-12-01T00:00:00Z",
            )
            .unwrap();
            clear_user_opt_out_suppression(conn, "dlxy:user:42", "did:plc:alice").unwrap();
            assert_eq!(read_reason(conn, "dlxy:user:42"), None);

            suppress_external_item(
                conn,
                "dlxy:post:99",
                SuppressionReason::UserDeleted,
                "did:plc:alice",
                "2026-12-01T00:00:00Z",
            )
            .unwrap();
            clear_user_opt_out_suppression(conn, "dlxy:post:99", "did:plc:alice").unwrap();
            assert_eq!(
                read_reason(conn, "dlxy:post:99").as_deref(),
                Some("user_deleted")
            );
        });
    }
}
