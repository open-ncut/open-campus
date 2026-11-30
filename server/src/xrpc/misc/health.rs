use crate::state::AppState;
use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use rusqlite::Connection;
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncHealth {
    enabled_sources: usize,
    stale_sources: usize,
    failing_sources: usize,
    latest_synced_at: Option<String>,
}

impl SyncHealth {
    fn load(conn: &Connection, stale_minutes: i64) -> rusqlite::Result<Self> {
        conn.query_row("SELECT 1", [], |_| Ok(()))?;
        conn.query_row(
            "WITH enabled AS (
                SELECT st.last_synced_at, st.last_error,
                       (SELECT status FROM sync_runs WHERE source_key = s.source_key
                        ORDER BY id DESC LIMIT 1) AS latest_status
                FROM sync_sources s LEFT JOIN sync_state st ON st.source = s.source_key
                WHERE s.enabled = 1
             )
             SELECT count(*),
                    count(*) FILTER (WHERE julianday(last_synced_at) IS NULL OR
                        julianday(last_synced_at) < julianday('now') - ?1 / 1440.0),
                    count(*) FILTER (WHERE length(last_error) > 0 OR latest_status != 'ok'),
                    (SELECT last_synced_at FROM enabled ORDER BY julianday(last_synced_at) DESC LIMIT 1)
             FROM enabled",
            [stale_minutes],
            |row| {
                Ok(Self {
                    enabled_sources: row.get(0)?,
                    stale_sources: row.get(1)?,
                    failing_sources: row.get(2)?,
                    latest_synced_at: row.get(3)?,
                })
            },
        )
    }
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    service: &'static str,
    db: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sync: Option<SyncHealth>,
}

pub async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let report = state
        .db
        .read(move |conn| Ok(SyncHealth::load(conn, state.config.sync_stale_minutes)?))
        .await;
    let (http, status, db, sync) = match report {
        Ok(sync) => {
            let degraded = sync.stale_sources > 0 || sync.failing_sources > 0;
            (
                StatusCode::OK,
                if degraded { "degraded" } else { "ok" },
                "ok",
                Some(sync),
            )
        }
        Err(_) => (StatusCode::SERVICE_UNAVAILABLE, "error", "error", None),
    };
    (
        http,
        Json(Health {
            status,
            service: "open-campus",
            db,
            sync,
        }),
    )
}
