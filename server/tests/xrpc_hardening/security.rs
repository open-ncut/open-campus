use crate::support::{json_body, test_app, test_config};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use open_campus_server::{auth::issue_tokens, db::Db, state::AppState, xrpc::build_router};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn upload_blob_accepts_five_mib_and_rejects_one_more_byte() {
    let cfg = test_config();
    let blob_dir = cfg.blob_dir.clone();
    let (token, _) = issue_tokens("did:plc:uploader", &cfg.jwt_secret).unwrap();
    let app = build_router(AppState::new(cfg, Db::open_in_memory().unwrap()));
    let upload = |size| {
        let request = Request::post("/xrpc/com.atproto.repo.uploadBlob")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/octet-stream")
            .body(Body::from(vec![0; size]))
            .unwrap();
        app.clone().oneshot(request)
    };
    let size = 5 * 1024 * 1024;
    let response = upload(size).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await["blob"]["size"], size);
    assert_eq!(
        upload(size + 1).await.unwrap().status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    std::fs::remove_dir_all(blob_dir).unwrap();
}

#[tokio::test]
async fn security_and_logic_hardening_regression() {
    let app = test_app();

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
