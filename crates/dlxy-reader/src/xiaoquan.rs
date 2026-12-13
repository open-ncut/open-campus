use std::collections::{HashMap, HashSet};
use std::num::NonZeroUsize;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes::Aes128;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use chrono::{DateTime, Utc};
use reqwest::blocking::Client;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderValue};
use serde::de::{DeserializeOwned, Deserializer};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::model::{
    Comment, FetchProgress, FreshKeyInfo, HotPost, Post, TimelinePage, Topic, non_empty_trimmed,
    normalize_author, trim_in_place,
};

const AES_KEY: &[u8; 16] = b"IVIVIV_LUYILAFEI";
const AES_IV: &[u8; 16] = b"XDXDXU_LUYILAFEI";

const DEFAULT_WM_BASE: &str = "https://wm.dolacc.com";
const DEFAULT_CDN_BASE: &str = "https://cdn5.dolacc.com/index.php/api";
const DEFAULT_ALIPRO_BASE: &str = "https://alipro.dolacc.cn/api";

/// Default school id: North China University of Technology (北方工业大学).
pub const DEFAULT_SCHOOL_ID: u64 = 12;

type Aes128CbcDec = cbc::Decryptor<Aes128>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct FreshKey(i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
struct Cursor(i64);

impl Cursor {
    const INITIAL: Self = Self(-1);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub wm_base: String,
    pub cdn_base: String,
    pub alipro_base: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            wm_base: DEFAULT_WM_BASE.to_owned(),
            cdn_base: DEFAULT_CDN_BASE.to_owned(),
            alipro_base: DEFAULT_ALIPRO_BASE.to_owned(),
        }
    }
}

impl Endpoints {
    fn wm(&self, path: &str) -> String {
        join_url(&self.wm_base, path)
    }

    fn cdn(&self, path: &str) -> String {
        join_url(&self.cdn_base, path)
    }

    fn alipro(&self, path: &str) -> String {
        join_url(&self.alipro_base, path)
    }
}

fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

#[derive(Debug, Clone)]
pub struct SyncConfig {
    /// School to read. Defaults to [`DEFAULT_SCHOOL_ID`] (`12`, North China University of Technology).
    pub school_id: u64,
    pub topic_id: u64,
    pub pages: NonZeroUsize,
    pub with_comments: bool,
    pub all_comment_pages: bool,
    pub max_comment_pages: usize,
    /// Optional map of `post_id -> fresh_key` for posts whose comments are already synced.
    /// When a timeline post has a positive `fresh_key` matching this map, comment fetching is skipped.
    pub known_post_fresh_keys: HashMap<u64, i64>,
    pub skip_invalid: bool,
    pub max_retries: u32,
    pub delay: Duration,
    pub timeout: Duration,
    pub token: Option<String>,
    pub endpoints: Endpoints,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            school_id: DEFAULT_SCHOOL_ID,
            topic_id: 0,
            pages: NonZeroUsize::MIN,
            with_comments: false,
            all_comment_pages: true,
            max_comment_pages: 1000,
            known_post_fresh_keys: HashMap::new(),
            skip_invalid: false,
            max_retries: 2,
            delay: Duration::from_millis(800),
            timeout: Duration::from_secs(15),
            token: None,
            endpoints: Endpoints::default(),
        }
    }
}

pub struct XiaoquanClient {
    client: Client,
    config: SyncConfig,
}

impl XiaoquanClient {
    /// Creates a new Xiaoquan HTTP client with the given sync configuration.
    ///
    /// # Errors
    /// Returns an error if the optional `token` header value is invalid or the
    /// underlying HTTP client cannot be initialized.
    pub fn new(config: SyncConfig) -> Result<Self> {
        let mut headers = HeaderMap::new();
        headers.insert(
            CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=UTF-8"),
        );
        headers.insert("x-token", HeaderValue::from_static("x-token"));
        if let Some(token) = config
            .token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let value = HeaderValue::from_str(token).map_err(|source| Error::InvalidHeader {
                name: "token",
                source,
            })?;
            headers.insert("token", value);
        }

        let client = Client::builder()
            .default_headers(headers)
            .timeout(config.timeout)
            .build()
            .map_err(Error::HttpClientBuild)?;

