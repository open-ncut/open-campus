mod auth;
mod cid;
mod config;
mod db;
mod state;
mod sync;
mod views;
mod xrpc;

use crate::config::Config;
use crate::db::Db;
use crate::state::AppState;
use crate::sync::dlxy::run_dlxy_sync_once;
use std::net::SocketAddr;
use std::time::Duration;
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::{info, warn};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "open_campus_server=info,tower_http=info".into()),
        )
        .init();

    let cfg = Config::from_env();
    let db = Db::open(&cfg.db_path).expect("failed to open SQLite database");
    let state = AppState::new(cfg.clone(), db.clone());

    if cfg.dlxy_enabled {
        let sync_db = db.clone();
        let sync_cfg = cfg.clone();
        tokio::spawn(async move {
            info!("Starting initial dlxy-reader sync...");
            match run_dlxy_sync_once(
                sync_db.clone(),
                sync_cfg.clone(),
                sync_cfg.dlxy_initial_pages,
            )
            .await
            {
                Ok(r) => info!(
                    "Initial dlxy sync done: fetched={}, posts={}, comments={}",
                    r.posts_fetched, r.posts_upserted, r.comments_upserted
                ),
                Err(e) => warn!("Initial dlxy sync failed (will retry later): {e}"),
            }

            let mut interval = tokio::time::interval(Duration::from_secs(
                sync_cfg.dlxy_sync_interval_secs.max(30),
            ));
            interval.tick().await;
            loop {
                interval.tick().await;
                match run_dlxy_sync_once(sync_db.clone(), sync_cfg.clone(), 1).await {
                    Ok(r) => info!(
                        "Periodic dlxy sync: fetched={}, posts={}, comments={}",
                        r.posts_fetched, r.posts_upserted, r.comments_upserted
                    ),
                    Err(e) => warn!("Periodic dlxy sync failed: {e}"),
                }
            }
        });
    }

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let app = xrpc::build_router(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    let addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port)
        .parse()
        .expect("invalid listen address");
    info!(
        "Open Campus XRPC server listening on http://{addr} (public_url={}, domain={})",
        cfg.public_url, cfg.domain
    );

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind TCP listener");
    axum::serve(listener, app).await.expect("server error");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    async fn json_body(res: axum::response::Response) -> Value {
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn end_to_end_xrpc_mvp_flow() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        let db = Db::open_in_memory().unwrap();
        let state = AppState::new(cfg, db);
        let app = xrpc::build_router(state);

        // 1. describeServer
        let res = app
            .clone()
            .oneshot(
                Request::get("/xrpc/com.atproto.server.describeServer")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = json_body(res).await;
        assert_eq!(body["availableUserDomains"][0], ".campus.local");

        // 2. createAccount
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": "alice.campus.local",
                            "email": "alice@campus.local",
                            "password": "password123"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let acct = json_body(res).await;
        let token = acct["accessJwt"].as_str().unwrap().to_string();
        let did = acct["did"].as_str().unwrap().to_string();

        // 3. uploadBlob
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.uploadBlob")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "image/png")
                    .body(Body::from(vec![1u8, 2, 3, 4]))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let blob_resp = json_body(res).await;
        let blob_cid = blob_resp["blob"]["ref"]["$link"].as_str().unwrap();

        // 4. createRecord (post with image)
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.createRecord")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did,
                            "collection": "app.bsky.feed.post",
                            "record": {
                                "$type": "app.bsky.feed.post",
                                "text": "Hello Open Campus!",
                                "embed": {
                                    "$type": "app.bsky.embed.images",
                                    "images": [{
                                        "alt": "test pic",
                                        "image": { "$type": "blob", "ref": { "$link": blob_cid } }
                                    }]
                                }
                            }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let post_resp = json_body(res).await;
        let post_uri = post_resp["uri"].as_str().unwrap().to_string();
        let post_cid = post_resp["cid"].as_str().unwrap().to_string();

        // 5. like the post
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.createRecord")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did,
                            "collection": "app.bsky.feed.like",
                            "record": {
                                "subject": { "uri": post_uri, "cid": post_cid }
                            }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        // 6. getTimeline & verify likeCount == 1 and image embed
        let res = app
            .clone()
            .oneshot(
                Request::get("/xrpc/app.bsky.feed.getTimeline")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let tl = json_body(res).await;
        assert_eq!(tl["feed"].as_array().unwrap().len(), 1);
        assert_eq!(tl["feed"][0]["post"]["likeCount"], 1);
        assert_eq!(
            tl["feed"][0]["post"]["embed"]["$type"],
            "app.bsky.embed.images#view"
        );

        // 7. create a reply to the post
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.createRecord")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did,
                            "collection": "app.bsky.feed.post",
                            "record": {
                                "$type": "app.bsky.feed.post",
                                "text": "First reply!",
                                "reply": {
                                    "root": { "uri": post_uri, "cid": post_cid },
                                    "parent": { "uri": post_uri, "cid": post_cid }
                                }
                            }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let reply_resp = json_body(res).await;
        let reply_uri = reply_resp["uri"].as_str().unwrap().to_string();

        // 8. getPostThreadV2 using handle-based AT-URI (as sent by web PostThread screen)
        let rkey = post_uri.rsplit('/').next().unwrap();
        let handle_uri = format!("at://alice.campus.local/app.bsky.feed.post/{rkey}");
        let res = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/xrpc/app.bsky.unspecced.getPostThreadV2?anchor={handle_uri}&below=6&branchingFactor=10&sort=oldest"
                ))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let thread_v2 = json_body(res).await;
        assert_eq!(thread_v2["hasOtherReplies"], false);
        let items = thread_v2["thread"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["uri"], post_uri);
        assert_eq!(items[0]["depth"], 0);
        assert_eq!(
            items[0]["value"]["$type"],
            "app.bsky.unspecced.defs#threadItemPost"
        );
        assert_eq!(items[0]["value"]["moreReplies"], 0);
        assert_eq!(items[1]["uri"], reply_uri);
        assert_eq!(items[1]["depth"], 1);

        // 9. getPostThreadV2 anchored on reply includes parent at depth -1
        let res = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/xrpc/app.bsky.unspecced.getPostThreadV2?anchor={reply_uri}"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let reply_thread = json_body(res).await;
        let reply_items = reply_thread["thread"].as_array().unwrap();
        assert_eq!(reply_items.len(), 2);
        assert_eq!(reply_items[0]["uri"], post_uri);
        assert_eq!(reply_items[0]["depth"], -1);
        assert_eq!(reply_items[1]["uri"], reply_uri);
        assert_eq!(reply_items[1]["depth"], 0);

        // 10. getPostThreadV2 for missing post returns threadItemNotFound
        let res = app
            .clone()
            .oneshot(
                Request::get(
                    "/xrpc/app.bsky.unspecced.getPostThreadV2?anchor=at://alice.campus.local/app.bsky.feed.post/missing",
                )
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let missing = json_body(res).await;
        assert_eq!(
            missing["thread"][0]["value"]["$type"],
            "app.bsky.unspecced.defs#threadItemNotFound"
        );

        // 11. getPostThreadOtherV2 returns empty thread
        let res = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/xrpc/app.bsky.unspecced.getPostThreadOtherV2?anchor={post_uri}"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let other = json_body(res).await;
        assert_eq!(other["thread"].as_array().unwrap().len(), 0);
    }
}
