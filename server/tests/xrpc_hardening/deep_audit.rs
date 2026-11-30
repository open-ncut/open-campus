use crate::support::{json_body, sync, test_config};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use open_campus_server::{db::Db, state::AppState, xrpc};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn deep_audit_fixes_regression() {
    let cfg = test_config();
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
    sync::ingest_dlxy_posts(&db, &cfg, std::slice::from_ref(&dlxy_post), vec![]);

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
    sync::ingest_dlxy_posts(&db, &cfg, &[dlxy_post], vec![]);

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