        Ok(Self { client, config })
    }

    fn sleep_polite(&self) {
        if !self.config.delay.is_zero() {
            thread::sleep(self.config.delay);
        }
    }

    fn sleep_backoff(&self, attempt: u32) {
        if !self.config.delay.is_zero() {
            let factor = 1_u32.checked_shl(attempt).unwrap_or(u32::MAX);
            thread::sleep(self.config.delay.saturating_mul(factor));
        }
    }

    fn get_api_once<T: DeserializeOwned, Q: Serialize + ?Sized>(
        &self,
        url: &str,
        endpoint: &str,
        query: &Q,
    ) -> Result<T> {
        let response =
            self.client
                .get(url)
                .query(query)
                .send()
                .map_err(|source| Error::Request {
                    endpoint: endpoint.to_owned(),
                    source,
                })?;

        let status = response.status();
        if !status.is_success() {
            return Err(Error::HttpStatus {
                endpoint: endpoint.to_owned(),
                status: status.as_u16(),
            });
        }

        let resp: ApiEnvelope<T> = response.json().map_err(|source| Error::DecodeJson {
            endpoint: endpoint.to_owned(),
            source,
        })?;

        resp.into_data(endpoint)
    }

    fn get_api<T: DeserializeOwned, Q: Serialize + ?Sized>(
        &self,
        url: &str,
        endpoint: &str,
        query: &Q,
    ) -> Result<T> {
        let mut attempt = 0;
        loop {
            match self.get_api_once(url, endpoint, query) {
                Ok(data) => return Ok(data),
                Err(err) if attempt < self.config.max_retries && err.is_retryable() => {
                    self.sleep_backoff(attempt);
                    attempt += 1;
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn fetch_home_freshkey(&self) -> Result<FreshKey> {
        #[derive(Serialize)]
        struct Query {
            #[serde(rename = "toId")]
            topic_id: u64,
            #[serde(rename = "scId")]
            school_id: u64,
            #[serde(rename = "pageSize")]
            page_size: u8,
            lastindex: u8,
            keyword: &'static str,
        }

        let url = self.config.endpoints.wm("/user/getHomeFreshkey");
        let data: HomeFreshKeyData = self.get_api(
            &url,
            "getHomeFreshkey",
            &Query {
                topic_id: self.config.topic_id,
                school_id: self.config.school_id,
                page_size: 10,
                lastindex: 0,
                keyword: "",
            },
        )?;
        Ok(data.fresh_key)
    }

    fn fetch_timeline_page(&self, cursor: Cursor, fresh_key: FreshKey) -> Result<Vec<RawPost>> {
        #[derive(Serialize)]
        struct Query {
            #[serde(rename = "toId")]
            topic_id: u64,
            #[serde(rename = "scId")]
            school_id: u64,
            lastindex: Cursor,
            #[serde(rename = "freshKey")]
            fresh_key: FreshKey,
        }

        let url = self.config.endpoints.cdn("/Postlist/index");
        let endpoint = format!("Postlist/index (lastindex={})", cursor.0);
        let data: PostListData = self.get_api(
            &url,
            &endpoint,
            &Query {
                topic_id: self.config.topic_id,
                school_id: self.config.school_id,
                lastindex: cursor,
                fresh_key,
            },
        )?;
        Ok(data.posts)
    }

    fn fetch_post_detail_raw(&self, post_id: u64, fresh_key: FreshKey) -> Result<PostDetailData> {
        #[derive(Serialize)]
        struct Query {
            #[serde(rename = "pId")]
            post_id: u64,
            nocache: u8,
            #[serde(rename = "orderType")]
            order_type: u8,
            freshkey: FreshKey,
        }

        let url = self.config.endpoints.cdn("/wxPostv2/visitPostCdnpw");
        let endpoint = format!("visitPostCdnpw (pId={post_id})");
        self.get_api(
            &url,
            &endpoint,
            &Query {
                post_id,
                nocache: 0,
                order_type: 0,
                freshkey: fresh_key,
            },
        )
    }

    fn fetch_comment_page(&self, post_id: u64, start_id: u64) -> Result<Vec<RawComment>> {
        #[derive(Serialize)]
        struct Query {
            startid: u64,
            #[serde(rename = "pId")]
            post_id: u64,
            #[serde(rename = "orderType")]
            order_type: u8,
        }

        let url = self.config.endpoints.alipro("/Wxpostv2/getCommentByPagev2");
        let endpoint = format!("getCommentByPagev2 (pId={post_id}, startid={start_id})");
        let data: CommentPageData = self.get_api(
            &url,
            &endpoint,
            &Query {
                startid: start_id,
                post_id,
                order_type: 0,
            },
        )?;
        Ok(data.comments)
    }

    fn collect_all_comments(
        &self,
        post_id: u64,
        expected_total: u64,
        initial_roots: Vec<RawComment>,
        mut warnings: Option<&mut Vec<String>>,
    ) -> Result<Vec<Comment>> {
        let mut last_root_id = initial_roots.last().map(|c| c.id);
        let mut all_roots = initial_roots;

        if self.config.all_comment_pages && self.config.max_comment_pages > 0 {
            let mut pages_fetched = 0;
            while let Some(start_id) = last_root_id {
                let fetched_count = count_raw_comments(&all_roots);
                if expected_total > 0 && fetched_count >= expected_total {
                    break;
                }
                if pages_fetched >= self.config.max_comment_pages {
                    if let Some(warnings) = warnings.as_deref_mut() {
                        warnings.push(format!(
                            "post id={post_id} comments truncated at max_comment_pages={} (fetched={fetched_count}, expected={expected_total})",
                            self.config.max_comment_pages,
                        ));
                    }
                    break;
                }

                self.sleep_polite();
                let next_page = self.fetch_comment_page(post_id, start_id)?;
                pages_fetched += 1;
                if next_page.is_empty() {
                    break;
                }

                let next_last = next_page.last().map(|c| c.id);
                all_roots.extend(next_page);
                match next_last {
                    Some(id) if id != start_id => last_root_id = Some(id),
                    _ => break,
                }
            }
        }

        let pid_str = post_id.to_string();
        collect_comments(all_roots, &pid_str)
    }

    /// Fetches the current fresh key and summary counts for a single post.
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_post_freshkey(&self, post_id: u64) -> Result<FreshKeyInfo> {
        #[derive(Serialize)]
        struct Query {
            id: u64,
        }

        let url = self.config.endpoints.wm("/user/getFreshkey");
        let endpoint = format!("getFreshkey (id={post_id})");
        let data: PostFreshKeyData = self.get_api(&url, &endpoint, &Query { id: post_id })?;
        Ok(FreshKeyInfo {
            fresh_key: data.freshkey.0,
            comment_count: data.commentsum,
            like_count: data.zansum,
        })
    }

    /// Fetches a single post's full details and comments.
    ///
    /// When `fresh_key` is `None`, this first queries `/user/getFreshkey`.
    ///
    /// # Errors
    /// Returns an error if any API request, AES decryption, or timestamp parsing fails.
    pub fn fetch_post_detail(&self, post_id: u64, fresh_key: Option<i64>) -> Result<Post> {
        let fk = if let Some(v) = fresh_key {
            FreshKey(v)
        } else {
            let info = self.fetch_post_freshkey(post_id)?;
            self.sleep_polite();
            FreshKey(info.fresh_key)
        };

        let mut data = self.fetch_post_detail_raw(post_id, fk)?;
        let expected_total = data.post_dtl.commentsum;
        let mut initial_roots = std::mem::take(&mut data.post_dtl.comments);
        initial_roots.extend(data.comments);

        let mut post = Post::try_from(data.post_dtl)?;
        let comments = self.collect_all_comments(post_id, expected_total, initial_roots, None)?;
        post.comment_count = comments.len();
        post.comments = comments;
        Ok(post)
    }

    /// Fetches all flattened, time-sorted comments for a single post.
    ///
    /// When [`SyncConfig::all_comment_pages`] is enabled, this paginates through
    /// `getCommentByPagev2` after the initial `visitPostCdnpw` page.
    ///
    /// # Errors
    /// Returns an error if any API request fails, returns a non-success status,
    /// or contains invalid comment timestamps.
    pub fn fetch_post_comments(&self, post_id: u64, fresh_key: i64) -> Result<Vec<Comment>> {
        self.fetch_post_comments_inner(post_id, FreshKey(fresh_key), 0, None)
    }

    fn fetch_post_comments_inner(
        &self,
        post_id: u64,
        fresh_key: FreshKey,
        hint_commentsum: u64,
        warnings: Option<&mut Vec<String>>,
    ) -> Result<Vec<Comment>> {
        let mut data = self.fetch_post_detail_raw(post_id, fresh_key)?;
        let expected_total = data.post_dtl.commentsum.max(hint_commentsum);
        let mut initial_roots = std::mem::take(&mut data.post_dtl.comments);
        initial_roots.extend(data.comments);
        self.collect_all_comments(post_id, expected_total, initial_roots, warnings)
    }

    /// Fetches all available topics for [`SyncConfig::school_id`].
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_topics(&self) -> Result<Vec<Topic>> {
        #[derive(Serialize)]
        struct Query {
            schoolid: u64,
            t: u64,
        }

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let url = self.config.endpoints.cdn("/Wxpostv2/getAllv2Topic");
        let data: TopicListData = self.get_api(
            &url,
            "getAllv2Topic",
            &Query {
                schoolid: self.config.school_id,
                t: now,
            },
        )?;

        Ok(data
            .topics
            .into_iter()
            .filter_map(|mut raw| {
                trim_in_place(&mut raw.name);
                (!raw.name.is_empty()).then_some(Topic {
                    id: raw.id,
                    name: raw.name,
                    order: raw.order,
                })
            })
            .collect())
    }

    /// Fetches the current Top 10 hot posts for [`SyncConfig::school_id`].
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_top10(&self) -> Result<Vec<HotPost>> {
        #[derive(Serialize)]
        struct Query {
            scid: u64,
        }

        let url = self.config.endpoints.cdn("/wxPostv2/getTop10v3");
        let data: Top10Data = self.get_api(
            &url,
            "getTop10v3",
            &Query {
                scid: self.config.school_id,
            },
        )?;

        Ok(data
            .top10
            .into_iter()
            .filter_map(|mut raw| {
                trim_in_place(&mut raw.name);
                trim_in_place(&mut raw.kind);
                (!raw.name.is_empty()).then_some(HotPost {
                    id: raw.id,
                    title: raw.name,
                    hot: raw.hots,
                    kind: raw.kind,
                })
            })
            .collect())
    }

    /// Fetches timeline posts according to [`SyncConfig`], optionally including comments.
    ///
    /// # Errors
    /// Returns an error if any API request, JSON decoding, or AES decryption fails
    /// (unless [`SyncConfig::skip_invalid`] is enabled for per-post failures).
    pub fn fetch(&self) -> Result<Vec<Post>> {
        Ok(self.fetch_timeline(None, None)?.posts)
    }

    /// Fetches timeline posts starting at an optional cursor and stopping once a
    /// non-pinned post with `id <= since_id` is reached.
    ///
    /// Returns the fetched posts, the next pagination cursor (if more pages may exist),
    /// and any per-post warnings collected when [`SyncConfig::skip_invalid`] is enabled.
    ///
    /// # Errors
    /// Returns an error if a timeline page request fails, or if a post fails to
    /// parse/decrypt when [`SyncConfig::skip_invalid`] is `false`.
    pub fn fetch_timeline(
        &self,
        start_cursor: Option<i64>,
        since_id: Option<u64>,
    ) -> Result<TimelinePage> {
        self.fetch_timeline_with_progress(start_cursor, since_id, |_| {})
    }

    /// Fetches timeline posts like [`Self::fetch_timeline`], invoking `on_progress`
    /// as each stage (fresh key, timeline page, post comments) begins or completes.
    ///
    /// # Errors
    /// Returns an error if a timeline page request fails, or if a post fails to
    /// parse/decrypt when [`SyncConfig::skip_invalid`] is `false`.
    pub fn fetch_timeline_with_progress<F>(
        &self,
        start_cursor: Option<i64>,
        since_id: Option<u64>,
        mut on_progress: F,
    ) -> Result<TimelinePage>
    where
        F: FnMut(FetchProgress),
    {
        on_progress(FetchProgress::FetchingFreshKey);
        let fresh_key = self.fetch_home_freshkey()?;
        let mut cursor = start_cursor.map_or(Cursor::INITIAL, Cursor);
        let mut seen_ids = HashSet::new();
        let mut posts = Vec::new();
        let mut warnings = Vec::new();
        let mut next_cursor_out = None;
        let total_pages = self.config.pages.get();

        for page_idx in 0..total_pages {
            let page = page_idx + 1;
            on_progress(FetchProgress::FetchingPage { page, total_pages });
            if page_idx > 0 {
                self.sleep_polite();
            }

            let raw_posts = self.fetch_timeline_page(cursor, fresh_key)?;
            if raw_posts.is_empty() {
                next_cursor_out = None;
                break;
            }

            // Cursor advances using the last non-pinned post's id (pinned posts have old ids).
            let next_cursor = next_page_cursor(&raw_posts);
            let comment_post_total = self.count_comment_targets(&raw_posts, &seen_ids, since_id);

            let mut comment_post_index = 0;
            let mut reached_since = false;

            for raw in raw_posts {
                let raw_id = raw.id;
                let is_pinned = raw.is_pinned;
                if !seen_ids.insert(raw_id) {
                    continue;
                }

                if let Some(cutoff) = since_id
                    && raw_id <= cutoff
                {
                    if !is_pinned {
                        reached_since = true;
                    }
                    continue;
                }

                let commentsum = raw.commentsum;
                let post_freshkey = raw.freshkey;
                let mut post = match Post::try_from(raw) {
                    Ok(p) => p,
                    Err(err) if self.config.skip_invalid => {
                        warnings.push(format!("skipped post id={raw_id}: {err}"));
                        continue;
                    }
                    Err(err) => return Err(err),
                };

                if self.should_fetch_comments(raw_id, commentsum, post_freshkey) {
                    comment_post_index += 1;
                    on_progress(FetchProgress::FetchingComments {
                        page,
                        total_pages,
                        post_id: raw_id,
                        comment_post_index,
                        comment_post_total,
                    });
                    self.sleep_polite();
                    self.attach_post_comments(
                        &mut post,
                        raw_id,
                        post_freshkey,
                        commentsum,
                        &mut warnings,
                    )?;
                }
                posts.push(post);
            }

            on_progress(FetchProgress::PageCompleted {
                page,
                total_pages,
                posts_loaded: posts.len(),
            });

            if reached_since {
                next_cursor_out = None;
                break;
            }

            match next_cursor {
                Some(next) if next != cursor => {
                    cursor = next;
                    next_cursor_out = Some(next.0);
                }
                _ => {
                    next_cursor_out = None;
                    break;
                }
            }
        }

        Ok(TimelinePage {
            posts,
            next_cursor: next_cursor_out,
            warnings,
        })
    }

    fn attach_post_comments(
        &self,
        post: &mut Post,
        post_id: u64,
        fresh_key: FreshKey,
        commentsum: u64,
        warnings: &mut Vec<String>,
    ) -> Result<()> {
        match self.fetch_post_comments_inner(post_id, fresh_key, commentsum, Some(warnings)) {
            Ok(comments) => {
                post.comment_count = comments.len();
                post.comments = comments;
            }
            Err(err) if self.config.skip_invalid => {
                warnings.push(format!(
                    "failed to fetch comments for post id={post_id}: {err}"
                ));
            }
            Err(err) => return Err(err),
        }
        Ok(())
    }

    fn should_fetch_comments(&self, post_id: u64, commentsum: u64, fresh_key: FreshKey) -> bool {
        self.config.with_comments
            && commentsum > 0
            && !is_fresh_key_known(post_id, fresh_key, &self.config.known_post_fresh_keys)
    }

    fn count_comment_targets(
        &self,
        raw_posts: &[RawPost],
        seen_ids: &HashSet<u64>,
        since_id: Option<u64>,
    ) -> usize {
        if !self.config.with_comments {
            return 0;
        }
        let mut preview_seen = seen_ids.clone();
        raw_posts
            .iter()
            .filter(|raw| {
                if !preview_seen.insert(raw.id) {
                    return false;
                }
                if let Some(cutoff) = since_id
                    && raw.id <= cutoff
                {
                    return false;
                }
                self.should_fetch_comments(raw.id, raw.commentsum, raw.freshkey)
            })
            .count()
    }
}

fn is_fresh_key_known(
    post_id: u64,
    fresh_key: FreshKey,
    known_post_fresh_keys: &HashMap<u64, i64>,
) -> bool {
    fresh_key.0 > 0
        && known_post_fresh_keys
            .get(&post_id)
            .is_some_and(|&known| known == fresh_key.0)
}

fn next_page_cursor(raw_posts: &[RawPost]) -> Option<Cursor> {
    raw_posts
        .iter()
        .rev()
        .find(|p| !p.is_pinned)
        .or_else(|| raw_posts.last())
        .and_then(|p| i64::try_from(p.id).ok())
        .map(Cursor)
}

/// Decrypts an AES-128-CBC PKCS7 Base64-encoded post body in place.
/// Fails fast on any invalid input.
fn decrypt_post_name(cipher_b64: &str, post_id: Option<u64>) -> Result<String> {
    let trimmed = cipher_b64.trim();
    if trimmed.is_empty() {
        return Err(Error::Decrypt {
            post_id,
            reason: "ciphertext is empty".to_owned(),
        });
    }

    let mut buf = BASE64.decode(trimmed).map_err(|e| Error::Decrypt {
        post_id,
        reason: format!("base64 decode failed: {e}"),
    })?;
    if buf.is_empty() || !buf.len().is_multiple_of(16) {
        return Err(Error::Decrypt {
            post_id,
            reason: format!("ciphertext length {} is not a multiple of 16", buf.len()),
        });
    }

    let plain_len = Aes128CbcDec::new(AES_KEY.into(), AES_IV.into())
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|_| Error::Decrypt {
            post_id,
            reason: "AES-128-CBC PKCS7 decryption/unpadding failed".to_owned(),
        })?
        .len();
    buf.truncate(plain_len);

    let mut text = String::from_utf8(buf).map_err(|e| Error::Decrypt {
        post_id,
        reason: format!("decrypted body is not valid UTF-8: {e}"),
    })?;
    trim_in_place(&mut text);
    Ok(text)
}

#[derive(Debug, Deserialize)]
struct ApiEnvelope<T> {
    code: i64,
    #[serde(default)]
    msg: String,
    data: Option<T>,
}

impl<T> ApiEnvelope<T> {
    fn into_data(self, endpoint: &str) -> Result<T> {
        if self.code != 1 {
            return Err(Error::Api {
                endpoint: endpoint.to_owned(),
                code: self.code,
                msg: self.msg,
            });
        }
        self.data.ok_or_else(|| Error::MissingData {
            endpoint: endpoint.to_owned(),
        })
    }
}

#[derive(Debug, Deserialize)]
struct HomeFreshKeyData {
    #[serde(rename = "freshKey")]
    fresh_key: FreshKey,
}

#[derive(Debug, Deserialize)]
struct PostFreshKeyData {
    #[serde(default)]
    freshkey: FreshKey,
    #[serde(default)]
    commentsum: u64,
    #[serde(default)]
    zansum: u64,
}

#[derive(Debug, Deserialize)]
struct PostListData {
    #[serde(default)]
    posts: Vec<RawPost>,
}

#[derive(Debug, Deserialize)]
struct PostDetailData {
    #[serde(rename = "postDtl")]
    post_dtl: RawPost,
    #[serde(default)]
    comments: Vec<RawComment>,
}

#[derive(Debug, Deserialize)]
struct CommentPageData {
    #[serde(default)]
    comments: Vec<RawComment>,
}

#[derive(Debug, Deserialize)]
struct TopicListData {
    #[serde(default)]
    topics: Vec<RawTopicItem>,
}

#[derive(Debug, Deserialize)]
struct RawTopicItem {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    order: i64,
}

#[derive(Debug, Deserialize)]
struct Top10Data {
    #[serde(default)]
    top10: Vec<RawHotPost>,
}

#[derive(Debug, Deserialize)]
struct RawHotPost {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    hots: u64,
    #[serde(default, rename = "type")]
    kind: String,
}

#[derive(Debug, Deserialize)]
struct RawPost {
    id: u64,
    name: String,
    #[serde(default)]
    user_id: i64,
    #[serde(default)]
    topic_id: i64,
    #[serde(default, rename = "top", deserialize_with = "deserialize_bool_flag")]
    is_pinned: bool,
    #[serde(default, deserialize_with = "deserialize_bool_flag")]
    majia: bool,
    #[serde(default, deserialize_with = "deserialize_bool_flag")]
    is_anonymous: bool,
    #[serde(default)]
    myimages: RawImages,
    #[serde(default)]
    createtime: i64,
    #[serde(default)]
    updatetime: i64,
    #[serde(default)]
    hot: u64,
    #[serde(default)]
    zansum: u64,
    #[serde(default)]
    commentsum: u64,
    #[serde(default)]
    freshkey: FreshKey,
    #[serde(default)]
    user: Option<RawUser>,
    #[serde(default)]
    topic: Option<RawTopic>,
    #[serde(default)]
    comments: Vec<RawComment>,
}

fn deserialize_bool_flag<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum FlagValue {
        Str(String),
        Int(i64),
        Bool(bool),
    }

    Ok(match Option::<FlagValue>::deserialize(deserializer)? {
        Some(FlagValue::Str(s)) => {
            let trimmed = s.trim();
            trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
        }
        Some(FlagValue::Int(n)) => n != 0,
        Some(FlagValue::Bool(b)) => b,
        None => false,
    })
}

impl TryFrom<RawPost> for Post {
    type Error = Error;

    fn try_from(raw: RawPost) -> Result<Self> {
        let content = decrypt_post_name(&raw.name, Some(raw.id))?;
        if content.is_empty() {
            return Err(Error::EmptyContent { post_id: raw.id });
        }

        let author = normalize_author(raw.user.as_ref().and_then(|u| u.nickname.as_deref()));
        let raw_author_id = positive_id(raw.user_id)
            .or_else(|| raw.user.as_ref().and_then(|u| u.id).and_then(positive_id));
        let is_anonymous = raw.majia || raw.is_anonymous || raw_author_id.is_none();
        // Privacy guardrail: never expose leaked upstream user_id on anonymous (`majia`) posts.
        let author_id = if is_anonymous { None } else { raw_author_id };
        let author_avatar = non_empty_trimmed(raw.user.as_ref().and_then(|u| u.avatar.as_deref()));

        let topic_id = positive_id(raw.topic_id)
            .or_else(|| raw.topic.as_ref().and_then(|t| t.id).and_then(positive_id));
        let (title, tags) = match raw
            .topic
            .as_ref()
            .and_then(|t| t.name.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(topic_name) => (Some(topic_name.to_owned()), vec![topic_name.to_owned()]),
            None => (None, Vec::new()),
        };

        let created_at = epoch_to_utc(raw.createtime, "post", raw.id)?;
        let updated_at = if raw.updatetime > 0 {
            Some(epoch_to_utc(raw.updatetime, "post", raw.id)?)
        } else {
            None
        };

        Ok(Self {
            id: raw.id.to_string(),
            author,
            author_id,
            author_avatar,
            is_anonymous,
            title,
            topic_id,
            content,
            tags,
            images: raw.myimages.into_vec(),
            created_at,
            updated_at,
            is_pinned: raw.is_pinned,
            like_count: raw.zansum,
            hot: raw.hot,
            fresh_key: raw.freshkey.0,
            comment_count: usize::try_from(raw.commentsum).unwrap_or(usize::MAX),
            comments: Vec::new(),
        })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(untagged)]
enum RawImages {
    #[default]
    Empty,
    Csv(String),
    List(Vec<String>),
}

impl RawImages {
    fn into_vec(self) -> Vec<String> {
        match self {
            Self::Empty => Vec::new(),
            Self::Csv(s) => s
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(ToOwned::to_owned)
                .collect(),
            Self::List(list) => list
                .into_iter()
                .filter_map(|mut s| {
                    trim_in_place(&mut s);
                    (!s.is_empty()).then_some(s)
                })
                .collect(),
        }
    }
}

fn positive_id(id: i64) -> Option<u64> {
    u64::try_from(id).ok().filter(|&v| v > 0)
}

/// Intentionally omits upstream `openid` / `pt_openid` / `appopenid` fields
/// so third-party `WeChat` identifiers are never deserialized or retained.
#[derive(Debug, Deserialize)]
struct RawUser {
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    nickname: Option<String>,
    #[serde(default)]
    avatar: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawTopic {
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawComment {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    user_id: i64,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    userimage: Option<String>,
    #[serde(default, deserialize_with = "deserialize_bool_flag")]
    is_anonymous: bool,
    #[serde(default, deserialize_with = "deserialize_bool_flag")]
    majia: bool,
    #[serde(default)]
    user: Option<RawUser>,
    #[serde(default)]
    touser: Option<RawUser>,
    #[serde(default)]
    comments_id: i64,
    #[serde(default)]
    zan: u64,
    #[serde(default)]
    myimages: RawImages,
    #[serde(default)]
    createtime: i64,
    #[serde(default)]
    comments: Vec<RawComment>,
}

fn count_raw_comments(roots: &[RawComment]) -> u64 {
    let mut stack: Vec<&RawComment> = roots.iter().collect();
    let mut total = 0_u64;
    while let Some(node) = stack.pop() {
        total = total.saturating_add(1);
        stack.extend(&node.comments);
    }
    total
}

fn collect_comments(
    roots: impl IntoIterator<Item = RawComment>,
    post_id: &str,
) -> Result<Vec<Comment>> {
    let mut stack: Vec<(RawComment, Option<u64>)> = roots.into_iter().map(|c| (c, None)).collect();
    stack.reverse();

    let mut seen = HashSet::new();
    let mut out = Vec::new();

    while let Some((mut raw, inherited_parent)) = stack.pop() {
        let raw_id = raw.id;
        for child in raw.comments.into_iter().rev() {
            stack.push((child, Some(raw_id)));
        }

        trim_in_place(&mut raw.name);
        let images = raw.myimages.into_vec();
        if (raw.name.is_empty() && images.is_empty()) || !seen.insert(raw_id) {
            continue;
        }

        let parent_id = if raw.comments_id > 0 {
            Some(raw.comments_id.to_string())
        } else {
            inherited_parent.map(|id| id.to_string())
        };
        let reply_to = non_empty_trimmed(raw.touser.as_ref().and_then(|u| u.nickname.as_deref()));

        let raw_author_id = positive_id(raw.user_id)
            .or_else(|| raw.user.as_ref().and_then(|u| u.id).and_then(positive_id));
        let is_anonymous = raw.is_anonymous || raw.majia || raw_author_id.is_none();
        // Privacy guardrail: never expose leaked upstream user_id on anonymous comments.
        let author_id = if is_anonymous { None } else { raw_author_id };

        let nested_nickname = raw
            .user
            .as_ref()
            .and_then(|u| u.nickname.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let snapshot_username = raw
            .username
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        // For non-anonymous comments, prefer current `user.nickname` over historical `username` snapshot.
        let author = if is_anonymous {
            normalize_author(snapshot_username.or(nested_nickname))
        } else {
            normalize_author(nested_nickname.or(snapshot_username))
        };

        let author_avatar = non_empty_trimmed(
            raw.user
                .as_ref()
                .and_then(|u| u.avatar.as_deref())
                .or(raw.userimage.as_deref()),
        );
        let created_at = epoch_to_utc(raw.createtime, "comment", raw_id)?;

        out.push(Comment {
            id: raw_id.to_string(),
            post_id: post_id.to_owned(),
            parent_id,
            reply_to,
            author,
            author_id,
            author_avatar,
            is_anonymous,
            content: raw.name,
            like_count: raw.zan,
            images,
            created_at,
        });
    }

    out.sort_by_key(|c| c.created_at);
    Ok(out)
}

fn epoch_to_utc(ts: i64, kind: &'static str, id: u64) -> Result<DateTime<Utc>> {
    DateTime::from_timestamp(ts, 0).ok_or(Error::InvalidTimestamp {
        kind,
        id,
        timestamp: ts,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::VecDeque;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

    const SAMPLE_CIPHER: &str = "VNmj2WWB2B3kDK/sFwBAAA==";

    struct MockResponse {
        status: u16,
        body: String,
    }

    impl MockResponse {
        fn ok(body: impl Into<String>) -> Self {
            Self {
                status: 200,
                body: body.into(),
            }
        }

        fn status(status: u16, body: impl Into<String>) -> Self {
            Self {
                status,
                body: body.into(),
            }
        }
    }

    struct RecordedRequest {
        target: String,
        headers: Vec<(String, String)>,
    }

    fn spawn_mock_server(
        responses: Vec<MockResponse>,
    ) -> (
        String,
        Arc<Mutex<Vec<RecordedRequest>>>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let queue = VecDeque::from(responses);
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let recorded_clone = Arc::clone(&recorded);

        let handle = thread::spawn(move || {
            let mut queue = queue;
            while let Some(resp) = queue.pop_front() {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_line = String::new();
                reader.read_line(&mut req_line).unwrap();
                let target = req_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned();

                let mut headers = Vec::new();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = trimmed.split_once(':') {
                        headers.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
                    }
                }
                recorded_clone
                    .lock()
                    .unwrap()
                    .push(RecordedRequest { target, headers });

                let reason = match resp.status {
                    200 => "OK",
                    429 => "Too Many Requests",
                    500 => "Internal Server Error",
                    _ => "Error",
                };
                let wire = format!(
                    "HTTP/1.1 {} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp.status,
                    resp.body.len(),
                    resp.body
                );
                stream.write_all(wire.as_bytes()).unwrap();
            }
        });

        (format!("http://{addr}"), recorded, handle)
    }

    fn test_config(base: &str) -> SyncConfig {
        SyncConfig {
            delay: Duration::ZERO,
            timeout: Duration::from_secs(5),
            endpoints: Endpoints {
                wm_base: base.to_owned(),
                cdn_base: base.to_owned(),
                alipro_base: base.to_owned(),
            },
            ..SyncConfig::default()
        }
    }

    #[test]
    fn decrypts_real_xiaoquan_ciphertext() {
        let plain = decrypt_post_name(SAMPLE_CIPHER, Some(5_840_668)).unwrap();
        assert_ne!(plain, "");
    }

    #[test]
    fn fails_fast_on_invalid_ciphertext() {
        assert!(matches!(
            decrypt_post_name("", None),
            Err(Error::Decrypt { .. })
        ));
        assert!(matches!(
            decrypt_post_name("not-valid-base64!!!", Some(1)),
            Err(Error::Decrypt {
                post_id: Some(1),
                ..
            })
        ));
        assert!(matches!(
            decrypt_post_name("YWJj", None),
            Err(Error::Decrypt { .. })
        ));
    }

    #[test]
    fn parses_raw_post_and_metadata_fields() {
        let json = format!(
            r#"{{
                "id": 5840668,
                "user_id": 325830,
                "topic_id": 7,
                "name": "{SAMPLE_CIPHER}",
                "top": "1",
                "myimages": "https://a.example/1.jpg,https://a.example/2.jpg",
                "createtime": 1795795797,
                "updatetime": 1795796000,
                "hot": 42,
                "zansum": 9,
                "commentsum": 2,
                "freshkey": 5,
                "user": {{"id": 325830, "nickname": "测试同学", "avatar": "https://a.example/av.png"}},
                "topic": {{"id": 7, "name": "投稿"}}
            }}"#
        );
        let raw: RawPost = serde_json::from_str(&json).unwrap();
        assert!(raw.is_pinned);
        let post = Post::try_from(raw).unwrap();
        assert_eq!(post.id, "5840668");
        assert_eq!(post.author, "测试同学");
        assert_eq!(post.author_id, Some(325_830));
        assert_eq!(
            post.author_avatar.as_deref(),
            Some("https://a.example/av.png")
        );
        assert_eq!(post.topic_id, Some(7));
        assert_eq!(post.title.as_deref(), Some("投稿"));
        assert_eq!(post.tags, vec!["投稿"]);
        assert_eq!(post.images.len(), 2);
        assert!(post.is_pinned);
        assert_eq!(post.like_count, 9);
        assert_eq!(post.hot, 42);
        assert_eq!(post.fresh_key, 5);
        assert!(post.updated_at.is_some());
    }

    #[test]
    fn handles_negative_user_and_topic_ids() {
        let post_json = format!(
            r#"{{
                "id": 651140,
                "user_id": -1,
                "topic_id": -1,
                "name": "{SAMPLE_CIPHER}",
                "createtime": 1795795797,
                "user": {{"id": -1, "nickname": "已注销"}},
                "topic": {{"id": -1, "name": "树洞"}}
            }}"#
        );
        let raw_post: RawPost = serde_json::from_str(&post_json).unwrap();
        let post = Post::try_from(raw_post).unwrap();
        assert_eq!(post.author, "已注销");
        assert_eq!(post.author_id, None);
        assert_eq!(post.topic_id, None);

        let comment_json = r#"{
            "id": 200,
            "name": "回复已注销用户",
            "comments_id": -1,
            "user": {"id": -1, "nickname": "已注销"},
            "touser": {"id": -1, "nickname": "已注销"},
            "createtime": 1795795900,
            "comments": []
        }"#;
        let raw_comment: RawComment = serde_json::from_str(comment_json).unwrap();
        let comments = collect_comments([raw_comment], "651140").unwrap();
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].author, "已注销");
        assert_eq!(comments[0].parent_id, None);
        assert_eq!(comments[0].reply_to.as_deref(), Some("已注销"));
    }

    #[test]
    fn flattens_nested_comments_preserving_parent_and_reply_to() {
        let json = r#"{
            "id": 100,
            "name": "主评论",
            "username": "甲",
            "zan": 3,
            "createtime": 1795795900,
            "comments": [
                {
                    "id": 101,
                    "name": "子回复",
                    "username": "乙",
                    "comments_id": 100,
                    "touser": {"nickname": "甲"},
                    "zan": 1,
                    "myimages": ["https://a.example/c.jpg"],
                    "createtime": 1795795950,
                    "comments": []
                }
            ]
        }"#;
        let raw: RawComment = serde_json::from_str(json).unwrap();
        let out = collect_comments([raw], "5840665").unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].id, "100");
        assert_eq!(out[0].parent_id, None);
        assert_eq!(out[0].like_count, 3);
        assert_eq!(out[1].id, "101");
        assert_eq!(out[1].parent_id.as_deref(), Some("100"));
        assert_eq!(out[1].reply_to.as_deref(), Some("甲"));
        assert_eq!(out[1].like_count, 1);
        assert_eq!(out[1].images, vec!["https://a.example/c.jpg"]);
    }

    #[test]
    fn preserves_image_only_comments_and_skips_truly_empty_comments() {
        let json = r#"[
            {
                "id": 201,
                "name": "   ",
                "username": "图评用户",
                "myimages": ["https://a.example/only-img.jpg"],
                "createtime": 1795795900,
                "comments": []
            },
            {
                "id": 202,
                "name": "   ",
                "username": "空评论用户",
                "myimages": [],
                "createtime": 1795795910,
                "comments": []
            },
            {
                "id": 203,
                "name": "",
                "username": "无图空评论用户",
                "createtime": 1795795920,
                "comments": []
            }
        ]"#;
        let raws: Vec<RawComment> = serde_json::from_str(json).unwrap();
        let out = collect_comments(raws, "5840665").unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "201");
        assert_eq!(out[0].author, "图评用户");
        assert_eq!(out[0].content, "");
        assert_eq!(out[0].images, vec!["https://a.example/only-img.jpg"]);
    }

    #[test]
    fn fails_fast_on_invalid_comment_timestamp() {
        let json = r#"{
            "id": 102,
            "name": "异常时间评论",
            "createtime": 999999999999999999
        }"#;
        let raw: RawComment = serde_json::from_str(json).unwrap();
        assert!(matches!(
            collect_comments([raw], "5840665"),
            Err(Error::InvalidTimestamp {
                kind: "comment",
                id: 102,
                ..
            })
        ));
    }

    #[test]
    fn timeline_handles_pinned_cursor_since_id_and_skip_invalid() {
        let page1 = format!(
            r#"{{"code":1,"msg":"ok","data":{{"posts":[
                {{"id":100,"name":"{SAMPLE_CIPHER}","top":"1","createtime":1795795000}},
                {{"id":500,"name":"{SAMPLE_CIPHER}","top":"0","createtime":1795795900}},
                {{"id":499,"name":"not-valid-base64!!!","top":"0","createtime":1795795850}}
            ]}}}}"#
        );
        let page2 = format!(
            r#"{{"code":1,"msg":"ok","data":{{"posts":[
                {{"id":498,"name":"{SAMPLE_CIPHER}","top":"0","createtime":1795795800}},
                {{"id":495,"name":"{SAMPLE_CIPHER}","top":"0","createtime":1795795700}}
            ]}}}}"#
        );
        let (base, reqs, handle) = spawn_mock_server(vec![
            MockResponse::ok(r#"{"code":1,"msg":"ok","data":{"freshKey":77}}"#),
            MockResponse::ok(page1),
            MockResponse::ok(page2),
        ]);

        let mut cfg = test_config(&base);
        cfg.pages = NonZeroUsize::new(3).unwrap();
        cfg.skip_invalid = true;
        cfg.token = Some("my-skey".to_owned());

        let client = XiaoquanClient::new(cfg).unwrap();
        let result = client.fetch_timeline(None, Some(495)).unwrap();
        handle.join().unwrap();

        // Pinned post id=100 is <= since_id(495) so skipped without stopping;
        // post 499 is invalid so skipped with warning; post 495 hits since_id and stops pagination.
        let ids: Vec<&str> = result.posts.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["500", "498"]);
        assert_eq!(result.warnings.len(), 1);
        assert!(result.warnings[0].contains("499"));
        assert_eq!(result.next_cursor, None);

        let recorded = reqs.lock().unwrap();
        assert_eq!(recorded.len(), 3);
        assert!(recorded[1].target.contains("lastindex=-1"));
        assert!(recorded[2].target.contains("lastindex=499"));
        assert!(
            recorded[0]
                .headers
                .iter()
                .any(|(k, v)| k == "token" && v == "my-skey")
        );
    }

    #[test]
    fn retries_transient_http_500_and_429() {
        let (base, reqs, handle) = spawn_mock_server(vec![
            MockResponse::status(500, "boom"),
            MockResponse::status(429, "slow down"),
            MockResponse::ok(
                r#"{"code":1,"msg":"ok","data":{"topics":[{"id":1,"name":"投稿","order":10}]}}"#,
            ),
        ]);

        let mut cfg = test_config(&base);
        cfg.max_retries = 2;
        let client = XiaoquanClient::new(cfg).unwrap();
        let topics = client.fetch_topics().unwrap();
        handle.join().unwrap();

        assert_eq!(topics.len(), 1);
        assert_eq!(topics[0].name, "投稿");
        assert_eq!(reqs.lock().unwrap().len(), 3);
    }

    #[test]
    fn fetches_post_detail_and_paginates_comments() {
        let detail = format!(
            r#"{{"code":1,"msg":"ok","data":{{"postDtl":{{
                "id":9001,
                "name":"{SAMPLE_CIPHER}",
                "createtime":1795795797,
                "commentsum":3,
                "freshkey":12,
                "comments":[
                    {{"id":10,"name":"一楼","username":"A","createtime":1795795800,"comments":[]}},
                    {{"id":20,"name":"二楼","username":"B","createtime":1795795810,"comments":[]}}
                ]
            }}}}}}"#
        );
        let page2 = r#"{"code":1,"msg":"ok","data":{"comments":[
            {"id":30,"name":"三楼","username":"C","createtime":1795795820,"comments":[]}
        ]}}"#;

        let (base, reqs, handle) = spawn_mock_server(vec![
            MockResponse::ok(
                r#"{"code":1,"msg":"ok","data":{"freshkey":12,"commentsum":3,"zansum":4}}"#,
            ),
            MockResponse::ok(detail),
            MockResponse::ok(page2),
        ]);

        let client = XiaoquanClient::new(test_config(&base)).unwrap();
        let post = client.fetch_post_detail(9001, None).unwrap();
        handle.join().unwrap();

        assert_eq!(post.id, "9001");
        assert_eq!(post.comment_count, 3);
        let cids: Vec<&str> = post.comments.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(cids, vec!["10", "20", "30"]);

        let recorded = reqs.lock().unwrap();
        assert!(recorded[0].target.contains("/user/getFreshkey?id=9001"));
        assert!(recorded[1].target.contains("visitPostCdnpw"));
        assert!(
            recorded[2]
                .target
                .contains("getCommentByPagev2?startid=20&pId=9001")
        );
    }

    #[test]
    fn fetches_top10_hot_posts() {
        let (base, _reqs, handle) = spawn_mock_server(vec![MockResponse::ok(
            r#"{"code":1,"msg":"ok","data":{"top10":[
                {"id":777,"name":"热帖标题","hots":999,"type":"hot"}
            ]}}"#,
        )]);

        let client = XiaoquanClient::new(test_config(&base)).unwrap();
        let top = client.fetch_top10().unwrap();
        handle.join().unwrap();

        assert_eq!(
            top,
            vec![HotPost {
                id: 777,
                title: "热帖标题".to_owned(),
                hot: 999,
                kind: "hot".to_owned(),
            }]
        );
    }

    #[test]
    fn fetch_timeline_with_progress_reports_stages() {
        let page1 = format!(
            r#"{{"code":1,"msg":"ok","data":{{"posts":[
                {{"id":200,"name":"{SAMPLE_CIPHER}","createtime":1795795797,"commentsum":1,"freshkey":10}},
                {{"id":199,"name":"{SAMPLE_CIPHER}","createtime":1795795797,"commentsum":0,"freshkey":11}}
            ]}}}}"#
        );
        let detail = format!(
            r#"{{"code":1,"msg":"ok","data":{{"postDtl":{{
                "id":200,
                "name":"{SAMPLE_CIPHER}",
                "createtime":1795795797,
                "commentsum":1,
                "freshkey":10,
                "comments":[
                    {{"id":1,"name":"首评","username":"U","createtime":1795795800,"comments":[]}}
                ]
            }}}}}}"#
        );

        let (base, _reqs, handle) = spawn_mock_server(vec![
            MockResponse::ok(r#"{"code":1,"msg":"ok","data":{"freshKey":42}}"#),
            MockResponse::ok(page1),
            MockResponse::ok(detail),
        ]);

        let mut cfg = test_config(&base);
        cfg.with_comments = true;
        let client = XiaoquanClient::new(cfg).unwrap();

        let mut events = Vec::new();
        let page = client
            .fetch_timeline_with_progress(None, None, |p| events.push(p))
            .unwrap();
        handle.join().unwrap();

        assert_eq!(page.posts.len(), 2);
        assert_eq!(
            events,
            vec![
                FetchProgress::FetchingFreshKey,
                FetchProgress::FetchingPage {
                    page: 1,
                    total_pages: 1,
                },
                FetchProgress::FetchingComments {
                    page: 1,
                    total_pages: 1,
                    post_id: 200,
                    comment_post_index: 1,
                    comment_post_total: 1,
                },
                FetchProgress::PageCompleted {
                    page: 1,
                    total_pages: 1,
                    posts_loaded: 2,
                },
            ]
        );
    }

    #[test]
    fn majia_post_strips_leaked_user_id_and_marks_anonymous() {
        let json = format!(
            r#"{{
                "id": 5846601,
                "user_id": 685985,
                "majia": "1",
                "name": "{SAMPLE_CIPHER}",
                "createtime": 1795795797,
                "user": {{"id": 685985, "nickname": "同学e4470e", "avatar": "https://a.example/av.jpg"}}
            }}"#
        );
        let raw: RawPost = serde_json::from_str(&json).unwrap();
        let post = Post::try_from(raw).unwrap();
        assert!(post.is_anonymous);
        assert_eq!(post.author_id, None);
        assert_eq!(post.author, "同学e4470e");
    }

    #[test]
    fn comments_extract_user_id_avatar_current_nickname_and_anonymity() {
        let json = r#"[
            {
                "id": 15805550,
                "name": "根评论",
                "user_id": 427105,
                "username": "ルルミミオ",
                "userimage": "https://file.dolacc.com/root.jpg",
                "is_anonymous": 0,
                "majia": 0,
                "user": null,
                "createtime": 1795795800,
                "comments": [
                    {
                        "id": 15805551,
                        "name": "子评论昵称已更新",
                        "user_id": 197369,
                        "username": "旧快照昵称",
                        "userimage": "https://file.dolacc.com/old.jpg",
                        "is_anonymous": 0,
                        "majia": 0,
                        "comments_id": 15805550,
                        "user": {
                            "id": 197369,
                            "nickname": "当前新昵称",
                            "avatar": "https://file.dolacc.com/new.jpg",
                            "openid": "should_be_ignored"
                        },
                        "createtime": 1795795810,
                        "comments": []
                    },
                    {
                        "id": 15805552,
                        "name": "匿名马甲评论",
                        "user_id": 999999,
                        "username": "同学abcdef",
                        "userimage": "https://file.dolacc.com/anon.jpg",
                        "is_anonymous": 1,
                        "majia": 1,
                        "comments_id": 15805550,
                        "createtime": 1795795820,
                        "comments": []
                    }
                ]
            }
        ]"#;
        let raws: Vec<RawComment> = serde_json::from_str(json).unwrap();
        let out = collect_comments(raws, "5846601").unwrap();
        assert_eq!(out.len(), 3);

        assert_eq!(out[0].author_id, Some(427_105));
        assert_eq!(
            out[0].author_avatar.as_deref(),
            Some("https://file.dolacc.com/root.jpg")
        );
        assert!(!out[0].is_anonymous);
        assert_eq!(out[0].author, "ルルミミオ");

        assert_eq!(out[1].author_id, Some(197_369));
        assert_eq!(out[1].author, "当前新昵称");
        assert_eq!(
            out[1].author_avatar.as_deref(),
            Some("https://file.dolacc.com/new.jpg")
        );
        assert!(!out[1].is_anonymous);

        assert!(out[2].is_anonymous);
        assert_eq!(out[2].author_id, None);
        assert_eq!(out[2].author, "同学abcdef");
    }

    #[test]
    fn default_config_targets_ncut() {
        let cfg = SyncConfig::default();
        assert_eq!(cfg.school_id, 12);
        assert_eq!(DEFAULT_SCHOOL_ID, 12);
        assert!(cfg.max_comment_pages >= 1000);
    }

    #[test]
    fn paginates_past_20_comment_pages_by_default() {
        // 20 initial roots + 25 pages * 5 roots = 145 roots (> old 120 cap).
        let make_comment = |id: u64| {
            format!(
                r#"{{"id":{id},"name":"c{id}","username":"u","createtime":{},"comments":[]}}"#,
                1_795_795_800 + id
            )
        };
        let initial_comments: Vec<String> = (1..=20).map(make_comment).collect();
        let detail = format!(
            r#"{{"code":1,"msg":"ok","data":{{"postDtl":{{
                "id":651140,
                "name":"{SAMPLE_CIPHER}",
                "createtime":1795795797,
                "commentsum":145,
                "freshkey":1962,
                "comments":[{}]
            }}}}}}"#,
            initial_comments.join(",")
        );

        let mut responses = vec![MockResponse::ok(detail)];
        for page in 0..25_u64 {
            let start = 21 + page * 5;
            let batch: Vec<String> = (start..start + 5).map(make_comment).collect();
            responses.push(MockResponse::ok(format!(
                r#"{{"code":1,"msg":"ok","data":{{"comments":[{}]}}}}"#,
                batch.join(",")
            )));
        }

        let (base, reqs, handle) = spawn_mock_server(responses);
        let client = XiaoquanClient::new(test_config(&base)).unwrap();
        let comments = client.fetch_post_comments(651_140, 1962).unwrap();
        handle.join().unwrap();

        assert_eq!(comments.len(), 145);
        assert_eq!(reqs.lock().unwrap().len(), 26);
    }

    #[test]
    fn warns_when_comments_are_truncated_by_max_comment_pages() {
        let page1 = format!(
            r#"{{"code":1,"msg":"ok","data":{{"posts":[
                {{"id":651140,"name":"{SAMPLE_CIPHER}","top":"1","createtime":1795795797,"commentsum":20,"freshkey":5}}
            ]}}}}"#
        );
        let detail = format!(
            r#"{{"code":1,"msg":"ok","data":{{"postDtl":{{
                "id":651140,
                "name":"{SAMPLE_CIPHER}",
                "createtime":1795795797,
                "commentsum":20,
                "freshkey":5,
                "comments":[
                    {{"id":1,"name":"c1","username":"u","createtime":1795795801,"comments":[]}}
                ]
            }}}}}}"#
        );
        let cpage1 = r#"{"code":1,"msg":"ok","data":{"comments":[
            {"id":2,"name":"c2","username":"u","createtime":1795795802,"comments":[]}
        ]}}"#;

        let (base, _reqs, handle) = spawn_mock_server(vec![
            MockResponse::ok(r#"{"code":1,"msg":"ok","data":{"freshKey":1}}"#),
            MockResponse::ok(page1),
            MockResponse::ok(detail),
            MockResponse::ok(cpage1),
        ]);

        let mut cfg = test_config(&base);
        cfg.with_comments = true;
        cfg.max_comment_pages = 1;
        let client = XiaoquanClient::new(cfg).unwrap();
        let result = client.fetch_timeline(None, None).unwrap();
        handle.join().unwrap();

        assert_eq!(result.posts.len(), 1);
        assert_eq!(result.posts[0].comments.len(), 2);
        assert_eq!(result.warnings.len(), 1);
        assert!(result.warnings[0].contains("651140"));
        assert!(result.warnings[0].contains("truncated"));
    }

    #[test]
    fn skips_comments_when_post_fresh_key_is_unchanged() {
        let page1 = format!(
            r#"{{"code":1,"msg":"ok","data":{{"posts":[
                {{"id":651140,"name":"{SAMPLE_CIPHER}","top":"1","createtime":1795795797,"commentsum":1418,"freshkey":1961}},
                {{"id":5888355,"name":"{SAMPLE_CIPHER}","top":"0","createtime":1795795900,"commentsum":1,"freshkey":4}}
            ]}}}}"#
        );
        let detail_changed = format!(
            r#"{{"code":1,"msg":"ok","data":{{"postDtl":{{
                "id":5888355,
                "name":"{SAMPLE_CIPHER}",
                "createtime":1795795900,
                "commentsum":1,
                "freshkey":4,
                "comments":[
                    {{"id":99,"name":"new reply","username":"u","createtime":1795795910,"comments":[]}}
                ]
            }}}}}}"#
        );

        let (base, reqs, handle) = spawn_mock_server(vec![
            MockResponse::ok(r#"{"code":1,"msg":"ok","data":{"freshKey":1}}"#),
            MockResponse::ok(page1),
            MockResponse::ok(detail_changed),
        ]);

        let mut cfg = test_config(&base);
        cfg.with_comments = true;
        cfg.known_post_fresh_keys.insert(651_140, 1961);
        cfg.known_post_fresh_keys.insert(5_888_355, 3); // stale -> should fetch

        let client = XiaoquanClient::new(cfg).unwrap();
        let result = client.fetch_timeline(None, None).unwrap();
        handle.join().unwrap();

        assert_eq!(result.posts.len(), 2);
        assert!(result.posts[0].comments.is_empty());
        assert_eq!(result.posts[1].comments.len(), 1);
        assert_eq!(reqs.lock().unwrap().len(), 3);
    }
}
