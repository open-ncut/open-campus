use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use open_campus_server::{
    auth::issue_tokens,
    config::{Config, DEFAULT_SYSTEM_NOTICE_AUTHOR_DID},
    core::cid::{cid_from_bytes, is_valid_cid_v1_raw},
    db::Db,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::{Value, json};
use tower::ServiceExt;

const ALICE: &str = "did:web:alice.test";
const BOB: &str = "did:web:bob.test";
const SHADOW: &str = "did:plc:shadow000000000000000000";
const DEACTIVATED: &str = "did:web:deactivated.test";
const MERGED: &str = "did:web:merged.test";
const DAY: &str = "2026-12-07T00:00:00Z";
const ADMIN_TOKEN: &str = "test-admin-secret";
const ADMIN_SYSTEM_NOTICE: &str = "/admin/notifications/system";
const GROUPED_NOTIFICATIONS: &str = "/xrpc/app.bsky.notification.getGroupedNotifications";
const LIST_NOTIFICATIONS: &str = "/xrpc/app.bsky.notification.listNotifications";
const UNREAD_COUNT: &str = "/xrpc/app.bsky.notification.getUnreadCount";

struct Harness {
    app: Router,
    db: Db,
    service_did: String,
    alice_token: String,
    bob_token: String,
}

impl Harness {
    fn new(admin_token: Option<&str>) -> Self {
        Self::with_overrides(admin_token, None, None)
    }

    fn with_overrides(
        admin_token: Option<&str>,
        author_did: Option<&str>,
        service_did: Option<&str>,
    ) -> Self {
        let mut config = Config::from_env();
        config.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
        config.rate_limit_per_min = 0;
        config.admin_token = admin_token.map(str::to_owned);
        if let Some(did) = author_did {
            config.system_notice_author_did = did.to_owned();
        }
        if let Some(did) = service_did {
            config.service_did = did.to_owned();
        }
        let configured_service_did = config.service_did.clone();
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            for (did, handle, account_type, lifecycle_state) in [
                (ALICE, "alice.test", "active", "active"),
                (BOB, "bob.test", "active", "active"),
                (SHADOW, "u1.xym.test", "shadow", "shadow"),
                (DEACTIVATED, "deactivated.test", "active", "deactivated"),
                (MERGED, "merged.test", "active", "merged"),
            ] {
                conn.execute(
                    "INSERT INTO users(did, handle, account_type, lifecycle_state, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![did, handle, account_type, lifecycle_state, DAY],
                )
                .unwrap();
            }
        });
        let alice_token = issue_tokens(ALICE, &config.jwt_secret).unwrap().0;
        let bob_token = issue_tokens(BOB, &config.jwt_secret).unwrap().0;
        let app = build_router(AppState::new(config, db.clone()));
        Self {
            app,
            db,
            service_did: configured_service_did,
            alice_token,
            bob_token,
        }
    }

    async fn post_json(&self, path: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        let mut req = Request::post(path).header(header::CONTENT_TYPE, "application/json");
        if let Some(token) = token {
            req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let value = serde_json::from_slice(&bytes).unwrap();
        (status, value)
    }

    async fn get_json(&self, path: &str, token: &str) -> (StatusCode, Value) {
        let req = Request::get(path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let value = serde_json::from_slice(&bytes).unwrap();
        (status, value)
    }

    fn notification_count(&self) -> i64 {
        self.db.with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM notifications", [], |row| row.get(0))
                .unwrap()
        })
    }
}

#[tokio::test]
async fn unauthorized_admin_requests_are_rejected() {
    let payload = json!({
        "title": "System notice",
        "body": "Scheduled maintenance tonight.",
        "level": "info",
        "recipients": [ALICE],
    });

    let h = Harness::new(Some(ADMIN_TOKEN));
    let (status, _) = h
        .post_json(ADMIN_SYSTEM_NOTICE, None, payload.clone())
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = h
        .post_json(ADMIN_SYSTEM_NOTICE, Some("wrong-token"), payload.clone())
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(h.notification_count(), 0);

    let unconfigured = Harness::new(None);
    let (status, _) = unconfigured
        .post_json(ADMIN_SYSTEM_NOTICE, Some(ADMIN_TOKEN), payload)
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(unconfigured.notification_count(), 0);
}

