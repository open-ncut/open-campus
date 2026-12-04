use super::{XrpcError, XrpcResult, moderation, post_features};
use crate::{
    auth::require_viewer_did,
    config::Config,
    state::AppState,
    views::{PostRow, get_post_by_uri, try_resolve_at_uri, visibility::blocked_post},
};
use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    routing::post,
};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use unicode_segmentation::UnicodeSegmentation;

/// Custom embed type stored in `app.bsky.feed.post.embed`.
pub(crate) const EMBED_TYPE: &str = "social.opencampus.embed.poll";
/// Custom view type returned from `PostView.embed`.
pub(crate) const VIEW_TYPE: &str = "social.opencampus.embed.poll#view";

const MIN_OPTIONS: usize = 2;
const MAX_OPTIONS: usize = 4;
const MAX_OPTION_GRAPHEMES: usize = 25;
const MIN_DURATION_HOURS: i64 = 1;
const MAX_DURATION_HOURS: i64 = 7 * 24;
const MAX_ACTIVE_POLLS: i64 = 3;
const MAX_POLLS_PER_DAY: i64 = 5;
const ALLOWED_IMAGE_MIMES: &[&str] = &["image/jpeg", "image/png", "image/webp"];
const MAX_IMAGE_BYTES: i64 = 2_000_000;
const MAX_IMAGE_DIMENSION: u32 = 10_000;

/// How a post is being written. Poll validation differs between a normal
/// author write, a post update and a repository import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteMode {
    Create,
    Update,
    Import,
}

#[derive(Debug, Clone)]
pub(crate) struct PollMeta {
    pub closes_at: String,
}

struct PollOptionRecord {
    text: String,
    image: Option<PollImageRef>,
}

struct PollImageRef {
    cid: String,
    width: Option<u32>,
    height: Option<u32>,
}

struct BlobMeta {
    mime_type: String,
    size: i64,
}

struct PollRow {
    closes_at: String,
    ended_at: Option<String>,
}

/// Validate an embedded poll definition. Returns `None` when the record has no
/// direct poll embed.
pub(crate) fn validate_record(
    conn: &Connection,
    record: &Value,
    created_at: &str,
    mode: WriteMode,
) -> XrpcResult<Option<PollMeta>> {
    let Some(embed) = record.get("embed") else {
        return Ok(None);
    };

    if embed.get("$type").and_then(Value::as_str) != Some(EMBED_TYPE) {
        if contains_poll(embed) {
            return Err(invalid("A poll must be the top-level embed"));
        }
        return Ok(None);
    }

    if mode == WriteMode::Update {
        return Err(immutable());
    }

    let text = record
        .get("text")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err(invalid("A poll post needs a question in its text"));
    }

    let _options = parse_options(conn, embed, mode)?;
    let closes_at = parse_closes_at(embed, created_at, mode)?;
    Ok(Some(PollMeta { closes_at }))
}

fn parse_options(
    conn: &Connection,
    embed: &Value,
    mode: WriteMode,
) -> XrpcResult<Vec<PollOptionRecord>> {
    let items = embed
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("Poll options are required"))?;
    if !(MIN_OPTIONS..=MAX_OPTIONS).contains(&items.len()) {
        return Err(invalid(format!(
            "A poll must have between {MIN_OPTIONS} and {MAX_OPTIONS} options"
        )));
    }

    let mut seen = HashSet::new();
    let mut options = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let text = item
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("Each poll option needs text"))?
            .trim();
        if text.is_empty() || text.contains(['\n', '\r']) {
            return Err(invalid("Poll option text must be a non-empty single line"));
        }
        if text.len() > 400 {
            return Err(invalid("Poll option text is too long"));
        }
        if text.graphemes(true).count() > MAX_OPTION_GRAPHEMES {
            return Err(invalid(format!(
                "Poll options must be at most {MAX_OPTION_GRAPHEMES} characters"
            )));
        }
        if !seen.insert(text.to_lowercase()) {
            return Err(invalid("Poll options must be unique"));
        }
        let image = match item.get("image") {
            None | Some(Value::Null) => None,
            Some(raw_image) => match validate_option_image(conn, raw_image, index + 1) {
                Ok(image) => Some(image),
                Err(error) if mode == WriteMode::Import && error.error == "PollInvalid" => {
                    tracing::warn!(
                        option = index + 1,
                        reason = %error.message,
                        "dropping invalid imported poll option image"
                    );
                    None
                }
                Err(error) => return Err(error),
            },
        };
        options.push(PollOptionRecord {
            text: text.to_owned(),
            image,
        });
    }
    Ok(options)
}

