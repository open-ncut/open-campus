use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use open_campus_server::{
    auth::issue_tokens, config::Config, db::Db, state::AppState, xrpc::build_router,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tower::ServiceExt;

const WORKER: &str = "test-worker-credential-0123456789abcdef";
const MODERATOR: &str = "test-moderation-admin";
const ALICE: &str = "did:plc:aaaaaaaaaaaaaaaaaaaaaaaa";
const BOB: &str = "did:plc:bbbbbbbbbbbbbbbbbbbbbbbb";
const DEVICE: &str = "abcdefghijklmnopqrst123456";
const APP: &str = "org.openncut.campus";
const REGISTER: &str = "/xrpc/app.bsky.notification.registerPush";
const UNREGISTER: &str = "/xrpc/app.bsky.notification.unregisterPush";
const LEASE: &str = "/internal/push/lease";
const FINISH: &str = "/internal/push/finish";

struct TestApp {
    router: Router,
    db: Db,
    alice: String,
    bob: String,
    registration: Value,
}

impl TestApp {
    fn new(enabled: bool) -> Self {
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            for (did, handle) in [(ALICE, "alice.campus.local"), (BOB, "bob.campus.local")] {
                conn.execute(
                    "INSERT INTO users(did,handle,created_at) VALUES (?1,?2,datetime('now'))",
                    params![did, handle],
                )
                .unwrap();
            }
        });
        let mut cfg = Config::from_env();
        cfg.push_worker_token = enabled.then(|| WORKER.into());
        cfg.admin_token = Some(MODERATOR.into());
        let alice = issue_tokens(ALICE, &cfg.jwt_secret).unwrap().0;
        let bob = issue_tokens(BOB, &cfg.jwt_secret).unwrap().0;
        let registration = json!({"serviceDid": cfg.service_did, "token": DEVICE,
                                  "appId": APP, "platform": "android"});
        Self {
            router: build_router(AppState::new(cfg, db.clone())),
            db,
            alice,
            bob,
            registration,
        }
    }

    async fn post(&self, path: &str, token: &str, body: &Value, expected: StatusCode) -> Value {
        let response = self
            .router
            .clone()
            .oneshot(
                Request::post(path)
                    .header("authorization", format!("Bearer {token}"))
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected, "{path}");
        let bytes = to_bytes(response.into_body(), 16384).await.unwrap();
        if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        }
    }

    async fn register(&self) {
        self.post(
            REGISTER,
            &self.alice,
            &self.registration,
            StatusCode::NO_CONTENT,
        )
        .await;
    }

    async fn lease(&self) -> Value {
        self.post(
            LEASE,
            WORKER,
            &json!({"platform":"android","app_id":APP}),
            StatusCode::OK,
        )
        .await
    }

    async fn finish(&self, job: &Value, result: &str) {
        self.post(
            FINISH,
            WORKER,
            &json!({"id":job["id"],"lease":job["lease"],"result":result}),
            StatusCode::NO_CONTENT,
        )
        .await;
    }

    fn add_notification(&self) {
        self.db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO notifications(recipient_did,author_did,reason,record_uri,record_cid,record_json,created_at)
                 VALUES (?1,?2,'follow',?3,'cid','{}',datetime('now'))",
                params![ALICE, BOB, format!("at://{BOB}/app.bsky.graph.follow/test")],
            ).unwrap();
        });
    }
}

