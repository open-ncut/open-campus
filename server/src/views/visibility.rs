use super::PostRow;
use crate::{config::Config, xrpc::graph::list_view_basic};
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Value, json};

/// SQL subquery returning DIDs blocked by or blocking `viewer` (directly or via list).
pub(crate) fn blocked_actors_sql(viewer: &str) -> String {
    format!(
        "SELECT blocked_did FROM blocks WHERE blocker_did = {viewer}
         UNION ALL SELECT blocker_did FROM blocks WHERE blocked_did = {viewer}
         UNION ALL SELECT subject_did FROM list_blocked_actors WHERE user_did = {viewer}
         UNION ALL SELECT user_did FROM list_blocked_actors WHERE subject_did = {viewer}"
    )
}

/// SQL subquery returning DIDs fully muted or blocked (either direction) by `viewer`.
pub(crate) fn muted_or_blocked_actors_sql(viewer: &str) -> String {
    let blocked = blocked_actors_sql(viewer);
    format!(
        "SELECT subject_did FROM mutes WHERE user_did = {viewer} AND only_reposts = 0 AND only_quoteposts = 0
         UNION ALL SELECT subject_did FROM list_muted_actors WHERE user_did = {viewer}
         UNION ALL {blocked}"
    )
}

/// Viewer-scoped post visibility. Anonymous viewers only see local posts:
/// synced external content (dlxy/xym) requires an authenticated session.
pub(crate) const VISIBLE_AUTHOR: &str = "(p.author_did NOT IN (
    SELECT subject_did FROM mutes WHERE user_did = :viewer AND only_reposts = 0 AND only_quoteposts = 0
    UNION ALL SELECT blocked_did FROM blocks WHERE blocker_did = :viewer
    UNION ALL SELECT blocker_did FROM blocks WHERE blocked_did = :viewer
    UNION ALL SELECT subject_did FROM list_muted_actors WHERE user_did = :viewer
    UNION ALL SELECT subject_did FROM list_blocked_actors WHERE user_did = :viewer
    UNION ALL SELECT user_did FROM list_blocked_actors WHERE subject_did = :viewer
    UNION ALL SELECT did FROM users WHERE lifecycle_state = 'deactivated'
) AND (:viewer IS NOT NULL OR p.source = 'local'))";

/// Whether `viewer` may see `post`. Anonymous viewers cannot read synced
/// external content, even when they know the post URI.
pub(crate) fn visible_to_viewer(viewer: Option<&str>, post: &PostRow) -> bool {
    viewer.is_some() || post.source == "local"
}

/// Viewer-scoped SQL predicate for `users` rows: anonymous viewers only see local (`is_external = 0`) actors.
pub(crate) fn visible_user_sql(alias: &str, viewer_param: &str) -> String {
    let col = if alias.is_empty() {
        "is_external".to_owned()
    } else {
        format!("{alias}.is_external")
    };
    format!("({viewer_param} IS NOT NULL OR {col} = 0)")
}

/// Whether `viewer` may see the actor `did`. Anonymous viewers cannot read synced external profiles.
pub(crate) fn actor_visible_to_viewer(
    conn: &Connection,
    viewer: Option<&str>,
    did: &str,
) -> rusqlite::Result<bool> {
    if viewer.is_some() {
        return Ok(true);
    }
    Ok(!super::actor_is_external(conn, did)?)
}

#[derive(Default)]
pub(super) struct Relationship {
    muted: bool,
    muted_only_reposts: bool,
    muted_only_quoteposts: bool,
    blocked_by: bool,
    blocking: Option<String>,
    muted_by_list: Option<String>,
    blocking_by_list: Option<String>,
}

