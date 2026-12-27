use crate::support::{json_body, sync, test_config};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use open_campus_server::{auth, config, db::Db, state::AppState, xrpc};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn dual_platform_smooth_migration_all_paths_e2e() {
    let cfg = test_config();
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
    sync::ingest_dlxy_posts(&db, &cfg, &dlxy_posts);

    // Seed xym users u69500 (claim_merge) and u88888 (claim_separate)
    let xym_posts = vec![
        xym_reader::Post {
            id: "8001".into(),
            school_id: config::DEFAULT_XYM_SCHOOL_ID,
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
            school_id: config::DEFAULT_XYM_SCHOOL_ID,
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
    sync::ingest_xym_posts(&db, &cfg, &xym_posts);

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
                Request::get("/xrpc/org.openncut.migration.searchShadow?q=427105&platform=dlxy")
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
                        json!({ "handle": "bob.campus.local", "email": "bob@example.test", "password": "password123" })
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
            admission: open_campus_server::invite::CheckedAdmission::open(),
        },
    )
    .await
    .unwrap();
    assert_eq!(upgraded["did"], dlxy_shadow_did);
    assert_eq!(upgraded["inherited"]["postsCount"], 2);
    assert_eq!(upgraded["inherited"]["followersCount"], 1);
    let lulu_tok = upgraded["accessJwt"].as_str().unwrap().to_string();
    let (last_login_at, refreshed_at): (Option<i64>, Option<i64>) = db
        .with_conn(|conn| {
            conn.query_row(
                "SELECT last_login_at, refreshed_at
                 FROM user_token_refreshes WHERE user_did = ?1",
                [&dlxy_shadow_did],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .unwrap();
    assert!(
        last_login_at.is_some_and(|ts| ts > 0),
        "migration token issuance must record last_login_at"
    );
    assert_eq!(refreshed_at, None);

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
    sync::ingest_dlxy_posts(&db, &cfg, &[new_dlxy_post]);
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
            admission: open_campus_server::invite::CheckedAdmission::open(),
        },
    )
    .await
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
                .header("authorization", format!("Bearer {lulu_tok}"))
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
    sync::ingest_dlxy_posts(&db, &cfg, &dlxy_posts[..1]);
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
            admission: open_campus_server::invite::CheckedAdmission::open(),
        },
    )
    .await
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
            admission: open_campus_server::invite::CheckedAdmission::open(),
        },
    )
    .await
    .unwrap();
    assert_eq!(opted["removedPosts"], 1);
    // Re-syncing u99999 must skip completely
    sync::ingest_dlxy_posts(&db, &cfg, &dlxy_posts[1..]);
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
