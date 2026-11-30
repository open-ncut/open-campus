use crate::xrpc::pagination::{MAX_LIMIT, parse_time_key, time_key};
use crate::xrpc::{XrpcError, XrpcResult};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use url::{Host, Url};

fn bad_query(message: impl Into<String>) -> XrpcError {
    XrpcError::bad_request_with_code("BadQueryString", message)
}

#[derive(Default, Clone, Copy)]
pub(super) enum SearchSort {
    #[default]
    Latest,
    Top,
}

#[derive(Clone, Copy)]
pub(super) enum SearchVersion {
    V1,
    V2,
}

pub(super) struct Cursor {
    pub score: Option<i64>,
    pub created_at: String,
    pub uri: String,
}

impl SearchSort {
    fn parse_cursor(self, raw: &str) -> XrpcResult<Cursor> {
        let invalid = || bad_query("Invalid cursor for search sort");
        let (score, key) = match self {
            Self::Latest => (None, raw),
            Self::Top => {
                let (score, key) = raw.split_once('|').ok_or_else(invalid)?;
                (Some(score.parse().map_err(|_| invalid())?), key)
            }
        };
        let (ts, uri) = parse_time_key(key).ok_or_else(invalid)?;
        Ok(Cursor {
            score,
            created_at: ts.to_owned(),
            uri: uri.to_owned(),
        })
    }

    pub fn encode_cursor(self, score: i64, ts: &str, uri: &str) -> String {
        let key = time_key(ts, uri);
        match self {
            Self::Latest => key,
            Self::Top => format!("{score}|{key}"),
        }
    }
}

#[derive(Default)]
pub(super) struct SearchQuery {
    pub terms: Vec<String>,
    pub excluded_terms: Vec<String>,
    pub sort: SearchSort,
    pub limit: usize,
    pub cursor: Option<Cursor>,
    pub authors: Vec<String>,
    pub exclude_authors: Vec<String>,
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    pub tags: TagFilter,
    pub facets: FacetFilters,
    pub from_me: bool,
    pub following: bool,
    pub has_media: bool,
    pub has_video: bool,
    pub replies: Option<bool>,
    pub reply_parent_uri: Option<String>,
    pub thread_root_uri: Option<String>,
}

#[derive(Default)]
pub(super) struct TagFilter {
    pub all: Vec<String>,
    pub any: Vec<String>,
    pub exclude: Vec<String>,
}

#[derive(Default)]
pub(super) struct FacetFilters {
    pub mentions: ValuesFilter,
    pub urls: ValuesFilter,
    pub domains: ValuesFilter,
    pub languages: ValuesFilter,
    pub embeds: ValuesFilter,
}

impl FacetFilters {
    pub fn is_empty(&self) -> bool {
        self.mentions.is_empty()
            && self.urls.is_empty()
            && self.domains.is_empty()
            && self.languages.is_empty()
            && self.embeds.is_empty()
    }
}

#[derive(Default)]
pub(super) struct ValuesFilter {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

impl ValuesFilter {
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }

    pub fn matches(&self, matches: impl Fn(&str) -> bool) -> bool {
        (self.include.is_empty() || self.include.iter().any(|value| matches(value)))
            && !self.exclude.iter().any(|value| matches(value))
    }
}

impl TagFilter {
    pub fn is_empty(&self) -> bool {
        self.all.is_empty() && self.any.is_empty() && self.exclude.is_empty()
    }
}

impl SearchQuery {
    pub fn parse(raw: &str, version: SearchVersion) -> XrpcResult<Self> {
        let v2 = matches!(version, SearchVersion::V2);
        let mut q = None;
        let mut cursor = None;
        let mut replies_only = false;
        let mut exclude_replies = false;
        let mut query = Self {
            sort: if v2 {
                SearchSort::Top
            } else {
                SearchSort::Latest
            },
            limit: 25,
            ..Self::default()
        };
        for field in raw.split('&').filter(|field| !field.is_empty()) {
            let (name, value) = field.split_once('=').unwrap_or((field, ""));
            let value = decode(value)?;
            match decode(name)?.as_str() {
                "q" if !v2 => q = Some(value),
                "query" if v2 => q = Some(value),
                "sort" => {
                    query.sort = match (version, value.as_str()) {
                        (SearchVersion::V1, "latest") | (SearchVersion::V2, "recent") => {
                            SearchSort::Latest
                        }
                        (_, "top") => SearchSort::Top,
                        (SearchVersion::V1, _) => {
                            return Err(bad_query("sort must be latest or top"));
                        }
                        (SearchVersion::V2, _) => {
                            return Err(bad_query("sort must be recent or top"));
                        }
                    }
                }
                "limit" => {
                    query.limit = value
                        .parse::<usize>()
                        .map_err(|_| bad_query("Invalid limit"))?
                        .clamp(1, MAX_LIMIT)
                }
                "cursor" => cursor = Some(value),
                "author" if !v2 => query.authors = vec![value],
                "authors" if v2 => query.authors.push(value),
                "excludeAuthors" if v2 => query.exclude_authors.push(value),
                "since" => query.since = Some(date_bound(&value)?),
                "until" => query.until = Some(date_bound(&value)?),
                "tag" if !v2 => query.tags.all.push(tag(&value)?),
                "hashtags" if v2 => query.tags.any.push(tag(&value)?),
                "excludeHashtags" if v2 => query.tags.exclude.push(tag(&value)?),
                "following" if v2 => query.following = flag(&value)?,
                "hasMedia" if v2 => query.has_media = flag(&value)?,
                "hasVideo" if v2 => query.has_video = flag(&value)?,
                "repliesOnly" if v2 => replies_only = flag(&value)?,
                "excludeReplies" if v2 => exclude_replies = flag(&value)?,
                "replyParentUri" if v2 => query.reply_parent_uri = Some(value),
                "threadRootUri" if v2 => query.thread_root_uri = Some(value),
                "mentions" => query.facets.mentions.include.push(value),
                "excludeMentions" if v2 => query.facets.mentions.exclude.push(value),
                "url" if !v2 => query.facets.urls.include.push(search_url(&value)?),
                "urls" if v2 => query.facets.urls.include.push(search_url(&value)?),
                "excludeUrls" if v2 => query.facets.urls.exclude.push(search_url(&value)?),
                "domain" if !v2 => query.facets.domains.include.push(search_domain(&value)?),
                "domains" if v2 => query.facets.domains.include.push(search_domain(&value)?),
                "excludeDomains" if v2 => {
                    query.facets.domains.exclude.push(search_domain(&value)?);
                }
                "lang" if !v2 => query
                    .facets
                    .languages
                    .include
                    .push(value.to_ascii_lowercase()),
                "languages" if v2 => query
                    .facets
                    .languages
                    .include
                    .push(value.to_ascii_lowercase()),
                "excludeLanguages" if v2 => {
                    query
                        .facets
                        .languages
                        .exclude
                        .push(value.to_ascii_lowercase());
                }
                "embeddedAtUris" if v2 => query.facets.embeds.include.push(value),
                "excludeEmbeddedAtUris" if v2 => query.facets.embeds.exclude.push(value),
                _ => {}
            }
        }
        if !v2 && q.is_none() {
            return Err(bad_query("Missing q parameter"));
        }
        if replies_only && exclude_replies {
            return Err(bad_query(
                "repliesOnly and excludeReplies are mutually exclusive",
            ));
        }
        query.replies = (replies_only || exclude_replies).then_some(replies_only);
        query.terms = terms(q.as_deref().unwrap_or_default(), v2, &mut query);
        query.cursor = cursor
            .map(|raw| query.sort.parse_cursor(&raw))
            .transpose()?;
        Ok(query)
    }

