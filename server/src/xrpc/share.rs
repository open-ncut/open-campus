//! Share-card creation, scan tracking, and link-based share IDs.
//!
//! Cards point at public post URLs. Scans and post views are deduplicated per
//! card/post, day, and salted client IP hash; signup conversions are written by
//! `create_account`.

use crate::auth::require_viewer_did;
use crate::security::hashed_client_ip;
use crate::state::AppState;
use crate::views::{get_post_by_uri, visibility::blocked_post};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Query, State},
    http::HeaderMap,
    routing::post,
};
use chrono::{Duration, Utc};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::HashMap, net::SocketAddr};
use uuid::Uuid;

pub(crate) fn write_routes() -> Router<AppState> {
    Router::new()
        .route("/xrpc/app.openncut.share.createCard", post(create_card))
        .route("/xrpc/app.openncut.share.trackScan", post(track_scan))
        .route("/xrpc/app.openncut.share.trackView", post(track_view))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCardInput {
    pub post_uri: String,
}

pub async fn create_card(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateCardInput>,
) -> XrpcResult<Json<Value>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    if !state.share_daily_limiter.admit(&viewer_did) {
        return Err(XrpcError::too_many_requests_with_message(
            "Daily share-card limit reached. Try again tomorrow.",
        ));
    }
    let post_uri = body.post_uri.trim().to_owned();
    let card_id = format!("sc_{}", Uuid::new_v4().simple());
    let now = Utc::now().to_rfc3339();
    let cfg = state.config.clone();

    let (card_id, post_uri, share_path) = state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let post = get_post_by_uri(&tx, &post_uri)?
                .ok_or_else(|| XrpcError::not_found("Post not found"))?;
            if blocked_post(&tx, &cfg, Some(&viewer_did), &post)?.is_some() {
                return Err(XrpcError::not_found("Post not found"));
            }

            tx.execute(
                "INSERT INTO share_cards (
                    id, post_uri, author_did, card_variant, source, created_at
                 ) VALUES (?1, ?2, ?3, 'post', ?4, ?5)",
                params![card_id, post.uri, post.author_did, post.source, now],
            )?;

            let handle: String = tx
                .query_row(
                    "SELECT handle FROM users WHERE did = ?1",
                    params![post.author_did],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| XrpcError::not_found("Post author not found"))?;
            let share_path = format!("/profile/{handle}/post/{}?share={card_id}", post.rkey);
            tx.commit()?;
            Ok((card_id, post.uri, share_path))
        })
        .await?;

    Ok(Json(json!({
        "cardId": card_id,
        "postUri": post_uri,
        "sharePath": share_path,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackScanInput {
    pub card_id: String,
}

pub async fn track_scan(
    State(state): State<AppState>,
    headers: HeaderMap,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(body): Json<TrackScanInput>,
) -> XrpcResult<Json<Value>> {
    let card_id = body.card_id;
    if card_id.is_empty() || card_id.len() > 64 || card_id.chars().any(char::is_whitespace) {
        return Err(XrpcError::bad_request("Invalid cardId"));
    }

    let peer_ip = peer.map(|Extension(ConnectInfo(addr))| addr.ip());
    let ip_hash = hashed_client_ip(&headers, peer_ip, &state.config.jwt_secret);
    let now = Utc::now();
    let day = now.format("%Y-%m-%d").to_string();
    let created_at = now.to_rfc3339();

    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM share_cards WHERE id = ?1)",
                params![card_id],
                |row| row.get(0),
            )?;
            if exists {
                tx.execute(
                    "INSERT OR IGNORE INTO share_scans (card_id, day, ip_hash, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![card_id, day, ip_hash, created_at],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackViewInput {
    pub post_uri: String,
}

pub async fn track_view(
    State(state): State<AppState>,
    headers: HeaderMap,
    peer: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(body): Json<TrackViewInput>,
) -> XrpcResult<Json<Value>> {
    let post_uri = body.post_uri.trim().to_owned();
    if post_uri.is_empty() || post_uri.len() > 512 || !post_uri.starts_with("at://") {
        return Err(XrpcError::bad_request("Invalid postUri"));
    }

    let peer_ip = peer.map(|Extension(ConnectInfo(addr))| addr.ip());
    let ip_hash = hashed_client_ip(&headers, peer_ip, &state.config.jwt_secret);
    let now = Utc::now();
    let day = now.format("%Y-%m-%d").to_string();
    let created_at = now.to_rfc3339();

    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            if let Some(post) = get_post_by_uri(&tx, &post_uri)? {
                tx.execute(
                    "INSERT OR IGNORE INTO post_views (post_uri, day, ip_hash, created_at)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![post.uri, day, ip_hash, created_at],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;

    Ok(Json(json!({ "ok": true })))
}

#[derive(Debug, Deserialize)]
pub struct ShareStatsQuery {
    pub days: Option<i64>,
}

pub async fn share_stats(
    State(state): State<AppState>,
    Query(query): Query<ShareStatsQuery>,
) -> XrpcResult<Json<Value>> {
    let days = query.days.unwrap_or(30).clamp(1, 365);
    let today = Utc::now().date_naive();
    let from_date = today - Duration::days(days - 1);
    let from = from_date.format("%Y-%m-%d").to_string();
    let to = today.format("%Y-%m-%d").to_string();

    let stats = state
        .db
        .read(move |conn| Ok(load_share_stats(conn, &from, &to, days)?))
        .await?;
    Ok(Json(stats))
}

#[derive(Default)]
struct DayCounts {
    post_views: i64,
    cards: i64,
    scans: i64,
    signups: i64,
}

fn load_share_stats(
    conn: &rusqlite::Connection,
    from: &str,
    to: &str,
    days: i64,
) -> rusqlite::Result<Value> {
    let post_views = count_by_day(
        conn,
        "SELECT day, COUNT(*) FROM post_views
         WHERE day BETWEEN ?1 AND ?2 GROUP BY day",
        from,
        to,
    )?;
    let cards = count_by_day(
        conn,
        "SELECT substr(created_at, 1, 10) AS day, COUNT(*) FROM share_cards
         WHERE substr(created_at, 1, 10) BETWEEN ?1 AND ?2 GROUP BY day",
        from,
        to,
    )?;
    let scans = count_by_day(
        conn,
        "SELECT day, COUNT(*) FROM share_scans
         WHERE day BETWEEN ?1 AND ?2 GROUP BY day",
        from,
        to,
    )?;
    let signups = count_by_day(
        conn,
        "SELECT substr(created_at, 1, 10) AS day, COUNT(*) FROM share_conversions
         WHERE substr(created_at, 1, 10) BETWEEN ?1 AND ?2 GROUP BY day",
        from,
        to,
    )?;

    let mut daily = Vec::with_capacity(days.max(0) as usize);
    let mut totals = DayCounts::default();
    let mut date = chrono::NaiveDate::parse_from_str(from, "%Y-%m-%d")
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    let to_date = chrono::NaiveDate::parse_from_str(to, "%Y-%m-%d")
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    while date <= to_date {
        let day = date.format("%Y-%m-%d").to_string();
        let counts = DayCounts {
            post_views: post_views.get(&day).copied().unwrap_or(0),
            cards: cards.get(&day).copied().unwrap_or(0),
            scans: scans.get(&day).copied().unwrap_or(0),
            signups: signups.get(&day).copied().unwrap_or(0),
        };
        totals.post_views += counts.post_views;
        totals.cards += counts.cards;
        totals.scans += counts.scans;
        totals.signups += counts.signups;
        daily.push(json!({
            "day": day,
            "postViews": counts.post_views,
            "cards": counts.cards,
            "scans": counts.scans,
            "signups": counts.signups,
        }));
        date += Duration::days(1);
    }

    let mut stmt = conn.prepare(
        "SELECT c.id, c.post_uri, c.author_did, c.created_at,
                (SELECT COUNT(*) FROM share_scans s WHERE s.card_id = c.id) AS scans,
                (SELECT COUNT(*) FROM share_conversions v WHERE v.card_id = c.id) AS signups
         FROM share_cards c
         WHERE substr(c.created_at, 1, 10) BETWEEN ?1 AND ?2
         ORDER BY c.created_at DESC, c.id DESC
         LIMIT 50",
    )?;
    let top_cards = stmt
        .query_map(params![from, to], |row| {
            Ok(json!({
                "cardId": row.get::<_, String>(0)?,
                "postUri": row.get::<_, String>(1)?,
                "authorDid": row.get::<_, String>(2)?,
                "createdAt": row.get::<_, String>(3)?,
                "scans": row.get::<_, i64>(4)?,
                "signups": row.get::<_, i64>(5)?,
            }))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(json!({
        "days": days,
        "from": from,
        "to": to,
        "funnel": {
            "postViews": totals.post_views,
            "cards": totals.cards,
            "scans": totals.scans,
            "signups": totals.signups,
            "cardPerView": ratio(totals.cards, totals.post_views),
            "scanPerCard": ratio(totals.scans, totals.cards),
            "signupPerScan": ratio(totals.signups, totals.scans),
        },
        "daily": daily,
        "topCards": top_cards,
    }))
}

fn count_by_day(
    conn: &rusqlite::Connection,
    sql: &str,
    from: &str,
    to: &str,
) -> rusqlite::Result<HashMap<String, i64>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![from, to], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut counts = HashMap::new();
    for row in rows {
        let (day, count) = row?;
        counts.insert(day, count);
    }
    Ok(counts)
}

fn ratio(numerator: i64, denominator: i64) -> Value {
    if denominator == 0 {
        Value::Null
    } else {
        json!(((numerator as f64 / denominator as f64) * 10_000.0).round() / 10_000.0)
    }
}
