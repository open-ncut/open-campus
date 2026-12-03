mod rules;

use super::{paginate_posts, parse_cursor};
use crate::config::{Config, DiscoverMode, FeedSpec};
use crate::views::{
    POST_SELECT_COLS, PostRow, engagement::discovery_score_sql, row_to_post,
    visibility::VISIBLE_AUTHOR,
};
use crate::xrpc::{
    XrpcError, XrpcResult, discover,
    pagination::{next_cursor, parse_time_key, sql_limit},
};
use rusqlite::{Connection, OptionalExtension, ToSql, named_params, params};
use std::time::Instant;

pub(in crate::xrpc) enum FeedFilter<'cfg> {
    Discover(&'cfg Config, &'cfg discover::Snapshots),
    Hot,
    Rule(&'cfg FeedSpec),
    DefaultAll {
        dlxy_school_id: i64,
        xym_school_id: i64,
    },
    Local,
    SourceSchool {
        source: String,
        school_id: i64,
        source_key: Option<String>,
        include_legacy_null: bool,
    },
}

pub(in crate::xrpc) fn resolve_feed_filter<'cfg>(
    conn: &Connection,
    cfg: &'cfg Config,
    discover_snapshots: &'cfg discover::Snapshots,
    rkey: &str,
) -> rusqlite::Result<Option<FeedFilter<'cfg>>> {
    if let Some(rule) = cfg.feed_rules.get(rkey) {
        return Ok(Some(FeedFilter::Rule(rule)));
    }
    Ok(match rkey {
        "all" => Some(FeedFilter::default_all(cfg)),
        "discover" => Some(FeedFilter::Discover(cfg, discover_snapshots)),
        "hot-24h" => Some(FeedFilter::Hot),
        "local" => Some(FeedFilter::Local),
        "campus-wall" => Some(FeedFilter::SourceSchool {
            source: "dlxy".to_string(),
            school_id: cfg.dlxy_school_id as i64,
            source_key: None,
            include_legacy_null: true,
        }),
        "xym" => Some(FeedFilter::SourceSchool {
            source: "xym".to_string(),
            school_id: cfg.xym_school_id as i64,
            source_key: None,
            include_legacy_null: true,
        }),
        other if !other.is_empty() => conn
            .query_row(
                "SELECT source_key, driver, school_id
                 FROM sync_sources
                 WHERE feed_rkey = ?1 AND enabled = 1",
                params![other],
                |row| {
                    Ok(FeedFilter::SourceSchool {
                        source_key: Some(row.get(0)?),
                        source: row.get(1)?,
                        school_id: row.get(2)?,
                        include_legacy_null: false,
                    })
                },
            )
            .optional()?,
        _ => None,
    })
}