fn validate_option_image(
    conn: &Connection,
    raw_image: &Value,
    option_number: usize,
) -> XrpcResult<PollImageRef> {
    let image = parse_option_image_ref(raw_image, option_number)?;
    let blob = load_blob(conn, &image.cid)?.ok_or_else(|| {
        invalid(format!(
            "Poll option {option_number} image blob does not exist"
        ))
    })?;
    if !is_allowed_image_mime(&blob.mime_type) {
        return Err(invalid(format!(
            "Poll option {option_number} image must be JPEG, PNG, or WebP"
        )));
    }
    if !is_allowed_image_size(blob.size) {
        return Err(invalid(format!(
            "Poll option {option_number} image size must be between 1 byte and 2 MB"
        )));
    }
    Ok(image)
}

fn parse_option_image_ref(raw_image: &Value, option_number: usize) -> XrpcResult<PollImageRef> {
    if !raw_image.is_object() {
        return Err(invalid(format!(
            "Poll option {option_number} image must be an object"
        )));
    }
    let cid = raw_image
        .pointer("/image/ref/$link")
        .and_then(Value::as_str)
        .filter(|cid| crate::cid::is_valid_cid_v1_raw(cid))
        .ok_or_else(|| {
            invalid(format!(
                "Poll option {option_number} image has an invalid blob reference"
            ))
        })?;
    let (width, height) = parse_aspect_ratio(raw_image.get("aspectRatio"), option_number)?;
    Ok(PollImageRef {
        cid: cid.to_owned(),
        width,
        height,
    })
}

fn parse_aspect_ratio(
    value: Option<&Value>,
    option_number: usize,
) -> XrpcResult<(Option<u32>, Option<u32>)> {
    let Some(aspect_ratio) = value.filter(|v| !v.is_null()) else {
        return Ok((None, None));
    };
    let Some(map) = aspect_ratio.as_object() else {
        return Err(invalid(format!(
            "Poll option {option_number} image aspectRatio must be an object"
        )));
    };
    let (Some(width), Some(height)) = (
        parse_dimension(map.get("width")),
        parse_dimension(map.get("height")),
    ) else {
        return Err(invalid(format!(
            "Poll option {option_number} image aspectRatio width and height must be integers between 1 and {MAX_IMAGE_DIMENSION}"
        )));
    };
    Ok((Some(width), Some(height)))
}

fn parse_dimension(value: Option<&Value>) -> Option<u32> {
    let raw = value?.as_u64()?;
    let dim = u32::try_from(raw).ok()?;
    (1..=MAX_IMAGE_DIMENSION).contains(&dim).then_some(dim)
}

fn load_blob(conn: &Connection, cid: &str) -> rusqlite::Result<Option<BlobMeta>> {
    conn.query_row(
        "SELECT mime_type, size FROM blobs WHERE cid = ?1",
        [cid],
        |row| {
            Ok(BlobMeta {
                mime_type: row.get(0)?,
                size: row.get(1)?,
            })
        },
    )
    .optional()
}

fn is_allowed_image_mime(mime: &str) -> bool {
    let normalized = mime.trim().to_ascii_lowercase();
    ALLOWED_IMAGE_MIMES.contains(&normalized.as_str())
}

fn is_allowed_image_size(size: i64) -> bool {
    (1..=MAX_IMAGE_BYTES).contains(&size)
}