    pub fn has_filters(&self) -> bool {
        !self.authors.is_empty()
            || !self.excluded_terms.is_empty()
            || !self.exclude_authors.is_empty()
            || self.since.is_some()
            || self.until.is_some()
            || !self.tags.is_empty()
            || !self.facets.is_empty()
            || self.from_me
            || self.following
            || self.has_media
            || self.has_video
            || self.replies.is_some()
            || self.reply_parent_uri.is_some()
            || self.thread_root_uri.is_some()
    }
}

fn search_url(value: &str) -> XrpcResult<String> {
    Url::parse(value)
        .map(Into::into)
        .map_err(|_| bad_query("Expected an absolute URL"))
}

fn search_domain(value: &str) -> XrpcResult<String> {
    Host::parse(value.trim_end_matches('.'))
        .map(|host| host.to_string().to_ascii_lowercase())
        .map_err(|_| bad_query("Expected a domain name"))
}

fn tag(value: &str) -> XrpcResult<String> {
    let tag = value
        .trim()
        .trim_start_matches(['#', '＃'])
        .trim_start()
        .to_lowercase();
    if tag.is_empty() {
        return Err(bad_query("Empty search tag"));
    }
    Ok(tag)
}

fn flag(value: &str) -> XrpcResult<bool> {
    value
        .parse()
        .map_err(|_| bad_query("Expected true or false"))
}

fn decode(raw: &str) -> XrpcResult<String> {
    let form = raw.replace('+', " ");
    let decoded =
        urlencoding::decode(&form).map_err(|_| bad_query("Invalid UTF-8 in query string"))?;
    if decoded.contains('\0') {
        return Err(bad_query("Unexpected NUL in query string"));
    }
    Ok(decoded.into_owned())
}

fn date_bound(value: &str) -> XrpcResult<DateTime<Utc>> {
    if value.len() == 10
        && let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d")
    {
        return Ok(date.and_time(NaiveTime::MIN).and_utc());
    }
    DateTime::parse_from_rfc3339(value)
        .map(|dt| dt.to_utc())
        .map_err(|_| bad_query("Expected a YYYY-MM-DD date or RFC3339 timestamp"))
}

fn terms(mut rest: &str, v2: bool, query: &mut SearchQuery) -> Vec<String> {
    let mut terms = Vec::new();
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        if let Some((phrase, tail)) = rest.strip_prefix('"').and_then(quoted_phrase) {
            if !phrase.is_empty() {
                terms.push(phrase);
            }
            rest = tail;
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let word = &rest[..end];
            match word {
                "from:me" if v2 => query.from_me = true,
                "mentions:me" | "to:me" if v2 => query.facets.mentions.include.push("me".into()),
                _ => {
                    let excluded = word.strip_prefix('-').filter(|term| {
                        v2 && !term.is_empty() && !term.starts_with('-') && !term.contains('"')
                    });
                    if let Some(excluded) = excluded {
                        query.excluded_terms.push(excluded.to_owned());
                    } else {
                        terms.push(word.to_owned());
                    }
                }
            }
            rest = &rest[end..];
        }
    }
    terms
}

/// Doubled quotes denote a literal quote inside a phrase. An unmatched opening
/// quote falls back to a literal character in an unquoted term.
fn quoted_phrase(mut rest: &str) -> Option<(String, &str)> {
    let mut phrase = String::new();
    loop {
        let (part, tail) = rest.split_once('"')?;
        phrase.push_str(part);
        if let Some(after_quote) = tail.strip_prefix('"') {
            phrase.push('"');
            rest = after_quote;
        } else {
            return Some((phrase, tail));
        }
    }
}
