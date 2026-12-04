pub(crate) mod sync;

use axum::Router;
use open_campus_server::{config::Config, db::Db, state::AppState, xrpc};
use serde_json::Value;

pub(crate) fn test_config() -> Config {
    let mut cfg = Config::from_env();
    cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
    cfg
}

pub(crate) fn test_app() -> Router {
    test_app_with_db().0
}

pub(crate) fn test_app_with_db() -> (Router, Db) {
    let cfg = test_config();
    let db = Db::open_in_memory().unwrap();
    let app = xrpc::build_router(AppState::new(cfg, db.clone()));
    (app, db)
}

pub(crate) async fn json_body(res: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}
