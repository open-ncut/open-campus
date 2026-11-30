mod facets;
mod query;

use self::facets::FacetMatcher;
use self::query::{SearchQuery, SearchSort, SearchVersion, TagFilter};
use super::XrpcResult;
use super::pagination::{DATE_COLUMNS, next_cursor, timestamp_parts};
use crate::auth::optional_viewer_did;
use crate::state::AppState;
use crate::views::{
    POST_SELECT_COLS, PostRow, engagement::score_sql, get_user_by_actor, row_to_post,
    try_build_post_view,
};
use axum::{
    Json,
    extract::{RawQuery, State},
    http::HeaderMap,
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, params_from_iter, types::Value as Param};
use serde_json::{Value, json};

pub(super) async fn search_posts(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    search(state, headers, raw, SearchVersion::V1).await
}

pub(super) async fn search_posts_v2(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    search(state, headers, raw, SearchVersion::V2).await
}

async fn search(
    state: AppState,
    headers: HeaderMap,
    raw: Option<String>,
    version: SearchVersion,
) -> XrpcResult<Json<Value>> {
    let query = SearchQuery::parse(raw.as_deref().unwrap_or_default(), version)?;
    if query.terms.is_empty() && (matches!(version, SearchVersion::V1) || !query.has_filters()) {
        return Ok(Json(json!({"posts": []})));
    }
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            let mut hits = matches(conn, &query, viewer.as_deref())?;
            let cursor = next_cursor(&mut hits, query.limit, |(post, score)| {
                query
                    .sort
                    .encode_cursor(*score, &post.created_at, &post.uri)
            });
            let posts = hits
                .into_iter()
                .map(|(post, _)| try_build_post_view(conn, &state.config, &post, viewer.as_deref()))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut response = json!({"posts": posts});
            if let Some(cursor) = cursor {
                response["cursor"] = json!(cursor);
            }
            Ok(Json(response))
        })
        .await
}

#[derive(Default)]
struct Predicates {
    clauses: Vec<&'static str>,
    params: Vec<Param>,
}

impl Predicates {
    fn add(&mut self, clause: &'static str, values: impl IntoIterator<Item = Param>) {
        self.clauses.push(clause);
        self.params.extend(values);
    }

    /// Trigrams index substrings of three Unicode scalars or more. Short CJK
    /// terms need LIKE. Quote each FTS phrase and bind both kinds of literals.
    fn text(&mut self, terms: &[String], exclude: bool) {
        let mut phrases = Vec::new();
        for term in terms {
            if term.chars().count() >= 3 {
                phrases.push(format!("\"{}\"", term.replace('"', "\"\"")));
            } else {
                let escaped = term
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                let clause = if exclude {
                    r"p.text NOT LIKE ? ESCAPE '\'"
                } else {
                    r"p.text LIKE ? ESCAPE '\'"
                };
                self.add(clause, [format!("%{escaped}%").into()]);
            }
        }
        if !phrases.is_empty() {
            let (clause, operator) = if exclude {
                (
                    "p.rowid NOT IN (SELECT rowid FROM posts_fts WHERE posts_fts MATCH ?)",
                    " OR ",
                )
            } else {
                (
                    "p.rowid IN (SELECT rowid FROM posts_fts WHERE posts_fts MATCH ?)",
                    " AND ",
                )
            };
            self.add(clause, [phrases.join(operator).into()]);
        }
    }

    fn for_posts(
        conn: &Connection,
        query: &SearchQuery,
        viewer: Option<&str>,
    ) -> rusqlite::Result<Self> {
        let mut filter = Self::default();
        filter.add(
            crate::views::visibility::VISIBLE_AUTHOR,
            [actor_param(viewer)],
        );
        filter.text(&query.terms, false);
        filter.text(&query.excluded_terms, true);
        if !query.authors.is_empty() {
            filter.add(
                "p.author_did IN (SELECT value FROM json_each(?))",
                [resolve_actors(conn, &query.authors)?.into()],
            );
        }
        if !query.exclude_authors.is_empty() {
            filter.add(
                "p.author_did NOT IN (SELECT value FROM json_each(?))",
                [resolve_actors(conn, &query.exclude_authors)?.into()],
            );
        }
        if query.from_me {
            filter.add("p.author_did = ?", [actor_param(viewer)]);
        }
        if query.following {
            filter.add(
                "p.author_did IN (SELECT followee_did FROM follows WHERE follower_did = :viewer)",
                [],
            );
        }
        if query.has_media {
            filter.add("(p.images_json != '[]' OR json_extract(p.embed_json, '$.\"$type\"') = 'app.bsky.embed.video')", []);
        }
        if query.has_video {
            filter.add(
                "json_extract(p.embed_json, '$.\"$type\"') = 'app.bsky.embed.video'",
                [],
            );
        }
        if let Some(replies) = query.replies {
            filter.add(
                if replies {
                    "p.reply_parent_uri IS NOT NULL"
                } else {
                    "p.reply_parent_uri IS NULL"
                },
                [],
            );
        }
        if let Some(uri) = &query.reply_parent_uri {
            filter.add("p.reply_parent_uri = ?", [uri.clone().into()]);
        }
        if let Some(uri) = &query.thread_root_uri {
            filter.add("p.reply_root_uri = ?", [uri.clone().into()]);
        }
        Ok(filter)
    }

