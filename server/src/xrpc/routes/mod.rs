mod actor;
mod admin;
mod feed;
mod identity;
mod misc;
mod repo;

use crate::state::AppState;
use crate::xrpc::{invite, ota, share};
use axum::Router;

pub(super) fn admin_routes(state: &AppState) -> Router<AppState> {
    admin::routes(state).merge(crate::admin::ui_routes(state))
}

pub(super) fn rate_limited_writes(state: &AppState) -> Router<AppState> {
    admin::write_routes(state)
        .merge(admin::auth_session_routes(state))
        .merge(admin::invite_probe_routes(state))
}

pub(super) fn public_routes() -> Router<AppState> {
    Router::new()
        .merge(identity::routes())
        .merge(repo::routes())
        .merge(actor::routes())
        .merge(feed::routes())
        .merge(misc::routes())
        .merge(share::public_routes())
        .merge(invite::read_routes())
        .merge(ota::routes())
}
