use crate::support::{json_body, sync, test_config};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use open_campus_server::{auth::issue_tokens, cid, config::Config, db::Db, state::AppState, xrpc};
use serde_json::json;
use tower::ServiceExt;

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
    sync::ingest_dlxy_posts(&db, &cfg, &[post], vec![]);

    let state = AppState::new(cfg, db);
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
    let cfg = test_config();
    std::fs::create_dir_all(&cfg.blob_dir).unwrap();
    let db = Db::open_in_memory().unwrap();

    // Write a localized logo blob directly into blob_dir and register a stale file_path
    // to verify /blobs/<cid> falls back cleanly to cfg.blob_dir.
    let logo_bytes = b"\x89PNG\r\n\x1a\nlogo-bytes";
    let logo_cid = cid::cid_from_bytes(logo_bytes);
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
    sync::ingest_xym_posts(&db, &cfg, &posts, vec![]);

    let all_feed = cfg.feed_uri("all");
    let ncut_xym_feed = cfg.feed_uri("xym");
    let bupt_xym_feed = cfg.feed_uri("xym-15");
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO users (did, handle, created_at) VALUES ('did:web:viewer.test', 'viewer.test', ?1)",
            [now.as_str()],
        )
        .unwrap();
    });
    let token = issue_tokens("did:web:viewer.test", &cfg.jwt_secret)
        .unwrap()
        .0;
    let bearer = format!("Bearer {token}");
    let state = AppState::new(cfg.clone(), db.clone());
    let app = xrpc::build_router(state);

    // 1. Default `all` and `xym` feeds must only contain NCUT post (never BUPT).
    for feed_uri in [&all_feed, &ncut_xym_feed] {
        let encoded = urlencoding::encode(feed_uri);
        let body = json_body(
            app.clone()
                .oneshot(
                    Request::get(format!("/xrpc/app.bsky.feed.getFeed?feed={encoded}"))
                        .header("authorization", bearer.as_str())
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
                    .header("authorization", bearer.as_str())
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
                .header("authorization", bearer.as_str())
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