    fn for_page(query: &SearchQuery) -> Self {
        let mut filter = Self::default();
        if let Some(since) = query.since {
            filter.add("(utc_second, fraction) >= (?, ?)", bound_params(since));
        }
        if let Some(until) = query.until {
            filter.add("(utc_second, fraction) < (?, ?)", bound_params(until));
        }
        if let Some(cursor) = &query.cursor {
            let key = [cursor.created_at.clone().into(), cursor.uri.clone().into()];
            if let Some(score) = cursor.score {
                filter.add(
                    "(score, created_at, uri) < (?, ?, ?)",
                    [score.into()].into_iter().chain(key),
                );
            } else {
                filter.add("(created_at, uri) < (?, ?)", key);
            }
        }
        filter
    }
}

fn actor_param(actor: Option<&str>) -> Param {
    actor.map_or(Param::Null, |did| did.to_owned().into())
}

fn resolve_actors(conn: &Connection, actors: &[String]) -> rusqlite::Result<String> {
    let dids = actors
        .iter()
        .map(|actor| get_user_by_actor(conn, actor))
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!(
        dids.into_iter()
            .flatten()
            .map(|actor| actor.did)
            .collect::<Vec<_>>()
    )
    .to_string())
}

fn bound_params(bound: DateTime<Utc>) -> [Param; 2] {
    let (second, fraction) = timestamp_parts(bound);
    [second.into(), fraction.into()]
}

fn matches(
    conn: &Connection,
    query: &SearchQuery,
    viewer: Option<&str>,
) -> rusqlite::Result<Vec<(PostRow, i64)>> {
    let mut filter = Predicates::for_posts(conn, query, viewer)?;
    let facets = FacetMatcher::new(conn, &query.facets, viewer)?;
    let page = Predicates::for_page(query);
    let (score, order) = match query.sort {
        SearchSort::Latest => ("0".to_owned(), ""),
        SearchSort::Top => (score_sql(), "score DESC, "),
    };
    let bounds = if query.since.is_some() || query.until.is_some() {
        DATE_COLUMNS
    } else {
        ""
    };
    let page_where = if page.clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", page.clauses.join(" AND "))
    };
    // SQLite may inline a CTE. A top cursor reads the score for both seeking and sorting.
    let materialize = if matches!(query.sort, SearchSort::Top) && query.cursor.is_some() {
        "MATERIALIZED"
    } else {
        ""
    };
    let sql = format!(
        "WITH candidates AS {materialize} (
            SELECT {POST_SELECT_COLS}, {score} AS score {bounds}
            FROM posts p WHERE {}
         )
         SELECT * FROM candidates {page_where}
         ORDER BY {order}created_at DESC, uri DESC LIMIT ?",
        filter.clauses.join(" AND ")
    );
    filter.params.extend(page.params);
    // Match structured post content before applying the result limit.
    let limit = if query.tags.is_empty() && query.facets.is_empty() {
        (query.limit + 1) as i64
    } else {
        -1
    };
    filter.params.push(limit.into());
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(filter.params))?;
    let mut hits = Vec::new();
    while let Some(row) = rows.next()? {
        let post = row_to_post(row)?;
        if has_tags(&post, &query.tags) && facets.matches(conn, &post)? {
            hits.push((post, row.get("score")?));
            if hits.len() > query.limit {
                break;
            }
        }
    }
    Ok(hits)
}

fn has_tags(post: &PostRow, tags: &TagFilter) -> bool {
    if tags.is_empty() {
        return true;
    }
    let post_tags = super::tags::post_tags(&post.text, post.facets_json.as_deref());
    tags.all.iter().all(|tag| post_tags.contains_key(tag))
        && (tags.any.is_empty() || tags.any.iter().any(|tag| post_tags.contains_key(tag)))
        && !tags.exclude.iter().any(|tag| post_tags.contains_key(tag))
}
