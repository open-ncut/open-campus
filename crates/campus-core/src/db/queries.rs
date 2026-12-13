use chrono::DateTime;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

pub const LIKES_COUNT_SQL: &str = "(SELECT count(*) FROM likes WHERE post_uri = p.uri)";
pub const REPOSTS_COUNT_SQL: &str = "(SELECT count(*) FROM reposts WHERE post_uri = p.uri)";
pub const REPLIES_COUNT_SQL: &str = "(SELECT count(*) FROM posts WHERE reply_parent_uri = p.uri)";

/// Unweighted engagement score (`external_like_count + likes + reposts + replies`).
pub const ENGAGEMENT_SCORE_SQL: &str = "p.external_like_count + (SELECT count(*) FROM likes WHERE post_uri = p.uri) + (SELECT count(*) FROM reposts WHERE post_uri = p.uri) + (SELECT count(*) FROM posts WHERE reply_parent_uri = p.uri)";

/// Weighted hot/digest engagement score (`external_like_count + likes + 2*reposts + 2*replies`).
pub const HOT_ENGAGEMENT_SCORE_SQL: &str = "p.external_like_count + (SELECT count(*) FROM likes WHERE post_uri = p.uri) + 2 * (SELECT count(*) FROM reposts WHERE post_uri = p.uri) + 2 * (SELECT count(*) FROM posts WHERE reply_parent_uri = p.uri)";

/// Canonical SQL predicate matching posts `p` belonging to sync source `(?1 = source_key, ?2 = driver, ?3 = school_id)`.
/// Legacy rows without `source_key` fall back to `(source, school_id)` ONLY when `p.source_key IS NULL`.
pub const POST_MATCHES_SYNC_SOURCE_SQL: &str =
    "(p.source_key = ?1 OR (p.source_key IS NULL AND p.source = ?2 AND p.school_id = ?3))";

/// Optional-source filter predicate for digest/timeline queries (`?3` is optional `source_key`).
pub const DIGEST_SOURCE_SQL: &str =
    "(?3 IS NULL OR p.source_key = ?3 OR (p.source_key IS NULL AND EXISTS (
         SELECT 1 FROM sync_sources s WHERE s.source_key = ?3
           AND s.driver = p.source AND s.school_id = p.school_id)))";

const SOURCE_HEALTH_SQL: &str = "
SELECT s.source_key,
       st.last_synced_at,
       unixepoch('now') - unixepoch(st.last_synced_at),
       st.last_error,
       (SELECT count(*) FROM sync_runs r WHERE r.source_key = s.source_key
        AND r.id > coalesce((SELECT id FROM sync_runs WHERE source_key = s.source_key
                             AND status = 'ok' ORDER BY id DESC LIMIT 1), 0))
FROM sync_sources s
LEFT JOIN sync_state st ON st.source = s.source_key
WHERE s.enabled = 1
ORDER BY s.source_key";

