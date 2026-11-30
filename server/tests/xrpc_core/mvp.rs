use crate::support::{json_body, test_app};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn end_to_end_xrpc_mvp_flow() {
    let app = test_app();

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
