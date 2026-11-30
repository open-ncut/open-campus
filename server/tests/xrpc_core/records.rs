use crate::support::{json_body, test_app};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use open_campus_server::{cid, config::Config, db::Db, state::AppState, xrpc};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn apply_writes_and_v139_endpoints_smoke() {
    let app = test_app();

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
    ] {
        let res = app
            .clone()
            .oneshot(
                Request::get(path)
                    .header("authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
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
        assert!(cid::is_valid_cid_v1_raw(cid), "bad feed cid: {cid}");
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
        cid::is_valid_cid_v1_raw(lbl_cid),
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
        cid::is_valid_cid_v1_raw(commit_cid),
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
