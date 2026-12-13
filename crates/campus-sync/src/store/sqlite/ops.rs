use super::SqliteStore;
use anyhow::{Result, ensure};
pub use campus_core::db::{DIGEST_SOURCE_SQL as DIGEST_SOURCE, HealthReport, SourceHealth};
use campus_core::db::{HOT_ENGAGEMENT_SCORE_SQL, load_health_report};
use rusqlite::params;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct DigestReport {
    pub hours: i64,
    pub source_key: Option<String>,
    pub total_posts: usize,
    pub total_comments: usize,
    pub posts: Vec<DigestPost>,
}

#[derive(Debug, Serialize)]
pub struct DigestPost {
    pub uri: String,
    pub text: String,
    pub source_key: Option<String>,
    pub created_at: String,
    pub score: i64,
}

// The coarse date lets SQLite seek the timestamp index across legacy timezone offsets.
pub(super) const DIGEST_TIME: &str =
    "p.created_at >= coalesce(date(julianday(?1) - ?2 / 24.0 - 1), '')
     AND julianday(p.created_at) BETWEEN julianday(?1) - ?2 / 24.0 AND julianday(?1)";

impl SqliteStore {
    pub fn health_report(
        &self,
        max_stale_minutes: i64,
        max_consecutive_failures: usize,
    ) -> Result<HealthReport> {
        ensure!(
            max_stale_minutes > 0 && max_consecutive_failures > 0,
            "health thresholds must be positive"
        );
        self.with_conn(|conn| {
            Ok(load_health_report(
                conn,
                max_stale_minutes,
                max_consecutive_failures,
            )?)
        })
    }

    pub fn collect_digest_posts(
        &self,
        hours: i64,
        limit: usize,
        source_key: Option<&str>,
    ) -> Result<DigestReport> {
        ensure!(
            hours > 0 && limit > 0,
            "digest hours and limit must be positive"
        );
        let limit = i64::try_from(limit)?;
        // Anchor both queries to the same instant as well as the same WAL snapshot.
        let end = chrono::Utc::now().to_rfc3339();
        self.with_conn(|conn| {
            let tx = conn.transaction()?;
            let (total_posts, total_comments) = tx.query_row(
                &format!(
                    "SELECT count(*) FILTER (WHERE p.reply_parent_uri IS NULL),
                        count(*) FILTER (WHERE p.reply_parent_uri IS NOT NULL)
                 FROM posts p WHERE {DIGEST_TIME} AND {DIGEST_SOURCE}"
                ),
                params![end, hours, source_key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let posts = tx
                .prepare(&format!(
                    "SELECT p.uri, p.text, p.source_key, p.created_at,
                        {HOT_ENGAGEMENT_SCORE_SQL} AS score
                 FROM posts p WHERE p.reply_parent_uri IS NULL AND {DIGEST_TIME} AND {DIGEST_SOURCE}
                 ORDER BY score DESC, p.created_at DESC, p.uri DESC LIMIT ?4"
                ))?
                .query_map(params![end, hours, source_key, limit], |row| {
                    Ok(DigestPost {
                        uri: row.get(0)?,
                        text: row.get(1)?,
                        source_key: row.get(2)?,
                        created_at: row.get(3)?,
                        score: row.get(4)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            tx.commit()?;
            Ok(DigestReport {
                hours,
                source_key: source_key.map(str::to_owned),
                total_posts,
                total_comments,
                posts,
            })
        })
    }
}
