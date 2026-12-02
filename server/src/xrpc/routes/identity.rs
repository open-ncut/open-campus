use crate::state::AppState;
use crate::xrpc::{migration, server};
use axum::{
    Router,
    routing::{get, post},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        // Self-hosted PLC Directory & DID Web well-known endpoints
        .route("/.well-known/did.json", get(server::serve_well_known_did))
        .route(
            "/.well-known/atproto-did",
            get(server::serve_well_known_atproto_did),
        )
        .route("/plc/{did}", get(server::serve_plc_did_doc))
        .route("/plc/{did}/log", get(server::serve_plc_log))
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
}
