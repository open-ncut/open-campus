pub mod actor;
pub mod feed;
pub mod graph;
pub mod migration;
pub mod misc;
pub mod repo;
pub mod server;

use crate::state::AppState;
use axum::{
    Json, Router,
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
        Self {
            status: StatusCode::BAD_REQUEST,
            error: "InvalidRequest",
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

    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            error: "InternalServerError",
            message: msg.into(),
        }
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

pub fn build_router(state: AppState) -> Router {
    Router::new()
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
        .route("/admin/sync/status", get(misc::dlxy_sync_status))
        .route("/admin/sync/xym/status", get(misc::xym_sync_status))
        .route("/admin/sync/status/all", get(misc::all_sync_status))
        // Local blobs only. External media is localized by campus-sync.
        .route("/blobs/{cid}", get(misc::serve_blob_path))
        // com.atproto.server.* & identity.*
        .route(
            "/xrpc/com.atproto.server.describeServer",
            get(server::describe_server),
        )
        .route(
            "/xrpc/com.atproto.server.createAccount",
            post(server::create_account),
        )
        .route(
            "/xrpc/com.atproto.server.createSession",
            post(server::create_session),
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
        .route("/xrpc/com.atproto.repo.uploadBlob", post(repo::upload_blob))
        .route(
            "/xrpc/com.atproto.repo.createRecord",
            post(repo::create_record),
        )
        .route(
            "/xrpc/com.atproto.repo.deleteRecord",
            post(repo::delete_record),
        )
        .route("/xrpc/com.atproto.repo.putRecord", post(repo::put_record))
        .route("/xrpc/com.atproto.repo.getRecord", get(repo::get_record))
        .route(
            "/xrpc/com.atproto.repo.listRecords",
            get(repo::list_records),
        )
        .route(
            "/xrpc/com.atproto.repo.applyWrites",
            post(repo::apply_writes),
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
            get(feed::get_author_feed),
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
        .route("/xrpc/app.bsky.feed.searchPosts", get(feed::search_posts))
        .route(
            "/xrpc/app.bsky.feed.getActorFeeds",
            get(feed::get_actor_feeds),
        )
        // app.bsky.graph.*
        .route("/xrpc/app.bsky.graph.getFollows", get(graph::get_follows))
        .route(
            "/xrpc/app.bsky.graph.getFollowers",
            get(graph::get_followers),
        )
        .route("/xrpc/app.bsky.graph.getLists", get(graph::empty_lists))
        .route("/xrpc/app.bsky.graph.getMutes", get(graph::empty_mutes))
        .route("/xrpc/app.bsky.graph.getBlocks", get(graph::empty_blocks))
        .route(
            "/xrpc/app.bsky.graph.getSuggestedFollowsByActor",
            get(graph::empty_suggestions),
        )
        .route(
            "/xrpc/app.bsky.graph.getActorStarterPacks",
            get(graph::empty_starter_packs),
        )
        // app.bsky.notification.*, labeler.*, unspecced.*
        .route(
            "/xrpc/app.bsky.notification.getUnreadCount",
            get(misc::get_unread_count),
        )
        .route(
            "/xrpc/app.bsky.notification.listNotifications",
            get(misc::list_notifications),
        )
        .route(
            "/xrpc/app.bsky.notification.updateSeen",
            post(misc::update_seen),
        )
        .route(
            "/xrpc/app.bsky.notification.getPreferences",
            get(misc::notification_preferences),
        )
        .route(
            "/xrpc/app.bsky.notification.putPreferencesV2",
            post(misc::notification_preferences),
        )
        .route(
            "/xrpc/app.bsky.notification.getGroupedNotifications",
            get(misc::get_grouped_notifications),
        )
        .route(
            "/xrpc/app.bsky.ageassurance.getConfig",
            get(misc::age_assurance_config),
        )
        .route(
            "/xrpc/app.bsky.ageassurance.getState",
            get(misc::age_assurance_state),
        )
        .route("/xrpc/app.bsky.draft.getDrafts", get(misc::empty_drafts))
        .route(
            "/xrpc/app.bsky.bookmark.getBookmarks",
            get(misc::empty_bookmarks),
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
            get(misc::unspecced_trending),
        )
        .route(
            "/xrpc/app.bsky.unspecced.getTrends",
            get(misc::unspecced_trends),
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
        .with_state(state)
}
