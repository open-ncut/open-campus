use super::{XrpcError, XrpcResult};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) const MAX_LIMIT: usize = 100;

/// SQLite only accepts signed 64-bit integers. Page limits are validated to a
/// small range; clamp defensively so an unexpected caller cannot wrap.
pub(super) fn sql_limit(limit: usize) -> i64 {
    i64::try_from(limit).unwrap_or(i64::MAX)
}

/// Convert a non-negative SQLite COUNT/size column into `usize`.
pub(super) fn sql_usize(value: i64, column: usize) -> rusqlite::Result<usize> {
    usize::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, value))
}

// SQLite rounds fractional seconds to milliseconds. Read the whole second
// with its UTC offset and compare the original fraction separately.
pub(super) const DATE_COLUMNS: &str = ",
    unixepoch(upper(substr(p.created_at, 1, 19)) || CASE WHEN upper(substr(p.created_at, -1)) = 'Z'
        THEN 'Z' ELSE substr(p.created_at, -6) END) AS utc_second,
    CAST(CASE WHEN substr(p.created_at, 20, 1) = '.' THEN
        substr(p.created_at, 20, length(p.created_at) - 19 -
            CASE upper(substr(p.created_at, -1)) WHEN 'Z' THEN 1 ELSE 6 END)
        ELSE '0' END AS REAL) AS fraction";

pub(super) fn timestamp_parts<Tz: chrono::TimeZone>(time: DateTime<Tz>) -> (i64, f64) {
    (
        time.timestamp(),
        f64::from(time.timestamp_subsec_nanos()) / 1e9,
    )
}

/// The timestamp and AT-URI cannot contain a literal '|'.
pub(super) fn time_key(created_at: &str, uri: &str) -> String {
    format!("{created_at}|{uri}")
}

pub(super) fn parse_time_key(raw: &str) -> Option<(&str, &str)> {
    let (ts, uri) = raw.split_once('|')?;
    (DateTime::parse_from_rfc3339(ts).is_ok() && uri.starts_with("at://") && !uri.contains('|'))
        .then_some((ts, uri))
}

/// Fetch one extra row so a full final page has no cursor. Resume after the last emitted row.
pub(super) fn next_cursor<T, Cursor>(
    rows: &mut Vec<T>,
    limit: usize,
    encode: impl FnOnce(&T) -> Cursor,
) -> Option<Cursor> {
    if rows.len() <= limit {
        return None;
    }
    rows.truncate(limit);
    rows.last().map(encode)
}

pub(super) fn page_result<T: Serialize>(key: &str, items: Vec<T>, cursor: Option<String>) -> Value {
    let mut response = json!({ key: items });
    if let Some(cursor) = cursor {
        response["cursor"] = json!(cursor);
    }
    response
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
