pub mod actor;
mod atom;
mod auxiliary;
mod bookmark;
pub(crate) mod chat;
pub(crate) mod discover;
mod draft;
pub mod feed;
pub mod graph;
pub mod migration;
pub mod misc;
mod moderation;
pub(crate) mod notification;
mod pagination;
pub(crate) mod post_features;
mod record_uri;
pub mod repo;
mod search;
pub mod server;
mod tags;
mod trends;
mod video;

use crate::state::AppState;
use axum::{
    Json, Router,
    extract::DefaultBodyLimit,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::json;

#[derive(Debug)]
pub struct XrpcError {
    pub status: StatusCode,
    pub error: &'static str,
    pub message: String,
}

impl XrpcError {
    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::bad_request_with_code("InvalidRequest", msg)
    }

    pub fn bad_request_with_code(error: &'static str, msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            error,
            message: msg.into(),
        }
    }

    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            error: "AuthenticationRequired",
            message: msg.into(),
        }
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            error: "NotFound",
            message: msg.into(),
        }
    }

    pub fn too_many_requests() -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            error: "RateLimitExceeded",
            message: "Write limit reached. Retry in a minute.".into(),
        }
    }

    pub fn service_unavailable(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            error: "ServiceUnavailable",
            message: msg.into(),
        }
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            error: "InternalServerError",
            message: msg.into(),
        }
    }
}

impl From<rusqlite::Error> for XrpcError {
    fn from(error: rusqlite::Error) -> Self {
        tracing::error!(%error, "database operation failed");
        Self::internal("Database operation failed")
    }
}

impl IntoResponse for XrpcError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({
                "error": self.error,
                "message": self.message,
            })),
        )
            .into_response()
    }
}

pub type XrpcResult<T> = Result<T, XrpcError>;

fn admin_routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/admin/sync/status", get(misc::dlxy_sync_status))
        .route("/admin/sync/xym/status", get(misc::xym_sync_status))
        .route("/admin/sync/status/all", get(misc::all_sync_status))
        .route("/admin/moderation/reports", get(moderation::list_reports))
        .route("/admin/moderation/appeals", get(moderation::list_appeals))
        .route("/admin/moderation/actions", post(moderation::take_action))
        .route("/admin/moderation/audit", get(moderation::audit))
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::authorize_admin,
        ))
}

