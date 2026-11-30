use super::PostRow;
use rusqlite::{Connection, params};
use serde::Serialize;

// Bind :viewer once. A NULL viewer has no entries in any of the three sets.
pub(crate) const VISIBLE_AUTHOR: &str = "p.author_did NOT IN (
    SELECT subject_did FROM mutes WHERE user_did = :viewer AND only_reposts = 0 AND only_quoteposts = 0
    UNION ALL SELECT blocked_did FROM blocks WHERE blocker_did = :viewer
    UNION ALL SELECT blocker_did FROM blocks WHERE blocked_did = :viewer
)";

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Relationship {
    muted: bool,
    #[serde(flatten)]
    blocks: BlockState,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct BlockState {
    blocked_by: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    blocking: Option<String>,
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
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM mutes WHERE user_did = ?1 AND subject_did = ?2
                    AND only_reposts = 0 AND only_quoteposts = 0),
                EXISTS(SELECT 1 FROM blocks WHERE blocker_did = ?2 AND blocked_did = ?1),
                (SELECT uri FROM blocks WHERE blocker_did = ?1 AND blocked_did = ?2)",
            params![viewer, subject],
            |r| {
                Ok(Self {
                    muted: r.get(0)?,
                    blocks: BlockState {
                        blocked_by: r.get(1)?,
                        blocking: r.get(2)?,
                    },
                })
            },
        )
    }
}

#[derive(Serialize)]
pub(crate) struct BlockedAuthor<'a> {
    did: &'a str,
    viewer: BlockState,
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
    viewer: Option<&str>,
    post: &'a PostRow,
) -> rusqlite::Result<Option<BlockedPost<'a>>> {
    let blocks = Relationship::load(conn, viewer, &post.author_did)?.blocks;
    Ok(
        (blocks.blocked_by || blocks.blocking.is_some()).then_some(BlockedPost {
            kind: "app.bsky.feed.defs#blockedPost",
            uri: &post.uri,
            blocked: true,
            author: BlockedAuthor {
                did: &post.author_did,
                viewer: blocks,
            },
        }),
    )
}
