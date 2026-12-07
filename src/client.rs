use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::thread;
use std::time::Duration;

use chrono::{DateTime, Utc};
use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, REFERER};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::error::{Error, Result};
use crate::model::{
    Comment, FetchProgress, HotWord, Plate, Post, School, SearchHot, TimelinePage, Topic,
    non_empty_trimmed, normalize_author, trim_in_place,
};

/// Default Campus Cat API root.
pub const DEFAULT_API_BASE: &str = "https://xiaoyuancat.com/api/v1";

/// Default school id: North China University of Technology (北方工业大学).
pub const DEFAULT_SCHOOL_ID: u64 = 3;

const SUBJECT_KIND_QUESTION: u8 = 1;
const DEFAULT_BULK_PAGE_SIZE: usize = 100;
const DEFAULT_HOT_PAGE_SIZE: usize = 30;
const MAX_SCHOOL_PAGES: usize = 100;

/// API endpoints used by [`XymClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub api_base: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            api_base: DEFAULT_API_BASE.to_owned(),
        }
    }
}

impl Endpoints {
    fn api(&self, path: &str) -> String {
        join_url(&self.api_base, path)
    }
}

fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// Client configuration.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone)]
pub struct SyncConfig {
    /// School to read. Defaults to [`DEFAULT_SCHOOL_ID`] (`3`, North China University of Technology).
    /// Obtain other ids from [`XymClient::fetch_schools`].
    pub school_id: u64,
    /// Optional tag filter for the timeline.
    pub tag_id: Option<u64>,
    /// Number of timeline pages to fetch per call.
    pub pages: NonZeroUsize,
    /// Timeline page size.
    pub page_size: NonZeroUsize,
    /// Send the `size` query parameter. When false, the server default is used,
    /// matching the official mini program which omits it.
    pub send_page_size: bool,
    /// Override the HTTP `User-Agent`.
    pub user_agent: Option<String>,
    /// Optional HTTP `Referer`.
    pub referer: Option<String>,
    /// Extra default headers, for example `Accept` or `Accept-Language`.
    pub extra_headers: Vec<(String, String)>,
    /// Request `with_top=1` on the first timeline page.
    pub with_top: bool,
    /// Attach comments while fetching the timeline.
    pub with_comments: bool,
    /// Fetch all root-comment pages and child-comment pages.
    pub all_comment_pages: bool,
    /// Maximum root-comment pages per post.
    pub max_comment_pages: usize,
    /// Maximum child-comment pages per root comment.
    pub max_child_comment_pages: usize,
    /// Skip malformed posts/comments instead of failing the whole fetch.
    pub skip_invalid: bool,
    /// Retries for timeouts, connection failures, 429 and 5xx.
    pub max_retries: u32,
    /// Delay between requests.
    pub delay: Duration,
    /// HTTP timeout.
    pub timeout: Duration,
    /// API endpoints (mainly for tests or mirrors).
    pub endpoints: Endpoints,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            school_id: DEFAULT_SCHOOL_ID,
            tag_id: None,
            pages: NonZeroUsize::MIN,
            page_size: NonZeroUsize::new(20).unwrap_or(NonZeroUsize::MIN),
            send_page_size: true,
            user_agent: None,
            referer: None,
            extra_headers: Vec::new(),
            with_top: true,
            with_comments: false,
            all_comment_pages: true,
            max_comment_pages: 20,
            max_child_comment_pages: 20,
            skip_invalid: false,
            max_retries: 2,
            delay: Duration::from_millis(500),
            timeout: Duration::from_secs(15),
            endpoints: Endpoints::default(),
        }
    }
}

/// Blocking, read-only Campus Cat client.
pub struct XymClient {
    client: Client,
    config: SyncConfig,
}

impl XymClient {
    /// Creates a client with the given configuration.
    ///
    /// # Errors
    /// Returns an error if the underlying HTTP client cannot be built.
    pub fn new(config: SyncConfig) -> Result<Self> {
        let mut headers = HeaderMap::new();
        if let Some(referer) = &config.referer {
            let value = HeaderValue::from_str(referer)
                .map_err(|_| Error::InvalidHeader("Referer".to_owned()))?;
            headers.insert(REFERER, value);
        }
        for (name, value) in &config.extra_headers {
            let header_name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| Error::InvalidHeader(name.clone()))?;
            let header_value =
                HeaderValue::from_str(value).map_err(|_| Error::InvalidHeader(name.clone()))?;
            headers.insert(header_name, header_value);
        }

        let mut builder = Client::builder().timeout(config.timeout);
        builder = if let Some(user_agent) = &config.user_agent {
            builder.user_agent(user_agent)
        } else {
            builder.user_agent(concat!("xym-reader/", env!("CARGO_PKG_VERSION")))
        };
        if !headers.is_empty() {
            builder = builder.default_headers(headers);
        }