#[test]
fn moderation_queue_upgrade_preserves_existing_delivery_leases() {
    let path = std::env::temp_dir().join(format!("push-v8-{}.sqlite", uuid::Uuid::new_v4()));
    let conn = Connection::open(&path).unwrap();
    for schema in [
        campus_core::db::CORE_SCHEMA_SQL,
        campus_core::db::SYNC_SCHEMA_SQL,
        campus_core::db::BOOKMARKS_SCHEMA_SQL,
        include_str!("../src/db/posts_fts.sql"),
        include_str!("../src/db/v3_moderation.sql"),
        include_str!("../src/db/local_social.sql"),
        include_str!("../src/db/graph.sql"),
        include_str!("../src/db/chat.sql"),
        include_str!("../src/db/account_and_drafts.sql"),
        include_str!("../src/db/push.sql"),
    ] {
        conn.execute_batch(schema).unwrap();
    }
    conn.execute_batch(
        "PRAGMA user_version=8;
         INSERT INTO users(did,handle,created_at) VALUES ('did:web:owner.test','owner.test',datetime('now'));
         INSERT INTO push_devices(id,did,platform,app_id,token,registered_at)
         VALUES (1,'did:web:owner.test','android','app','token',unixepoch());",
    ).unwrap();
    conn.execute_batch(
        "INSERT INTO notifications(id,recipient_did,author_did,reason,record_uri,record_cid,record_json,created_at)
         VALUES (1,'did:web:owner.test','did:web:author.test','mention','uri','cid','{}',datetime('now'));
         UPDATE push_deliveries SET lease='existing-lease',lease_generation=1,attempts=3;",
    ).unwrap();
    drop(conn);
    Db::open(&path).unwrap().with_conn(|conn| {
        let delivery = conn.query_row(
            "SELECT lease,lease_generation,attempts,moderation_event_id IS NULL FROM push_deliveries WHERE id=1",
            [], |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?,row.get::<_,i64>(2)?,row.get::<_,bool>(3)?)),
        ).unwrap();
        assert_eq!(delivery, ("existing-lease".to_owned(), 1, 3, true));
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r.get::<_,i64>(0)).unwrap(), 0);
    });
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn moderation_push_respects_preferences_seen_and_recipient_privacy() {
    const ACTION: &str = "/admin/moderation/actions";
    const PREFS: &str = "/xrpc/tools.ozone.inbox.putNotificationPreferences";
    const SEEN: &str = "/xrpc/tools.ozone.inbox.updateSeen";
    let app = TestApp::new(true);
    app.register().await;
    app.post(
        ACTION,
        MODERATOR,
        &json!({"action":"setAccountStanding","did":ALICE,"standing":"atRisk","note":"private note"}),
        StatusCode::OK,
    ).await;
    let job = app.lease().await;
    assert_eq!(
        job["data"],
        json!({"reason":"moderation-inbox","recipientDid":ALICE})
    );
    app.finish(&job, "sent").await;

    app.post(
        ACTION,
        MODERATOR,
        &json!({"action":"setAccountStanding","did":ALICE,"standing":"warning"}),
        StatusCode::OK,
    )
    .await;
    app.post(PREFS, &app.alice, &json!({"account":false}), StatusCode::OK)
        .await;
    assert!(app.lease().await.is_null());

    app.post(PREFS, &app.alice, &json!({"account":true}), StatusCode::OK)
        .await;
    app.post(
        ACTION,
        MODERATOR,
        &json!({"action":"setAccountStanding","did":ALICE,"standing":"good"}),
        StatusCode::OK,
    )
    .await;
    app.post(
        SEEN,
        &app.alice,
        &json!({"sections":["accountStatus"]}),
        StatusCode::OK,
    )
    .await;
    assert!(app.lease().await.is_null());
    app.post(
        ACTION,
        MODERATOR,
        &json!({"action":"setAccountStanding","did":BOB,"standing":"warning"}),
        StatusCode::OK,
    )
    .await;
    assert!(app.lease().await.is_null());
}

#[tokio::test]
async fn push_devices_are_owned_and_jobs_are_leased_retried_and_acknowledged() {
    let app = TestApp::new(true);
    app.post(LEASE, &app.bob, &json!({}), StatusCode::UNAUTHORIZED)
        .await;
    let mut external = app.registration.clone();
    external["serviceDid"] = json!("did:web:example.org");
    app.post(REGISTER, &app.alice, &external, StatusCode::BAD_REQUEST)
        .await;
    app.register().await;
    app.register().await;
    app.post(
        UNREGISTER,
        &app.bob,
        &app.registration,
        StatusCode::NO_CONTENT,
    )
    .await;
    app.add_notification();

    let (first, second) = tokio::join!(app.lease(), app.lease());
    let job = [first, second]
        .into_iter()
        .find(|value| !value.is_null())
        .unwrap();
    assert!(app.lease().await.is_null());
    assert_eq!(job["token"], DEVICE);
    assert_eq!(job["data"]["recipientDid"], ALICE);
    assert_eq!(job["data"]["reason"], "follow");
    app.finish(&job, "retry").await;
    assert!(app.lease().await.is_null());
    app.db.with_conn(|conn| {
        conn.execute("UPDATE push_deliveries SET ready_at = 0", [])
            .unwrap()
    });
    let retry = app.lease().await;
    assert_eq!(retry["id"], job["id"]);
    assert_ne!(retry["lease"], job["lease"]);
    app.finish(&job, "invalid_token").await;
    app.finish(&retry, "sent").await;
    app.add_notification();
    assert_eq!(app.lease().await["token"], DEVICE);

    app.post(
        UNREGISTER,
        &app.alice,
        &app.registration,
        StatusCode::NO_CONTENT,
    )
    .await;
    assert!(app.lease().await.is_null());
}