fn parse_closes_at(embed: &Value, created_at: &str, mode: WriteMode) -> XrpcResult<String> {
    let raw = embed
        .get("closesAt")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid("closesAt is required"))?;
    let closes_at = DateTime::parse_from_rfc3339(raw)
        .map_err(|_| invalid("Invalid closesAt timestamp"))?
        .with_timezone(&Utc);
    let created_at = DateTime::parse_from_rfc3339(created_at)
        .map_err(|_| invalid("Invalid createdAt timestamp"))?
        .with_timezone(&Utc);

    // The client picks a duration before the record is signed; the server's
    // `createdAt` can be a few seconds later. Allow a small tolerance so a
    // 1-hour poll does not fail on request latency or clock skew.
    let min = created_at + Duration::hours(MIN_DURATION_HOURS) - Duration::minutes(5);
    let max = created_at + Duration::hours(MAX_DURATION_HOURS) + Duration::minutes(5);
    if closes_at < min || closes_at > max {
        return Err(invalid(format!(
            "A poll must close between {MIN_DURATION_HOURS} hour and {MAX_DURATION_HOURS} hours after it is created"
        )));
    }
    if mode != WriteMode::Import && closes_at <= Utc::now() {
        return Err(invalid("A poll must close in the future"));
    }

    Ok(closes_at.to_rfc3339())
}

fn contains_poll(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            map.get("$type").and_then(Value::as_str) == Some(EMBED_TYPE)
                || map.values().any(contains_poll)
        }
        Value::Array(items) => items.iter().any(contains_poll),
        _ => false,
    }
}

pub(crate) fn has_poll(conn: &Connection, uri: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM polls WHERE uri = ?1)",
        [uri],
        |row| row.get(0),
    )
}

pub(crate) fn insert_poll(
    conn: &Connection,
    uri: &str,
    poll: &PollMeta,
    created_at: &str,
) -> XrpcResult<()> {
    conn.execute(
        "INSERT INTO polls(uri, closes_at, ended_at, created_at) VALUES (?1, ?2, NULL, ?3)
         ON CONFLICT(uri) DO UPDATE SET
             closes_at = excluded.closes_at,
             created_at = excluded.created_at",
        params![uri, poll.closes_at, created_at],
    )?;
    Ok(())
}

pub(crate) fn ensure_quota(conn: &Connection, author: &str) -> XrpcResult<()> {
    let now = Utc::now();
    let active: i64 = conn.query_row(
        "SELECT count(*) FROM polls p JOIN posts po ON po.uri = p.uri
         WHERE po.author_did = ?1 AND p.ended_at IS NULL AND p.closes_at > ?2",
        params![author, now.to_rfc3339()],
        |row| row.get(0),
    )?;
    if active >= MAX_ACTIVE_POLLS {
        return Err(limit_reached(format!(
            "You can have at most {MAX_ACTIVE_POLLS} active polls"
        )));
    }

    let day_start = now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .expect("midnight is valid")
        .and_utc();
    let today: i64 = conn.query_row(
        "SELECT count(*) FROM polls p JOIN posts po ON po.uri = p.uri
         WHERE po.author_did = ?1 AND p.created_at >= ?2",
        params![author, day_start.to_rfc3339()],
        |row| row.get(0),
    )?;
    if today >= MAX_POLLS_PER_DAY {
        return Err(limit_reached(format!(
            "You can create at most {MAX_POLLS_PER_DAY} polls per day"
        )));
    }
    Ok(())
}

pub(crate) fn immutable() -> XrpcError {
    XrpcError::bad_request_with_code(
        "PollImmutable",
        "A poll cannot be edited after it is created",
    )
}

