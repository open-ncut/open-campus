mod query;

use self::query::{SearchQuery, SearchSort};
use super::XrpcResult;
use super::pagination::next_cursor;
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
    let query = SearchQuery::parse(raw.as_deref().unwrap_or_default())?;
    if query.terms.is_empty() {
        return Ok(Json(json!({"posts": []})));
    }
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    state
        .db
        .read(move |conn| {
            let author = match &query.author {
                Some(actor) => match get_user_by_actor(conn, actor)? {
                    Some(user) => Some(user.did),
                    None => return Ok(Json(json!({"posts": []}))),
                },
                None => None,
            };
            let mut hits = matches(conn, &query, author, viewer.as_deref())?;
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
    fn text(&mut self, terms: &[String]) {
        let mut phrases = Vec::new();
        for term in terms {
            if term.chars().count() >= 3 {
                phrases.push(format!("\"{}\"", term.replace('"', "\"\"")));
            } else {
                let escaped = term
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                self.add(r"p.text LIKE ? ESCAPE '\'", [format!("%{escaped}%").into()]);
            }
        }
        if !phrases.is_empty() {
            self.add(
                "p.rowid IN (SELECT rowid FROM posts_fts WHERE posts_fts MATCH ?)",
                [phrases.join(" AND ").into()],
            );
        }
    }

    fn for_posts(query: &SearchQuery, author: Option<String>) -> Self {
        let mut filter = Self::default();
        filter.text(&query.terms);
        if let Some(did) = author {
            filter.add("p.author_did = ?", [did.into()]);
        }
        filter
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

fn bound_params(bound: DateTime<Utc>) -> [Param; 2] {
    [
        bound.timestamp().into(),
        (f64::from(bound.timestamp_subsec_nanos()) / 1e9).into(),
    ]
}

// SQLite's datetime functions round fractional seconds to milliseconds. Convert
// the whole second with its UTC offset and compare the original fraction separately.
const DATE_COLUMNS: &str = ",
    unixepoch(upper(substr(p.created_at, 1, 19)) || CASE WHEN upper(substr(p.created_at, -1)) = 'Z'
        THEN 'Z' ELSE substr(p.created_at, -6) END) AS utc_second,
    CAST(CASE WHEN substr(p.created_at, 20, 1) = '.' THEN
        substr(p.created_at, 20, length(p.created_at) - 19 -
            CASE upper(substr(p.created_at, -1)) WHEN 'Z' THEN 1 ELSE 6 END)
        ELSE '0' END AS REAL) AS fraction";

fn matches(
    conn: &Connection,
    query: &SearchQuery,
    author: Option<String>,
    viewer: Option<&str>,
) -> rusqlite::Result<Vec<(PostRow, i64)>> {
    let mut filter = Predicates::for_posts(query, author);
    if let Some(viewer) = viewer {
        filter.add(
            crate::views::visibility::VISIBLE_AUTHOR,
            [viewer.to_owned().into()],
        );
    }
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
    // Tag matching uses Unicode lowercasing and exact facet values. Stop reading
    // after a full page of matches, even if intervening candidates have other tags.
    let limit = if query.tags.is_empty() {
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
        if has_tags(&post, &query.tags) {
            hits.push((post, row.get("score")?));
            if hits.len() > query.limit {
                break;
            }
        }
    }
    Ok(hits)
}

fn has_tags(post: &PostRow, tags: &[String]) -> bool {
    if tags.is_empty() {
        return true;
    }
    let mut facet_tags = Vec::new();
    super::tags::visit_facet_tags(post.facets_json.as_deref(), |tag| {
        facet_tags.push(tag.to_lowercase())
    });
    let text = post.text.to_lowercase();
    tags.iter().all(|tag| {
        facet_tags.contains(tag)
            || text.split('#').skip(1).any(|tail| {
                tail.strip_prefix(tag).is_some_and(|rest| {
                    !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '-')
                })
            })
    })
}