#[tokio::test]
async fn valid_request_inserts_notification_for_specified_recipient() {
    let h = Harness::new(Some(ADMIN_TOKEN));

    let (status, body) = h
        .post_json(
            ADMIN_SYSTEM_NOTICE,
            Some(ADMIN_TOKEN),
            json!({
                "title": "校园喵同步恢复通知",
                "body": "校园喵内容同步已恢复正常。",
                "level": "info",
                "url": "https://open.oak.md/notices/1",
                "recipients": [ALICE, ALICE],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "sent": 1 }));

    let row = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT recipient_did, author_did, reason, reason_subject,
                    record_uri, record_cid, record_json, is_read
             FROM notifications",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                ))
            },
        )
        .unwrap()
    });
    assert_eq!(row.0, ALICE);
    assert_eq!(row.1, DEFAULT_SYSTEM_NOTICE_AUTHOR_DID);
    assert_eq!(row.2, "system-notice");
    assert_eq!(row.3, None);
    let expected_prefix = format!(
        "at://{}/open.campus.notification.systemNotice/",
        h.service_did
    );
    let suffix = row
        .4
        .strip_prefix(&expected_prefix)
        .expect("synthetic record_uri prefix");
    assert!(
        uuid::Uuid::parse_str(suffix).is_ok(),
        "expected uuid suffix, got {suffix}"
    );
    assert!(
        is_valid_cid_v1_raw(&row.5),
        "expected valid CIDv1, got {}",
        row.5
    );
    assert_eq!(row.5, cid_from_bytes(row.6.as_bytes()));
    assert_eq!(row.7, 0);

    let record: Value = serde_json::from_str(&row.6).unwrap();
    assert_eq!(
        record,
        json!({
            "$type": "open.campus.notification.systemNotice",
            "title": "校园喵同步恢复通知",
            "body": "校园喵内容同步已恢复正常。",
            "level": "info",
            "url": "https://open.oak.md/notices/1",
        })
    );

    // Omitting url must omit the key from record_json.
    let (status, body) = h
        .post_json(
            ADMIN_SYSTEM_NOTICE,
            Some(ADMIN_TOKEN),
            json!({
                "title": "Warning notice",
                "body": "Please update your app.",
                "level": "warning",
                "recipients": [BOB],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "sent": 1 }));

    let bob_record_json: String = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT record_json FROM notifications WHERE recipient_did = ?1",
            [BOB],
            |r| r.get(0),
        )
        .unwrap()
    });
    let bob_record: Value = serde_json::from_str(&bob_record_json).unwrap();
    assert_eq!(
        bob_record,
        json!({
            "$type": "open.campus.notification.systemNotice",
            "title": "Warning notice",
            "body": "Please update your app.",
            "level": "warning",
        })
    );
    assert!(bob_record.get("url").is_none());
}

#[tokio::test]
async fn omitting_recipients_targets_all_active_users() {
    let h = Harness::new(Some(ADMIN_TOKEN));

    let (status, body) = h
        .post_json(
            ADMIN_SYSTEM_NOTICE,
            Some(ADMIN_TOKEN),
            json!({
                "title": "Broadcast 1",
                "body": "Sent to all active users.",
                "level": "info",
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "sent": 2 }));

    let recipients: Vec<String> = h.db.with_conn(|conn| {
        let mut stmt = conn
            .prepare("SELECT recipient_did FROM notifications ORDER BY recipient_did")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    });
    assert_eq!(recipients, vec![ALICE.to_owned(), BOB.to_owned()]);

    // Explicit null recipients also targets all active users and generates a new unique URI.
    let (status, body) = h
        .post_json(
            ADMIN_SYSTEM_NOTICE,
            Some(ADMIN_TOKEN),
            json!({
                "title": "Broadcast 2",
                "body": "Second broadcast.",
                "level": "warning",
                "url": null,
                "recipients": null,
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "sent": 2 }));

    let distinct_uris: i64 = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT COUNT(DISTINCT record_uri) FROM notifications",
            [],
            |r| r.get(0),
        )
        .unwrap()
    });
    assert_eq!(distinct_uris, 2);
}