pub(crate) fn view(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    viewer: Option<&str>,
    embed: &Value,
) -> rusqlite::Result<Option<Value>> {
    let Some(poll) = load_poll(conn, &post.uri)? else {
        return Ok(None);
    };
    let Some(options) = view_options(embed) else {
        return Ok(None);
    };

    let mut counts = vec![0_i64; options.len()];
    {
        let mut statement = conn.prepare_cached(
            "SELECT option_index, count(*) FROM poll_votes
             WHERE poll_uri = ?1 GROUP BY option_index",
        )?;
        let rows = statement.query_map([&post.uri], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (index, count) = row?;
            if let Some(slot) = usize::try_from(index).ok().and_then(|i| counts.get_mut(i)) {
                *slot = count;
            }
        }
    }

    let viewer_vote = match viewer {
        Some(viewer) => conn
            .query_row(
                "SELECT option_index FROM poll_votes WHERE poll_uri = ?1 AND voter_did = ?2",
                params![post.uri, viewer],
                |row| row.get::<_, i64>(0),
            )
            .optional()?,
        None => None,
    };

    let closed = is_closed(&poll);
    let show_results = closed || viewer_vote.is_some();
    let mut option_views = Vec::with_capacity(options.len());
    for (index, option) in options.iter().enumerate() {
        let mut item = json!({ "text": option.text });
        if show_results {
            item["votes"] = json!(counts[index]);
        }
        if let Some(image) = option_image_view(conn, cfg, option.image.as_ref())? {
            item["image"] = image;
        }
        option_views.push(item);
    }

    let mut payload = json!({
        "$type": VIEW_TYPE,
        "options": option_views,
        "closesAt": poll.closes_at,
        "isClosed": closed,
        "showResults": show_results,
    });
    if show_results {
        payload["totalVotes"] = json!(counts.iter().sum::<i64>());
    }
    if let Some(vote) = viewer_vote {
        payload["viewerVote"] = json!(vote);
    }
    if let Some(ended_at) = poll.ended_at {
        payload["endedAt"] = json!(ended_at);
    }
    Ok(Some(payload))
}

fn option_image_view(
    conn: &Connection,
    cfg: &Config,
    image: Option<&PollImageRef>,
) -> rusqlite::Result<Option<Value>> {
    let Some(image) = image else {
        return Ok(None);
    };
    let Some(blob) = load_blob(conn, &image.cid)? else {
        return Ok(None);
    };
    if !is_allowed_image_mime(&blob.mime_type) || !is_allowed_image_size(blob.size) {
        return Ok(None);
    }
    let Some(url) = cfg.local_asset_url(&image.cid) else {
        return Ok(None);
    };
    let mut payload = json!({
        "thumb": url,
        "fullsize": url,
    });
    if let (Some(width), Some(height)) = (image.width, image.height) {
        payload["aspectRatio"] = json!({
            "width": width,
            "height": height,
        });
    }
    Ok(Some(payload))
}

fn view_options(embed: &Value) -> Option<Vec<PollOptionRecord>> {
    let items = embed.get("options")?.as_array()?;
    if !(MIN_OPTIONS..=MAX_OPTIONS).contains(&items.len()) {
        return None;
    }
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let text = item.get("text")?.as_str()?.trim().to_owned();
            let image = item
                .get("image")
                .filter(|v| !v.is_null())
                .and_then(|raw| parse_option_image_ref(raw, index + 1).ok());
            Some(PollOptionRecord { text, image })
        })
        .collect()
}

fn load_poll(conn: &Connection, uri: &str) -> rusqlite::Result<Option<PollRow>> {
    conn.query_row(
        "SELECT closes_at, ended_at FROM polls WHERE uri = ?1",
        [uri],
        |row| {
            Ok(PollRow {
                closes_at: row.get(0)?,
                ended_at: row.get(1)?,
            })
        },
    )
    .optional()
}

fn is_closed(poll: &PollRow) -> bool {
    poll.ended_at.is_some()
        || DateTime::parse_from_rfc3339(&poll.closes_at)
            .map(|closes| Utc::now() >= closes.with_timezone(&Utc))
            .unwrap_or(true)
}

fn stored_embed(conn: &Connection, uri: &str) -> rusqlite::Result<Option<Value>> {
    Ok(post_features::stored_record(conn, uri)?.and_then(|record| record.get("embed").cloned()))
}

#[derive(Deserialize)]
pub(crate) struct VoteInput {
    post: String,
    option: i64,
}

#[derive(Deserialize)]
pub(crate) struct EndPollInput {
    post: String,
}