impl FeedFilter<'_> {
    pub(super) fn default_all(cfg: &Config) -> Self {
        Self::DefaultAll {
            dlxy_school_id: cfg.dlxy_school_id as i64,
            xym_school_id: cfg.xym_school_id as i64,
        }
    }

    pub(in crate::xrpc) fn preview(
        &self,
        conn: &Connection,
        limit: usize,
    ) -> XrpcResult<Vec<PostRow>> {
        if let Self::Discover(cfg, _) = self
            && cfg.discover_mode == DiscoverMode::Ranked
        {
            return Ok(discover::preview(conn, cfg, limit)?);
        }
        self.page(conn, None, None, limit).map(|(posts, _)| posts)
    }

    pub(in crate::xrpc) fn page(
        &self,
        conn: &Connection,
        viewer: Option<&str>,
        cursor: Option<&str>,
        limit: usize,
    ) -> XrpcResult<(Vec<PostRow>, Option<String>)> {
        let (cursor_ts, cursor_uri) = parse_cursor(cursor);
        let fetch_limit = sql_limit(limit + 1);
        let mut bindings: Vec<(&str, &dyn ToSql)> = vec![
            (":viewer", &viewer),
            (":ts", &cursor_ts),
            (":uri", &cursor_uri),
            (":limit", &fetch_limit),
        ];
        let source_filter = match self {
            FeedFilter::Discover(cfg, snapshots) => {
                if cfg.discover_mode == DiscoverMode::Ranked {
                    return discover::page(conn, cfg, snapshots, viewer, cursor, limit);
                }
                if cursor.is_some_and(|raw| parse_time_key(raw).is_none()) {
                    return Err(discover::invalid_cursor());
                }
                let started = Instant::now();
                let baseline = Self::default_all(cfg).page(conn, viewer, cursor, limit)?;
                if cfg.discover_mode == DiscoverMode::Shadow
                    && cursor.is_none()
                    && limit >= discover::HEAD_SIZE
                    && let Err(error) =
                        discover::compare(conn, cfg, viewer, &baseline.0, started.elapsed())
                {
                    tracing::warn!(%error, "Discover shadow ranking failed");
                }
                return Ok(baseline);
            }
            FeedFilter::Hot => return hot_page(conn, viewer, cursor, limit),
            FeedFilter::Rule(rule) => return rules::page(conn, rule, viewer, cursor, limit),
            FeedFilter::Local => "p.source = 'local'",
            FeedFilter::DefaultAll {
                dlxy_school_id,
                xym_school_id,
            } => {
                bindings.extend_from_slice(&[
                    (":dlxy_school_id", dlxy_school_id),
                    (":xym_school_id", xym_school_id),
                ]);
                "(p.source = 'local' OR (s.enabled = 1 AND s.pinned = 1)
              OR (s.source_key IS NULL AND p.source = 'dlxy' AND (p.school_id = :dlxy_school_id OR p.school_id IS NULL))
              OR (s.source_key IS NULL AND p.source = 'xym' AND (p.school_id = :xym_school_id OR p.school_id IS NULL)))"
            }
            FeedFilter::SourceSchool {
                source,
                school_id,
                source_key,
                include_legacy_null,
            } => {
                bindings.extend_from_slice(&[
                    (":source_key", source_key),
                    (":source", source),
                    (":school_id", school_id),
                    (":include_legacy_null", include_legacy_null),
                ]);
                "(p.source_key = :source_key OR (p.source = :source
                  AND (p.school_id = :school_id OR (:include_legacy_null AND p.school_id IS NULL))))"
            }
        };
        let sql = format!(
            "SELECT {POST_SELECT_COLS} FROM posts p
        LEFT JOIN sync_sources s ON s.source_key = p.source_key
        WHERE p.reply_parent_uri IS NULL AND {VISIBLE_AUTHOR}
          AND (:ts IS NULL OR p.created_at < :ts OR (p.created_at = :ts AND p.uri < :uri))
          AND {source_filter}
        ORDER BY p.created_at DESC, p.uri DESC LIMIT :limit"
        );
        let posts = conn
            .prepare(&sql)?
            .query_map(bindings.as_slice(), row_to_post)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(paginate_posts(posts, limit))
    }
}

struct RankedPost {
    post: PostRow,
    score: i64,
}

fn hot_page(
    conn: &Connection,
    viewer: Option<&str>,
    cursor: Option<&str>,
    limit: usize,
) -> XrpcResult<(Vec<PostRow>, Option<String>)> {
    let key = cursor
        .map(|raw| {
            let invalid = || XrpcError::bad_request("Invalid hot feed cursor");
            let (score, rest) = raw.split_once('|').ok_or_else(invalid)?;
            let (time, uri) = parse_time_key(rest).ok_or_else(invalid)?;
            Ok::<_, XrpcError>((score.parse::<i64>().map_err(|_| invalid())?, time, uri))
        })
        .transpose()?;
    let sql = format!(
        "WITH ranked AS (
            SELECT {POST_SELECT_COLS}, {} AS score FROM posts p
            WHERE p.reply_parent_uri IS NULL AND {VISIBLE_AUTHOR}
              AND p.created_at >= date('now', '-2 days')
              AND julianday(p.created_at) BETWEEN julianday('now', '-24 hours') AND julianday('now')
         )
         SELECT * FROM ranked
         WHERE :score IS NULL OR (score, created_at, uri) < (:score, :time, :uri)
         ORDER BY score DESC, created_at DESC, uri DESC LIMIT :limit",
        discovery_score_sql()
    );
    let mut rows = conn
        .prepare_cached(&sql)?
        .query_map(
            named_params! {
                ":viewer": viewer, ":score": key.map(|k| k.0), ":time": key.map(|k| k.1),
                ":uri": key.map(|k| k.2), ":limit": sql_limit(limit + 1),
            },
            |row| {
                Ok(RankedPost {
                    post: row_to_post(row)?,
                    score: row.get("score")?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cursor = next_cursor(&mut rows, limit, |row| {
        format!("{}|{}|{}", row.score, row.post.created_at, row.post.uri)
    });
    Ok((rows.into_iter().map(|r| r.post).collect(), cursor))
}
