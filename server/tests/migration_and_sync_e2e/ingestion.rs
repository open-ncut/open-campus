use crate::support::{json_body, sync, test_config};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use open_campus_server::{auth::issue_tokens, config, db::Db, state::AppState, xrpc};
use tower::ServiceExt;

#[tokio::test]
async fn dlxy_ingest_to_xrpc_pipeline_smoke() {
    let cfg = test_config();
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

    let report = sync::ingest_dlxy_posts(&db, &cfg, &dlxy_posts, vec![]);
    assert_eq!(report.posts_upserted, 1);
    assert_eq!(report.comments_upserted, 2);
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO users (did, handle, created_at) VALUES ('did:web:viewer.test', 'viewer.test', ?1)",
            [chrono::Utc::now().to_rfc3339()],
        )
        .unwrap();
    });
    let bearer = format!(
        "Bearer {}",
        issue_tokens("did:web:viewer.test", &cfg.jwt_secret)
            .unwrap()
            .0
    );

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
            .header("authorization", bearer.as_str())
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
            .header("authorization", bearer.as_str())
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
async fn xym_ingest_to_xrpc_pipeline_smoke() {
    let cfg = test_config();
    let db = Db::open_in_memory().unwrap();

    let xym_posts = vec![xym_reader::Post {
        id: "9001".into(),
        school_id: config::DEFAULT_XYM_SCHOOL_ID,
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

    let report = sync::ingest_xym_posts(&db, &cfg, &xym_posts, vec![]);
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
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO users (did, handle, created_at) VALUES ('did:web:viewer2.test', 'viewer2.test', ?1)",
            [chrono::Utc::now().to_rfc3339()],
        )
        .unwrap();
    });
    let bearer = format!(
        "Bearer {}",
        issue_tokens("did:web:viewer2.test", &cfg.jwt_secret)
            .unwrap()
            .0
    );
    let state = AppState::new(cfg, db.clone());
    let app = xrpc::build_router(state);

    let encoded_xym = urlencoding::encode(&xym_feed);
    let res = app
        .clone()
        .oneshot(
            Request::get(format!(
                "/xrpc/app.bsky.feed.getFeed?feed={encoded_xym}&limit=10"
            ))
            .header("authorization", bearer.as_str())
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
            .header("authorization", bearer.as_str())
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
