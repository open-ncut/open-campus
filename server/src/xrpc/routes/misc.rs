use crate::state::AppState;
use crate::xrpc::{atom, misc};
use axum::{
    Router,
    routing::{get, post},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        // Health & Sync status (populated externally by campus-sync)
        .route("/health", get(misc::health))
        .route("/feeds/{feed}", get(atom::get))
        // Local blobs only. External media is localized by campus-sync.
        .route("/blobs/{cid}", get(misc::serve_blob_path))
        // Lightweight app.bsky surfaces served by the closed server.
        .route(
            "/xrpc/app.bsky.ageassurance.getConfig",
            get(misc::age_assurance_config),
        )
        .route(
            "/xrpc/app.bsky.ageassurance.getState",
            get(misc::age_assurance_state),
        )
        .route(
            "/xrpc/app.bsky.labeler.getServices",
            get(misc::get_labeler_services),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getConfig",
            get(misc::unspecced_config),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getAgeAssuranceState",
            get(misc::unspecced_age_assurance),
        )
        .route("/xrpc/app.bsky.feed.sendInteractions", post(misc::empty_ok))
}