#[tokio::test]
async fn invalid_inputs_and_recipients_are_rejected() {
    let h = Harness::new(Some(ADMIN_TOKEN));

    let cases = [
        json!({"title": "", "body": "ok", "level": "info", "recipients": [ALICE]}),
        json!({"title": "   ", "body": "ok", "level": "info", "recipients": [ALICE]}),
        json!({"title": "a".repeat(121), "body": "ok", "level": "info", "recipients": [ALICE]}),
        json!({"title": "ok", "body": "", "level": "info", "recipients": [ALICE]}),
        json!({"title": "ok", "body": "b".repeat(2001), "level": "info", "recipients": [ALICE]}),
        json!({"title": "ok", "body": "ok", "level": "error", "recipients": [ALICE]}),
        json!({"title": "ok", "body": "ok", "level": "INFO", "recipients": [ALICE]}),
        json!({"title": "ok", "body": "ok", "level": "info", "url": "http://open.oak.md", "recipients": [ALICE]}),
        json!({"title": "ok", "body": "ok", "level": "info", "url": "https://user:pass@open.oak.md/notices/1", "recipients": [ALICE]}),
        json!({"title": "ok", "body": "ok", "level": "info", "url": "javascript:alert(1)", "recipients": [ALICE]}),
        json!({"title": "ok", "body": "ok", "level": "info", "url": "", "recipients": [ALICE]}),
        json!({"title": "ok", "body": "ok", "level": "info", "recipients": []}),
        json!({"title": "ok", "body": "ok", "level": "info", "recipients": ["did:web:missing.test"]}),
        json!({"title": "ok", "body": "ok", "level": "info", "recipients": [ALICE, SHADOW]}),
        json!({"title": "ok", "body": "ok", "level": "info", "recipients": [ALICE, DEACTIVATED]}),
        json!({"title": "ok", "body": "ok", "level": "info", "recipients": [ALICE, MERGED]}),
    ];

    for payload in cases {
        let (status, body) = h
            .post_json(ADMIN_SYSTEM_NOTICE, Some(ADMIN_TOKEN), payload.clone())
            .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "expected 400 for {payload}, got {status} {body}"
        );
    }

    // Rejections must be atomic: zero rows inserted even when ALICE accompanied an inactive user.
    assert_eq!(h.notification_count(), 0);
}

