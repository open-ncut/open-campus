pub mod actor;
pub(crate) mod auxiliary;
mod blob_thumb;
mod bookmark;
pub(crate) mod chat;
pub(crate) mod discover;
mod draft;
pub mod feed;
mod gemini;
pub mod graph;
pub(crate) mod invite;
pub(crate) mod labeler;
pub mod migration;
pub mod misc;
pub(crate) mod moderation;
pub(crate) mod notification;
pub(crate) mod ota;
mod pagination;
pub(crate) mod poll;
pub(crate) mod post_cleanup;
pub(crate) mod post_features;
pub(crate) mod record_uri;
pub mod repo;
mod routes;
mod search;
pub mod server;
pub(crate) mod share;
mod tags;
pub(crate) mod translate;
mod trends;
mod verification;
mod video;

use crate::state::AppState;
use axum::Router;

pub use crate::error::AppError as XrpcError;
pub type XrpcResult<T> = crate::error::AppResult<T>;

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .merge(routes::admin_routes(&state))
        .merge(routes::rate_limited_writes(&state))
        .merge(routes::public_routes())
        .merge(video::routes(&state))
        .merge(moderation::inbox_routes(&state))
        .merge(notification::routes(&state))
        .merge(chat::routes(&state))
        .merge(draft::routes(&state))
        .merge(server::account_routes(&state))
        .layer(axum::middleware::from_fn(
            crate::labels::accept_labelers_middleware,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::auth::validate_account_session,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::auth::require_login,
        ))
        .layer(axum::middleware::from_fn(crate::security::no_store_xrpc))
        .with_state(state)
}
