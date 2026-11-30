use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::sync::LazyLock;

const LIKES: &str = "(SELECT count(*) FROM likes WHERE post_uri = p.uri)";
const REPOSTS: &str = "(SELECT count(*) FROM reposts WHERE post_uri = p.uri)";
const REPLIES: &str = "(SELECT count(*) FROM posts WHERE reply_parent_uri = p.uri)";

pub(crate) fn score_sql() -> String {
    format!("p.external_like_count + {LIKES} + {REPOSTS} + {REPLIES}")
}

pub(crate) fn discovery_score_sql() -> String {
    format!("p.external_like_count + {LIKES} + 2 * {REPOSTS} + 2 * {REPLIES}")
}

static POST_COUNTS: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT {LIKES}, {REPOSTS}, {REPLIES},
        (SELECT count(*) FROM bookmarks WHERE post_uri = p.uri),
        (SELECT uri FROM likes WHERE user_did = ?2 AND post_uri = p.uri),
        (SELECT uri FROM reposts WHERE user_did = ?2 AND post_uri = p.uri),
        EXISTS(SELECT 1 FROM bookmarks WHERE user_did = ?2 AND post_uri = p.uri),
        EXISTS(SELECT 1 FROM thread_mutes WHERE user_did = ?2
                   AND root_uri = COALESCE(p.reply_root_uri, p.uri))
     FROM posts p WHERE p.uri = ?1"
    )
});

pub(super) struct Engagement {
    pub likes: i64,
    pub reposts: i64,
    pub replies: i64,
    pub bookmarks: i64,
    pub viewer: Value,
}

impl Engagement {
    pub fn load(conn: &Connection, uri: &str, viewer: Option<&str>) -> rusqlite::Result<Self> {
        conn.prepare_cached(&POST_COUNTS)?
            .query_row(params![uri, viewer], |row| {
                let mut state = json!({"threadMuted": row.get::<_, bool>(7)?});
                if let Some(like_uri) = row.get::<_, Option<String>>(4)? {
                    state["like"] = json!(like_uri);
                }
                if let Some(repost_uri) = row.get::<_, Option<String>>(5)? {
                    state["repost"] = json!(repost_uri);
                }
                if viewer.is_some() {
                    state["bookmarked"] = json!(row.get::<_, bool>(6)?);
                }
                Ok(Self {
                    likes: row.get(0)?,
                    reposts: row.get(1)?,
                    replies: row.get(2)?,
                    bookmarks: row.get(3)?,
                    viewer: state,
                })
            })
    }
}
