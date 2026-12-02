use crate::state::AppState;
use crate::xrpc::{misc, repo};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{get, post},
};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .merge(repo::routes())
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
}
