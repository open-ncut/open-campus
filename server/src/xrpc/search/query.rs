use crate::xrpc::pagination::{MAX_LIMIT, parse_time_key, time_key};
use crate::xrpc::{XrpcError, XrpcResult};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};

fn bad_query(message: impl Into<String>) -> XrpcError {
    XrpcError::bad_request_with_code("BadQueryString", message)
}

#[derive(Default, Clone, Copy)]
pub(super) enum SearchSort {
    #[default]
    Latest,
    Top,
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

pub(super) struct SearchQuery {
    pub terms: Vec<String>,
    pub sort: SearchSort,
    pub limit: usize,
    pub cursor: Option<Cursor>,
    pub author: Option<String>,
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    pub tags: Vec<String>,
}

impl SearchQuery {
    pub fn parse(raw: &str) -> XrpcResult<Self> {
        let mut q = None;
        let mut sort = SearchSort::Latest;
        let mut limit = 25;
        let mut cursor = None;
        let mut author = None;
        let mut since = None;
        let mut until = None;
        let mut tags = Vec::new();
        for field in raw.split('&').filter(|field| !field.is_empty()) {
            let (name, value) = field.split_once('=').unwrap_or((field, ""));
            let value = decode(value)?;
            match decode(name)?.as_str() {
                "q" => q = Some(value),
                "sort" => {
                    sort = match value.as_str() {
                        "latest" => SearchSort::Latest,
                        "top" => SearchSort::Top,
                        _ => return Err(bad_query("sort must be latest or top")),
                    }
                }
                "limit" => {
                    limit = value
                        .parse::<usize>()
                        .map_err(|_| bad_query("Invalid limit"))?
                        .clamp(1, MAX_LIMIT)
                }
                "cursor" => cursor = Some(value),
                "author" => author = Some(value),
                "since" => since = Some(date_bound(&value)?),
                "until" => until = Some(date_bound(&value)?),
                "tag" => {
                    let tag = value.trim().trim_start_matches('#').to_lowercase();
                    if tag.is_empty() {
                        return Err(bad_query("Empty search tag"));
                    }
                    tags.push(tag);
                }
                _ => {}
            }
        }
        let q = q.ok_or_else(|| bad_query("Missing q parameter"))?;
        Ok(Self {
            terms: terms(&q),
            sort,
            limit,
            cursor: cursor.map(|raw| sort.parse_cursor(&raw)).transpose()?,
            author,
            since,
            until,
            tags,
        })
    }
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

fn terms(mut rest: &str) -> Vec<String> {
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
            terms.push(rest[..end].to_owned());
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