#[tokio::test]
async fn grouped_notifications_returns_system_notice_and_respects_preferences() {
    let h = Harness::new(Some(ADMIN_TOKEN));

    let (status, _) = h
        .post_json(
            ADMIN_SYSTEM_NOTICE,
            Some(ADMIN_TOKEN),
            json!({
                "title": "First notice",
                "body": "Details with link",
                "level": "info",
                "url": "https://open.oak.md/status",
                "recipients": [ALICE],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = h
        .post_json(
            ADMIN_SYSTEM_NOTICE,
            Some(ADMIN_TOKEN),
            json!({
                "title": "Second warning",
                "body": "No url attached",
                "level": "warning",
                "recipients": [ALICE],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let (status, unread) = h.get_json(UNREAD_COUNT, &h.alice_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unread["count"], 2);

    let (status, grouped) = h.get_json(GROUPED_NOTIFICATIONS, &h.alice_token).await;
    assert_eq!(status, StatusCode::OK, "{grouped}");
    let groups = grouped["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2, "each system notice must be its own group");
    assert_eq!(
        grouped["relatedViews"].as_array().unwrap().len(),
        0,
        "system notices must not require a post view"
    );

    // Newest first (id DESC when timestamps are equal or later).
    assert_eq!(groups[0]["count"], 1);
    assert_eq!(groups[0]["isRead"], false);
    assert_eq!(
        groups[0]["kind"],
        json!({
            "$type": "app.bsky.notification.getGroupedNotifications#systemNoticeNotification",
            "title": "Second warning",
            "body": "No url attached",
            "level": "warning",
        })
    );
    assert!(groups[0]["kind"].get("url").is_none());

    assert_eq!(groups[1]["count"], 1);
    assert_eq!(groups[1]["isRead"], false);
    assert_eq!(
        groups[1]["kind"],
        json!({
            "$type": "app.bsky.notification.getGroupedNotifications#systemNoticeNotification",
            "title": "First notice",
            "body": "Details with link",
            "level": "info",
            "url": "https://open.oak.md/status",
        })
    );
    assert_ne!(groups[0]["id"], groups[1]["id"]);

    // Bob did not receive any notices.
    let (status, bob_grouped) = h.get_json(GROUPED_NOTIFICATIONS, &h.bob_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bob_grouped["groups"], json!([]));

    // listNotifications also succeeds cleanly even when the official author DID is not in `users`.
    let (status, listed) = h.get_json(LIST_NOTIFICATIONS, &h.alice_token).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed["notifications"].as_array().unwrap().len(), 2);

    // Respects the existing preference query via the `systemNotice` channel mapping.
    h.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO notification_settings(user_did, preferences)
             VALUES (?1, '{\"systemNotice\":{\"list\":false}}')",
            [ALICE],
        )
        .unwrap();
    });
    let (status, hidden) = h.get_json(GROUPED_NOTIFICATIONS, &h.alice_token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hidden["groups"], json!([]));
}

#[tokio::test]
async fn malformed_record_json_does_not_crash_grouped_endpoint() {
    let h = Harness::new(Some(ADMIN_TOKEN));

    let (status, _) = h
        .post_json(
            ADMIN_SYSTEM_NOTICE,
            Some(ADMIN_TOKEN),
            json!({
                "title": "Healthy notice",
                "body": "Still visible alongside malformed rows",
                "level": "info",
                "recipients": [ALICE],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Inject both syntactically invalid JSON and structurally invalid JSON for system-notice.
    h.db.with_conn(|conn| {
        for (suffix, raw_json) in [
            ("bad-syntax", "{not valid json"),
            (
                "bad-shape",
                r#"{"$type":"open.campus.notification.systemNotice","title":123,"level":"unknown"}"#,
            ),
        ] {
            conn.execute(
                "INSERT INTO notifications (
                     recipient_did, author_did, reason, reason_subject,
                     record_uri, record_cid, record_json, is_read, created_at
                 ) VALUES (?1, ?2, 'system-notice', NULL, ?3, ?4, ?5, 0, ?6)",
                params![
                    ALICE,
                    DEFAULT_SYSTEM_NOTICE_AUTHOR_DID,
                    format!(
                        "at://{}/open.campus.notification.systemNotice/{suffix}",
                        h.service_did
                    ),
                    suffix,
                    raw_json,
                    DAY,
                ],
            )
            .unwrap();
        }
    });

    let (status, grouped) = h.get_json(GROUPED_NOTIFICATIONS, &h.alice_token).await;
    assert_eq!(status, StatusCode::OK, "{grouped}");
    let groups = grouped["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["kind"]["title"], "Healthy notice");
}

#[tokio::test]
async fn custom_author_and_service_did_are_recorded_on_inserted_notices() {
    const CUSTOM_AUTHOR: &str = "did:web:official.campus.test";
    const CUSTOM_SERVICE: &str = "did:web:notice-service.campus.test";
    let h = Harness::with_overrides(Some(ADMIN_TOKEN), Some(CUSTOM_AUTHOR), Some(CUSTOM_SERVICE));

    let (status, body) = h
        .post_json(
            ADMIN_SYSTEM_NOTICE,
            Some(ADMIN_TOKEN),
            json!({
                "title": "Custom author notice",
                "body": "Uses configured author DID.",
                "level": "info",
                "recipients": [ALICE],
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "sent": 1 }));

    let (author_did, record_uri, record_cid): (String, String, String) = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT author_did, record_uri, record_cid FROM notifications",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    });
    assert_eq!(author_did, CUSTOM_AUTHOR);
    let suffix = record_uri
        .strip_prefix(&format!(
            "at://{CUSTOM_SERVICE}/open.campus.notification.systemNotice/"
        ))
        .expect("custom service_did prefix in record_uri");
    assert!(
        uuid::Uuid::parse_str(suffix).is_ok(),
        "expected uuid suffix, got {suffix}"
    );
    assert!(
        is_valid_cid_v1_raw(&record_cid),
        "expected valid CIDv1, got {record_cid}"
    );
}
