use super::{XrpcError, XrpcResult};
use chrono::DateTime;
use serde::Deserialize;

pub(super) const MAX_LIMIT: usize = 100;

/// All keys sort descending. The timestamp and AT-URI cannot contain a literal '|'.
pub(super) fn time_key(created_at: &str, uri: &str) -> String {
    format!("{created_at}|{uri}")
}

pub(super) fn parse_time_key(raw: &str) -> Option<(&str, &str)> {
    let (ts, uri) = raw.split_once('|')?;
    (DateTime::parse_from_rfc3339(ts).is_ok() && uri.starts_with("at://") && !uri.contains('|'))
        .then_some((ts, uri))
}

/// Fetch one extra row so a full final page has no cursor. Resume after the last emitted row.
pub(super) fn next_cursor<T>(
    rows: &mut Vec<T>,
    limit: usize,
    encode: impl FnOnce(&T) -> String,
) -> Option<String> {
    if rows.len() <= limit {
        return None;
    }
    rows.truncate(limit);
    rows.last().map(encode)
}

#[derive(Deserialize)]
pub(super) struct Page {
    pub(super) limit: Option<usize>,
    pub(super) cursor: Option<String>,
}

impl Page {
    pub(super) fn checked_limit(limit: Option<usize>) -> XrpcResult<usize> {
        let limit = limit.unwrap_or(50);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(XrpcError::bad_request("Limit must be between 1 and 100"));
        }
        Ok(limit)
    }
}
