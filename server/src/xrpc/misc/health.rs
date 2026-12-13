use crate::state::AppState;
use axum::{Json, extract::State, http::StatusCode, response::IntoResponse};
use campus_core::db::{SyncHealthSummary, load_sync_health_summary};
use serde::Serialize;

#[derive(Serialize)]
struct Health {
    status: &'static str,
    service: &'static str,
    db: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    sync: Option<SyncHealthSummary>,
}

pub async fn health(State(state): State<AppState>) -> impl IntoResponse {
    let stale_minutes = state.config.sync_stale_minutes;
    let report = state
        .db
        .read(move |conn| Ok(load_sync_health_summary(conn, stale_minutes)?))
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