#[tokio::test]
async fn push_checks_current_preferences_and_skips_message_text() {
    let app = TestApp::new(true);
    app.register().await;
    app.add_notification();
    app.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO notification_settings(user_did,preferences) VALUES (?1,?2)",
            params![ALICE, "{\"follow\":{\"push\":false}}"],
        )
        .unwrap();
    });
    assert!(app.lease().await.is_null());
    app.db.with_conn(|conn| {
        conn.execute("INSERT INTO chat_conversations(id,direct_key,created_at) VALUES ('test-convo','test',datetime('now'))", []).unwrap();
        conn.execute("INSERT INTO chat_members(convo_id,did,status) VALUES ('test-convo',?1,'accepted'),('test-convo',?2,'accepted')", [ALICE, BOB]).unwrap();
        conn.execute("INSERT INTO chat_messages(convo_id,sender_did,body,sent_at) VALUES ('test-convo',?1,?2,datetime('now'))",
            params![BOB, "{\"text\":\"private message\"}"]
        ).unwrap();
    });
    let job = app.lease().await;
    assert_eq!(
        job["data"],
        json!({"reason":"chat-message","convoId":"test-convo","messageId":"1","recipientDid":ALICE})
    );
    assert!(!job.to_string().contains("private message"));
    app.finish(&job, "invalid_token").await;
    app.add_notification();
    assert!(app.lease().await.is_null());
}

#[tokio::test]
async fn reaction_push_targets_only_the_author_and_rechecks_visibility() {
    const ADD: &str = "/xrpc/chat.bsky.convo.addReaction";
    const REMOVE: &str = "/xrpc/chat.bsky.convo.removeReaction";
    let app = TestApp::new(true);
    app.register().await;
    app.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO chat_conversations(id,direct_key,created_at) VALUES ('reactions','test',datetime('now'))",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO chat_members(convo_id,did,status) VALUES ('reactions',?1,'accepted'),('reactions',?2,'accepted')",
            [ALICE, BOB],
        ).unwrap();
    });
    let message = app
        .post(
            "/xrpc/chat.bsky.convo.sendMessage",
            &app.alice,
            &json!({"convoId":"reactions","message":{"text":"private message"}}),
            StatusCode::OK,
        )
        .await;
    let reaction =
        |value: &str| json!({"convoId":"reactions","messageId":message["id"],"value":value});
    app.post(ADD, &app.alice, &reaction("💡"), StatusCode::OK)
        .await;
    assert!(app.lease().await.is_null());
    app.post(ADD, &app.bob, &reaction("👍"), StatusCode::OK)
        .await;
    app.post(ADD, &app.bob, &reaction("👍"), StatusCode::OK)
        .await;
    let delivered = app.lease().await;
    assert_eq!(
        delivered["data"],
        json!({
            "reason":"chat-reaction","recipientDid":ALICE,"convoId":"reactions","messageId":message["id"],
        })
    );
    app.finish(&delivered, "sent").await;
    assert!(app.lease().await.is_null());

    app.post(ADD, &app.bob, &reaction("🎉"), StatusCode::OK)
        .await;
    app.post(REMOVE, &app.bob, &reaction("🎉"), StatusCode::OK)
        .await;
    assert!(app.lease().await.is_null());

    app.post(ADD, &app.bob, &reaction("✨"), StatusCode::OK)
        .await;
    app.post(
        "/xrpc/chat.bsky.convo.muteConvo",
        &app.alice,
        &json!({"convoId":"reactions"}),
        StatusCode::OK,
    )
    .await;
    assert!(app.lease().await.is_null());
    app.post(
        "/xrpc/chat.bsky.convo.unmuteConvo",
        &app.alice,
        &json!({"convoId":"reactions"}),
        StatusCode::OK,
    )
    .await;

    app.post(ADD, &app.bob, &reaction("🔔"), StatusCode::OK)
        .await;
    let mut restricted = app.registration.clone();
    restricted["ageRestricted"] = json!(true);
    app.post(REGISTER, &app.alice, &restricted, StatusCode::NO_CONTENT)
        .await;
    assert!(app.lease().await.is_null());

    app.register().await;
    app.post(ADD, &app.bob, &reaction("📚"), StatusCode::OK)
        .await;
    app.post(
        "/xrpc/com.atproto.repo.createRecord",
        &app.alice,
        &json!({"repo":ALICE,"collection":"app.bsky.graph.block",
            "record":{"$type":"app.bsky.graph.block","subject":BOB,"createdAt":"2026-01-01T00:00:00Z"}}),
        StatusCode::OK,
    ).await;
    assert!(app.lease().await.is_null());
}