pub(crate) async fn vote_poll(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<VoteInput>, JsonRejection>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let Json(input) = input.map_err(|error| XrpcError::bad_request(error.body_text()))?;
    let cfg = state.config.clone();

    state
        .db
        .write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let uri = try_resolve_at_uri(&tx, &input.post)?;
            let post = get_post_by_uri(&tx, &uri)?.ok_or_else(not_found)?;
            if blocked_post(&tx, &cfg, Some(&viewer), &post)?.is_some() {
                return Err(not_found());
            }
            moderation::ensure_post_not_removed(&tx, &uri)?;

            let poll = load_poll(&tx, &uri)?.ok_or_else(not_found)?;
            if is_closed(&poll) {
                return Err(closed());
            }
            let embed = stored_embed(&tx, &uri)?.ok_or_else(not_found)?;
            let option_count = view_options(&embed)
                .map(|options| options.len())
                .ok_or_else(not_found)?;
            if input.option < 0
                || usize::try_from(input.option)
                    .ok()
                    .is_none_or(|i| i >= option_count)
            {
                return Err(option_invalid());
            }

            let inserted = tx.execute(
                "INSERT INTO poll_votes(poll_uri, voter_did, option_index, created_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(poll_uri, voter_did) DO NOTHING",
                params![uri, viewer, input.option, Utc::now().to_rfc3339()],
            )?;
            if inserted == 0 {
                let existing: Option<i64> = tx
                    .query_row(
                        "SELECT option_index FROM poll_votes
                         WHERE poll_uri = ?1 AND voter_did = ?2",
                        params![uri, viewer],
                        |row| row.get(0),
                    )
                    .optional()?;
                if existing != Some(input.option) {
                    return Err(already_voted());
                }
            }

            let view = view(&tx, &cfg, &post, Some(&viewer), &embed)?.ok_or_else(not_found)?;
            tx.commit()?;
            Ok(Json(json!({"poll": view})))
        })
        .await
}

pub(crate) async fn end_poll(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<EndPollInput>, JsonRejection>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let Json(input) = input.map_err(|error| XrpcError::bad_request(error.body_text()))?;
    let cfg = state.config.clone();

    state
        .db
        .write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let uri = try_resolve_at_uri(&tx, &input.post)?;
            let post = get_post_by_uri(&tx, &uri)?.ok_or_else(not_found)?;
            if post.author_did != viewer {
                return Err(not_author());
            }
            moderation::ensure_post_not_removed(&tx, &uri)?;

            let embed = stored_embed(&tx, &uri)?.ok_or_else(not_found)?;
            if load_poll(&tx, &uri)?.is_none() {
                return Err(not_found());
            }
            tx.execute(
                "UPDATE polls SET ended_at = ?1 WHERE uri = ?2 AND ended_at IS NULL",
                params![Utc::now().to_rfc3339(), uri],
            )?;

            let view = view(&tx, &cfg, &post, Some(&viewer), &embed)?.ok_or_else(not_found)?;
            tx.commit()?;
            Ok(Json(json!({"poll": view})))
        })
        .await
}

pub(crate) fn write_routes() -> Router<AppState> {
    Router::new()
        .route("/xrpc/social.opencampus.feed.votePoll", post(vote_poll))
        .route("/xrpc/social.opencampus.feed.endPoll", post(end_poll))
}

fn invalid(message: impl Into<String>) -> XrpcError {
    XrpcError::bad_request_with_code("PollInvalid", message)
}

fn not_found() -> XrpcError {
    XrpcError {
        status: StatusCode::NOT_FOUND,
        error: "PollNotFound".into(),
        message: "Poll not found".into(),
    }
}

fn closed() -> XrpcError {
    XrpcError::bad_request_with_code("PollClosed", "This poll is closed")
}

fn already_voted() -> XrpcError {
    XrpcError {
        status: StatusCode::CONFLICT,
        error: "PollAlreadyVoted".into(),
        message: "You have already voted in this poll".into(),
    }
}

fn option_invalid() -> XrpcError {
    XrpcError::bad_request_with_code("PollOptionInvalid", "Invalid poll option")
}

fn not_author() -> XrpcError {
    XrpcError {
        status: StatusCode::FORBIDDEN,
        error: "PollNotAuthor".into(),
        message: "Only the author can end this poll".into(),
    }
}

fn limit_reached(message: impl Into<String>) -> XrpcError {
    XrpcError {
        status: StatusCode::TOO_MANY_REQUESTS,
        error: "PollLimitReached".into(),
        message: message.into(),
    }
}
