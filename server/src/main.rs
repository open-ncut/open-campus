mod auth;
mod cid;
mod config;
mod db;
mod labels;
mod plc;
mod state;
#[cfg(test)]
mod sync;
mod views;
mod xrpc;

use crate::config::Config;
use crate::db::Db;
use crate::state::AppState;
use std::net::SocketAddr;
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
    let db = Db::open(&cfg.db_path).expect("failed to open SQLite database");
    db.migrate_legacy_identities(&cfg);
    let state = AppState::new(cfg.clone(), db.clone());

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

        // External image proxy is intentionally absent in closed mode.
        let res = app
            .clone()
            .oneshot(
                Request::get("/proxy/image?url=https%3A%2F%2Fexample.com%2Fpic.jpg")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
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
            is_anonymous: true,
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
                    author_id: None,
                    author_avatar: None,
                    is_anonymous: true,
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
                    author_id: None,
                    author_avatar: None,
                    is_anonymous: true,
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

        // 1. campus-wall feed returns the synced post without external media & 1 direct reply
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
            post.get("embed").is_none(),
            "external media must be dropped instead of proxied"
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

        // 2. Built-in sync trigger routes are removed (sync is owned by external `campus-sync`)
        for removed_route in ["/admin/sync/dlxy?pages=1", "/admin/sync/xym?pages=1"] {
            let res = app
                .clone()
                .oneshot(Request::post(removed_route).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
        }

        // 3. The external image proxy is gone; every /proxy/image request is a 404.
        let res = app
            .clone()
            .oneshot(
                Request::get("/proxy/image?url=https%3A%2F%2Fexample.com%2Fpic.jpg")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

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

        // 1. The external image proxy is gone. Only local blobs may be served.
        let unsigned_proxy = format!(
            "/proxy/image?url={}",
            urlencoding::encode("https://example.com/pic.jpg")
        );
        let res = app
            .clone()
            .oneshot(Request::get(&unsigned_proxy).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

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
            is_anonymous: true,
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
            author_id: None,
            author_avatar: None,
            is_anonymous: true,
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
            school_id: crate::config::DEFAULT_XYM_SCHOOL_ID,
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
                .starts_with("u42.xym.")
        );
        assert!(
            post["author"]["did"]
                .as_str()
                .unwrap()
                .starts_with("did:plc:")
        );
        assert!(
            post.get("embed").is_none(),
            "external media must be dropped instead of proxied"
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

    #[tokio::test]
    async fn self_hosted_plc_handle_update_and_app_passwords_e2e() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        let db = Db::open_in_memory().unwrap();
        let state = AppState::new(cfg, db);
        let app = xrpc::build_router(state);

        // 1. /.well-known/did.json
        let res = app
            .clone()
            .oneshot(
                Request::get("/.well-known/did.json")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let svc_doc = json_body(res).await;
        assert_eq!(svc_doc["id"], "did:web:campus.local");

        // 2. Reserved handles are rejected on createAccount
        for reserved in [
            "system.campus.local",
            "u42.dlxy.campus.local",
            "xym-u1.campus.local",
        ] {
            let res = app
                .clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.server.createAccount")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "handle": reserved,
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
                "reserved handle {reserved} should be rejected"
            );
        }

        // 3. Normal createAccount mints valid base32 did:plc and populates self-hosted /plc/{did}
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
        let did = acct["did"].as_str().unwrap().to_string();
        let token = acct["accessJwt"].as_str().unwrap().to_string();
        assert!(did.starts_with("did:plc:"));
        assert_eq!(did.strip_prefix("did:plc:").unwrap().len(), 24);
        assert_eq!(acct["didDoc"]["id"], did);

        let res = app
            .clone()
            .oneshot(
                Request::get(format!("/plc/{did}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let doc = json_body(res).await;
        assert_eq!(doc["alsoKnownAs"][0], "at://alice.campus.local");

        // 4. updateHandle updates PLC doc, reserves old alias, and blocks squatting
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.identity.updateHandle")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({ "handle": "alice2.campus.local" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let doc2 = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!("/plc/{did}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(doc2["alsoKnownAs"][0], "at://alice2.campus.local");

        // Old handle still resolves to same DID via handle_aliases
        let rh = json_body(
            app.clone()
                .oneshot(
                    Request::get(
                        "/xrpc/com.atproto.identity.resolveHandle?handle=alice.campus.local",
                    )
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(rh["did"], did);

        // Another user cannot squat alice.campus.local
        let squat = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": "alice.campus.local",
                            "password": "password123"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(squat.status(), StatusCode::BAD_REQUEST);

        // 5. App Password creation, login, privilege restriction, and revocation
        let ap_res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAppPassword")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(json!({ "name": "campus-bot" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ap_res.status(), StatusCode::OK);
        let ap_body = json_body(ap_res).await;
        let ap_secret = ap_body["password"].as_str().unwrap().to_string();

        let ap_sess = json_body(
            app.clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.server.createSession")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "identifier": "alice2.campus.local",
                                "password": ap_secret
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let ap_tok = ap_sess["accessJwt"].as_str().unwrap().to_string();

        // Non-privileged app password cannot updateHandle
        let forbidden = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.identity.updateHandle")
                    .header("authorization", format!("Bearer {ap_tok}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({ "handle": "hijacked.campus.local" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(forbidden.status(), StatusCode::UNAUTHORIZED);

        // Revoke app password and ensure login fails
        let rev = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.revokeAppPassword")
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(json!({ "name": "campus-bot" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(rev.status(), StatusCode::OK);

        let denied = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createSession")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "identifier": "alice2.campus.local",
                            "password": ap_secret
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn dual_platform_smooth_migration_all_paths_e2e() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        let db = Db::open_in_memory().unwrap();

        // Seed dlxy users u427105 (claim_upgrade) and u99999 (opt_out)
        let dlxy_posts = vec![
            dlxy_reader::Post {
                id: "5001".into(),
                author: "ルルミミオ".into(),
                author_id: Some(427_105),
                author_avatar: Some("https://file.dolacc.com/lulu.jpg".into()),
                is_anonymous: false,
                title: Some("哆啦校圈旧帖".into()),
                topic_id: Some(1),
                content: "哆啦校圈原帖正文".into(),
                tags: vec!["哆啦校圈".into()],
                images: vec![],
                created_at: chrono::Utc::now() - chrono::Duration::hours(2),
                updated_at: None,
                is_pinned: false,
                like_count: 5,
                hot: 10,
                fresh_key: 1,
                comment_count: 1,
                comments: vec![dlxy_reader::Comment {
                    id: "5101".into(),
                    post_id: "5001".into(),
                    parent_id: None,
                    reply_to: None,
                    author: "ルルミミオ".into(),
                    author_id: Some(427_105),
                    author_avatar: Some("https://file.dolacc.com/lulu.jpg".into()),
                    is_anonymous: false,
                    content: "自己的哆啦校圈评论".into(),
                    like_count: 1,
                    images: vec![],
                    created_at: chrono::Utc::now() - chrono::Duration::hours(1),
                }],
            },
            dlxy_reader::Post {
                id: "5002".into(),
                author: "不想被镜像的同学".into(),
                author_id: Some(99_999),
                author_avatar: None,
                is_anonymous: false,
                title: None,
                topic_id: None,
                content: "请把我下架".into(),
                tags: vec![],
                images: vec![],
                created_at: chrono::Utc::now() - chrono::Duration::hours(1),
                updated_at: None,
                is_pinned: false,
                like_count: 0,
                hot: 0,
                fresh_key: 1,
                comment_count: 0,
                comments: vec![],
            },
        ];
        crate::sync::dlxy::ingest_dlxy_posts(&db, &cfg, &dlxy_posts, vec![]);

        // Seed xym users u69500 (claim_merge) and u88888 (claim_separate)
        let xym_posts = vec![
            xym_reader::Post {
                id: "8001".into(),
                school_id: crate::config::DEFAULT_XYM_SCHOOL_ID,
                author: "校园喵老号".into(),
                author_id: Some(69_500),
                author_avatar: Some("https://img.xiaoyuancat.com/xym.jpg".into()),
                title: None,
                topic_id: Some(2),
                content: "校园喵原帖正文".into(),
                tags: vec!["二手".into()],
                images: vec![],
                created_at: chrono::Utc::now() - chrono::Duration::hours(2),
                updated_at: None,
                is_pinned: false,
                like_count: 4,
                hot: 8,
                view_count: 50,
                share_image: None,
                cover_size: None,
                review_status: 0,
                fresh_key: 0,
                comment_count: 0,
                comments: vec![],
            },
            xym_reader::Post {
                id: "8002".into(),
                school_id: crate::config::DEFAULT_XYM_SCHOOL_ID,
                author: "独立小号同学".into(),
                author_id: Some(88_888),
                author_avatar: None,
                title: None,
                topic_id: None,
                content: "我要保留独立小号".into(),
                tags: vec![],
                images: vec![],
                created_at: chrono::Utc::now() - chrono::Duration::hours(1),
                updated_at: None,
                is_pinned: false,
                like_count: 0,
                hot: 0,
                view_count: 10,
                share_image: None,
                cover_size: None,
                review_status: 0,
                fresh_key: 0,
                comment_count: 0,
                comments: vec![],
            },
        ];
        crate::sync::xym::ingest_xym_posts(&db, &cfg, &xym_posts, vec![]);

        let state = AppState::new(cfg.clone(), db.clone());
        let app = xrpc::build_router(state.clone());

        // 1. Campus labeler service is populated
        let lbl_svc = json_body(
            app.clone()
                .oneshot(
                    Request::get("/xrpc/app.bsky.labeler.getServices")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(lbl_svc["views"].as_array().unwrap().len(), 1);

        // 2. searchShadow locates dlxy:u427105 and xym:u69500
        let found_dlxy = json_body(
            app.clone()
                .oneshot(
                    Request::get(
                        "/xrpc/org.openncut.migration.searchShadow?q=427105&platform=dlxy",
                    )
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let dlxy_shadow_did = found_dlxy["shadows"][0]["shadowDid"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(found_dlxy["shadows"][0]["postsCount"], 2);

        let found_xym = json_body(
            app.clone()
                .oneshot(
                    Request::get("/xrpc/org.openncut.migration.searchShadow?q=69500&platform=xym")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let xym_shadow_did = found_xym["shadows"][0]["shadowDid"]
            .as_str()
            .unwrap()
            .to_string();
        let old_xym_post_uri = format!("at://{xym_shadow_did}/app.bsky.feed.post/xym8001");

        // Local user bob follows both shadows, likes & replies to xym post before migration
        let bob = json_body(
            app.clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.server.createAccount")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({ "handle": "bob.campus.local", "password": "password123" })
                                .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let bob_did = bob["did"].as_str().unwrap().to_string();
        let bob_tok = bob["accessJwt"].as_str().unwrap().to_string();

        for target_did in [&dlxy_shadow_did, &xym_shadow_did] {
            let r = app
                .clone()
                .oneshot(
                    Request::post("/xrpc/com.atproto.repo.createRecord")
                        .header("authorization", format!("Bearer {bob_tok}"))
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "repo": bob_did,
                                "collection": "app.bsky.graph.follow",
                                "record": { "$type": "app.bsky.graph.follow", "subject": target_did }
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::OK);
        }

        let xym_post_cid: String = db.with_conn(|conn| {
            conn.query_row(
                "SELECT cid FROM posts WHERE uri = ?1",
                rusqlite::params![old_xym_post_uri],
                |r| r.get(0),
            )
            .unwrap()
        });
        // Bob likes and replies to xym post
        let _ = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.createRecord")
                    .header("authorization", format!("Bearer {bob_tok}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": bob_did,
                            "collection": "app.bsky.feed.like",
                            "record": { "subject": { "uri": old_xym_post_uri, "cid": xym_post_cid } }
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
                Request::post("/xrpc/com.atproto.repo.createRecord")
                    .header("authorization", format!("Bearer {bob_tok}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": bob_did,
                            "collection": "app.bsky.feed.post",
                            "record": {
                                "$type": "app.bsky.feed.post",
                                "text": "Bob回复旧校园喵帖",
                                "reply": {
                                    "root": { "uri": old_xym_post_uri, "cid": xym_post_cid },
                                    "parent": { "uri": old_xym_post_uri, "cid": xym_post_cid }
                                }
                            }
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        // 3. Path A: claim_upgrade dlxy:u427105 in-place
        let ch_a = json_body(
            app.clone()
                .oneshot(
                    Request::post("/xrpc/org.openncut.migration.createChallenge")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "platform": "dlxy",
                                "externalUid": "427105",
                                "action": "claim_upgrade"
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let ch_a_row = xrpc::migration::ChallengeRow {
            id: ch_a["challengeId"].as_str().unwrap().into(),
            requester_did: None,
            platform: "dlxy".into(),
            external_uid: "427105".into(),
            action: "claim_upgrade".into(),
            status: "pending".into(),
            expires_at: ch_a["expiresAt"].as_str().unwrap().into(),
        };
        let upgraded = xrpc::migration::apply_verified_challenge(
            &state,
            &ch_a_row,
            xrpc::migration::ApplyCredentials {
                handle: Some("lulumimio.campus.local".into()),
                password_hash: Some(auth::hash_password("newpass123").unwrap()),
                email: Some("lulu@campus.local".into()),
                display_name: Some("全新昵称Lulu".into()),
            },
        )
        .unwrap();
        assert_eq!(upgraded["did"], dlxy_shadow_did);
        assert_eq!(upgraded["inherited"]["postsCount"], 2);
        assert_eq!(upgraded["inherited"]["followersCount"], 1);
        let lulu_tok = upgraded["accessJwt"].as_str().unwrap().to_string();

        // Verify labels transitioned from mirror-dlxy to migrated-dlxy
        let lulu_profile = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!(
                        "/xrpc/app.bsky.actor.getProfile?actor={dlxy_shadow_did}"
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let label_vals: Vec<&str> = lulu_profile["labels"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|l| l["val"].as_str())
            .collect();
        assert!(label_vals.contains(&"migrated-dlxy"));
        assert!(!label_vals.contains(&"mirror-dlxy"));

        // Dual-running sync: new dlxy post from u427105 lands under lulu's DID, keeps new displayName, gets synced-dlxy label
        let new_dlxy_post = dlxy_reader::Post {
            id: "5099".into(),
            author: "旧平台改的杂名".into(),
            author_id: Some(427_105),
            author_avatar: None,
            is_anonymous: false,
            title: None,
            topic_id: None,
            content: "双轨并行新帖".into(),
            tags: vec![],
            images: vec![],
            created_at: chrono::Utc::now(),
            updated_at: None,
            is_pinned: false,
            like_count: 0,
            hot: 0,
            fresh_key: 2,
            comment_count: 0,
            comments: vec![],
        };
        crate::sync::dlxy::ingest_dlxy_posts(&db, &cfg, &[new_dlxy_post], vec![]);
        let lulu_profile_after = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!(
                        "/xrpc/app.bsky.actor.getProfile?actor={dlxy_shadow_did}"
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(lulu_profile_after["displayName"], "全新昵称Lulu");

        // 4. Path B: claim_merge xym:u69500 into lulu's primary DID
        let ch_b = json_body(
            app.clone()
                .oneshot(
                    Request::post("/xrpc/org.openncut.migration.createChallenge")
                        .header("authorization", format!("Bearer {lulu_tok}"))
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "platform": "xym",
                                "externalUid": "69500",
                                "action": "claim_merge"
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let ch_b_row = xrpc::migration::ChallengeRow {
            id: ch_b["challengeId"].as_str().unwrap().into(),
            requester_did: Some(dlxy_shadow_did.clone()),
            platform: "xym".into(),
            external_uid: "69500".into(),
            action: "claim_merge".into(),
            status: "pending".into(),
            expires_at: ch_b["expiresAt"].as_str().unwrap().into(),
        };
        let merged = xrpc::migration::apply_verified_challenge(
            &state,
            &ch_b_row,
            xrpc::migration::ApplyCredentials {
                handle: None,
                password_hash: None,
                email: None,
                display_name: None,
            },
        )
        .unwrap();
        assert_eq!(merged["postsMoved"], 1);
        assert_eq!(merged["totals"]["followersCount"], 1); // bob deduplicated!

        // Old xym post URI resolves cleanly via uri_redirects to re-homed primary URI & retains Bob's reply + like
        let encoded_old_uri = urlencoding::encode(&old_xym_post_uri);
        let thread = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!(
                        "/xrpc/app.bsky.unspecced.getPostThreadV2?anchor={encoded_old_uri}"
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let items = thread["thread"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        let rehomed_uri = format!("at://{dlxy_shadow_did}/app.bsky.feed.post/xym8001");
        assert_eq!(items[0]["uri"], rehomed_uri);
        assert_eq!(items[0]["value"]["post"]["author"]["did"], dlxy_shadow_did);
        assert_eq!(items[0]["value"]["post"]["likeCount"], 5); // 4 external + 1 bob local

        // listBindings returns both dlxy and xym
        let bindings = json_body(
            app.clone()
                .oneshot(
                    Request::get("/xrpc/org.openncut.migration.listBindings")
                        .header("authorization", format!("Bearer {lulu_tok}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(bindings["bindings"].as_array().unwrap().len(), 2);

        // Zombie prevention: deleting a migrated post prevents re-sync resurrection
        let del = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.repo.deleteRecord")
                    .header("authorization", format!("Bearer {lulu_tok}"))
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "repo": dlxy_shadow_did,
                            "collection": "app.bsky.feed.post",
                            "rkey": "dlxy5001"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(del.status(), StatusCode::OK);
        crate::sync::dlxy::ingest_dlxy_posts(&db, &cfg, &dlxy_posts[..1], vec![]);
        let deleted_still_gone: i64 = db.with_conn(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM posts WHERE external_id = 'dlxy:post:5001'",
                [],
                |r| r.get(0),
            )
            .unwrap()
        });
        assert_eq!(
            deleted_still_gone, 0,
            "deleted migrated post must not resurrect"
        );

        // 5. Path C: claim_separate xym:u88888 stays independent
        let ch_c = json_body(
            app.clone()
                .oneshot(
                    Request::post("/xrpc/org.openncut.migration.createChallenge")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "platform": "xym",
                                "externalUid": "88888",
                                "action": "claim_separate"
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let ch_c_row = xrpc::migration::ChallengeRow {
            id: ch_c["challengeId"].as_str().unwrap().into(),
            requester_did: None,
            platform: "xym".into(),
            external_uid: "88888".into(),
            action: "claim_separate".into(),
            status: "pending".into(),
            expires_at: ch_c["expiresAt"].as_str().unwrap().into(),
        };
        let sep = xrpc::migration::apply_verified_challenge(
            &state,
            &ch_c_row,
            xrpc::migration::ApplyCredentials {
                handle: Some("alt-acct.campus.local".into()),
                password_hash: Some(auth::hash_password("altpass123").unwrap()),
                email: None,
                display_name: None,
            },
        )
        .unwrap();
        assert_ne!(sep["did"], dlxy_shadow_did);
        assert_eq!(sep["handle"], "alt-acct.campus.local");

        // 6. Path D: opt_out dlxy:u99999 wipes mirrored posts & blocks future sync
        let ch_d = json_body(
            app.clone()
                .oneshot(
                    Request::post("/xrpc/org.openncut.migration.createChallenge")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "platform": "dlxy",
                                "externalUid": "99999",
                                "action": "opt_out"
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let ch_d_row = xrpc::migration::ChallengeRow {
            id: ch_d["challengeId"].as_str().unwrap().into(),
            requester_did: None,
            platform: "dlxy".into(),
            external_uid: "99999".into(),
            action: "opt_out".into(),
            status: "pending".into(),
            expires_at: ch_d["expiresAt"].as_str().unwrap().into(),
        };
        let opted = xrpc::migration::apply_verified_challenge(
            &state,
            &ch_d_row,
            xrpc::migration::ApplyCredentials {
                handle: None,
                password_hash: None,
                email: None,
                display_name: None,
            },
        )
        .unwrap();
        assert_eq!(opted["removedPosts"], 1);
        // Re-syncing u99999 must skip completely
        crate::sync::dlxy::ingest_dlxy_posts(&db, &cfg, &dlxy_posts[1..], vec![]);
        let optout_posts: i64 = db.with_conn(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM posts WHERE external_id = 'dlxy:post:5002'",
                [],
                |r| r.get(0),
            )
            .unwrap()
        });
        assert_eq!(optout_posts, 0, "opted-out user posts must never re-ingest");
    }

    #[tokio::test]
    async fn legacy_did_web_shadow_migration_regression() {
        let cfg = Config::from_env();
        let db = Db::open_in_memory().unwrap();
        let old_did = "did:web:campus.local:dlxy:u77";
        let old_handle = "dlxy-u77.campus.local";
        let old_uri = format!("at://{old_did}/app.bsky.feed.post/dlxy7701");

        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO users (did, handle, display_name, is_external, account_type, lifecycle_state, created_at)
                 VALUES (?1, ?2, '老版本影子', 1, 'shadow', 'shadow', '2026-01-01T00:00:00Z')",
                rusqlite::params![old_did, old_handle],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO posts (uri, rkey, cid, author_did, text, source, external_id, created_at)
                 VALUES (?1, 'dlxy7701', 'bafkreilegacy77', ?2, '旧库迁移测试', 'dlxy', 'dlxy:post:7701', '2026-01-01T00:00:00Z')",
                rusqlite::params![old_uri, old_did],
            )
            .unwrap();
        });

        db.migrate_legacy_identities(&cfg);

        let (new_did, new_handle, resolved_uri): (String, String, String) = db.with_conn(|conn| {
            let (d, h): (String, String) = conn
                .query_row(
                    "SELECT u.did, u.handle FROM external_identities e JOIN users u ON u.did = e.shadow_did
                     WHERE e.platform = 'dlxy' AND e.external_uid = '77'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            let ru = crate::views::resolve_at_uri(conn, &old_uri);
            (d, h, ru)
        });

        assert!(new_did.starts_with("did:plc:"));
        assert_eq!(new_handle, "u77.dlxy.campus.local");
        assert_eq!(
            resolved_uri,
            format!("at://{new_did}/app.bsky.feed.post/dlxy7701")
        );
    }

    #[tokio::test]
    async fn xrpc_schema_cids_and_notification_preferences_regression() {
        let cfg = Config::from_env();
        let db = Db::open_in_memory().unwrap();
        let state = AppState::new(cfg, db);
        let app = xrpc::build_router(state);

        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": "schemauser.campus.local",
                            "email": "schemauser@campus.local",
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
        let token = acct["accessJwt"].as_str().unwrap();

        // 1. getFeedGenerators returns canonical CIDs for every generator
        let res = app
            .clone()
            .oneshot(
                Request::get("/xrpc/app.bsky.feed.getFeedGenerators")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let gens = json_body(res).await;
        for feed in gens["feeds"].as_array().unwrap() {
            let cid = feed["cid"].as_str().unwrap();
            assert!(crate::cid::is_valid_cid_v1_raw(cid), "bad feed cid: {cid}");
        }

        // 2. labeler.getServices returns a canonical CID
        let res = app
            .clone()
            .oneshot(
                Request::get("/xrpc/app.bsky.labeler.getServices")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let lbl = json_body(res).await;
        let lbl_cid = lbl["views"][0]["cid"].as_str().unwrap();
        assert!(
            crate::cid::is_valid_cid_v1_raw(lbl_cid),
            "bad labeler cid: {lbl_cid}"
        );

        // 3. checkAccountStatus returns a canonical repoCommit CID
        let res = app
            .clone()
            .oneshot(
                Request::get("/xrpc/com.atproto.server.checkAccountStatus")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let status = json_body(res).await;
        let commit_cid = status["repoCommit"].as_str().unwrap();
        assert!(
            crate::cid::is_valid_cid_v1_raw(commit_cid),
            "bad repoCommit cid: {commit_cid}"
        );

        // 4. notification.getPreferences returns all required Lexicon keys
        let res = app
            .clone()
            .oneshot(
                Request::get("/xrpc/app.bsky.notification.getPreferences")
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let prefs = json_body(res).await;
        for key in [
            "chat",
            "like",
            "quote",
            "reply",
            "follow",
            "repost",
            "mention",
            "verified",
            "unverified",
            "likeViaRepost",
            "subscribedPost",
            "repostViaRepost",
            "starterpackJoined",
        ] {
            assert!(
                prefs["preferences"].get(key).is_some(),
                "missing required notification preference key: {key}"
            );
        }
    }

    #[tokio::test]
    async fn migration_browsing_suggested_posts_and_no_custom_post_id() {
        let cfg = Config::from_env();
        let db = Db::open_in_memory().unwrap();
        let tmp = std::env::temp_dir().join(format!("oc-mig-ux-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let mut cfg = cfg;
        cfg.blob_dir = tmp;

        let post = dlxy_reader::Post {
            id: "8801".into(),
            author: "哆啦校圈博主".into(),
            author_id: Some(11101),
            author_avatar: None,
            is_anonymous: false,
            title: None,
            topic_id: None,
            content: "北门新开的牛肉面味道不错，推荐大家去试试".into(),
            tags: vec![],
            images: vec![],
            created_at: chrono::Utc::now(),
            updated_at: None,
            is_pinned: false,
            like_count: 1,
            hot: 0,
            fresh_key: 1,
            comment_count: 1,
            comments: vec![dlxy_reader::Comment {
                id: "9901".into(),
                post_id: "8801".into(),
                parent_id: None,
                reply_to: None,
                author: "纯评论同学".into(),
                author_id: Some(22202),
                author_avatar: None,
                is_anonymous: false,
                content: "我也觉得挺好吃".into(),
                like_count: 0,
                images: vec![],
                created_at: chrono::Utc::now(),
            }],
        };
        crate::sync::dlxy::ingest_dlxy_posts(&db, &cfg, &[post], vec![]);

        let state = state::AppState::new(cfg, db);
        let app = xrpc::build_router(state);

        // 1. Empty query searchShadow lists unclaimed accounts with user-friendly samplePosts
        let browse = json_body(
            app.clone()
                .oneshot(
                    Request::get("/xrpc/org.openncut.migration.searchShadow?platform=dlxy")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let shadows = browse["shadows"].as_array().unwrap();
        assert_eq!(shadows.len(), 2);

        // Both poster and commenter-only account receive suggested post previews (fallback to public post)
        let commenter = shadows
            .iter()
            .find(|s| s["externalUid"] == "22202")
            .expect("commenter shadow should appear in browse list");
        let sample_posts = commenter["samplePosts"].as_array().unwrap();
        assert_eq!(sample_posts.len(), 1);
        assert_eq!(sample_posts[0]["postId"], "8801");
        assert_eq!(sample_posts[0]["isOwnPost"], false);
        assert!(
            sample_posts[0]["preview"]
                .as_str()
                .unwrap()
                .contains("牛肉面")
        );

        // 2. createChallenge returns suggestedPosts and instructions without exposing "ID"
        let ch = json_body(
            app.clone()
                .oneshot(
                    Request::post("/xrpc/org.openncut.migration.createChallenge")
                        .header("content-type", "application/json")
                        .body(Body::from(
                            json!({
                                "platform": "dlxy",
                                "externalUid": "22202",
                                "action": "opt_out"
                            })
                            .to_string(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(ch["suggestedPosts"].as_array().unwrap().len(), 1);
        assert!(
            !ch["instructions"]
                .as_str()
                .unwrap()
                .to_ascii_uppercase()
                .contains("ID")
        );

        // 3. verifyAndApply rejects arbitrary custom postId not present in synced catalog
        let bad_res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/org.openncut.migration.verifyAndApply")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "challengeId": ch["challengeId"],
                            "postId": "999999999"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bad_res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn optional_school_feeds_isolated_and_searchable_with_localized_blobs() {
        let mut cfg = Config::from_env();
        cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&cfg.blob_dir).unwrap();
        let db = Db::open_in_memory().unwrap();

        // Write a localized logo blob directly into blob_dir and register a stale file_path
        // to verify /blobs/<cid> falls back cleanly to cfg.blob_dir.
        let logo_bytes = b"\x89PNG\r\n\x1a\nlogo-bytes";
        let logo_cid = crate::cid::cid_from_bytes(logo_bytes);
        std::fs::write(cfg.blob_dir.join(&logo_cid), logo_bytes).unwrap();
        let now = chrono::Utc::now().to_rfc3339();
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO blobs (cid, mime_type, size, file_path, uploader_did, created_at)
                 VALUES (?1, 'image/png', ?2, '/nonexistent/other-cwd/blob', ?3, ?4)",
                rusqlite::params![logo_cid, logo_bytes.len() as i64, cfg.service_did, now],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO sync_sources (
                    source_key, driver, school_id, school_name, display_name,
                    description, feed_rkey, avatar_cid, enabled, pinned, updated_at
                 ) VALUES
                    ('ncut-xym', 'xym', 3, '北方工业大学', '校园喵 (北方工业大学)', '北方工业大学校园喵', 'xym', NULL, 1, 1, ?1),
                    ('bupt-xym', 'xym', 15, '北京邮电大学', '校园喵 · 北京邮电大学', '北邮校园喵动态', 'xym-15', ?2, 1, 0, ?1)",
                rusqlite::params![now, logo_cid],
            )
            .unwrap();
        });

        // Ingest one NCUT post (school_id=3) and one BUPT post (school_id=15).
        let posts = vec![
            xym_reader::Post {
                id: "30001".into(),
                school_id: 3,
                author: "北方工大同学".into(),
                author_id: Some(301),
                author_avatar: None,
                title: None,
                topic_id: None,
                content: "北方工业大学西门樱花开了".into(),
                tags: vec![],
                images: vec![],
                created_at: chrono::Utc::now(),
                updated_at: None,
                is_pinned: false,
                like_count: 1,
                hot: 1,
                view_count: 10,
                share_image: None,
                cover_size: None,
                review_status: 0,
                fresh_key: 0,
                comment_count: 0,
                comments: vec![],
            },
            xym_reader::Post {
                id: "15001".into(),
                school_id: 15,
                author: "北邮同学".into(),
                author_id: Some(1501),
                author_avatar: None,
                title: None,
                topic_id: None,
                content: "北邮沙河校区图书馆占座".into(),
                tags: vec![],
                images: vec![],
                created_at: chrono::Utc::now(),
                updated_at: None,
                is_pinned: false,
                like_count: 2,
                hot: 2,
                view_count: 20,
                share_image: None,
                cover_size: None,
                review_status: 0,
                fresh_key: 0,
                comment_count: 0,
                comments: vec![],
            },
        ];
        crate::sync::xym::ingest_xym_posts(&db, &cfg, &posts, vec![]);

        let all_feed = cfg.feed_uri("all");
        let ncut_xym_feed = cfg.feed_uri("xym");
        let bupt_xym_feed = cfg.feed_uri("xym-15");
        let state = AppState::new(cfg.clone(), db.clone());
        let app = xrpc::build_router(state);

        // 1. Default `all` and `xym` feeds must only contain NCUT post (never BUPT).
        for feed_uri in [&all_feed, &ncut_xym_feed] {
            let encoded = urlencoding::encode(feed_uri);
            let body = json_body(
                app.clone()
                    .oneshot(
                        Request::get(format!("/xrpc/app.bsky.feed.getFeed?feed={encoded}"))
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap(),
            )
            .await;
            let items = body["feed"].as_array().unwrap();
            assert_eq!(items.len(), 1);
            assert!(
                items[0]["post"]["record"]["text"]
                    .as_str()
                    .unwrap()
                    .contains("北方工业大学")
            );
        }

        // 2. Optional BUPT feed (`xym-15`) returns only BUPT posts.
        let encoded_bupt = urlencoding::encode(&bupt_xym_feed);
        let bupt_body = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!("/xrpc/app.bsky.feed.getFeed?feed={encoded_bupt}"))
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let bupt_items = bupt_body["feed"].as_array().unwrap();
        assert_eq!(bupt_items.len(), 1);
        assert!(
            bupt_items[0]["post"]["record"]["text"]
                .as_str()
                .unwrap()
                .contains("北邮沙河校区")
        );

        // 3. Popular/Suggested feeds discovery supports ?query= search and exposes localized avatar blob URL.
        let q = urlencoding::encode("北邮");
        let suggested = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!(
                        "/xrpc/app.bsky.unspecced.getPopularFeedGenerators?query={q}"
                    ))
                    .body(Body::empty())
                    .unwrap(),
                )
                .await
                .unwrap(),
        )
        .await;
        let found = suggested["feeds"].as_array().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["uri"], bupt_xym_feed);
        assert_eq!(found[0]["avatar"], cfg.blob_url(&logo_cid));

        // 4. Serving /blobs/<cid> succeeds via blob_dir fallback.
        let blob_res = app
            .clone()
            .oneshot(
                Request::get(format!("/blobs/{logo_cid}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(blob_res.status(), StatusCode::OK);
        let served = axum::body::to_bytes(blob_res.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(served.as_ref(), logo_bytes);

        let _ = std::fs::remove_dir_all(&cfg.blob_dir);
    }
}
