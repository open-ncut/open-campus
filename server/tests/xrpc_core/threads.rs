use crate::support::{json_body, test_app};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn get_post_thread_v2_returns_all_top_level_replies_with_branching_factor_1() {
    let app = test_app();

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
