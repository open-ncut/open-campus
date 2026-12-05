use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use chrono::Utc;
use open_campus_server::{
    auth::issue_tokens, config::Config, db::Db, state::AppState, xrpc::build_router,
};
use rusqlite::params;
use serde_json::{Value, json};
use tower::ServiceExt;

const ALICE: &str = "did:web:alice.test";
const BOB: &str = "did:web:bob.test";
const DAY: &str = "2026-12-05T00:00:00Z";
const ADMIN: &str = "test-admin";
const CREATE_CARD: &str = "/xrpc/app.openncut.share.createCard";
const TRACK_SCAN: &str = "/xrpc/app.openncut.share.trackScan";
const TRACK_VIEW: &str = "/xrpc/app.openncut.share.trackView";
const RESOLVE_CARD: &str = "/xrpc/app.openncut.share.resolveCard";
const CREATE_ACCOUNT: &str = "/xrpc/com.atproto.server.createAccount";

struct Harness {
    app: Router,
    db: Db,
    alice: String,
    bob: String,
}

impl Harness {
    fn new() -> Self {
        Self::with_share_daily_limit(20)
    }

    fn with_share_daily_limit(limit: u32) -> Self {
        let mut config = Config::from_env();
        config.rate_limit_per_min = 0;
        config.share_daily_limit = limit;
        config.admin_token = Some(ADMIN.to_owned());
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            for (did, handle) in [(ALICE, "alice.test"), (BOB, "bob.test")] {
                conn.execute(
                    "INSERT INTO users(did, handle, created_at) VALUES (?1, ?2, ?3)",
                    params![did, handle, DAY],
                )
                .unwrap();
            }
        });
        let alice = issue_tokens(ALICE, &config.jwt_secret).unwrap().0;
        let bob = issue_tokens(BOB, &config.jwt_secret).unwrap().0;
        let app = build_router(AppState::new(config, db.clone()));
        Self {
            app,
            db,
            alice,
            bob,
        }
    }

    fn add_post(&self, author: &str, rkey: &str, source: &str) -> String {
        let uri = format!("at://{author}/app.bsky.feed.post/{rkey}");
        self.db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO posts(uri, rkey, cid, author_did, text, source, created_at)
                 VALUES (?1, ?2, 'cid', ?3, ?4, ?5, ?6)",
                params![uri, rkey, author, format!("post {rkey}"), source, DAY],
            )
            .unwrap();
        });
        uri
    }

    fn add_share_card(&self, id: &str) {
        self.db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO share_cards (id, post_uri, author_did, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    id,
                    format!("at://{ALICE}/app.bsky.feed.post/one"),
                    ALICE,
                    DAY
                ],
            )
            .unwrap();
        });
    }

    async fn post(
        &self,
        path: &str,
        token: Option<&str>,
        forwarded_for: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut builder = Request::post(path).header(header::CONTENT_TYPE, "application/json");
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(forwarded_for) = forwarded_for {
            builder = builder.header("x-forwarded-for", forwarded_for);
        }
        let response = self
            .app
            .clone()
            .oneshot(builder.body(Body::from(body.to_string())).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1_000_000).await.unwrap();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        (status, value)
    }

    async fn create_card(&self, post_uri: &str) -> Value {
        let (status, body) = self
            .post(
                CREATE_CARD,
                Some(&self.alice),
                None,
                json!({ "postUri": post_uri }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn get(&self, path: &str, token: Option<&str>) -> (StatusCode, Value) {
        let mut builder = Request::get(path);
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let response = self
            .app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1_000_000).await.unwrap();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        (status, value)
    }

    fn count(&self, sql: &str, card_id: &str) -> i64 {
        self.db.with_conn(|conn| {
            conn.query_row(sql, params![card_id], |row| row.get(0))
                .unwrap()
        })
    }
}

#[tokio::test]
async fn create_card_requires_auth_and_persists_each_call() {
    let h = Harness::new();
    let uri = h.add_post(ALICE, "one", "local");

    let (status, _) = h
        .post(CREATE_CARD, None, None, json!({ "postUri": uri.clone() }))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = h
        .post(
            CREATE_CARD,
            Some(&h.alice),
            None,
            json!({ "postUri": "at://did:web:alice.test/app.bsky.feed.post/missing" }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let first = h.create_card(&uri).await;
    let card_id = first["cardId"].as_str().unwrap();
    assert_eq!(card_id.len(), 8, "card id should be eight chars: {card_id}");
    assert!(
        card_id.chars().all(|c| c.is_ascii_alphanumeric()),
        "card id should be alphanumeric: {card_id}"
    );
    assert_eq!(first["postUri"].as_str(), Some(uri.as_str()));
    let expected_share_path = format!("/profile/alice.test/post/one?share={card_id}");
    assert_eq!(
        first["sharePath"].as_str(),
        Some(expected_share_path.as_str())
    );
    let expected_short_path = format!("/s/{card_id}");
    assert_eq!(
        first["shortPath"].as_str(),
        Some(expected_short_path.as_str())
    );

    let row: (String, String, String, String) = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT post_uri, author_did, card_variant, source FROM share_cards WHERE id = ?1",
            params![card_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap()
    });
    assert_eq!(
        row,
        (
            uri.clone(),
            ALICE.to_string(),
            "post".to_string(),
            "local".to_string()
        )
    );

    let second = h.create_card(&uri).await;
    assert_ne!(second["cardId"].as_str(), Some(card_id));
    assert_eq!(
        h.count("SELECT COUNT(*) FROM share_cards WHERE id = ?1", card_id),
        1
    );
    assert_eq!(
        h.db.with_conn(|conn| conn
            .query_row("SELECT COUNT(*) FROM share_cards", [], |row| row
                .get::<_, i64>(0))
            .unwrap()),
        2
    );
}

#[tokio::test]
async fn resolve_card_returns_the_canonical_share_path() {
    let h = Harness::new();
    let uri = h.add_post(ALICE, "one", "local");
    let card = h.create_card(&uri).await;
    let card_id = card["cardId"].as_str().unwrap();

    let (status, body) = h
        .get(&format!("{RESOLVE_CARD}?cardId={card_id}"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["cardId"].as_str(), Some(card_id));
    let expected_share_path = format!("/profile/alice.test/post/one?share={card_id}");
    assert_eq!(
        body["sharePath"].as_str(),
        Some(expected_share_path.as_str())
    );
    let expected_short_path = format!("/s/{card_id}");
    assert_eq!(
        body["shortPath"].as_str(),
        Some(expected_short_path.as_str())
    );

    let (status, _) = h
        .get(&format!("{RESOLVE_CARD}?cardId=sc_missing"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = h.get(&format!("{RESOLVE_CARD}?cardId=bad"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn create_card_daily_limit_is_per_viewer() {
    let h = Harness::with_share_daily_limit(2);
    let uri = h.add_post(ALICE, "capped", "local");

    h.create_card(&uri).await;
    h.create_card(&uri).await;

    let (status, body) = h
        .post(
            CREATE_CARD,
            Some(&h.alice),
            None,
            json!({ "postUri": uri.as_str() }),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["error"], "RateLimitExceeded");
    assert_eq!(
        body["message"],
        "Daily share-card limit reached. Try again tomorrow."
    );

    let (status, body) = h
        .post(
            CREATE_CARD,
            Some(&h.bob),
            None,
            json!({ "postUri": uri.as_str() }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn create_card_rejects_blocked_posts() {
    let h = Harness::new();
    let uri = h.add_post(BOB, "blocked", "dlxy");
    h.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO blocks (uri, rkey, blocker_did, blocked_did, created_at)
             VALUES (?1, 'blocked-block', ?2, ?3, ?4)",
            params![
                format!("at://{ALICE}/app.bsky.graph.block/blocked-block"),
                ALICE,
                BOB,
                DAY
            ],
        )
        .unwrap();
    });

    let (status, body) = h
        .post(CREATE_CARD, Some(&h.alice), None, json!({ "postUri": uri }))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(
        h.db.with_conn(|conn| conn
            .query_row("SELECT COUNT(*) FROM share_cards", [], |row| row
                .get::<_, i64>(0))
            .unwrap()),
        0
    );
}

#[tokio::test]
async fn track_scan_dedupes_and_ignores_unknown_cards() {
    let h = Harness::new();
    let uri = h.add_post(ALICE, "one", "local");
    let card = h.create_card(&uri).await;
    let card_id = card["cardId"].as_str().unwrap().to_string();
    let forwarded = "198.51.100.1, 203.0.113.9";

    for _ in 0..2 {
        let (status, body) = h
            .post(
                TRACK_SCAN,
                None,
                Some(forwarded),
                json!({ "cardId": card_id.as_str() }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({ "ok": true }));
    }
    assert_eq!(
        h.count(
            "SELECT COUNT(*) FROM share_scans WHERE card_id = ?1",
            &card_id
        ),
        1
    );

    let (status, _) = h
        .post(
            TRACK_SCAN,
            None,
            Some("203.0.113.10"),
            json!({ "cardId": card_id.as_str() }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        h.count(
            "SELECT COUNT(*) FROM share_scans WHERE card_id = ?1",
            &card_id
        ),
        2
    );

    let (status, body) = h
        .post(
            TRACK_SCAN,
            None,
            Some(forwarded),
            json!({ "cardId": "sc_missing" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "ok": true }));
    assert_eq!(
        h.count(
            "SELECT COUNT(*) FROM share_scans WHERE card_id = ?1",
            "sc_missing"
        ),
        0
    );

    let too_long = "x".repeat(65);
    for invalid in ["", "has space", too_long.as_str()] {
        let (status, _) = h
            .post(
                TRACK_SCAN,
                None,
                Some(forwarded),
                json!({ "cardId": invalid }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{invalid:?}");
    }
}

#[tokio::test]
async fn track_view_dedupes_and_ignores_unknown_posts() {
    let h = Harness::new();
    let uri = h.add_post(ALICE, "view", "local");
    let forwarded = "198.51.100.1, 203.0.113.9";

    for _ in 0..2 {
        let (status, body) = h
            .post(
                TRACK_VIEW,
                None,
                Some(forwarded),
                json!({ "postUri": uri.as_str() }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({ "ok": true }));
    }
    assert_eq!(
        h.count("SELECT COUNT(*) FROM post_views WHERE post_uri = ?1", &uri),
        1
    );

    let unknown = "at://did:web:alice.test/app.bsky.feed.post/missing-view";
    let (status, body) = h
        .post(
            TRACK_VIEW,
            None,
            Some(forwarded),
            json!({ "postUri": unknown }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "ok": true }));
    assert_eq!(
        h.count(
            "SELECT COUNT(*) FROM post_views WHERE post_uri = ?1",
            unknown
        ),
        0
    );

    let too_long = format!("at://{}", "x".repeat(510));
    for invalid in ["", "https://example.test/post", too_long.as_str()] {
        let (status, _) = h
            .post(
                TRACK_VIEW,
                None,
                Some(forwarded),
                json!({ "postUri": invalid }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{invalid:?}");
    }
}

#[tokio::test]
async fn share_stats_funnel_daily_top_cards_and_admin_auth() {
    let h = Harness::new();
    let now = Utc::now();
    let today = now.format("%Y-%m-%d").to_string();
    let created = now.to_rfc3339();
    let post_uri = h.add_post(ALICE, "stats", "local");
    h.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO share_cards (id, post_uri, author_did, created_at)
             VALUES ('sc_stats', ?1, ?2, ?3)",
            params![post_uri, ALICE, created],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO share_scans (card_id, day, ip_hash, created_at)
             VALUES ('sc_stats', ?1, 'ip-hash', ?2)",
            params![today, created],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO post_views (post_uri, day, ip_hash, created_at)
             VALUES (?1, ?2, 'ip-hash', ?3)",
            params![post_uri, today, created],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO share_conversions (card_id, user_did, created_at)
             VALUES ('sc_stats', 'did:web:new.test', ?1)",
            params![created],
        )
        .unwrap();
    });

    let (status, stats) = h.get("/admin/share/stats?days=30", Some(ADMIN)).await;
    assert_eq!(status, StatusCode::OK, "{stats}");
    assert_eq!(stats["days"], 30);
    assert_eq!(stats["to"], today);
    assert_eq!(stats["funnel"]["postViews"], 1);
    assert_eq!(stats["funnel"]["cards"], 1);
    assert_eq!(stats["funnel"]["scans"], 1);
    assert_eq!(stats["funnel"]["signups"], 1);
    assert_eq!(stats["funnel"]["cardPerView"].as_f64(), Some(1.0));
    assert_eq!(stats["funnel"]["scanPerCard"].as_f64(), Some(1.0));
    assert_eq!(stats["funnel"]["signupPerScan"].as_f64(), Some(1.0));
    let daily = stats["daily"].as_array().unwrap();
    assert_eq!(daily.len(), 30);
    let today_row = daily
        .iter()
        .find(|row| row["day"] == today)
        .expect("today row");
    assert_eq!(today_row["postViews"], 1);
    assert_eq!(today_row["cards"], 1);
    assert_eq!(today_row["scans"], 1);
    assert_eq!(today_row["signups"], 1);
    let top = stats["topCards"].as_array().unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0]["cardId"], "sc_stats");
    assert_eq!(top[0]["postUri"], post_uri);
    assert_eq!(top[0]["authorDid"], ALICE);
    assert_eq!(top[0]["scans"], 1);
    assert_eq!(top[0]["signups"], 1);

    let (status, _) = h.get("/admin/share/stats?days=30", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, clamped_low) = h.get("/admin/share/stats?days=0", Some(ADMIN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(clamped_low["days"], 1);
    assert_eq!(clamped_low["daily"].as_array().unwrap().len(), 1);

    let (status, clamped_high) = h.get("/admin/share/stats?days=999", Some(ADMIN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(clamped_high["days"], 365);
    assert_eq!(clamped_high["daily"].as_array().unwrap().len(), 365);

    let (status, _) = h.get("/admin/share/stats?days=abc", Some(ADMIN)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let empty = Harness::new();
    let (status, empty_stats) = empty.get("/admin/share/stats?days=1", Some(ADMIN)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(empty_stats["funnel"]["postViews"], 0);
    assert_eq!(empty_stats["funnel"]["cards"], 0);
    assert!(empty_stats["funnel"]["cardPerView"].is_null());
    assert!(empty_stats["funnel"]["scanPerCard"].is_null());
    assert!(empty_stats["funnel"]["signupPerScan"].is_null());
}

#[tokio::test]
async fn create_account_attribution_ignores_missing_cards() {
    let h = Harness::new();
    h.add_share_card("sc_signup");

    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            None,
            json!({
                "handle": "share-signup",
                "email": "share-signup@example.test",
                "password": "password123",
                "shareCardId": "sc_signup"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let did = body["did"].as_str().unwrap().to_string();
    let attributed: i64 = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM share_conversions WHERE card_id = 'sc_signup' AND user_did = ?1",
            params![did],
            |row| row.get(0),
        )
        .unwrap()
    });
    assert_eq!(attributed, 1);

    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            None,
            json!({
                "handle": "share-invalid",
                "email": "share-invalid@example.test",
                "password": "password123",
                "shareCardId": "sc_missing"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let invalid_did = body["did"].as_str().unwrap().to_string();
    let invalid_conversions: i64 = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM share_conversions WHERE user_did = ?1",
            params![invalid_did],
            |row| row.get(0),
        )
        .unwrap()
    });
    assert_eq!(invalid_conversions, 0);

    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            None,
            json!({
                "handle": "share-unchanged",
                "email": "share-unchanged@example.test",
                "password": "password123"
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let unchanged_did = body["did"].as_str().unwrap().to_string();
    let unchanged_conversions: i64 = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM share_conversions WHERE user_did = ?1",
            params![unchanged_did],
            |row| row.get(0),
        )
        .unwrap()
    });
    assert_eq!(unchanged_conversions, 0);
}