impl Relationship {
    pub(super) fn load(
        conn: &Connection,
        viewer: Option<&str>,
        subject: &str,
    ) -> rusqlite::Result<Self> {
        let Some(viewer) = viewer else {
            return Ok(Self::default());
        };
        conn.prepare_cached(
            "SELECT m.subject_did IS NOT NULL AND m.only_reposts = 0 AND m.only_quoteposts = 0,
                    COALESCE(m.only_reposts, 0),
                    COALESCE(m.only_quoteposts, 0),
                    EXISTS(SELECT 1 FROM blocks WHERE blocker_did = ?2 AND blocked_did = ?1)
                    OR EXISTS(SELECT 1 FROM list_blocked_actors WHERE user_did = ?2 AND subject_did = ?1),
                    (SELECT uri FROM blocks WHERE blocker_did = ?1 AND blocked_did = ?2),
                    (SELECT min(list_uri) FROM list_muted_actors WHERE user_did = ?1 AND subject_did = ?2),
                    (SELECT min(list_uri) FROM list_blocked_actors WHERE user_did = ?1 AND subject_did = ?2)
             FROM (SELECT 1) LEFT JOIN mutes m ON m.user_did = ?1 AND m.subject_did = ?2",
        )?.query_row(params![viewer, subject], |row| {
            let muted_by_list: Option<String> = row.get(5)?;
            let muted = row.get::<_, bool>(0)? || muted_by_list.is_some();
            Ok(Self {
                muted,
                muted_only_reposts: !muted && row.get::<_, bool>(1)?,
                muted_only_quoteposts: !muted && row.get::<_, bool>(2)?,
                blocked_by: row.get(3)?,
                blocking: row.get(4)?,
                muted_by_list,
                blocking_by_list: row.get(6)?,
            })
        })
    }

    pub(super) fn view(&self, conn: &Connection, cfg: &Config) -> rusqlite::Result<Value> {
        let mut value = json!({
            "muted": self.muted,
            "mutedOnlyReposts": self.muted_only_reposts,
            "mutedOnlyQuoteposts": self.muted_only_quoteposts,
            "blockedBy": self.blocked_by,
        });
        if let Some(uri) = &self.blocking {
            value["blocking"] = json!(uri);
        }
        for (key, uri) in [
            ("mutedByList", &self.muted_by_list),
            ("blockingByList", &self.blocking_by_list),
        ] {
            if let Some(uri) = uri
                && let Some(view) = list_view_basic(conn, cfg, uri, None)?
            {
                value[key] = view;
            }
        }
        Ok(value)
    }

    fn is_blocked(&self) -> bool {
        self.blocked_by || self.blocking.is_some() || self.blocking_by_list.is_some()
    }
}

pub(crate) fn actors_blocked(
    conn: &Connection,
    viewer: Option<&str>,
    subject: &str,
) -> rusqlite::Result<bool> {
    Ok(Relationship::load(conn, viewer, subject)?.is_blocked())
}

pub(crate) fn actor_blocking(
    conn: &Connection,
    blocker: &str,
    blocked: &str,
) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM blocks WHERE blocker_did = ?1 AND blocked_did = ?2)
                OR EXISTS(SELECT 1 FROM list_blocked_actors WHERE user_did = ?1 AND subject_did = ?2)",
    )?.query_row(params![blocker, blocked], |row| row.get(0))
}

pub(crate) fn follows(conn: &Connection, follower: &str, followee: &str) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM follows WHERE follower_did = ?1 AND followee_did = ?2)",
    )?
    .query_row(params![follower, followee], |row| row.get(0))
}

#[derive(Serialize)]
pub(crate) struct BlockedAuthor<'a> {
    did: &'a str,
    viewer: Value,
}

#[derive(Serialize)]
pub(crate) struct BlockedPost<'a> {
    #[serde(rename = "$type")]
    kind: &'static str,
    pub(crate) uri: &'a str,
    blocked: bool,
    pub(crate) author: BlockedAuthor<'a>,
}

pub(crate) fn blocked_post<'a>(
    conn: &Connection,
    cfg: &Config,
    viewer: Option<&str>,
    post: &'a PostRow,
) -> rusqlite::Result<Option<BlockedPost<'a>>> {
    let relationship = Relationship::load(conn, viewer, &post.author_did)?;
    if !relationship.is_blocked() {
        return Ok(None);
    }
    Ok(Some(BlockedPost {
        kind: "app.bsky.feed.defs#blockedPost",
        uri: &post.uri,
        blocked: true,
        author: BlockedAuthor {
            did: &post.author_did,
            viewer: relationship.view(conn, cfg)?,
        },
    }))
}