        let client = builder.build().map_err(Error::HttpClientBuild)?;
        Ok(Self { client, config })
    }

    /// Returns the active configuration.
    #[must_use]
    pub fn config(&self) -> &SyncConfig {
        &self.config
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
        path: &str,
        endpoint: &str,
        query: &Q,
    ) -> Result<T> {
        let response = self
            .client
            .get(self.config.endpoints.api(path))
            .query(query)
            .send()
            .map_err(|source| Error::Request {
                endpoint: endpoint.to_owned(),
                source,
            })?;

        let status = response.status();
        let status_code = status.as_u16();
        let body = response.bytes().map_err(|source| Error::Request {
            endpoint: endpoint.to_owned(),
            source,
        })?;

        if !status.is_success() {
            if let Ok(envelope) = serde_json::from_slice::<ApiEnvelope<serde_json::Value>>(&body) {
                return Err(Error::Api {
                    endpoint: endpoint.to_owned(),
                    status: Some(status_code),
                    code: envelope.code,
                    msg: envelope.msg,
                });
            }
            return Err(Error::HttpStatus {
                endpoint: endpoint.to_owned(),
                status: status_code,
            });
        }

        let envelope: ApiEnvelope<T> =
            serde_json::from_slice(&body).map_err(|source| Error::DecodeJson {
                endpoint: endpoint.to_owned(),
                source,
            })?;
        if envelope.code != 200 {
            return Err(Error::Api {
                endpoint: endpoint.to_owned(),
                status: Some(status_code),
                code: envelope.code,
                msg: envelope.msg,
            });
        }
        envelope.data.ok_or_else(|| Error::MissingData {
            endpoint: endpoint.to_owned(),
        })
    }

    fn get_api<T: DeserializeOwned, Q: Serialize + ?Sized>(
        &self,
        path: &str,
        endpoint: &str,
        query: &Q,
    ) -> Result<T> {
        let mut attempt = 0_u32;
        loop {
            match self.get_api_once(path, endpoint, query) {
                Ok(data) => return Ok(data),
                Err(err) if attempt < self.config.max_retries && err.is_retryable() => {
                    self.sleep_backoff(attempt);
                    attempt = attempt.saturating_add(1);
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn fetch_question_page(&self, page: usize, with_top: bool) -> Result<QuestionListData> {
        let query = QuestionQuery {
            page,
            size: self
                .config
                .send_page_size
                .then_some(self.config.page_size.get()),
            school_id: self.config.school_id,
            with_top: with_top.then_some(1),
            tag_id: self.config.tag_id,
        };
        let endpoint = format!("GET /question (page={page})");
        self.get_api("/question", &endpoint, &query)
    }

    fn fetch_answer_page(&self, post_id: u64, page: usize) -> Result<AnswerListData> {
        let query = AnswerQuery {
            page,
            size: self
                .config
                .send_page_size
                .then_some(self.config.page_size.get()),
            subject_id: post_id,
            subject_kind: SUBJECT_KIND_QUESTION,
        };
        let endpoint = format!("GET /answer (post_id={post_id}, page={page})");
        self.get_api("/answer", &endpoint, &query)
    }

    fn fetch_children_page(
        &self,
        post_id: u64,
        answer_id: u64,
        page: usize,
    ) -> Result<AnswerListData> {
        let query = ChildrenQuery {
            page,
            size: self
                .config
                .send_page_size
                .then_some(self.config.page_size.get()),
            subject_id: post_id,
            subject_kind: SUBJECT_KIND_QUESTION,
            subject_answer_id: answer_id,
        };
        let endpoint =
            format!("GET /answer/children (post_id={post_id}, answer_id={answer_id}, page={page})");
        self.get_api("/answer/children", &endpoint, &query)
    }

    fn fetch_tag_page_raw(&self, page: usize, size: usize) -> Result<TagListData> {
        let query = TagQuery {
            page,
            size: size.max(1),
            school_id: self.config.school_id,
        };
        let endpoint = format!("GET /tag (page={page})");
        self.get_api("/tag", &endpoint, &query)
    }

    fn fetch_school_page(&self, page: usize, size: usize) -> Result<SchoolListData> {
        let query = PageQuery {
            page,
            size: size.max(1),
        };
        let endpoint = format!("GET /school (page={page})");
        self.get_api("/school", &endpoint, &query)
    }

    fn fetch_plate_list(&self) -> Result<PlateListData> {
        let query = SchoolQuery {
            school_id: self.config.school_id,
        };
        self.get_api("/plate", "GET /plate", &query)
    }

    fn fetch_hot_list_page(&self, page: usize, size: usize) -> Result<QuestionListData> {
        let query = HotListQuery {
            page,
            size: size.max(1),
            school_id: self.config.school_id,
        };
        let endpoint = format!("GET /question/hot_list (page={page})");
        self.get_api("/question/hot_list", &endpoint, &query)
    }

    fn fetch_school_detail_raw(&self, school_id: u64) -> Result<RawSchool> {
        let query = IdQuery { id: school_id };
        let endpoint = format!("GET /school/detail (id={school_id})");
        self.get_api("/school/detail", &endpoint, &query)
    }

    fn fetch_tag_detail_raw(&self, tag_id: u64) -> Result<RawTag> {
        let query = IdQuery { id: tag_id };
        let endpoint = format!("GET /tag/detail (id={tag_id})");
        self.get_api("/tag/detail", &endpoint, &query)
    }

    fn fetch_search_hot_raw(&self) -> Result<SearchHotData> {
        let query = SchoolQuery {
            school_id: self.config.school_id,
        };
        self.get_api("/search/hot", "GET /search/hot", &query)
    }

    /// Fetches timeline posts according to [`SyncConfig`].
    ///
    /// # Errors
    /// Returns an error if a page request fails or a post cannot be parsed
    /// (unless [`SyncConfig::skip_invalid`] is enabled).
    pub fn fetch(&self) -> Result<Vec<Post>> {
        Ok(self.fetch_timeline(None, None)?.posts)
    }

    /// Fetches timeline posts starting at `start_page` (1-based).
    ///
    /// When `since_id` is set, non-pinned posts with `id <= since_id` are
    /// skipped and pagination stops at the first such post. Pinned posts are
    /// always included.
    ///
    /// # Errors
    /// Returns an error if a page request fails or a post cannot be parsed
    /// (unless [`SyncConfig::skip_invalid`] is enabled).
    pub fn fetch_timeline(
        &self,
        start_page: Option<usize>,
        since_id: Option<u64>,
    ) -> Result<TimelinePage> {
        self.fetch_timeline_with_progress(start_page, since_id, |_| {})
    }

    /// Fetches timeline posts and reports progress.
    ///
    /// # Errors
    /// Returns an error if a page request fails or a post cannot be parsed
    /// (unless [`SyncConfig::skip_invalid`] is enabled).
    #[allow(clippy::too_many_lines)]
    pub fn fetch_timeline_with_progress<F>(
        &self,
        start_page: Option<usize>,
        since_id: Option<u64>,
        mut on_progress: F,
    ) -> Result<TimelinePage>
    where
        F: FnMut(FetchProgress),
    {
        let start = start_page.unwrap_or(1).max(1);
        let total_pages = self.config.pages.get();
        let mut posts = Vec::new();
        let mut warnings = Vec::new();
        let mut seen_ids = HashSet::new();
        let mut next_page = None;
        let mut stopped = false;
        let mut last_list_len = 0_usize;

        for offset in 0..total_pages {
            let page = start.saturating_add(offset);
            on_progress(FetchProgress::FetchingPage { page, total_pages });
            if offset > 0 {
                self.sleep_polite();
            }

            let data = self.fetch_question_page(
                page,
                self.config.with_top && start == 1 && offset == 0 && self.config.tag_id.is_none(),
            )?;
            last_list_len = data.list.len();

            let mut raws = Vec::with_capacity(data.top_list.len() + data.list.len());
            raws.extend(data.top_list.into_iter().map(|raw| (raw, true)));
            raws.extend(data.list.into_iter().map(|raw| (raw, false)));

            let comment_post_total = if self.config.with_comments {
                let mut preview_seen = seen_ids.clone();
                raws.iter()
                    .filter(|(raw, forced)| {
                        if !preview_seen.insert(raw.id) {
                            return false;
                        }
                        let pinned = *forced || raw.top;
                        if since_id.is_some_and(|cutoff| raw.id <= cutoff && !pinned) {
                            return false;
                        }
                        raw.answer_num > 0
                    })
                    .count()
            } else {
                0
            };

            let mut page_seen = HashSet::new();
            let mut reached_since = false;
            let mut comment_post_index = 0_usize;

            for (raw, forced_pinned) in raws {
                if !page_seen.insert(raw.id) {
                    continue;
                }
                let raw_id = raw.id;
                let pinned = forced_pinned || raw.top;
                if since_id.is_some_and(|cutoff| raw_id <= cutoff && !pinned) {
                    reached_since = true;
                    continue;
                }
                if !seen_ids.insert(raw_id) {
                    continue;
                }

                let answer_num = raw.answer_num;
                let mut post = match raw.into_post(self.config.school_id) {
                    Ok(mut post) => {
                        post.is_pinned = post.is_pinned || forced_pinned;
                        post
                    }
                    Err(err) if self.config.skip_invalid => {
                        warnings.push(format!("skipped post id={raw_id}: {err}"));
                        continue;
                    }
                    Err(err) => return Err(err),
                };

                if self.config.with_comments && answer_num > 0 {
                    comment_post_index = comment_post_index.saturating_add(1);
                    on_progress(FetchProgress::FetchingComments {
                        page,
                        total_pages,
                        post_id: raw_id,
                        comment_post_index,
                        comment_post_total,
                    });
                    self.sleep_polite();
                    match self.fetch_comments_for_post(raw_id) {
                        Ok(comments) => {
                            post.comment_count = post.comment_count.max(comments.len());
                            post.comments = comments;
                        }
                        Err(err) if self.config.skip_invalid => {
                            warnings.push(format!(
                                "failed to fetch comments for post id={raw_id}: {err}"
                            ));
                        }
                        Err(err) => return Err(err),
                    }
                }

                posts.push(post);
            }

            on_progress(FetchProgress::PageCompleted {
                page,
                total_pages,
                posts_loaded: posts.len(),
            });

            if last_list_len == 0 || reached_since {
                stopped = true;
                next_page = None;
                break;
            }
            next_page = Some(page.saturating_add(1));
        }

        if !stopped && last_list_len < self.config.page_size.get() {
            next_page = None;
        }

        Ok(TimelinePage {
            posts,
            next_page,
            warnings,
        })
    }

    /// Fetches a post's detail and all comments.
    ///
    /// # Errors
    /// Returns an error if the post or any comment page cannot be fetched or parsed.
    pub fn fetch_post_detail(&self, post_id: u64) -> Result<Post> {
        let query = IdQuery { id: post_id };
        let endpoint = format!("GET /question/detail (id={post_id})");
        let raw: RawPost = self.get_api("/question/detail", &endpoint, &query)?;
        let mut post = raw.into_post(self.config.school_id)?;
        let comments = self.fetch_comments_for_post(post_id)?;
        post.comment_count = post.comment_count.max(comments.len());
        post.comments = comments;
        Ok(post)
    }

    /// Fetches all comments for a post, flattened and sorted by creation time.
    ///
    /// # Errors
    /// Returns an error if any comment page cannot be fetched or parsed.
    pub fn fetch_post_comments(&self, post_id: u64) -> Result<Vec<Comment>> {
        self.fetch_comments_for_post(post_id)
    }

    fn fetch_comments_for_post(&self, post_id: u64) -> Result<Vec<Comment>> {
        let mut roots = Vec::new();
        let mut total_roots = 0_u64;
        let mut page = 1_usize;
        let root_page_limit = self.config.max_comment_pages.max(1);

        loop {
            let data = self.fetch_answer_page(post_id, page)?;
            if page == 1 {
                total_roots = data.total;
            }
            let empty = data.list.is_empty();
            if !empty {
                roots.extend(data.list);
            }
            if empty
                || !self.config.all_comment_pages
                || (total_roots > 0
                    && u64::try_from(roots.len()).unwrap_or(u64::MAX) >= total_roots)
                || page >= root_page_limit
            {
                break;
            }
            page = page.saturating_add(1);
            self.sleep_polite();
        }

        let mut comments = Vec::new();
        let mut seen = HashSet::new();

        for mut root in roots {
            let root_id = root.id;
            let root_total = root.total;
            let mut children = root.children.take().unwrap_or_default();

            if self.config.all_comment_pages
                && self.config.max_child_comment_pages > 0
                && root_total > u64::try_from(children.len()).unwrap_or(u64::MAX)
            {
                let child_page_limit = self.config.max_child_comment_pages;
                let mut child_page = 1_usize;
                while child_page <= child_page_limit {
                    self.sleep_polite();
                    let data = self.fetch_children_page(post_id, root_id, child_page)?;
                    if data.list.is_empty() {
                        break;
                    }
                    children.extend(data.list);
                    if root_total > 0
                        && u64::try_from(children.len()).unwrap_or(u64::MAX) >= root_total
                    {
                        break;
                    }
                    child_page = child_page.saturating_add(1);
                }
            }

            match root.into_comment(post_id, None) {
                Ok(comment) => {
                    if seen.insert(comment.id.clone()) {
                        comments.push(comment);
                    }
                }
                Err(_err) if self.config.skip_invalid => {}
                Err(err) => return Err(err),
            }

            for child in children {
                match child.into_comment(post_id, Some(root_id)) {
                    Ok(comment) => {
                        if seen.insert(comment.id.clone()) {
                            comments.push(comment);
                        }
                    }
                    Err(_err) if self.config.skip_invalid => {}
                    Err(err) => return Err(err),
                }
            }
        }

        comments.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(comments)
    }

    /// Fetches the first page of tags for the configured school.
    ///
    /// Tags can be numerous; use [`Self::fetch_topic_page`] for paging.
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_topics(&self) -> Result<Vec<Topic>> {
        self.fetch_topic_page(1, DEFAULT_BULK_PAGE_SIZE)
    }

    /// Fetches one page of tags for the configured school.
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_topic_page(&self, page: usize, size: usize) -> Result<Vec<Topic>> {
        let data = self.fetch_tag_page_raw(page, size)?;
        Ok(data
            .list
            .into_iter()
            .filter_map(RawTag::into_topic)
            .collect())
    }

    /// Fetches one tag's detail.
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_topic_detail(&self, tag_id: u64) -> Result<Topic> {
        self.fetch_tag_detail_raw(tag_id)?
            .into_topic()
            .ok_or_else(|| Error::MissingData {
                endpoint: format!("GET /tag/detail (id={tag_id})"),
            })
    }

    /// Fetches the school's first page of hot posts.
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_hot_posts(&self) -> Result<Vec<Post>> {
        self.fetch_hot_page(1, DEFAULT_HOT_PAGE_SIZE)
    }

    /// Fetches one page of the school's hot posts.
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_hot_page(&self, page: usize, size: usize) -> Result<Vec<Post>> {
        let data = self.fetch_hot_list_page(page, size)?;
        let mut warnings = Vec::new();
        let mut posts = Vec::with_capacity(data.list.len());
        for raw in data.list {
            if let Some(post) = self.convert_post(raw, false, &mut warnings)? {
                posts.push(post);
            }
        }
        Ok(posts)
    }

    /// Fetches all schools.
    ///
    /// # Errors
    /// Returns an error if any page request or JSON decoding fails.
    pub fn fetch_schools(&self) -> Result<Vec<School>> {
        let mut schools = Vec::new();
        let mut page = 1_usize;
        loop {
            let data = self.fetch_school_page(page, DEFAULT_BULK_PAGE_SIZE)?;
            let total = data.total;
            let empty = data.list.is_empty();
            if !empty {
                schools.extend(data.list.into_iter().map(RawSchool::into_school));
            }
            if empty
                || (total > 0 && u64::try_from(schools.len()).unwrap_or(u64::MAX) >= total)
                || page >= MAX_SCHOOL_PAGES
            {
                break;
            }
            page = page.saturating_add(1);
            self.sleep_polite();
        }
        Ok(schools)
    }

    /// Fetches one school's detail.
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_school_detail(&self, school_id: u64) -> Result<School> {
        Ok(self.fetch_school_detail_raw(school_id)?.into_school())
    }

    /// Fetches the school's navigation plates.
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails.
    pub fn fetch_plates(&self) -> Result<Vec<Plate>> {
        Ok(self
            .fetch_plate_list()?
            .list
            .into_iter()
            .map(RawPlate::into_plate)
            .collect())
    }

    /// Fetches hot search words for the configured school.
    ///
    /// # Errors
    /// Returns an error if the API request or JSON decoding fails, including
    /// the API's 404 when the school has no hot-search record.
    pub fn fetch_search_hot(&self) -> Result<SearchHot> {
        let data = self.fetch_search_hot_raw()?;
        Ok(SearchHot {
            words: data
                .hot
                .list
                .into_iter()
                .filter_map(RawHotWord::into_word)
                .collect(),
            school: data.school.map(RawSchool::into_school),
        })
    }

    fn convert_post(
        &self,
        raw: RawPost,
        forced_pinned: bool,
        warnings: &mut Vec<String>,
    ) -> Result<Option<Post>> {
        let id = raw.id;
        match raw.into_post(self.config.school_id) {
            Ok(mut post) => {
                post.is_pinned = post.is_pinned || forced_pinned;
                Ok(Some(post))
            }
            Err(err) if self.config.skip_invalid => {
                warnings.push(format!("skipped post id={id}: {err}"));
                Ok(None)
            }
            Err(err) => Err(err),
        }
    }
}

#[derive(Debug, Deserialize)]
struct ApiEnvelope<T> {
    code: i64,
    #[serde(default)]
    msg: String,
    data: Option<T>,
}

#[derive(Debug, Serialize)]
struct PageQuery {
    page: usize,
    size: usize,
}

#[derive(Debug, Serialize)]
struct IdQuery {
    id: u64,
}

#[derive(Debug, Serialize)]
struct SchoolQuery {
    school_id: u64,
}

#[derive(Debug, Serialize)]
struct QuestionQuery {
    page: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<usize>,
    school_id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    with_top: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag_id: Option<u64>,
}

#[derive(Debug, Serialize)]
struct AnswerQuery {
    page: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<usize>,
    subject_id: u64,
    subject_kind: u8,
}

#[derive(Debug, Serialize)]
struct ChildrenQuery {
    page: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<usize>,
    subject_id: u64,
    subject_kind: u8,
    subject_answer_id: u64,
}

#[derive(Debug, Serialize)]
struct TagQuery {
    page: usize,
    size: usize,
    school_id: u64,
}

#[derive(Debug, Serialize)]
struct HotListQuery {
    page: usize,
    size: usize,
    school_id: u64,
}

#[derive(Debug, Deserialize)]
struct QuestionListData {
    #[serde(default)]
    list: Vec<RawPost>,
    #[serde(default)]
    top_list: Vec<RawPost>,
}

#[derive(Debug, Deserialize)]
struct AnswerListData {
    #[serde(default)]
    list: Vec<RawAnswer>,
    #[serde(default)]
    total: u64,
}

#[derive(Debug, Deserialize)]
struct TagListData {
    #[serde(default)]
    list: Vec<RawTag>,
}

#[derive(Debug, Deserialize)]
struct SchoolListData {
    #[serde(default)]
    list: Vec<RawSchool>,
    #[serde(default)]
    total: u64,
}

#[derive(Debug, Deserialize)]
struct PlateListData {
    #[serde(default)]
    list: Vec<RawPlate>,
}

#[derive(Debug, Deserialize)]
struct SearchHotData {
    hot: HotData,
    #[serde(default)]
    school: Option<RawSchool>,
}

#[derive(Debug, Deserialize)]
struct HotData {
    #[serde(default)]
    list: Vec<RawHotWord>,
}

#[derive(Debug, Deserialize)]
struct RawHotWord {
    #[serde(default)]
    word: String,
    #[serde(default)]
    hot: u64,
}

#[derive(Debug, Deserialize)]
struct RawTag {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    related_num: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct RawSchool {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    logo: Option<String>,
    #[serde(default)]
    verify_switch: i64,
    #[serde(default)]
    paper_manual_url: Option<String>,
    #[serde(default)]
    course_manual_url: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawPlate {
    id: u64,
    #[serde(default)]
    school_id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    badge: Option<String>,
    #[serde(default)]
    link: Option<String>,
    #[serde(default)]
    order_num: i64,
}

#[derive(Debug, Deserialize)]
struct RawUser {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    avatar: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawPost {
    id: u64,
    #[serde(default)]
    user_id: Option<u64>,
    #[serde(default)]
    school_id: Option<u64>,
    #[serde(default)]
    content: String,
    #[serde(default)]
    images: Option<RawImages>,
    #[serde(default)]
    share_image: Option<String>,
    #[serde(default)]
    view_num: u64,
    #[serde(default)]
    answer_num: u64,
    #[serde(default)]
    like_num: u64,
    #[serde(default)]
    review_status: i64,
    #[serde(default)]
    hot_score: f64,
    #[serde(default)]
    cover_size: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    user: Option<RawUser>,
    #[serde(default)]
    school: Option<RawSchool>,
    #[serde(default)]
    tags: Option<Vec<RawTag>>,
    #[serde(default, rename = "top", deserialize_with = "deserialize_top_flag")]
    top: bool,
}

#[derive(Debug, Deserialize)]
struct RawAnswer {
    id: u64,
    #[serde(default)]
    user_id: Option<u64>,
    #[serde(default)]
    subject_answer_id: u64,
    #[serde(default)]
    content: String,
    #[serde(default)]
    images: Option<RawImages>,
    #[serde(default)]
    like_num: u64,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    user: Option<RawUser>,
    #[serde(default)]
    to_username: Option<String>,
    #[serde(default)]
    children: Option<Vec<RawAnswer>>,
    #[serde(default)]
    total: u64,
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

fn deserialize_top_flag<'de, D>(deserializer: D) -> std::result::Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum TopValue {
        Bool(bool),
        Int(i64),
        Str(String),
    }

    Ok(match Option::<TopValue>::deserialize(deserializer)? {
        Some(TopValue::Bool(value)) => value,
        Some(TopValue::Int(value)) => value == 1,
        Some(TopValue::Str(value)) => value.trim() == "1",
        None => false,
    })
}

impl RawPost {
    fn into_post(self, default_school_id: u64) -> Result<Post> {
        let mut content = self.content;
        trim_in_place(&mut content);

        let tags = self
            .tags
            .unwrap_or_default()
            .into_iter()
            .filter_map(|tag| {
                let mut name = tag.name;
                trim_in_place(&mut name);
                (!name.is_empty()).then_some((tag.id, name))
            })
            .collect::<Vec<_>>();
        let topic_id = tags.first().map(|(id, _)| *id);
        let tag_names = tags.into_iter().map(|(_, name)| name).collect();

        let created_at =
            parse_timestamp(self.created_at.as_deref().unwrap_or(""), "post", self.id)?;
        let updated_at = self
            .updated_at
            .as_deref()
            .map(|value| {
                if value.trim().is_empty() {
                    Ok(None)
                } else {
                    parse_timestamp(value, "post", self.id).map(Some)
                }
            })
            .transpose()?
            .flatten();

        let school_id = self.school_id.unwrap_or_else(|| {
            self.school
                .as_ref()
                .map_or(default_school_id, |school| school.id)
        });
        let author = normalize_author(self.user.as_ref().and_then(|u| u.username.as_deref()));
        let author_id = self
            .user_id
            .or_else(|| self.user.as_ref().and_then(|u| u.id))
            .filter(|&id| id > 0);
        let author_avatar = non_empty_trimmed(self.user.as_ref().and_then(|u| u.avatar.as_deref()));

        Ok(Post {
            id: self.id.to_string(),
            school_id,
            author,
            author_id,
            author_avatar,
            title: None,
            topic_id,
            content,
            tags: tag_names,
            images: self.images.unwrap_or_default().into_vec(),
            created_at,
            updated_at,
            is_pinned: self.top,
            like_count: self.like_num,
            hot: hot_score_to_u64(self.hot_score),
            view_count: self.view_num,
            share_image: non_empty_trimmed(self.share_image.as_deref()),
            cover_size: non_empty_trimmed(self.cover_size.as_deref()),
            review_status: self.review_status,
            fresh_key: 0,
            comment_count: usize::try_from(self.answer_num).unwrap_or(usize::MAX),
            comments: Vec::new(),
        })
    }
}

impl RawAnswer {
    fn into_comment(self, post_id: u64, inherited_parent: Option<u64>) -> Result<Comment> {
        let id = self.id;
        let parent_id = if self.subject_answer_id > 0 {
            Some(self.subject_answer_id)
        } else {
            inherited_parent
        }
        .filter(|&parent| parent > 0)
        .map(|parent| parent.to_string());

        let mut content = self.content;
        trim_in_place(&mut content);
        let created_at = parse_timestamp(self.created_at.as_deref().unwrap_or(""), "comment", id)?;
        let author = normalize_author(self.user.as_ref().and_then(|u| u.username.as_deref()));
        let author_id = self
            .user_id
            .or_else(|| self.user.as_ref().and_then(|u| u.id))
            .filter(|&value| value > 0);
        let author_avatar = non_empty_trimmed(self.user.as_ref().and_then(|u| u.avatar.as_deref()));

        Ok(Comment {
            id: id.to_string(),
            post_id: post_id.to_string(),
            parent_id,
            reply_to: non_empty_trimmed(self.to_username.as_deref()),
            author,
            author_id,
            author_avatar,
            content,
            like_count: self.like_num,
            images: self.images.unwrap_or_default().into_vec(),
            created_at,
        })
    }
}

impl RawTag {
    fn into_topic(self) -> Option<Topic> {
        let mut name = self.name;
        trim_in_place(&mut name);
        (!name.is_empty()).then_some(Topic {
            id: self.id,
            name,
            order: 0,
            related_num: self.related_num.unwrap_or(0),
        })
    }
}

impl RawSchool {
    fn into_school(self) -> School {
        let mut name = self.name;
        trim_in_place(&mut name);
        School {
            id: self.id,
            name,
            logo: non_empty_trimmed(self.logo.as_deref()),
            verify_switch: self.verify_switch,
            paper_manual_url: non_empty_trimmed(self.paper_manual_url.as_deref()),
            course_manual_url: non_empty_trimmed(self.course_manual_url.as_deref()),
        }
    }
}

impl RawPlate {
    fn into_plate(self) -> Plate {
        let mut name = self.name;
        trim_in_place(&mut name);
        Plate {
            id: self.id,
            school_id: self.school_id,
            name,
            icon: non_empty_trimmed(self.icon.as_deref()),
            badge: non_empty_trimmed(self.badge.as_deref()),
            link: non_empty_trimmed(self.link.as_deref()),
            order_num: self.order_num,
        }
    }
}

impl RawHotWord {
    fn into_word(self) -> Option<HotWord> {
        let mut word = self.word;
        trim_in_place(&mut word);
        (!word.is_empty()).then_some(HotWord {
            word,
            hot: self.hot,
        })
    }
}

fn parse_timestamp(value: &str, kind: &'static str, id: u64) -> Result<DateTime<Utc>> {
    let trimmed = value.trim();
    DateTime::parse_from_rfc3339(trimmed)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|_| Error::InvalidTimestamp {
            kind,
            id,
            value: trimmed.to_owned(),
        })
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn hot_score_to_u64(value: f64) -> u64 {
    if value.is_finite() && value > 0.0 {
        value.round() as u64
    } else {
        0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::VecDeque;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    use super::*;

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
        std::thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let queue = VecDeque::from(responses);
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let recorded_clone = Arc::clone(&recorded);

        let handle = std::thread::spawn(move || {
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
                    if let Some((key, value)) = trimmed.split_once(':') {
                        headers.push((key.trim().to_ascii_lowercase(), value.trim().to_owned()));
                    }
                }
                recorded_clone
                    .lock()
                    .unwrap()
                    .push(RecordedRequest { target, headers });

                let reason = match resp.status {
                    200 => "OK",
                    401 => "Unauthorized",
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
            school_id: 1,
            pages: NonZeroUsize::new(2).unwrap(),
            page_size: NonZeroUsize::new(2).unwrap(),
            delay: Duration::ZERO,
            timeout: Duration::from_secs(5),
            endpoints: Endpoints {
                api_base: base.to_owned(),
            },
            ..SyncConfig::default()
        }
    }

    fn envelope<T: DeserializeOwned>(json: &str) -> T {
        let envelope: ApiEnvelope<T> = serde_json::from_str(json).unwrap();
        assert_eq!(envelope.code, 200);
        envelope.data.unwrap()
    }

    fn post_json(id: u64, top: bool, answer_num: u64) -> String {
        format!(
            r#"{{"id":{id},"user_id":1001,"school_id":1,"content":"post {id}","created_at":"2026-01-01T12:00:00+08:00","answer_num":{answer_num},"top":{top}}}"#
        )
    }

    #[test]
    fn parses_timeline_fixture() {
        let data: QuestionListData = envelope(include_str!("../docs/fixtures/timeline.json"));
        assert_eq!(data.list.len(), 2);
        assert!(data.top_list.is_empty());

        let post = data.list.into_iter().next().unwrap().into_post(1).unwrap();
        assert_eq!(post.id, "900001");
        assert_eq!(post.school_id, 1);
        assert_eq!(post.author, "校园用户A");
        assert_eq!(post.author_id, Some(1001));
        assert_eq!(post.topic_id, Some(920_001));
        assert_eq!(post.tags, vec!["示例话题"]);
        assert_eq!(post.images, [] as [String; 0]);
        assert_eq!(post.comment_count, 2);
        assert_eq!(post.like_count, 1);
        assert_eq!(post.hot, 1);
        assert!(!post.is_pinned);
        assert_eq!(post.created_at.to_rfc3339(), "2026-01-01T04:00:00+00:00");
    }

    #[test]
    fn parses_detail_fixture_and_splits_images() {
        let raw: RawPost = envelope(include_str!("../docs/fixtures/post-detail.json"));
        let post = raw.into_post(7).unwrap();
        assert_eq!(post.school_id, 1);
        assert_eq!(
            post.images,
            vec!["https://img.example.com/image/sample-1.jpg"]
        );
        assert!(post.title.is_none());
        assert_eq!(post.cover_size.as_deref(), Some("1080x1440"));
    }

    #[test]
    fn parses_answers_and_children_fixtures() {
        let data: AnswerListData = envelope(include_str!("../docs/fixtures/answers.json"));
        assert_eq!(data.total, 1);
        let mut root = data.list.into_iter().next().unwrap();
        let root_id = root.id;
        let children = root.children.take().unwrap();
        let root_comment = root.into_comment(900_001, None).unwrap();
        assert_eq!(root_comment.id, "910001");
        assert_eq!(root_comment.post_id, "900001");
        assert!(root_comment.parent_id.is_none());
        assert_eq!(root_comment.author, "校园用户C");
        assert_eq!(root_comment.like_count, 3);

        let child = children.into_iter().next().unwrap();
        let child_comment = child.into_comment(900_001, Some(root_id)).unwrap();
        assert_eq!(child_comment.id, "910002");
        assert_eq!(child_comment.parent_id.as_deref(), Some("910001"));
        assert_eq!(child_comment.author, "校园用户D");
    }

    #[test]
    fn parses_tags_schools_plates_and_hot_fixtures() {
        let tags: TagListData = envelope(include_str!("../docs/fixtures/tags.json"));
        let topics: Vec<Topic> = tags
            .list
            .into_iter()
            .filter_map(RawTag::into_topic)
            .collect();
        assert_eq!(topics.len(), 2);
        assert_eq!(topics[0].name, "示例话题");
        assert_eq!(topics[0].related_num, 1);

        let schools: SchoolListData = envelope(include_str!("../docs/fixtures/schools.json"));
        assert_eq!(schools.total, 1);
        assert_eq!(
            schools.list.into_iter().next().unwrap().into_school().name,
            "示例大学"
        );

        let plates: PlateListData = envelope(include_str!("../docs/fixtures/plates.json"));
        let plates: Vec<Plate> = plates.list.into_iter().map(RawPlate::into_plate).collect();
        assert_eq!(plates.len(), 2);
        assert_eq!(plates[0].badge.as_deref(), Some("新"));

        let hot: SearchHotData = envelope(include_str!("../docs/fixtures/search-hot.json"));
        assert_eq!(hot.hot.list.len(), 3);
        assert_eq!(hot.school.unwrap().into_school().name, "示例大学");

        let hot_posts: QuestionListData = envelope(include_str!("../docs/fixtures/hot-list.json"));
        let post = hot_posts
            .list
            .into_iter()
            .next()
            .unwrap()
            .into_post(1)
            .unwrap();
        assert_eq!(post.tags, [] as [String; 0]);
        assert_eq!(post.review_status, 3);
        assert_eq!(post.hot, 516);
    }

    #[test]
    fn timeline_honors_top_list_since_id_and_anonymous_access() {
        let page1 = format!(
            r#"{{"code":200,"msg":"ok","data":{{"top_list":[{}],"list":[{},{}]}}}}"#,
            post_json(100, false, 0),
            post_json(501, false, 0),
            post_json(500, false, 0),
        );
        let page2 = format!(
            r#"{{"code":200,"msg":"ok","data":{{"list":[{}]}}}}"#,
            post_json(499, false, 0),
        );

        let (base, reqs, handle) =
            spawn_mock_server(vec![MockResponse::ok(page1), MockResponse::ok(page2)]);

        let client = XymClient::new(test_config(&base)).unwrap();
        let page = client.fetch_timeline(Some(1), Some(499)).unwrap();
        handle.join().unwrap();

        let ids: Vec<&str> = page.posts.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["100", "501", "500"]);
        assert!(page.posts[0].is_pinned);
        assert!(page.next_page.is_none());

        let recorded = reqs.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert!(recorded[0].target.contains("with_top=1"));
        assert!(!recorded[1].target.contains("with_top"));
        assert!(recorded.iter().all(|req| {
            !req.headers
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case("sid"))
        }));
    }

    #[test]
    fn comments_include_child_pages_and_parent_links() {
        let roots = r#"{"code":200,"msg":"ok","data":{"list":[{
            "id":10,
            "content":"root",
            "created_at":"2026-01-01T12:00:00+08:00",
            "children":[{"id":11,"subject_answer_id":10,"content":"child one","created_at":"2026-01-01T12:01:00+08:00"}],
            "total":2
        }],"total":1}}"#;
        let children = r#"{"code":200,"msg":"ok","data":{"list":[
            {"id":12,"subject_answer_id":10,"content":"child two","created_at":"2026-01-01T12:02:00+08:00"}
        ],"total":2}}"#;

        let (base, reqs, handle) =
            spawn_mock_server(vec![MockResponse::ok(roots), MockResponse::ok(children)]);

        let client = XymClient::new(test_config(&base)).unwrap();
        let comments = client.fetch_post_comments(9001).unwrap();
        handle.join().unwrap();

        let ids: Vec<&str> = comments.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["10", "11", "12"]);
        assert!(comments[0].parent_id.is_none());
        assert_eq!(comments[1].parent_id.as_deref(), Some("10"));
        assert_eq!(comments[2].parent_id.as_deref(), Some("10"));

        let recorded = reqs.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert!(recorded[0].target.contains("/answer?"));
        assert!(recorded[0].target.contains("subject_id=9001"));
        assert!(recorded[1].target.contains("/answer/children?"));
        assert!(recorded[1].target.contains("subject_answer_id=10"));
    }

    #[test]
    fn retries_transient_500_and_429() {
        let (base, reqs, handle) = spawn_mock_server(vec![
            MockResponse::status(500, "boom"),
            MockResponse::status(429, "slow down"),
            MockResponse::ok(
                r#"{"code":200,"msg":"ok","data":{"list":[{"id":1,"name":"示例话题","related_num":1}]}}"#,
            ),
        ]);

        let mut config = test_config(&base);
        config.max_retries = 2;
        let client = XymClient::new(config).unwrap();
        let topics = client.fetch_topics().unwrap();
        handle.join().unwrap();

        assert_eq!(topics.len(), 1);
        assert_eq!(topics[0].name, "示例话题");
        assert_eq!(reqs.lock().unwrap().len(), 3);
    }

    #[test]
    fn api_401_is_not_retried() {
        let (base, reqs, handle) = spawn_mock_server(vec![MockResponse::status(
            401,
            r#"{"code":401,"msg":"unauthorized","data":null}"#,
        )]);

        let client = XymClient::new(test_config(&base)).unwrap();
        let err = client.fetch_topics().unwrap_err();
        handle.join().unwrap();

        assert!(matches!(
            err,
            Error::Api {
                status: Some(401),
                code: 401,
                ..
            }
        ));
        assert!(!err.is_retryable());
        assert_eq!(reqs.lock().unwrap().len(), 1);
    }

    #[test]
    fn school_pages_stop_at_total() {
        let page1 = r#"{"code":200,"msg":"ok","data":{"list":[
            {"id":1,"name":"示例大学一"},
            {"id":2,"name":"示例大学二"}
        ],"total":3}}"#;
        let page2 = r#"{"code":200,"msg":"ok","data":{"list":[
            {"id":3,"name":"示例大学三"}
        ],"total":3}}"#;

        let (base, reqs, handle) =
            spawn_mock_server(vec![MockResponse::ok(page1), MockResponse::ok(page2)]);

        let client = XymClient::new(test_config(&base)).unwrap();
        let schools = client.fetch_schools().unwrap();
        handle.join().unwrap();

        assert_eq!(schools.len(), 3);
        assert_eq!(schools[2].name, "示例大学三");
        assert_eq!(reqs.lock().unwrap().len(), 2);
    }

    #[test]
    fn default_config_targets_ncut() {
        assert_eq!(SyncConfig::default().school_id, 3);
        assert_eq!(DEFAULT_SCHOOL_ID, 3);
    }

    #[test]
    fn timeline_omits_size_and_sends_configured_headers() {
        let body = format!(
            r#"{{"code":200,"msg":"ok","data":{{"list":[{}],"top_list":[]}}}}"#,
            post_json(900_001, false, 0)
        );
        let (base, recorded, handle) = spawn_mock_server(vec![MockResponse::ok(body)]);
        let referer = "https://servicewechat.com/wxf92dbebf6ee92e72/36/page-frame.html";
        let config = SyncConfig {
            school_id: 1,
            pages: NonZeroUsize::new(1).unwrap(),
            send_page_size: false,
            user_agent: Some("mini-program-ua".to_owned()),
            referer: Some(referer.to_owned()),
            extra_headers: vec![("X-Test".to_owned(), "yes".to_owned())],
            delay: Duration::ZERO,
            timeout: Duration::from_secs(5),
            endpoints: Endpoints { api_base: base },
            ..SyncConfig::default()
        };

        XymClient::new(config)
            .unwrap()
            .fetch_timeline(None, None)
            .unwrap();
        handle.join().unwrap();

        let recorded = recorded.lock().unwrap();
        let request = &recorded[0];
        assert!(request.target.starts_with("/question?"));
        assert!(!request.target.contains("size="), "{}", request.target);
        assert!(request.target.contains("page=1"), "{}", request.target);
        assert!(request.target.contains("school_id=1"), "{}", request.target);
        assert!(request.target.contains("with_top=1"), "{}", request.target);

        let header = |name: &str| {
            request
                .headers
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        assert_eq!(header("user-agent"), Some("mini-program-ua"));
        assert_eq!(header("referer"), Some(referer));
        assert_eq!(header("x-test"), Some("yes"));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod extra_tests {
    use super::*;

    #[test]
    fn post_detail_attaches_comments() {
        let base = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let responses = vec![
                r#"{"code":200,"msg":"ok","data":{"id":9001,"school_id":1,"content":"detail","created_at":"2026-01-01T12:00:00+08:00","answer_num":1}}"#.to_owned(),
                r#"{"code":200,"msg":"ok","data":{"list":[{"id":10,"content":"root","created_at":"2026-01-01T12:01:00+08:00"}],"total":1}}"#.to_owned(),
            ];
            std::thread::spawn(move || {
                use std::io::{BufRead, BufReader, Write};
                for body in responses {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).unwrap();
                        if header.trim().is_empty() {
                            break;
                        }
                    }
                    let wire = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    stream.write_all(wire.as_bytes()).unwrap();
                }
            });
            format!("http://{addr}")
        };

        let config = SyncConfig {
            endpoints: Endpoints { api_base: base },
            delay: Duration::ZERO,
            timeout: Duration::from_secs(5),
            ..SyncConfig::default()
        };
        let client = XymClient::new(config).unwrap();
        let post = client.fetch_post_detail(9001).unwrap();
        assert_eq!(post.id, "9001");
        assert_eq!(post.comments.len(), 1);
        assert_eq!(post.comment_count, 1);
        assert_eq!(post.comments[0].parent_id, None);
    }
}
