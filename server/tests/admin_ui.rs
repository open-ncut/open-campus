use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use open_campus_server::{
    admin::{
        self,
        ui::{HTMX_SHA256, HTMX_VERSION},
    },
    auth::{ADMIN_COOKIE_NAME, hash_password},
    config::{Config, RequireLogin},
    db::Db,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

const ADMIN_DID: &str = "did:plc:adminalice";
const ADMIN_HANDLE: &str = "alice.campus.local";
const ADMIN_PASSWORD: &str = "AdminPrimary#2026";
const USER_DID: &str = "did:plc:userbob";
const USER_HANDLE: &str = "bob.campus.local";
const POST_URI: &str = "at://did:plc:userbob/app.bsky.feed.post/post1";
const POST_CID: &str = "bafkreipost1cid";
const POST2_URI: &str = "at://did:plc:userbob/app.bsky.feed.post/post2";
const POST2_CID: &str = "bafkreipost2cid";
const PUBLIC_URL: &str = "https://campus.example.edu";
const ADMIN_TOKEN: &str = "bearer-ops-token";
const CREATED_AT: &str = "2026-12-11T00:00:00Z";

struct Fixture {
    app: Router,
    db: Db,
    admin_cookie: String,
}

struct Resp {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Resp {
    fn location(&self) -> Option<&str> {
        self.headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
}

async fn send(app: &Router, req: Request<Body>) -> Resp {
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    Resp {
        status,
        headers,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

async fn setup() -> Fixture {
    let mut cfg = Config::from_env();
    cfg.is_production = true;
    cfg.require_login = RequireLogin::On;
    cfg.public_url = PUBLIC_URL.to_string();
    cfg.domain = "campus.local".to_string();
    cfg.admin_token = Some(ADMIN_TOKEN.to_string());
    cfg.blob_dir = std::env::temp_dir().join(format!("oc-admin-ui-{}", uuid::Uuid::new_v4()));

    let db = Db::open_in_memory().unwrap();
    let admin_hash = hash_password(ADMIN_PASSWORD).unwrap();

    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO users (did, handle, email, password_hash, is_external, account_type, lifecycle_state, created_at)
             VALUES (?1, ?2, 'alice@campus.local', ?3, 0, 'active', 'active', ?4)",
            params![ADMIN_DID, ADMIN_HANDLE, admin_hash, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO users (did, handle, is_external, account_type, lifecycle_state, created_at)
             VALUES (?1, ?2, 0, 'active', 'active', ?3)",
            params![USER_DID, USER_HANDLE, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO posts (uri, rkey, cid, author_did, text, source, created_at)
             VALUES (?1, 'post1', ?2, ?3, '涉嫌广告内容 <script>alert(1)</script>', 'local', ?4)",
            params![POST_URI, POST_CID, USER_DID, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO posts (uri, rkey, cid, author_did, text, source, created_at)
             VALUES (?1, 'post2', ?2, ?3, '待下架违规帖子', 'local', ?4)",
            params![POST2_URI, POST2_CID, USER_DID, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sync_state (source, last_post_id, posts_synced, last_synced_at, last_error)
             VALUES ('dlxy', 'dlxy-99', 42, '2026-12-11T10:00:00Z', '<script>xss</script>')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sync_sources (source_key, driver, school_id, school_name, display_name, feed_rkey, enabled, pinned, updated_at)
             VALUES ('ncut-dlxy', 'dlxy', 12, '北方工业大学', '北方工业大学', 'ncut-dlxy', 1, 1, ?1)",
            params![CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sync_state (source, last_post_id, posts_synced, last_synced_at, last_error)
             VALUES ('ncut-dlxy', '12345', 88, '2026-12-11T11:00:00Z', NULL)",
            [],
        )
        .unwrap();
    });

    admin::add_admin(&db, ADMIN_DID, Some("ops"), "script:test").unwrap();
    let app = build_router(AppState::new(cfg, db.clone()));

    let login = send(
        &app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/login")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(format!(
                "identifier={}&password={}",
                urlencoding::encode(ADMIN_HANDLE),
                urlencoding::encode(ADMIN_PASSWORD)
            )))
            .unwrap(),
    )
    .await;
    assert_eq!(login.status, StatusCode::SEE_OTHER);
    let set_cookie = login
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    let admin_cookie = set_cookie
        .strip_prefix(&format!("{ADMIN_COOKIE_NAME}="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();

    Fixture {
        app,
        db,
        admin_cookie,
    }
}

fn insert_report(db: &Db, uri: &str, cid: &str, reason: &str) -> i64 {
    db.with_conn(|conn| {
        conn.query_row(
            "INSERT INTO moderation_reports
             (reporter_did, subject_type, subject_uri, subject_cid, reason_type, reason, created_at)
             VALUES (?1, 'strongRef', ?2, ?3, 'com.atproto.moderation.defs#reasonSpam', ?4, ?5)
             RETURNING id",
            params![ADMIN_DID, uri, cid, reason, CREATED_AT],
            |r| r.get(0),
        )
        .unwrap()
    })
}

#[tokio::test]
async fn static_htmx_and_css_are_self_hosted_with_strict_csp() {
    let fx = setup().await;

    let htmx_resp = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/static/htmx-2.0.4.min.js")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(htmx_resp.status, StatusCode::OK);
    assert_eq!(
        htmx_resp.header("content-type"),
        Some("application/javascript; charset=utf-8")
    );
    assert_eq!(htmx_resp.header("x-content-type-options"), Some("nosniff"));
    assert!(
        htmx_resp
            .body
            .contains(&format!("version:\"{HTMX_VERSION}\""))
    );
    let digest = hex::encode(Sha256::digest(htmx_resp.body.as_bytes()));
    assert_eq!(digest, HTMX_SHA256);

    let css_resp = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/static/admin.css")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(css_resp.status, StatusCode::OK);
    assert_eq!(
        css_resp.header("content-type"),
        Some("text/css; charset=utf-8")
    );
    assert!(css_resp.body.contains(".htmx-indicator"));
}

#[tokio::test]
async fn overview_sync_status_and_htmx_partial_escape_html_and_use_no_cdn() {
    let fx = setup().await;

    let page = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(page.header("cache-control"), Some("no-store"));
    let csp = page.header("content-security-policy").unwrap();
    assert!(csp.contains("script-src 'self'"));
    assert!(csp.contains("style-src 'self'"));
    assert!(!csp.contains("unsafe-inline"));
    assert!(!csp.contains("unsafe-eval"));

    // Self-hosted htmx only; no external CDN and no inline <script>.
    assert!(page.body.contains("/admin/ui/static/htmx-2.0.4.min.js"));
    assert!(!page.body.contains("unpkg.com"));
    assert!(!page.body.contains("cdn."));
    assert!(!page.body.contains("<script>"));
    // Sync data rendered & XSS escaped by Askama.
    assert!(page.body.contains("北方工业大学"));
    assert!(page.body.contains("ncut-dlxy"));
    assert!(page.body.contains("dlxy-99"));
    assert!(!page.body.contains("<script>xss</script>"));
    assert!(
        page.body.contains("&lt;script&gt;xss") || page.body.contains("&#60;script&#62;xss"),
        "expected escaped script tag in body"
    );

    // HTMX partial refresh returns fragment without full <html> shell.
    let partial = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/sync/status")
            .header("hx-request", "true")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(partial.status, StatusCode::OK);
    assert!(!partial.body.contains("<!doctype html>"));
    assert!(partial.body.contains("ncut-dlxy"));
}

#[tokio::test]
async fn reports_queue_detail_and_htmx_actions_enforce_csrf_and_record_actor_did() {
    let fx = setup().await;
    let r1 = insert_report(&fx.db, POST_URI, POST_CID, "刷屏广告 <b>bold</b>");
    let r2 = insert_report(&fx.db, POST2_URI, POST2_CID, "违规帖子");
    let r3 = insert_report(&fx.db, POST_URI, POST_CID, "脚本驳回测试");

    // Unauthenticated access to reports redirects to login.
    let unauth = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/reports")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(unauth.status, StatusCode::SEE_OTHER);
    assert_eq!(unauth.location(), Some("/admin/ui/login"));

    // Authenticated queue lists open reports and escapes HTML.
    let list = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/reports?status=open")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(list.status, StatusCode::OK);
    assert!(list.body.contains(&format!("/admin/ui/reports/{r1}")));
    assert!(
        list.body.contains("&#60;b&#62;bold") || list.body.contains("&lt;b&gt;bold"),
        "expected escaped report reason"
    );
    assert!(!list.body.contains("<b>bold</b>"));

    // Report detail shows post preview (escaped) and actions.
    let detail = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri(format!("/admin/ui/reports/{r1}"))
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(detail.status, StatusCode::OK);
    assert!(detail.body.contains(USER_HANDLE));
    assert!(
        detail.body.contains("&#60;script&#62;alert(1)")
            || detail.body.contains("&lt;script&gt;alert(1)"),
        "expected escaped post text"
    );
    assert!(!detail.body.contains("<script>alert(1)</script>"));

    // HTMX POST with cross-site Origin MUST be rejected by require_same_origin_post (403).
    let cross_site_htmx = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/admin/ui/reports/{r1}/action"))
            .header("hx-request", "true")
            .header(header::ORIGIN, "https://evil.example")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie),
            )
            .body(Body::from("action=emitLabel&label=spam&note=csrf"))
            .unwrap(),
    )
    .await;
    assert_eq!(cross_site_htmx.status, StatusCode::FORBIDDEN);

    // HTMX POST with same-origin Origin resolves report #1 via emitLabel and records admin DID.
    let htmx_ok = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/admin/ui/reports/{r1}/action"))
            .header("hx-request", "true")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie),
            )
            .body(Body::from("action=emitLabel&label=spam&note=web-labeled"))
            .unwrap(),
    )
    .await;
    assert_eq!(htmx_ok.status, StatusCode::OK);
    assert!(!htmx_ok.body.contains("<!doctype html>"));
    assert!(htmx_ok.body.contains("report-detail-panel"));
    assert!(htmx_ok.body.contains("resolved"));
    assert!(htmx_ok.body.contains("spam"));
    assert!(htmx_ok.body.contains(ADMIN_DID));

    // Standard non-HTMX POST resolves report #2 via takedownPost and removes post from DB.
    let takedown = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/admin/ui/reports/{r2}/action"))
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie),
            )
            .body(Body::from("action=takedownPost&note=removed-via-ui"))
            .unwrap(),
    )
    .await;
    assert_eq!(takedown.status, StatusCode::SEE_OTHER);
    assert_eq!(
        takedown.location(),
        Some(format!("/admin/ui/reports/{r2}").as_str())
    );

    let post2_exists: bool = fx.db.with_conn(|conn| {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM posts WHERE uri = ?1)",
            [POST2_URI],
            |r| r.get(0),
        )
        .unwrap()
    });
    assert!(!post2_exists);

    // Bearer admin_token JSON API still works and records actor = "token" in moderation_audit_log.
    let bearer_dismiss = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/moderation/actions")
            .header(header::AUTHORIZATION, format!("Bearer {ADMIN_TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"action": "dismissReport", "reportId": r3, "note": "via-script"})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(bearer_dismiss.status, StatusCode::OK);

    // Verify audit log actors via the existing JSON audit endpoint.
    let audit_resp = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/moderation/audit?limit=10")
            .header(header::AUTHORIZATION, format!("Bearer {ADMIN_TOKEN}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(audit_resp.status, StatusCode::OK);
    let audit_json: Value = serde_json::from_str(&audit_resp.body).unwrap();
    let entries = audit_json["audit"].as_array().unwrap();

    let by_report = |rid: i64| {
        entries
            .iter()
            .find(|e| e["reportId"].as_i64() == Some(rid))
            .expect("audit entry for report")
    };
    assert_eq!(by_report(r1)["actor"], ADMIN_DID);
    assert_eq!(by_report(r1)["action"], "emitLabel");
    assert_eq!(by_report(r2)["actor"], ADMIN_DID);
    assert_eq!(by_report(r2)["action"], "takedownPost");
    assert_eq!(by_report(r3)["actor"], "token");
    assert_eq!(by_report(r3)["action"], "dismissReport");
}
