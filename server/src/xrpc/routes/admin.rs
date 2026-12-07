use crate::state::AppState;
use crate::xrpc::{bookmark, graph, invite, misc, moderation, poll, repo, server, share};
use axum::{
    Router,
    routing::{get, post},
};

pub(super) fn routes(state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/admin/sync/status", get(misc::dlxy_sync_status))
        .route("/admin/sync/xym/status", get(misc::xym_sync_status))
        .route("/admin/sync/status/all", get(misc::all_sync_status))
        .route("/admin/moderation/reports", get(moderation::list_reports))
        .route("/admin/moderation/appeals", get(moderation::list_appeals))
        .route("/admin/moderation/actions", post(moderation::take_action))
        .route("/admin/moderation/audit", get(moderation::audit))
        .route("/admin/share/stats", get(share::share_stats))
        .route("/admin/invites/issue", post(invite::admin_issue))
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::authorize_admin,
        ))
}

pub(super) fn write_routes(state: &AppState) -> Router<AppState> {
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
        .merge(poll::write_routes())
        .merge(share::write_routes())
        .merge(invite::write_routes())
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_write,
        ))
}
