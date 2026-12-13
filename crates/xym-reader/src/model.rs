use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Author name used when the API omits or blanks a username.
pub const DEFAULT_AUTHOR: &str = "匿名同学";

/// A Campus Cat (校园喵) post.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Post {
    /// Numeric API id, stored as a string for parity with `dlxy-reader`.
    pub id: String,
    /// School that owns the post.
    #[serde(default)]
    pub school_id: u64,
    pub author: String,
    #[serde(default)]
    pub author_id: Option<u64>,
    #[serde(default)]
    pub author_avatar: Option<String>,
    /// Campus Cat posts do not have titles; always `None`.
    #[serde(default)]
    pub title: Option<String>,
    /// First tag id, when the post has tags.
    #[serde(default)]
    pub topic_id: Option<u64>,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub images: Vec<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub like_count: u64,
    /// Rounded `hot_score` from the API.
    #[serde(default)]
    pub hot: u64,
    #[serde(default)]
    pub view_count: u64,
    #[serde(default)]
    pub share_image: Option<String>,
    #[serde(default)]
    pub cover_size: Option<String>,
    #[serde(default)]
    pub review_status: i64,
    /// Reserved for parity with `dlxy-reader`; Campus Cat does not expose it.
    #[serde(default)]
    pub fresh_key: i64,
    #[serde(default)]
    pub comment_count: usize,
    #[serde(default)]
    pub comments: Vec<Comment>,
}

/// A root answer or a nested reply on a post.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub post_id: String,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub reply_to: Option<String>,
    pub author: String,
    #[serde(default)]
    pub author_id: Option<u64>,
    #[serde(default)]
    pub author_avatar: Option<String>,
    pub content: String,
    #[serde(default)]
    pub like_count: u64,
    #[serde(default)]
    pub images: Vec<String>,
    pub created_at: DateTime<Utc>,
}

/// A tag, exposed as a topic for parity with `dlxy-reader`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topic {
    pub id: u64,
    pub name: String,
    /// Campus Cat has no explicit order; kept as `0` for schema parity.
    #[serde(default)]
    pub order: i64,
    /// Number of posts currently carrying this tag.
    #[serde(default)]
    pub related_num: u64,
}

/// A school entry from `/school`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct School {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub logo: Option<String>,
    #[serde(default)]
    pub verify_switch: i64,
    #[serde(default)]
    pub paper_manual_url: Option<String>,
    #[serde(default)]
    pub course_manual_url: Option<String>,
}

/// A navigation plate from `/plate`.
///
/// Plates are entry points (external links, in-app pages or other mini
/// programs), not post categories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plate {
    pub id: u64,
    pub school_id: u64,
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub order_num: i64,
}

/// One hot search word.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotWord {
    pub word: String,
    #[serde(default)]
    pub hot: u64,
}

/// Hot search words plus the school they belong to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHot {
    #[serde(default)]
    pub words: Vec<HotWord>,
    #[serde(default)]
    pub school: Option<School>,
}

/// One timeline page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimelinePage {
    pub posts: Vec<Post>,
    /// Page number to request next, when more posts may exist.
    #[serde(default)]
    pub next_page: Option<usize>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Progress updates emitted by [`crate::XymClient::fetch_timeline_with_progress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchProgress {
    /// Fetching a timeline page.
    FetchingPage { page: usize, total_pages: usize },
    /// Fetching comments for one post on the current timeline page.
    FetchingComments {
        page: usize,
        total_pages: usize,
        post_id: u64,
        comment_post_index: usize,
        comment_post_total: usize,
    },
    /// Finished a timeline page.
    PageCompleted {
        page: usize,
        total_pages: usize,
        posts_loaded: usize,
    },
}

pub(crate) fn normalize_author(raw: Option<&str>) -> String {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_AUTHOR)
        .to_owned()
}

pub(crate) fn non_empty_trimmed(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

/// Trims leading and trailing whitespace in place without reallocating.
pub(crate) fn trim_in_place(s: &mut String) {
    s.truncate(s.trim_end().len());
    let leading = s.len() - s.trim_start().len();
    if leading > 0 {
        s.drain(..leading);
    }
}

#[cfg(test)]
mod tests {
    use super::trim_in_place;

    #[test]
    fn trim_in_place_handles_edges() {
        let mut s = "  hello world \n\t ".to_owned();
        trim_in_place(&mut s);
        assert_eq!(s, "hello world");

        let mut empty = "   \t\n  ".to_owned();
        trim_in_place(&mut empty);
        assert_eq!(empty, "");

        let mut clean = "中文内容".to_owned();
        trim_in_place(&mut clean);
        assert_eq!(clean, "中文内容");
    }
}
