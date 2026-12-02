use crate::state::AppState;
use crate::xrpc::actor;
use axum::{
    Router,
    routing::{get, post},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        // app.bsky.actor.*
        .route("/xrpc/app.bsky.actor.getProfile", get(actor::get_profile))
        .route("/xrpc/app.bsky.actor.getProfiles", get(actor::get_profiles))
        .route(
            "/xrpc/app.bsky.actor.getPreferences",
            get(actor::get_preferences),
        )
        .route(
            "/xrpc/app.bsky.actor.putPreferences",
            post(actor::put_preferences),
        )
        .route(
            "/xrpc/app.bsky.actor.searchActors",
            get(actor::search_actors),
        )
        .route(
            "/xrpc/app.bsky.actor.searchActorsTypeahead",
            get(actor::search_actors),
        )
        .route(
            "/xrpc/app.bsky.actor.getSuggestions",
            get(actor::get_suggestions),
        )
        // app.bsky.unspecced suggested users
        .route(
            "/xrpc/app.bsky.unspecced.getSuggestedUsers",
            get(actor::get_suggestions),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getSuggestedUsersForDiscover",
            get(actor::get_suggestions),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getSuggestedUsersForExplore",
            get(actor::get_suggestions),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getSuggestedUsersForSeeMore",
            get(actor::get_suggestions),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getSuggestedOnboardingUsers",
            get(actor::get_suggestions),
        )
}
