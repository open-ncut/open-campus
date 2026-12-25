use crate::state::AppState;
use crate::xrpc::{
    bookmark, graph, invite, labeler, migration, misc, moderation, notification, poll, repo,
    server, share, translate,
};
use axum::{
    Router,
    routing::{delete, get, post},
};

pub(super) fn routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/admin/sync/status/all", get(misc::all_sync_status))
        .route("/admin/moderation/reports", get(moderation::list_reports))
        .route("/admin/moderation/appeals", get(moderation::list_appeals))
        .route("/admin/moderation/actions", post(moderation::take_action))
        .route("/admin/moderation/audit", get(moderation::audit))
        .route(
            "/admin/labelers",
            get(labeler::admin_list_labelers).post(labeler::admin_add_labeler),
        )
        .route(
            "/admin/labelers/{did}",
            delete(labeler::admin_remove_labeler),
        )
        .route("/admin/share/stats", get(share::share_stats))
        .route(
            "/admin/notifications/system",
            post(notification::send_system_notice),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::authorize_admin,
        ))
}

pub(super) fn write_routes(state: &AppState) -> Router<AppState> {
    Router::new()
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
        .route(
            "/xrpc/org.openncut.labeler.emitLabels",
            post(labeler::emit_labels),
        )
        .merge(poll::write_routes())
        .merge(share::write_routes())
        .merge(translate::write_routes())
        .merge(invite::authenticated_write_routes())
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_write,
        ))
}

pub(super) fn auth_session_routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/xrpc/com.atproto.server.createSession",
            post(server::create_session),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_auth_session,
        ))
}

/// Endpoints that accept an invite code share one per-IP budget so codes
/// cannot be probed through a less-limited route.
pub(super) fn invite_probe_routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/xrpc/com.atproto.server.createAccount",
            post(server::create_account),
        )
        .route(
            "/xrpc/org.openncut.migration.verifyAndApply",
            post(migration::verify_and_apply),
        )
        .merge(invite::probe_routes())
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_invite_probe,
        ))
}