#[tokio::test]
async fn group_pushes_reach_invitees_and_former_members() {
    let app = TestApp::new(true);
    app.register().await;
    let mut owner_device = app.registration.clone();
    owner_device["token"] = json!("owner-device-token-123456");
    app.post(REGISTER, &app.bob, &owner_device, StatusCode::NO_CONTENT)
        .await;
    app.post(
        "/xrpc/com.atproto.repo.putRecord",
        &app.alice,
        &json!({"repo":ALICE,"collection":"chat.bsky.actor.declaration","rkey":"self",
            "record":{"$type":"chat.bsky.actor.declaration","allowIncoming":"all","allowGroupInvites":"all"}}),
        StatusCode::OK,
    ).await;
    let group = app
        .post(
            "/xrpc/chat.bsky.group.createGroup",
            &app.bob,
            &json!({"name":"Private group name","members":[ALICE]}),
            StatusCode::OK,
        )
        .await;
    let id = &group["convo"]["id"];
    let added = app.lease().await;
    assert_eq!(
        added["data"],
        json!({"reason":"chat-added-to-group","convoId":id,"recipientDid":ALICE})
    );
    app.finish(&added, "sent").await;
    assert!(
        app.lease().await.is_null(),
        "The owner does not receive their own invite"
    );

    app.post(
        "/xrpc/chat.bsky.convo.acceptConvo",
        &app.alice,
        &json!({"convoId":id}),
        StatusCode::OK,
    )
    .await;
    let members = json!({"convoId":id,"members":[ALICE]});
    let remove = "/xrpc/chat.bsky.group.removeMembers";
    app.post(remove, &app.bob, &members, StatusCode::OK).await;
    let removed = app.lease().await;
    assert_eq!(
        removed["data"],
        json!({"reason":"chat-removed-from-group","convoId":id,"recipientDid":ALICE})
    );
    app.finish(&removed, "sent").await;

    app.post(
        "/xrpc/chat.bsky.group.addMembers",
        &app.bob,
        &members,
        StatusCode::OK,
    )
    .await;
    app.post(remove, &app.bob, &members, StatusCode::OK).await;
    let after_quick_removal = app.lease().await;
    assert_eq!(
        after_quick_removal["data"]["reason"],
        "chat-removed-from-group"
    );
    app.finish(&after_quick_removal, "sent").await;
    assert!(app.lease().await.is_null(), "The stale invite is discarded");
}

#[tokio::test]
async fn join_decision_pushes_follow_requester_state_and_channel_preferences() {
    let app = TestApp::new(true);
    app.register().await;
    let group = app
        .post(
            "/xrpc/chat.bsky.group.createGroup",
            &app.bob,
            &json!({"name":"Moderated group","members":[]}),
            StatusCode::OK,
        )
        .await;
    let id = &group["convo"]["id"];
    let link = app
        .post(
            "/xrpc/chat.bsky.group.createJoinLink",
            &app.bob,
            &json!({"convoId":id,"joinRule":"anyone","requireApproval":true}),
            StatusCode::OK,
        )
        .await;
    let request = json!({"code":link["joinLink"]["code"]});
    let decision = json!({"convoId":id,"member":ALICE});
    let join = "/xrpc/chat.bsky.group.requestJoin";
    let reject = "/xrpc/chat.bsky.group.rejectJoinRequest";
    let prefs = "/xrpc/chat.bsky.notification.putPreferences";
    app.post(
        prefs,
        &app.alice,
        &json!({"chat":{"push":false,"include":"all"}}),
        StatusCode::OK,
    )
    .await;
    app.post(join, &app.alice, &request, StatusCode::OK).await;
    app.post(reject, &app.bob, &decision, StatusCode::NO_CONTENT)
        .await;
    app.post(reject, &app.bob, &decision, StatusCode::NO_CONTENT)
        .await;
    let rejected = app.lease().await;
    assert_eq!(
        rejected["data"],
        json!({"reason":"chat-join-request-rejected","convoId":id,"recipientDid":ALICE})
    );
    app.finish(&rejected, "sent").await;
    assert!(app.lease().await.is_null());

    app.post(join, &app.alice, &request, StatusCode::OK).await;
    app.post(reject, &app.bob, &decision, StatusCode::NO_CONTENT)
        .await;
    app.post(join, &app.alice, &request, StatusCode::OK).await;
    assert!(
        app.lease().await.is_null(),
        "A new request supersedes the old rejection"
    );
    app.post(
        prefs,
        &app.alice,
        &json!({"chat":{"push":true,"include":"all"}}),
        StatusCode::OK,
    )
    .await;
    app.post(
        "/xrpc/chat.bsky.group.approveJoinRequest",
        &app.bob,
        &decision,
        StatusCode::OK,
    )
    .await;
    let approved = app.lease().await;
    assert_eq!(
        approved["data"],
        json!({"reason":"chat-added-to-group","convoId":id,"recipientDid":ALICE})
    );
    app.finish(&approved, "sent").await;
    assert!(app.lease().await.is_null());
}

