use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const DEFAULT_AUTHOR: &str = "匿名同学";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub id: String,
    pub author: String,
    #[serde(default)]
    pub author_id: Option<u64>,
    #[serde(default)]
    pub author_avatar: Option<String>,
    #[serde(default)]
    pub is_anonymous: bool,
    pub title: Option<String>,
    #[serde(default)]
    pub topic_id: Option<u64>,
    pub content: String,
    pub tags: Vec<String>,
    pub images: Vec<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub like_count: u64,
    #[serde(default)]
    pub hot: u64,
    #[serde(default)]
    pub fresh_key: i64,
    pub comment_count: usize,
    pub comments: Vec<Comment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default)]
    pub is_anonymous: bool,
    pub content: String,
    #[serde(default)]
    pub like_count: u64,
    #[serde(default)]
    pub images: Vec<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topic {
    pub id: u64,
    pub name: String,
    pub order: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotPost {
    pub id: u64,
    pub title: String,
    pub hot: u64,
    pub kind: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreshKeyInfo {
    pub fresh_key: i64,
    pub comment_count: u64,
    pub like_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelinePage {
    pub posts: Vec<Post>,
    pub next_cursor: Option<i64>,
    pub warnings: Vec<String>,
}

/// Progress updates emitted by [`crate::XiaoquanClient::fetch_timeline_with_progress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchProgress {
    /// Fetching the initial home fresh key before requesting timeline pages.
    FetchingFreshKey,
    /// Fetching a timeline page (1-based `page` out of `total_pages`).
    FetchingPage { page: usize, total_pages: usize },
    /// Fetching comments for a post on the current page.
    FetchingComments {
        page: usize,
        total_pages: usize,
        post_id: u64,
        comment_post_index: usize,
        comment_post_total: usize,
    },
    /// Finished processing a timeline page.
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