#[derive(Debug, Clone, Serialize)]
pub struct HealthReport {
    pub healthy: bool,
    pub sources: Vec<SourceHealth>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceHealth {
    pub source_key: String,
    pub last_synced_at: Option<String>,
    pub age_seconds: Option<i64>,
    pub consecutive_failures: usize,
    pub last_error: Option<String>,
    pub reasons: Vec<String>,
    #[serde(skip)]
    pub is_stale: bool,
    #[serde(skip)]
    pub is_failing: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncHealthSummary {
    pub enabled_sources: i64,
    pub stale_sources: i64,
    pub failing_sources: i64,
    pub latest_synced_at: Option<String>,
}

/// Evaluate enabled sync source health against `max_stale_minutes` and `max_consecutive_failures`.
pub fn load_health_report(
    conn: &Connection,
    max_stale_minutes: i64,
    max_consecutive_failures: usize,
) -> rusqlite::Result<HealthReport> {
    conn.query_row("SELECT 1", [], |_| Ok(()))?;
    let max_age_secs = max_stale_minutes.saturating_mul(60);
    let mut stmt = conn.prepare(SOURCE_HEALTH_SQL)?;
    let sources = stmt
        .query_map([], |row| {
            let last_synced_at: Option<String> = row.get(1)?;
            let age_seconds: Option<i64> = row.get(2)?;
            let last_error: Option<String> = row.get(3)?;
            let consecutive_failures = row.get::<_, i64>(4)?.max(0) as usize;

            let mut reasons = Vec::new();
            let is_stale = match age_seconds {
                None => {
                    reasons.push("Missing sync timestamp".to_owned());
                    true
                }
                Some(age) if age > max_age_secs => {
                    reasons.push(format!("Last sync was {age} seconds ago"));
                    true
                }
                _ => false,
            };

            let has_last_error = last_error.as_deref().is_some_and(|e| !e.is_empty());
            let effective_failures = if consecutive_failures == 0 && has_last_error {
                1
            } else {
                consecutive_failures
            };
            let is_failing = effective_failures >= max_consecutive_failures;
            if consecutive_failures >= max_consecutive_failures {
                reasons.push(format!("{consecutive_failures} consecutive failures"));
            } else if is_failing && let Some(ref err) = last_error {
                reasons.push(format!("Sync error: {err}"));
            }

            Ok(SourceHealth {
                source_key: row.get(0)?,
                last_synced_at,
                age_seconds,
                consecutive_failures,
                last_error,
                reasons,
                is_stale,
                is_failing,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(HealthReport {
        healthy: sources.iter().all(|s| !s.is_stale && !s.is_failing),
        sources,
    })
}

/// Aggregate enabled sync source health for the HTTP `/health` endpoint.
pub fn load_sync_health_summary(
    conn: &Connection,
    max_stale_minutes: i64,
) -> rusqlite::Result<SyncHealthSummary> {
    let report = load_health_report(conn, max_stale_minutes, 1)?;
    let enabled_sources = report.sources.len() as i64;
    let stale_sources = report.sources.iter().filter(|s| s.is_stale).count() as i64;
    let failing_sources = report.sources.iter().filter(|s| s.is_failing).count() as i64;
    let latest_synced_at = report
        .sources
        .iter()
        .filter_map(|s| s.last_synced_at.as_deref())
        .max_by(|a, b| {
            match (
                DateTime::parse_from_rfc3339(a),
                DateTime::parse_from_rfc3339(b),
            ) {
                (Ok(da), Ok(db)) => da.cmp(&db),
                _ => a.cmp(b),
            }
        })
        .map(str::to_owned);

    Ok(SyncHealthSummary {
        enabled_sources,
        stale_sources,
        failing_sources,
        latest_synced_at,
    })
}

fn resolve_merged_did(
    conn: &Connection,
    did: String,
    merged_into: Option<String>,
) -> rusqlite::Result<String> {
    if let Some(target_did) = merged_into
        && target_did != did
        && let Some(canonical) = conn
            .query_row(
                "SELECT did FROM users WHERE did = ?1 AND lifecycle_state <> 'deactivated'",
                params![target_did],
                |r| r.get::<_, String>(0),
            )
            .optional()?
    {
        return Ok(canonical);
    }
    Ok(did)
}

fn resolve_actor_did_direct(conn: &Connection, did: &str) -> rusqlite::Result<Option<String>> {
    let Some((found_did, merged_into)) = conn
        .query_row(
            "SELECT did, merged_into_did FROM users
             WHERE did = ?1 AND lifecycle_state <> 'deactivated'",
            params![did],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?
    else {
        return Ok(None);
    };
    resolve_merged_did(conn, found_did, merged_into).map(Some)
}

/// Resolve an actor identifier (DID, current handle, historical `handle_aliases`, or `did_aliases`)
/// to its canonical non-deactivated DID, following `merged_into_did`.
pub fn resolve_actor_did(conn: &Connection, actor: &str) -> rusqlite::Result<Option<String>> {
    if let Some((did, merged_into)) = conn
        .query_row(
            "SELECT did, merged_into_did FROM users
             WHERE (did = ?1 OR lower(handle) = lower(?1)) AND lifecycle_state <> 'deactivated'",
            params![actor],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()?
    {
        return resolve_merged_did(conn, did, merged_into).map(Some);
    }

    if let Some(did) = conn
        .query_row(
            "SELECT did FROM handle_aliases WHERE lower(old_handle) = lower(?1)",
            params![actor],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return resolve_actor_did_direct(conn, &did);
    }

    if let Some(canonical_did) = conn
        .query_row(
            "SELECT canonical_did FROM did_aliases WHERE old_did = ?1",
            params![actor],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return resolve_actor_did_direct(conn, &canonical_did);
    }

    Ok(None)
}

/// Resolve an `at://` URI across `uri_redirects`, handles, `handle_aliases`, `did_aliases`, and `merged_into_did`.
pub fn try_resolve_at_uri(conn: &Connection, uri: &str) -> rusqlite::Result<String> {
    let redirect = |candidate: &str| {
        conn.query_row(
            "SELECT new_uri FROM uri_redirects WHERE old_uri = ?1",
            [candidate],
            |row| row.get::<_, String>(0),
        )
        .optional()
    };
    if let Some(target) = redirect(uri)? {
        return Ok(target);
    }
    if let Some((actor, tail)) = uri.strip_prefix("at://").and_then(|s| s.split_once('/'))
        && let Some(canonical_did) = resolve_actor_did(conn, actor)?
        && canonical_did != actor
    {
        let candidate = format!("at://{canonical_did}/{tail}");
        return Ok(redirect(&candidate)?.unwrap_or(candidate));
    }
    Ok(uri.to_owned())
}

#[must_use]
pub fn resolve_at_uri(conn: &Connection, uri: &str) -> String {
    try_resolve_at_uri(conn, uri).unwrap_or_else(|_| uri.to_owned())
}