#[tokio::test]
async fn system_notice_push_includes_notice_fields_and_skips_malformed_records() {
    let app = TestApp::new(true);
    app.register().await;

    let with_url = json!({
        "$type": "open.campus.notification.systemNotice",
        "title": "Campus maintenance",
        "body": "Scheduled maintenance tonight at 23:00.",
        "level": "info",
        "url": "https://open.oak.md/notices/maintenance",
    });
    app.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO notifications(recipient_did,author_did,reason,reason_subject,record_uri,record_cid,record_json,created_at)
             VALUES (?1,'did:plc:official000000000000000','system-notice',NULL,?2,'cid-1',?3,datetime('now'))",
            params![
                ALICE,
                "at://did:web:open.oak.md/open.campus.notification.systemNotice/1",
                with_url.to_string(),
            ],
        )
        .unwrap();
    });

    let job = app.lease().await;
    assert_eq!(job["token"], DEVICE);
    assert_eq!(
        job["data"],
        json!({
            "reason": "system-notice",
            "title": "Campus maintenance",
            "body": "Scheduled maintenance tonight at 23:00.",
            "level": "info",
            "url": "https://open.oak.md/notices/maintenance",
            "recipientDid": ALICE,
        })
    );
    app.finish(&job, "sent").await;
    assert!(app.lease().await.is_null());

    // Malformed records are skipped without blocking subsequent valid notices.
    let without_url = json!({
        "$type": "open.campus.notification.systemNotice",
        "title": "Security warning",
        "body": "Please update your client.",
        "level": "warning",
    });
    app.db.with_conn(|conn| {
        for (suffix, raw_json) in [
            ("bad-json", "{not valid json"),
            (
                "bad-shape",
                r#"{"$type":"open.campus.notification.systemNotice","title":"","body":"x","level":"info"}"#,
            ),
            ("valid-warning", &without_url.to_string()),
        ] {
            conn.execute(
                "INSERT INTO notifications(recipient_did,author_did,reason,reason_subject,record_uri,record_cid,record_json,created_at)
                 VALUES (?1,'did:plc:official000000000000000','system-notice',NULL,?2,?3,?4,datetime('now'))",
                params![
                    ALICE,
                    format!("at://did:web:open.oak.md/open.campus.notification.systemNotice/{suffix}"),
                    suffix,
                    raw_json,
                ],
            )
            .unwrap();
        }
    });

    let warning_job = app.lease().await;
    assert_eq!(
        warning_job["data"],
        json!({
            "reason": "system-notice",
            "title": "Security warning",
            "body": "Please update your client.",
            "level": "warning",
            "recipientDid": ALICE,
        })
    );
    assert!(warning_job["data"].get("url").is_none());
    app.finish(&warning_job, "sent").await;
    assert!(app.lease().await.is_null());
}

#[tokio::test]
async fn push_is_opt_in() {
    let app = TestApp::new(false);
    app.post(
        REGISTER,
        &app.alice,
        &app.registration,
        StatusCode::SERVICE_UNAVAILABLE,
    )
    .await;
    app.post(LEASE, WORKER, &json!({}), StatusCode::SERVICE_UNAVAILABLE)
        .await;
}
