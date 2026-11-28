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
use crate::sync::xym::run_xym_sync_once;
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
    if cfg.jwt_secret == crate::config::DEFAULT_JWT_SECRET {
        warn!("Using default OPEN_CAMPUS_JWT_SECRET; set a strong secret in production!");
    }
    if cfg.admin_token.is_none() {
        warn!(
            "OPEN_CAMPUS_ADMIN_TOKEN is not set; /admin/sync/dlxy and /admin/sync/xym are unauthenticated!"
        );
    }
    let db = Db::open(&cfg.db_path).expect("failed to open SQLite database");
    migrate_proxy_avatars(&db, &cfg);
    let state = AppState::new(cfg.clone(), db.clone());

    if cfg.dlxy_enabled {
        let sync_db = db.clone();
        let sync_cfg = cfg.clone();
        let sync_lock = state.dlxy_sync_lock.clone();
        tokio::spawn(async move {
            {
                let _guard = sync_lock.lock().await;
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
            }

            let mut interval = tokio::time::interval(Duration::from_secs(
                sync_cfg.dlxy_sync_interval_secs.max(30),
            ));
            interval.tick().await;
            loop {
                interval.tick().await;
                let _guard = sync_lock.lock().await;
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

    if cfg.xym_enabled {
        let sync_db = db.clone();
        let sync_cfg = cfg.clone();
        let sync_lock = state.xym_sync_lock.clone();
        tokio::spawn(async move {
            {
                let _guard = sync_lock.lock().await;
                info!("Starting initial xym-reader sync...");
                match run_xym_sync_once(
                    sync_db.clone(),
                    sync_cfg.clone(),
                    sync_cfg.xym_initial_pages,
                )
                .await
                {
                    Ok(r) => info!(
                        "Initial xym sync done: fetched={}, posts={}, comments={}",
                        r.posts_fetched, r.posts_upserted, r.comments_upserted
                    ),
                    Err(e) => warn!("Initial xym sync failed (will retry later): {e}"),
                }
            }

            let mut interval =
                tokio::time::interval(Duration::from_secs(sync_cfg.xym_sync_interval_secs.max(30)));
            interval.tick().await;
            loop {
                interval.tick().await;
                let _guard = sync_lock.lock().await;
                match run_xym_sync_once(sync_db.clone(), sync_cfg.clone(), 1).await {
                    Ok(r) => info!(
                        "Periodic xym sync: fetched={}, posts={}, comments={}",
                        r.posts_fetched, r.posts_upserted, r.comments_upserted
                    ),
                    Err(e) => warn!("Periodic xym sync failed: {e}"),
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

fn migrate_proxy_avatars(db: &Db, cfg: &Config) {
    db.with_conn_mut(|conn| {
        let rows: Vec<(String, String)> = match conn.prepare(
            "SELECT did, avatar_url FROM users WHERE avatar_url LIKE '%/proxy/image?url=%'",
        ) {
            Ok(mut stmt) => stmt
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .ok()
                .map(|it| it.filter_map(Result::ok).collect())
                .unwrap_or_default(),
            Err(_) => return,
        };

        let mut updated = 0usize;
        for (did, avatar_url) in rows {
            let Ok(parsed) = reqwest::Url::parse(&avatar_url) else {
                continue;
            };
            let raw_url = parsed
                .query_pairs()
                .find(|(k, _)| k == "url")
                .map(|(_, v)| v.into_owned());
            let Some(raw_url) = raw_url else {
                continue;
            };
            let signed_url = cfg.proxy_image_url(&raw_url);
            if signed_url != avatar_url
                && conn
                    .execute(
                        "UPDATE users SET avatar_url = ?1 WHERE did = ?2",
                        rusqlite::params![signed_url, did],
                    )
                    .is_ok()
            {
                updated += 1;
            }
        }
        if updated > 0 {
            info!("Re-signed {updated} legacy proxy avatar URLs");
        }
    });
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

    #[tokio::test]
    async fn apply_writes_and_v139_endpoints_smoke() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        let db = Db::open_in_memory().unwrap();
        let state = AppState::new(cfg, db);
        let app = xrpc::build_router(state);

        // Create account
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": "smoke.campus.local",
                            "email": "smoke@campus.local",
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

        // applyWrites: create post + threadgate + update profile
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.applyWrites")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did,
                            "validate": true,
                            "writes": [
                                {
                                    "$type": "com.atproto.repo.applyWrites#create",
                                    "collection": "app.bsky.feed.post",
                                    "rkey": "3ksmoke000001",
                                    "value": {
                                        "$type": "app.bsky.feed.post",
                                        "text": "Posted via applyWrites!"
                                    }
                                },
                                {
                                    "$type": "com.atproto.repo.applyWrites#create",
                                    "collection": "app.bsky.feed.threadgate",
                                    "rkey": "3ksmoke000001",
                                    "value": {
                                        "$type": "app.bsky.feed.threadgate"
                                    }
                                },
                                {
                                    "$type": "com.atproto.repo.applyWrites#update",
                                    "collection": "app.bsky.actor.profile",
                                    "rkey": "self",
                                    "value": {
                                        "$type": "app.bsky.actor.profile",
                                        "displayName": "Smoke Tester"
                                    }
                                }
                            ]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let aw = json_body(res).await;
        let results = aw["results"].as_array().unwrap();
        assert_eq!(results.len(), 3);
        assert_eq!(
            results[0]["$type"],
            "com.atproto.repo.applyWrites#createResult"
        );
        assert_eq!(
            results[2]["$type"],
            "com.atproto.repo.applyWrites#updateResult"
        );

        // Verify post appears in timeline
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
        assert_eq!(
            tl["feed"][0]["post"]["record"]["text"],
            "Posted via applyWrites!"
        );
        assert_eq!(
            tl["feed"][0]["post"]["author"]["displayName"],
            "Smoke Tester"
        );

        // applyWrites: delete post
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.applyWrites")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did,
                            "writes": [{
                                "$type": "com.atproto.repo.applyWrites#delete",
                                "collection": "app.bsky.feed.post",
                                "rkey": "3ksmoke000001"
                            }]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let del = json_body(res).await;
        assert_eq!(
            del["results"][0]["$type"],
            "com.atproto.repo.applyWrites#deleteResult"
        );

        // Smoke-check v1.139 social-app endpoints
        for path in [
            "/xrpc/app.bsky.ageassurance.getConfig",
            "/xrpc/app.bsky.ageassurance.getState",
            "/xrpc/app.bsky.notification.getGroupedNotifications",
            "/xrpc/app.bsky.unspecced.getTrends",
            "/xrpc/app.bsky.unspecced.getSuggestedFeeds",
            "/xrpc/app.bsky.draft.getDrafts",
            "/xrpc/app.bsky.bookmark.getBookmarks",
        ] {
            let res = app
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK, "GET {path} failed");
        }

        // SSRF guard on /proxy/image
        for blocked in [
            "http://127.0.0.1:3000/health",
            "http://localhost/secret",
            "http://192.168.1.1/a.jpg",
            "file:///etc/passwd",
        ] {
            let url = format!("/proxy/image?url={}", urlencoding::encode(blocked));
            let res = app
                .clone()
                .oneshot(Request::get(&url).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                StatusCode::BAD_REQUEST,
                "expected 400 for blocked proxy URL {blocked}"
            );
        }
    }

    #[tokio::test]
    async fn dlxy_ingest_to_xrpc_pipeline_smoke() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        let db = Db::open_in_memory().unwrap();

        let dlxy_posts = vec![dlxy_reader::Post {
            id: "9001".into(),
            author: "匿名同学A".into(),
            author_id: None,
            author_avatar: Some("https://file.dolacc.com/avatar.jpg".into()),
            title: Some("失物招领".into()),
            topic_id: Some(1),
            content: "图书馆三楼捡到校园卡".into(),
            tags: vec!["失物招领".into()],
            images: vec!["https://file.dolacc.com/card.jpg".into()],
            created_at: chrono::Utc::now(),
            updated_at: None,
            is_pinned: false,
            like_count: 3,
            hot: 10,
            fresh_key: 1,
            comment_count: 2,
            comments: vec![
                dlxy_reader::Comment {
                    id: "9101".into(),
                    post_id: "9001".into(),
                    parent_id: None,
                    reply_to: None,
                    author: "匿名同学B".into(),
                    content: "帮顶".into(),
                    like_count: 1,
                    images: vec![],
                    created_at: chrono::Utc::now(),
                },
                dlxy_reader::Comment {
                    id: "9102".into(),
                    post_id: "9001".into(),
                    parent_id: Some("9101".into()),
                    reply_to: Some("匿名同学B".into()),
                    author: "匿名同学C".into(),
                    content: "已联系失主".into(),
                    like_count: 0,
                    images: vec![],
                    created_at: chrono::Utc::now(),
                },
            ],
        }];

        let report = crate::sync::dlxy::ingest_dlxy_posts(&db, &cfg, &dlxy_posts, vec![]);
        assert_eq!(report.posts_upserted, 1);
        assert_eq!(report.comments_upserted, 2);

        let state = AppState::new(cfg, db);
        let app = xrpc::build_router(state);

        // 1. campus-wall feed returns the synced post with proxied image & 1 direct reply (nested comment is under 9101)
        let feed_uri =
            urlencoding::encode("at://did:web:campus.local/app.bsky.feed.generator/campus-wall");
        let res = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/xrpc/app.bsky.feed.getFeed?feed={feed_uri}&limit=10"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let wall = json_body(res).await;
        let items = wall["feed"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        let post = &items[0]["post"];
        assert_eq!(post["replyCount"], 1);
        assert_eq!(post["likeCount"], 3);
        assert!(
            post["embed"]["images"][0]["fullsize"]
                .as_str()
                .unwrap()
                .contains("/proxy/image?url=")
        );

        // 2. getPostThreadV2 with handle-based URI returns root + nested 2 comments (depths 0, 1, 2) with 3 distinct author DIDs
        let handle = post["author"]["handle"].as_str().unwrap();
        let raw_handle_uri = format!("at://{handle}/app.bsky.feed.post/dlxy9001");
        let handle_uri = urlencoding::encode(&raw_handle_uri);
        let res = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/xrpc/app.bsky.unspecced.getPostThreadV2?anchor={handle_uri}"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let thread = json_body(res).await;
        let t_items = thread["thread"].as_array().unwrap();
        assert_eq!(t_items.len(), 3);
        assert_eq!(t_items[0]["depth"], 0);
        assert_eq!(t_items[1]["depth"], 1);
        assert_eq!(t_items[2]["depth"], 2);
        let author_dids: std::collections::HashSet<&str> = t_items
            .iter()
            .map(|it| it["value"]["post"]["author"]["did"].as_str().unwrap())
            .collect();
        assert_eq!(
            author_dids.len(),
            3,
            "root post and 2 anonymous comments must have 3 distinct DIDs"
        );
    }

    #[tokio::test]
    async fn get_post_thread_v2_returns_all_top_level_replies_with_branching_factor_1() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        let db = Db::open_in_memory().unwrap();
        let state = AppState::new(cfg, db);
        let app = xrpc::build_router(state);

        // Create account
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": "threader.campus.local",
                            "email": "threader@campus.local",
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

        // Create root post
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
                                "text": "Root post with many comments"
                            }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let root = json_body(res).await;
        let root_uri = root["uri"].as_str().unwrap().to_string();
        let root_cid = root["cid"].as_str().unwrap().to_string();

        // Create 15 top-level replies; keep first reply's uri/cid for nested sub-replies
        let mut first_reply = None;
        for i in 0..15 {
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
                                    "text": format!("Top-level reply #{i}"),
                                    "reply": {
                                        "root": { "uri": root_uri, "cid": root_cid },
                                        "parent": { "uri": root_uri, "cid": root_cid }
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
            let r = json_body(res).await;
            if first_reply.is_none() {
                first_reply = Some((
                    r["uri"].as_str().unwrap().to_string(),
                    r["cid"].as_str().unwrap().to_string(),
                ));
            }
        }

        // Add 3 nested replies under the first top-level reply
        let (first_uri, first_cid) = first_reply.unwrap();
        for j in 0..3 {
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
                                    "text": format!("Nested reply #{j}"),
                                    "reply": {
                                        "root": { "uri": root_uri, "cid": root_cid },
                                        "parent": { "uri": first_uri, "cid": first_cid }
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
        }

        // Linear view params sent by social-app: below=10, branchingFactor=1
        let anchor = urlencoding::encode(&root_uri);
        let res = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/xrpc/app.bsky.unspecced.getPostThreadV2?anchor={anchor}&below=10&branchingFactor=1&sort=oldest"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let thread = json_body(res).await;
        let items = thread["thread"].as_array().unwrap();

        let depth0 = items.iter().filter(|it| it["depth"] == 0).count();
        let depth1 = items.iter().filter(|it| it["depth"] == 1).count();
        let depth2 = items.iter().filter(|it| it["depth"] == 2).count();
        assert_eq!(depth0, 1);
        assert_eq!(
            depth1, 15,
            "all 15 top-level replies must be returned even when branchingFactor=1"
        );
        assert_eq!(
            depth2, 1,
            "branchingFactor=1 must still limit nested sub-replies at depth >= 1"
        );
        let first_item = items
            .iter()
            .find(|it| it["uri"] == first_uri)
            .expect("first reply present");
        assert_eq!(first_item["value"]["moreReplies"], 2);
    }

    #[tokio::test]
    async fn security_and_logic_hardening_regression() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        cfg.admin_token = Some("secret-admin-token".into());
        let db = Db::open_in_memory().unwrap();
        let state = AppState::new(cfg, db);
        let app = xrpc::build_router(state);

        // 1. Handle validation rejects invalid chars and foreign domains
        for bad_handle in [
            "bad/handle.campus.local",
            "alice.bsky.social",
            "..campus.local",
        ] {
            let res = app
                .clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.server.createAccount")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "handle": bad_handle,
                                "password": "password123"
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                StatusCode::BAD_REQUEST,
                "expected 400 for invalid handle {bad_handle}"
            );
        }

        // Create valid user
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": "hardened.campus.local",
                            "email": "hardened@campus.local",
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
        let refresh = acct["refreshJwt"].as_str().unwrap().to_string();
        let did = acct["did"].as_str().unwrap().to_string();

        // 2. Admin sync endpoint requires admin token when configured
        let res = app
            .clone()
            .oneshot(
                Request::post("/admin/sync/dlxy?pages=1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        let res = app
            .clone()
            .oneshot(
                Request::post("/admin/sync/xym?pages=1")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // 3. SSRF guard blocks IPv4-mapped IPv6, IPv6 loopback, and CGNAT
        for blocked in [
            "http://[::ffff:127.0.0.1]/a.jpg",
            "http://[::1]/a.jpg",
            "http://100.64.0.1/a.jpg",
            "http://169.254.169.254/latest/meta-data/",
        ] {
            let url = format!("/proxy/image?url={}", urlencoding::encode(blocked));
            let res = app
                .clone()
                .oneshot(Request::get(&url).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                res.status(),
                StatusCode::BAD_REQUEST,
                "expected 400 for blocked SSRF URL {blocked}"
            );
        }

        // 4. uploadBlob rejects HTML/SVG and serves PNG with nosniff + CSP sandbox
        for bad_mime in ["text/html", "image/svg+xml"] {
            let res = app
                .clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.repo.uploadBlob")
                        .header("authorization", format!("Bearer {token}"))
                        .header("content-type", bad_mime)
                        .body(Body::from("<script>alert(1)</script>"))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        }
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.uploadBlob")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "image/png")
                    .body(Body::from(vec![0x89, b'P', b'N', b'G']))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let blob_cid = json_body(res).await["blob"]["ref"]["$link"]
            .as_str()
            .unwrap()
            .to_string();
        let res = app
            .clone()
            .oneshot(
                Request::get(format!("/blobs/{blob_cid}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers()
                .get("x-content-type-options")
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            res.headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok()),
            Some("sandbox")
        );

        // 5. Repo mismatch is rejected & applyWrites is atomic on failure
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.createRecord")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": "did:plc:someoneelse000000000000",
                            "collection": "app.bsky.feed.post",
                            "record": { "text": "spoofed" }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.applyWrites")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did,
                            "writes": [
                                {
                                    "$type": "com.atproto.repo.applyWrites#create",
                                    "collection": "app.bsky.feed.post",
                                    "rkey": "atomic0000001",
                                    "value": { "text": "Should roll back" }
                                },
                                {
                                    "$type": "com.atproto.repo.applyWrites#update",
                                    "collection": "app.bsky.actor.profile"
                                    // missing rkey & value -> must fail and roll back first write
                                }
                            ]
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let tl = json_body(
            app.clone()
                .oneshot(
                    Request::get("/xrpc/app.bsky.feed.getTimeline")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(tl["feed"].as_array().unwrap().len(), 0);

        // 6. Composite cursor pagination with identical timestamps does not drop posts
        let same_ts = "2026-05-01T12:00:00Z";
        for rkey in ["same000000001", "same000000002"] {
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
                                "rkey": rkey,
                                "record": {
                                    "$type": "app.bsky.feed.post",
                                    "text": format!("Post {rkey}"),
                                    "createdAt": same_ts
                                }
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
        }
        let p1 = json_body(
            app.clone()
                .oneshot(
                    Request::get("/xrpc/app.bsky.feed.getTimeline?limit=1")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(p1["feed"].as_array().unwrap().len(), 1);
        let cursor = p1["cursor"].as_str().expect("cursor expected");
        let p2 = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!(
                        "/xrpc/app.bsky.feed.getTimeline?limit=1&cursor={}",
                        urlencoding::encode(cursor)
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(p2["feed"].as_array().unwrap().len(), 1);
        assert_ne!(p1["feed"][0]["post"]["uri"], p2["feed"][0]["post"]["uri"]);
        assert!(p2.get("cursor").is_none());

        // 7. LIKE wildcard escaping & empty search
        let sp = json_body(
            app.clone()
                .oneshot(
                    Request::get("/xrpc/app.bsky.feed.searchPosts?q=%25")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(sp["posts"].as_array().unwrap().len(), 0);

        // 8. Profile putRecord clears description when omitted
        let _ = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.putRecord")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did,
                            "collection": "app.bsky.actor.profile",
                            "rkey": "self",
                            "record": { "displayName": "H", "description": "initial bio" }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let _ = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.putRecord")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did,
                            "collection": "app.bsky.actor.profile",
                            "rkey": "self",
                            "record": { "displayName": "H" }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let prof = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!("/xrpc/app.bsky.actor.getProfile?actor={did}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert!(prof.get("description").is_none());

        // 9. refreshSession rotates old refresh token & deleteSession revokes access token
        let rf_res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.refreshSession")
                    .header("authorization", format!("Bearer {refresh}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rf_res.status(), StatusCode::OK);
        let new_access = json_body(rf_res).await["accessJwt"]
            .as_str()
            .unwrap()
            .to_string();

        // Reusing old refresh token must fail
        let rf_reuse = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.refreshSession")
                    .header("authorization", format!("Bearer {refresh}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rf_reuse.status(), StatusCode::UNAUTHORIZED);

        // deleteSession revokes new_access
        let del_res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.deleteSession")
                    .header("authorization", format!("Bearer {new_access}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(del_res.status(), StatusCode::OK);

        let gs_after = app
            .clone()
            .oneshot(
                Request::get("/xrpc/com.atproto.server.getSession")
                    .header("authorization", format!("Bearer {new_access}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(gs_after.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn deep_audit_fixes_regression() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        let db = Db::open_in_memory().unwrap();
        let state = AppState::new(cfg.clone(), db.clone());
        let app = xrpc::build_router(state);

        // 1. Proxy image rejects unsigned external URLs; Config signs/verifies properly
        let unsigned_proxy = format!(
            "/proxy/image?url={}",
            urlencoding::encode("https://example.com/pic.jpg")
        );
        let res = app
            .clone()
            .oneshot(Request::get(&unsigned_proxy).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let signed = cfg.proxy_image_url("https://example.com/pic.jpg");
        let sig = signed.split("&sig=").nth(1).expect("sig param present");
        assert!(cfg.verify_proxy_image_sig("https://example.com/pic.jpg", sig));
        assert!(!cfg.verify_proxy_image_sig("https://evil.com/pic.jpg", sig));

        // 2. Password < 8 chars rejected; duplicate account does not leak SQLite constraint text
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": "shortpw.campus.local",
                            "password": "1234567"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": "audit1.campus.local",
                            "email": "audit1@campus.local",
                            "password": "password123"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let acct1 = json_body(res).await;
        let tok1 = acct1["accessJwt"].as_str().unwrap().to_string();
        let ref1 = acct1["refreshJwt"].as_str().unwrap().to_string();
        let did1 = acct1["did"].as_str().unwrap().to_string();

        let dup = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": "audit1.campus.local",
                            "email": "audit1@campus.local",
                            "password": "password123"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(dup.status(), StatusCode::BAD_REQUEST);
        let dup_body = json_body(dup).await;
        assert!(
            !dup_body["message"]
                .as_str()
                .unwrap_or("")
                .contains("UNIQUE constraint"),
            "must not leak raw SQLite constraint message"
        );

        // 3. Invalid rkey, invalid/future createdAt, duplicate rkey -> 400, self-reply -> 400
        for bad_rkey in ["bad/key", "bad|key", "..", ""] {
            let res = app
                .clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.repo.createRecord")
                        .header("authorization", format!("Bearer {tok1}"))
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "repo": did1,
                                "collection": "app.bsky.feed.post",
                                "rkey": bad_rkey,
                                "record": { "text": "hello" }
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "rkey={bad_rkey}");
        }

        for bad_ts in ["9999-12-31T23:59:59Z", "2026-01-01|evil", "not-a-date"] {
            let res = app
                .clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.repo.createRecord")
                        .header("authorization", format!("Bearer {tok1}"))
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "repo": did1,
                                "collection": "app.bsky.feed.post",
                                "record": { "text": "hello", "createdAt": bad_ts }
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "ts={bad_ts}");
        }

        // Duplicate rkey returns 400 (not 500)
        for expected in [StatusCode::OK, StatusCode::BAD_REQUEST] {
            let res = app
                .clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.repo.createRecord")
                        .header("authorization", format!("Bearer {tok1}"))
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "repo": did1,
                                "collection": "app.bsky.feed.post",
                                "rkey": "duptest000001",
                                "record": { "text": "first" }
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), expected);
        }

        // Self-reply rejected
        let self_uri = format!("at://{did1}/app.bsky.feed.post/selfloop00001");
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.createRecord")
                    .header("authorization", format!("Bearer {tok1}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did1,
                            "collection": "app.bsky.feed.post",
                            "rkey": "selfloop00001",
                            "record": {
                                "text": "loop",
                                "reply": {
                                    "root": { "uri": self_uri, "cid": "bafkreia" },
                                    "parent": { "uri": self_uri, "cid": "bafkreia" }
                                }
                            }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // 4. putRecord rejects unknown collection with 400
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.putRecord")
                    .header("authorization", format!("Bearer {tok1}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did1,
                            "collection": "com.example.unknown",
                            "rkey": "abc",
                            "record": { "foo": "bar" }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // 5. get_actor_likes cursor pagination + updateSeen respects seenAt
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.createRecord")
                    .header("authorization", format!("Bearer {tok1}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": did1,
                            "collection": "app.bsky.feed.post",
                            "rkey": "duptest000002",
                            "record": { "text": "second" }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let p1_uri = format!("at://{did1}/app.bsky.feed.post/duptest000001");
        let p2_uri = format!("at://{did1}/app.bsky.feed.post/duptest000002");

        for (uri, ts) in [
            (&p1_uri, "2026-01-01T10:00:00Z"),
            (&p2_uri, "2026-01-01T11:00:00Z"),
        ] {
            let res = app
                .clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.repo.createRecord")
                        .header("authorization", format!("Bearer {tok1}"))
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "repo": did1,
                                "collection": "app.bsky.feed.like",
                                "record": {
                                    "subject": { "uri": uri, "cid": "bafkreia" },
                                    "createdAt": ts
                                }
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK);
        }

        let likes_p1 = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!(
                        "/xrpc/app.bsky.feed.getActorLikes?actor={did1}&limit=1"
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(likes_p1["feed"].as_array().unwrap().len(), 1);
        let likes_cursor = likes_p1["cursor"].as_str().expect("likes cursor expected");
        let likes_p2 = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!(
                        "/xrpc/app.bsky.feed.getActorLikes?actor={did1}&limit=1&cursor={}",
                        urlencoding::encode(likes_cursor)
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(likes_p2["feed"].as_array().unwrap().len(), 1);
        assert_ne!(
            likes_p1["feed"][0]["post"]["uri"],
            likes_p2["feed"][0]["post"]["uri"]
        );

        // 6. deleteSession with refreshJwt also revokes paired accessJwt
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.deleteSession")
                    .header("authorization", format!("Bearer {ref1}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let gs = app
            .clone()
            .oneshot(
                Request::get("/xrpc/com.atproto.server.getSession")
                    .header("authorization", format!("Bearer {tok1}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            gs.status(),
            StatusCode::UNAUTHORIZED,
            "accessJwt must be revoked when its session refreshJwt is deleted"
        );

        // 7. dlxy ingest keeps canonical root (uri, cid) when post text/author changes
        let mut dlxy_post = dlxy_reader::Post {
            id: "7777".into(),
            author: "原匿名名".into(),
            author_id: None,
            author_avatar: None,
            title: None,
            topic_id: None,
            content: "初始内容".into(),
            tags: vec![],
            images: vec![],
            created_at: chrono::Utc::now(),
            updated_at: None,
            is_pinned: false,
            like_count: 0,
            hot: 0,
            fresh_key: 0,
            comment_count: 0,
            comments: vec![],
        };
        crate::sync::dlxy::ingest_dlxy_posts(&db, &cfg, std::slice::from_ref(&dlxy_post), vec![]);

        // Second sync: post text and anonymous author name changed, and an image-only comment arrived
        dlxy_post.author = "改名后的匿名".into();
        dlxy_post.content = "修改后的内容".into();
        dlxy_post.comments.push(dlxy_reader::Comment {
            id: "7778".into(),
            post_id: "7777".into(),
            parent_id: None,
            reply_to: Some("原匿名名".into()),
            author: "图评同学".into(),
            content: String::new(),
            like_count: 0,
            images: vec!["https://example.com/only.jpg".into()],
            created_at: chrono::Utc::now(),
        });
        crate::sync::dlxy::ingest_dlxy_posts(&db, &cfg, &[dlxy_post], vec![]);

        let (root_uri, root_cid, c_root_uri, c_root_cid, c_text): (
            String,
            String,
            String,
            String,
            String,
        ) = db.with_conn(|conn| {
            let (ru, rc): (String, String) = conn
                .query_row(
                    "SELECT uri, cid FROM posts WHERE external_id = 'dlxy:post:7777'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            let (cru, crc, ct): (String, String, String) = conn
                .query_row(
                    "SELECT reply_root_uri, reply_root_cid, text FROM posts WHERE external_id = 'dlxy:comment:7778'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap();
            (ru, rc, cru, crc, ct)
        });
        assert_eq!(c_root_uri, root_uri);
        assert_eq!(c_root_cid, root_cid);
        assert_eq!(c_text, "回复 @原匿名名");
    }

    #[tokio::test]
    async fn xym_ingest_to_xrpc_pipeline_smoke() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        let db = Db::open_in_memory().unwrap();

        let xym_posts = vec![xym_reader::Post {
            id: "9001".into(),
            school_id: 1,
            author: "校园喵同学A".into(),
            author_id: Some(42),
            author_avatar: Some("https://img.xiaoyuancat.com/avatar.jpg".into()),
            title: None,
            topic_id: Some(1),
            content: "图书馆三楼捡到校园卡".into(),
            tags: vec!["失物招领".into()],
            images: vec!["https://img.xiaoyuancat.com/card.jpg".into()],
            created_at: chrono::Utc::now(),
            updated_at: None,
            is_pinned: false,
            like_count: 3,
            hot: 10,
            view_count: 100,
            share_image: None,
            cover_size: None,
            review_status: 0,
            fresh_key: 0,
            comment_count: 2,
            comments: vec![
                xym_reader::Comment {
                    id: "9101".into(),
                    post_id: "9001".into(),
                    parent_id: None,
                    reply_to: None,
                    author: "校园喵同学B".into(),
                    author_id: Some(43),
                    author_avatar: None,
                    content: "帮顶".into(),
                    like_count: 1,
                    images: vec![],
                    created_at: chrono::Utc::now(),
                },
                xym_reader::Comment {
                    id: "9102".into(),
                    post_id: "9001".into(),
                    parent_id: Some("9101".into()),
                    reply_to: Some("校园喵同学B".into()),
                    author: "校园喵同学C".into(),
                    author_id: Some(44),
                    author_avatar: None,
                    content: "已联系失主".into(),
                    like_count: 0,
                    images: vec![],
                    created_at: chrono::Utc::now(),
                },
            ],
        }];

        let report = crate::sync::xym::ingest_xym_posts(&db, &cfg, &xym_posts, vec![]);
        assert_eq!(report.posts_upserted, 1);
        assert_eq!(report.comments_upserted, 2);

        let (source, external_id): (String, String) = db.with_conn(|conn| {
            conn.query_row(
                "SELECT source, external_id FROM posts WHERE external_id = 'xym:post:9001'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        });
        assert_eq!(source, "xym");
        assert_eq!(external_id, "xym:post:9001");

        let xym_feed = cfg.feed_uri("xym");
        let dlxy_feed = cfg.feed_uri("campus-wall");
        let state = AppState::new(cfg, db.clone());
        let app = xrpc::build_router(state);

        let encoded_xym = urlencoding::encode(&xym_feed);
        let res = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/xrpc/app.bsky.feed.getFeed?feed={encoded_xym}&limit=10"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let xym_wall = json_body(res).await;
        let items = xym_wall["feed"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        let post = &items[0]["post"];
        assert_eq!(post["replyCount"], 1);
        assert!(
            post["author"]["handle"]
                .as_str()
                .unwrap()
                .starts_with("xym-u42.")
        );
        assert!(
            post["embed"]["images"][0]["fullsize"]
                .as_str()
                .unwrap()
                .contains("/proxy/image?url=")
        );

        let encoded_dlxy = urlencoding::encode(&dlxy_feed);
        let res = app
            .clone()
            .oneshot(
                Request::get(format!(
                    "/xrpc/app.bsky.feed.getFeed?feed={encoded_dlxy}&limit=10"
                ))
                .body(Body::empty())
                .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let dlxy_wall = json_body(res).await;
        assert!(
            dlxy_wall["feed"].as_array().unwrap().is_empty(),
            "xym posts must not leak into the dlxy campus-wall feed"
        );

        let res = app
            .oneshot(
                Request::get("/admin/sync/status/all")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let status = json_body(res).await;
        assert_eq!(status["dlxy"]["source"], "dlxy");
        assert_eq!(status["xym"]["source"], "xym");
    }
}
