use crate::state::AppState;
use crate::xrpc::{labeler, misc};
use axum::{
    Router,
    routing::{get, post},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/health", get(misc::health))
        // Local blobs only. External media is localized by campus-sync.
        .route("/blobs/{cid}", get(misc::serve_blob_path))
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
            get(labeler::get_services),
        )
        .route(
            "/xrpc/com.atproto.label.queryLabels",
            get(labeler::query_labels),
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