fn rate_limited_writes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/xrpc/com.atproto.server.createAccount",
            post(server::create_account),
        )
        .route(
            "/xrpc/com.atproto.server.createSession",
            post(server::create_session),
        )
        .route(
            "/xrpc/com.atproto.repo.createRecord",
            post(repo::create_record),
        )
        .route(
            "/xrpc/com.atproto.repo.applyWrites",
            post(repo::apply_writes),
        )
        .route(
            "/xrpc/app.bsky.bookmark.createBookmark",
            post(bookmark::create_bookmark),
        )
        .merge(graph::write_routes())
        .route(
            "/xrpc/com.atproto.moderation.createReport",
            post(moderation::create_report),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_write,
        ))
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .merge(admin_routes(&state))
        .merge(rate_limited_writes(&state))
        .merge(repo::routes())
        .merge(video::routes(&state))
        .merge(moderation::inbox_routes(&state))
        .merge(notification::routes(&state))
        .merge(chat::routes(&state))
        .merge(draft::routes(&state))
        .merge(server::account_routes(&state))
        // Self-hosted PLC Directory & DID Web well-known endpoints
        .route("/.well-known/did.json", get(server::serve_well_known_did))
        .route(
            "/.well-known/atproto-did",
            get(server::serve_well_known_atproto_did),
        )
        .route("/plc/{did}", get(server::serve_plc_did_doc))
        .route("/plc/{did}/log", get(server::serve_plc_log))
        // Health & Sync Status (populated externally by campus-sync)
        .route("/health", get(misc::health))
        .route("/feeds/{feed}", get(atom::get))
        // Local blobs only. External media is localized by campus-sync.
        .route("/blobs/{cid}", get(misc::serve_blob_path))
        // com.atproto.server.* & identity.*
        .route(
            "/xrpc/com.atproto.server.describeServer",
            get(server::describe_server),
        )
        .route(
            "/xrpc/com.atproto.server.getSession",
            get(server::get_session),
        )
        .route(
            "/xrpc/com.atproto.server.refreshSession",
            post(server::refresh_session),
        )
        .route(
            "/xrpc/com.atproto.server.deleteSession",
            post(server::delete_session),
        )
        .route(
            "/xrpc/com.atproto.identity.resolveHandle",
            get(server::resolve_handle),
        )
        .route(
            "/xrpc/com.atproto.identity.updateHandle",
            post(server::update_handle),
        )
        .route(
            "/xrpc/com.atproto.server.checkAccountStatus",
            get(server::check_account_status),
        )
        .route(
            "/xrpc/com.atproto.server.deactivateAccount",
            post(server::deactivate_account),
        )
        .route(
            "/xrpc/com.atproto.server.activateAccount",
            post(server::activate_account),
        )
        .route(
            "/xrpc/com.atproto.server.createAppPassword",
            post(server::create_app_password),
        )
        .route(
            "/xrpc/com.atproto.server.listAppPasswords",
            get(server::list_app_passwords),
        )
        .route(
            "/xrpc/com.atproto.server.revokeAppPassword",
            post(server::revoke_app_password),
        )
        // org.openncut.migration.* (dual-platform warm-start claim / merge / opt-out)
        .route(
            "/xrpc/org.openncut.migration.searchShadow",
            get(migration::search_shadow),
        )
        .route(
            "/xrpc/org.openncut.migration.createChallenge",
            post(migration::create_challenge),
        )
        .route(
            "/xrpc/org.openncut.migration.verifyAndApply",
            post(migration::verify_and_apply),
        )
        .route(
            "/xrpc/org.openncut.migration.listBindings",
            get(migration::list_bindings),
        )
        .route(
            "/xrpc/org.openncut.migration.updateSyncMode",
            post(migration::update_sync_mode),
        )
        // com.atproto.repo.* & sync.*
        .route(
            "/xrpc/com.atproto.repo.uploadBlob",
            post(repo::upload_blob).layer(DefaultBodyLimit::max(5 * 1024 * 1024)),
        )
        .route(
            "/xrpc/com.atproto.repo.deleteRecord",
            post(repo::delete_record),
        )
        .route("/xrpc/com.atproto.repo.putRecord", post(repo::put_record))
        .route(
            "/xrpc/com.atproto.repo.describeRepo",
            get(repo::describe_repo),
        )
        .route("/xrpc/com.atproto.repo.getRecord", get(repo::get_record))
        .route(
            "/xrpc/com.atproto.repo.listRecords",
            get(repo::list_records),
        )
        .route("/xrpc/com.atproto.sync.getBlob", get(misc::serve_blob_xrpc))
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
        // app.bsky.feed.*
        .route("/xrpc/app.bsky.feed.getTimeline", get(feed::get_timeline))
        .route("/xrpc/app.bsky.feed.getFeed", get(feed::get_feed))
        .route(
            "/xrpc/app.bsky.feed.getFeedGenerator",
            get(feed::get_feed_generator),
        )
        .route(
            "/xrpc/app.bsky.feed.getFeedGenerators",
            get(feed::get_feed_generators),
        )
        .route(
            "/xrpc/app.bsky.feed.getSuggestedFeeds",
            get(feed::get_suggested_feeds),
        )
        .route(
            "/xrpc/app.bsky.feed.getAuthorFeed",
            get(feed::activity::author_feed),
        )
        .route(
            "/xrpc/app.bsky.feed.getPostThread",
            get(feed::get_post_thread),
        )
        .route("/xrpc/app.bsky.feed.getPosts", get(feed::get_posts))
        .route("/xrpc/app.bsky.feed.getLikes", get(feed::get_likes))
        .route(
            "/xrpc/app.bsky.feed.getRepostedBy",
            get(feed::get_reposted_by),
        )
        .route(
            "/xrpc/app.bsky.feed.getActorLikes",
            get(feed::get_actor_likes),
        )
        .route("/xrpc/app.bsky.feed.searchPosts", get(search::search_posts))
        .route(
            "/xrpc/app.bsky.feed.searchPostsV2",
            get(search::search_posts_v2),
        )
        .route(
            "/xrpc/app.bsky.feed.getActorFeeds",
            get(feed::extras::actor_feeds),
        )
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
        .route(
            "/xrpc/app.bsky.feed.getListFeed",
            get(feed::extras::list_feed),
        )
        .route("/xrpc/app.bsky.feed.getQuotes", get(feed::extras::quotes))
        .route(
            "/xrpc/app.bsky.feed.describeFeedGenerator",
            get(feed::extras::describe),
        )
        .route(
            "/xrpc/app.bsky.feed.getFeedSkeleton",
            get(feed::extras::skeleton),
        )
        .merge(graph::routes())
        .route(
            "/xrpc/app.bsky.ageassurance.getConfig",
            get(misc::age_assurance_config),
        )
        .route(
            "/xrpc/app.bsky.ageassurance.getState",
            get(misc::age_assurance_state),
        )
        .route(
            "/xrpc/app.bsky.bookmark.getBookmarks",
            get(bookmark::get_bookmarks),
        )
        .route(
            "/xrpc/app.bsky.bookmark.deleteBookmark",
            post(bookmark::delete_bookmark),
        )
        .route("/xrpc/app.bsky.feed.sendInteractions", post(misc::empty_ok))
        .route(
            "/xrpc/app.bsky.labeler.getServices",
            get(misc::get_labeler_services),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getConfig",
            get(misc::unspecced_config),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getTrendingTopics",
            get(trends::get_topics),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getTrends",
            get(trends::get_trends),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getPopularFeedGenerators",
            get(feed::get_suggested_feeds),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getSuggestedFeeds",
            get(feed::get_suggested_feeds),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getAgeAssuranceState",
            get(misc::unspecced_age_assurance),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getPostThreadV2",
            get(feed::get_post_thread_v2),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getPostThreadOtherV2",
            get(feed::get_post_thread_other_v2),
        )
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::auth::validate_account_session,
        ))
        .with_state(state)
}
