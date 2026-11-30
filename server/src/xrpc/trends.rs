use super::{XrpcError, XrpcResult, record_uri, tags::post_tags};
use crate::auth::optional_viewer_did;
use crate::config::Config;
use crate::state::AppState;
use crate::views::{
    engagement::discovery_score_sql, get_user_by_actor, visibility::VISIBLE_AUTHOR,
};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, FixedOffset};
use rusqlite::{Connection, Row};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Deserialize)]
pub(super) struct TrendsQuery {
    limit: Option<usize>,
}

#[derive(Deserialize)]
pub(super) struct TopicsQuery {
    limit: Option<usize>,
    viewer: Option<String>,
}

fn checked_limit(limit: Option<usize>) -> XrpcResult<usize> {
    let limit = limit.unwrap_or(10);
    if (1..=25).contains(&limit) {
        Ok(limit)
    } else {
        Err(XrpcError::bad_request("Limit must be between 1 and 25"))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrendingTopic {
    topic: String,
    display_name: String,
    link: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BasicProfile {
    did: String,
    handle: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    avatar: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TrendView {
    #[serde(flatten)]
    topic: TrendingTopic,
    started_at: String,
    post_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<&'static str>,
    actors: Vec<BasicProfile>,
}

#[derive(Serialize)]
pub(super) struct Trends {
    trends: Vec<TrendView>,
}

#[derive(Serialize)]
pub(super) struct TrendingTopics {
    topics: Vec<TrendingTopic>,
    suggested: Vec<TrendingTopic>,
}

struct TaggedPost {
    text: String,
    facets: Option<String>,
    author: String,
    created_at: String,
    time: DateTime<FixedOffset>,
    score: i64,
}

impl TaggedPost {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let created_at: String = row.get(3)?;
        let time = DateTime::parse_from_rfc3339(&created_at).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                3,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?;
        Ok(Self {
            text: row.get(0)?,
            facets: row.get(1)?,
            author: row.get(2)?,
            created_at,
            time,
            score: row.get(4)?,
        })
    }
}

struct Trend {
    topic: TrendingTopic,
    started_at: String,
    earliest: DateTime<FixedOffset>,
    latest: DateTime<FixedOffset>,
    post_count: usize,
    engagement: i128,
    authors: Vec<String>,
}

impl Trend {
    fn into_view(self, conn: &Connection, cfg: &Config) -> rusqlite::Result<TrendView> {
        let mut actors = Vec::new();
        for did in self.authors {
            if let Some(user) = get_user_by_actor(conn, &did)? {
                actors.push(BasicProfile {
                    did: user.did,
                    handle: user.handle,
                    display_name: user.display_name,
                    avatar: user
                        .avatar_url
                        .as_deref()
                        .and_then(|url| cfg.local_asset_url(url)),
                });
            }
        }
        Ok(TrendView {
            topic: self.topic,
            started_at: self.started_at,
            post_count: self.post_count,
            status: (self.post_count >= 2 || self.engagement >= 3).then_some("hot"),
            actors,
        })
    }
}

fn ranked(conn: &Connection, viewer: Option<&str>, limit: usize) -> XrpcResult<Vec<Trend>> {
    // The coarse lower bound uses the timestamp index, including legacy rows with UTC offsets.
    let sql = format!(
        "SELECT p.text, p.facets_json, p.author_did, p.created_at, {} FROM posts p
         WHERE {VISIBLE_AUTHOR}
           AND p.created_at >= date('now', '-3 days')
           AND julianday(p.created_at) BETWEEN julianday('now', '-48 hours') AND julianday('now')
           AND (instr(p.text, '#') > 0 OR instr(p.text, '＃') > 0 OR p.facets_json IS NOT NULL)
         ORDER BY p.created_at DESC, p.uri DESC",
        discovery_score_sql()
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut trends = HashMap::new();
    for row in stmt.query_map([viewer], TaggedPost::from_row)? {
        let post = row?;
        for (topic, spelling) in post_tags(&post.text, post.facets.as_deref()) {
            let trend = trends.entry(topic.clone()).or_insert_with(|| Trend {
                topic: TrendingTopic {
                    display_name: format!("#{spelling}"),
                    link: format!("/search?q=%23{}", urlencoding::encode(&topic)),
                    topic,
                },
                started_at: post.created_at.clone(),
                earliest: post.time,
                latest: post.time,
                post_count: 0,
                engagement: 0,
                authors: Vec::new(),
            });
            if post.time < trend.earliest {
                trend.earliest = post.time;
                trend.started_at.clone_from(&post.created_at);
            }
            trend.latest = trend.latest.max(post.time);
            trend.post_count += 1;
            trend.engagement += i128::from(post.score);
            if trend.authors.len() < 3 && !trend.authors.contains(&post.author) {
                trend.authors.push(post.author.clone());
            }
        }
    }
    let mut trends: Vec<_> = trends.into_values().collect();
    trends.sort_unstable_by(|a, b| {
        b.post_count
            .cmp(&a.post_count)
            .then_with(|| b.engagement.cmp(&a.engagement))
            .then_with(|| b.latest.cmp(&a.latest))
            .then_with(|| a.topic.topic.cmp(&b.topic.topic))
    });
    trends.truncate(limit);
    Ok(trends)
}

pub(super) async fn get_trends(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TrendsQuery>,
) -> XrpcResult<Json<Trends>> {
    let limit = checked_limit(q.limit)?;
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            let trends = ranked(conn, viewer.as_deref(), limit)?
                .into_iter()
                .map(|trend| trend.into_view(conn, &state.config))
                .collect::<rusqlite::Result<_>>()?;
            Ok(Json(Trends { trends }))
        })
        .await
}

pub(super) async fn get_topics(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<TopicsQuery>,
) -> XrpcResult<Json<TrendingTopics>> {
    let limit = checked_limit(q.limit)?;
    if q.viewer
        .as_deref()
        .is_some_and(|did| !record_uri::valid_did(did))
    {
        return Err(XrpcError::bad_request("Invalid viewer DID"));
    }
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret).or(q.viewer);
    state
        .db
        .read(move |conn| {
            let topics = ranked(conn, viewer.as_deref(), limit)?
                .into_iter()
                .map(|t| t.topic)
                .collect();
            Ok(Json(TrendingTopics {
                topics,
                suggested: Vec::new(),
            }))
        })
        .await
}
