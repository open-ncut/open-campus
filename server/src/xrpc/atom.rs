use super::{XrpcError, XrpcResult, feed::selection::resolve_feed_filter};
use crate::config::Config;
use crate::state::AppState;
use crate::views::{PostRow, StoredImage, get_user_by_actor};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use rusqlite::Connection;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
pub(super) struct AtomQuery {
    limit: Option<usize>,
}

pub(super) async fn get(
    State(state): State<AppState>,
    Path(file): Path<String>,
    Query(query): Query<AtomQuery>,
    headers: HeaderMap,
) -> XrpcResult<Response> {
    let rkey = file
        .strip_suffix(".xml")
        .filter(|key| !key.is_empty())
        .ok_or_else(|| XrpcError::not_found("Feed not found"))?
        .to_owned();
    let xml = state
        .db
        .read(move |conn| {
            let cfg = &state.config;
            let filter = resolve_feed_filter(conn, cfg, &state.discover_snapshots, &rkey)?
                .ok_or_else(|| XrpcError::not_found("Feed not found"))?;
            let limit = query.limit.unwrap_or(30);
            if !(1..=50).contains(&limit) {
                return Err(XrpcError::bad_request(
                    "Atom limit must be between 1 and 50",
                ));
            }
            let posts = filter.preview(conn, limit)?;
            render(conn, cfg, &rkey, query.limit, posts)
        })
        .await?;

    let digest = Sha256::digest(xml.as_bytes());
    let etag = format!("\"{}\"", hex::encode(&digest[..16]));
    let matches = headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag);
    let headers = [
        (header::CONTENT_TYPE, "application/atom+xml; charset=utf-8"),
        (header::CACHE_CONTROL, "public, max-age=60"),
        (header::ETAG, etag.as_str()),
    ];
    Ok(if matches {
        (StatusCode::NOT_MODIFIED, headers).into_response()
    } else {
        (headers, xml).into_response()
    })
}

fn render(
    conn: &Connection,
    cfg: &Config,
    rkey: &str,
    limit: Option<usize>,
    posts: Vec<PostRow>,
) -> XrpcResult<String> {
    let url = format!("{}/feeds/{}.xml", cfg.public_url, urlencoding::encode(rkey));
    let self_url = limit.map_or_else(|| url.clone(), |limit| format!("{url}?limit={limit}"));
    let title = cfg
        .feed_rules
        .get(rkey)
        .map_or(rkey, |rule| &rule.display_name);
    let mut entries = String::new();
    let mut latest = None::<DateTime<Utc>>;
    for post in posts {
        let time = DateTime::parse_from_rfc3339(&post.created_at)
            .map_err(|_| XrpcError::internal("Invalid stored post timestamp"))?
            .to_utc();
        latest = Some(latest.map_or(time, |old| old.max(time)));
        let author = get_user_by_actor(conn, &post.author_did)?
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        let name = author
            .display_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&author.handle);
        let title: String = post
            .text
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("校园动态")
            .chars()
            .take(100)
            .collect();
        let link = format!(
            "{}/profile/{}/post/{}",
            cfg.public_url,
            urlencoding::encode(&post.author_did),
            urlencoding::encode(&post.rkey)
        );
        entries.push_str(&format!(
            "<entry><id>{}</id><title>{}</title><updated>{}</updated><author><name>{}</name></author>\n\
             <link href=\"{}\"/><summary type=\"text\">{}</summary>\n",
            escape(&post.uri),
            escape(&title),
            time.to_rfc3339(),
            escape(name),
            escape(&link),
            escape(&post.text),
        ));
        let images: Vec<StoredImage> = serde_json::from_str(&post.images_json).unwrap_or_default();
        for url in images.iter().filter_map(|img| {
            img.cid
                .as_deref()
                .and_then(|cid| cfg.local_asset_url(cid))
                .or_else(|| cfg.local_asset_url(&img.url))
        }) {
            entries.push_str(&format!(
                "<link rel=\"enclosure\" href=\"{}\"/>\n",
                escape(&url)
            ));
        }
        entries.push_str("</entry>\n");
    }
    // A stable timestamp keeps an empty feed cacheable across requests.
    let updated = latest.unwrap_or(DateTime::UNIX_EPOCH).to_rfc3339();
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <feed xmlns=\"http://www.w3.org/2005/Atom\"><id>{}</id><title>Open Campus · {}</title>\n\
        <updated>{updated}</updated><author><name>Open Campus</name></author>\n\
        <link rel=\"self\" href=\"{}\"/>\n{entries}</feed>\n",
        escape(&url),
        escape(title),
        escape(&self_url)
    ))
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 excludes most C0 controls and these two Unicode noncharacters.
            '\t'
            | '\n'
            | '\r'
            | ' '..='\u{d7ff}'
            | '\u{e000}'..='\u{fffd}'
            | '\u{10000}'..='\u{10ffff}' => out.push(c),
            _ => {}
        }
    }
    out
}
