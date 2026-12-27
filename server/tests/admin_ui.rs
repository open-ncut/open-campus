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
    auth::{ADMIN_COOKIE_NAME, hash_password, issue_tokens},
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
    jwt_secret: String,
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
    let jwt_secret = cfg.jwt_secret.clone();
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
        jwt_secret,
    }
}

async fn post_form(fx: &Fixture, path: &str, data: &str, htmx: bool) -> Resp {
    let mut request = Request::post(path)
        .header(header::ORIGIN, PUBLIC_URL)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(
            header::COOKIE,
            format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie),
        );
    if htmx {
        request = request.header("hx-request", "true");
    }
    send(&fx.app, request.body(Body::from(data.to_owned())).unwrap()).await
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

    // Self-hosted htmx only; no external CDN, no inline <script>, strict htmx-config (no style settling).
    assert!(page.body.contains("/admin/ui/static/htmx-2.0.4.min.js"));
    assert!(page.body.contains("attributesToSettle"));
    assert!(page.body.contains("allowScriptTags"));
    assert!(!page.body.contains("unpkg.com"));
    assert!(!page.body.contains("cdn."));
    assert!(!page.body.contains("<script>"));
    // Sync data rendered & XSS escaped by Askama.
    assert!(page.body.contains("北方工业大学"));
    assert!(page.body.contains("ncut-dlxy"));
    assert!(page.body.contains("dlxy-99"));
    // The two channels can have different states even with only one enabled source.
    assert!(page.body.contains("同步报错"));
    assert!(page.body.contains("暂无同步时间"));
    assert!(page.body.contains("1 个启用源"));
    assert!(!page.body.contains("<script>xss</script>"));
    assert!(
        page.body.contains("&lt;script&gt;xss") || page.body.contains("&#60;script&#62;xss"),
        "expected escaped script tag in body"
    );

    assert!(page.body.contains("/admin/ui/static/admin.js"));
    assert!(page.body.contains("/admin/ui/reports?status=open"));
    assert!(page.body.contains("/admin/ui/appeals?status=pending"));
    assert!(
        page.body
            .contains("待处理举报 <strong class=\"stat-value\">0</strong>")
    );
    insert_report(&fx.db, POST_URI, POST_CID, "待复核");
    let closed = insert_report(&fx.db, POST_URI, POST_CID, "已驳回");
    fx.db.with_conn(|conn| {
        conn.execute(
            "UPDATE moderation_reports SET status='dismissed' WHERE id=?1",
            [closed],
        )
        .unwrap();
    });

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
    assert!(!partial.body.contains("管理导航"));
    assert!(partial.body.contains("同步报错"));
    assert!(
        partial
            .body
            .contains("待处理举报 <strong class=\"stat-value\">1</strong>")
    );
}

#[tokio::test]
async fn reports_queue_detail_and_htmx_actions_enforce_csrf_and_record_actor_did() {
    let fx = setup().await;
    let r1 = insert_report(&fx.db, POST_URI, POST_CID, "刷屏广告 <b>bold</b>");
    let r2 = insert_report(&fx.db, POST2_URI, POST2_CID, "违规帖子");
    let r3 = insert_report(&fx.db, POST_URI, POST_CID, "脚本驳回测试");

    fx.db.with_conn(|conn| {
        conn.execute(
            "UPDATE moderation_reports SET reason_type=?1 WHERE id=?2",
            params!["custom#reason<unknown>", r3],
        )
        .unwrap();
    });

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
    // A translated reason retains its code. Unknown codes must remain visible and escaped.
    assert!(list.body.contains("垃圾信息"));
    assert!(list.body.contains("com.atproto.moderation.defs#reasonSpam"));
    assert!(list.body.contains("custom#reason"));
    assert!(!list.body.contains("<unknown>"));
    assert!(list.body.contains("本页 3 条记录"));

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

#[tokio::test]
async fn appeals_audit_share_notices_invites_and_readonly_admins_work_end_to_end() {
    let fx = setup().await;
    let cookie_header = format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie);

    // 1. Seed a label action on Bob's post and submit a real appeal from Bob.
    let label_resp = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/moderation/actions")
            .header(header::AUTHORIZATION, format!("Bearer {ADMIN_TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "action": "emitLabel",
                    "target": POST_URI,
                    "cid": POST_CID,
                    "label": "spam",
                    "note": "initial label"
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(label_resp.status, StatusCode::OK);

    let action_id: i64 = fx.db.with_conn(|conn| {
        conn.query_row(
            "SELECT id FROM moderation_inbox_actions ORDER BY id DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap()
    });
    let (bob_jwt, _) = issue_tokens(USER_DID, &fx.jwt_secret).unwrap();
    let appeal_create = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/xrpc/tools.ozone.inbox.appealActionedSubject")
            .header(header::AUTHORIZATION, format!("Bearer {bob_jwt}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "subject": {
                        "$type": "com.atproto.repo.strongRef",
                        "uri": POST_URI,
                        "cid": POST_CID,
                    },
                    "reason": "不是广告，请复核"
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(appeal_create.status, StatusCode::OK);

    // Appeals queue renders the pending appeal.
    let appeals_get = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/appeals?status=pending")
            .header(header::COOKIE, &cookie_header)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(appeals_get.status, StatusCode::OK);
    assert!(appeals_get.body.contains("不是广告，请复核"));
    assert!(
        appeals_get
            .body
            .contains(&format!("/admin/ui/appeals/{action_id}/resolve"))
    );

    // Cross-site HTMX POST on appeal resolve is rejected.
    let evil_appeal = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/admin/ui/appeals/{action_id}/resolve"))
            .header("hx-request", "true")
            .header(header::ORIGIN, "https://evil.example")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie_header)
            .body(Body::from("approved=true&note=csrf"))
            .unwrap(),
    )
    .await;
    assert_eq!(evil_appeal.status, StatusCode::FORBIDDEN);

    // Same-origin HTMX POST approves the appeal and attributes both reversal & approveAppeal to ADMIN_DID.
    let approve_appeal = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri(format!("/admin/ui/appeals/{action_id}/resolve"))
            .header("hx-request", "true")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie_header)
            .body(Body::from("approved=true&note=confirmed-false-positive"))
            .unwrap(),
    )
    .await;
    assert_eq!(approve_appeal.status, StatusCode::OK);
    assert!(approve_appeal.body.contains("approved"));

    // 2. Share stats page matches /admin/share/stats.
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let now_rfc = chrono::Utc::now().to_rfc3339();
    fx.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO post_views (post_uri, day, ip_hash, created_at)
             VALUES (?1, ?2, 'ip-a', ?3)",
            params![POST_URI, today, now_rfc],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO share_cards (id, post_uri, author_did, created_at)
             VALUES ('AbCd1234', ?1, ?2, ?3)",
            params![POST_URI, USER_DID, now_rfc],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO share_scans (card_id, day, ip_hash, created_at)
             VALUES ('AbCd1234', ?1, 'ip-b', ?2)",
            params![today, now_rfc],
        )
        .unwrap();
    });
    let share_get = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/share?days=7")
            .header(header::COOKIE, &cookie_header)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(share_get.status, StatusCode::OK);
    assert!(share_get.body.contains("AbCd1234"));
    assert!(share_get.body.contains("100.00%"));

    // 3. System notice: send via Web UI (HTMX) and via Bearer API; verify actor attribution.
    let notice_ui = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/notices")
            .header("hx-request", "true")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie_header)
            .body(Body::from(format!(
                "title={}&level=info&body={}&recipients={}",
                urlencoding::encode("系统维护通知"),
                urlencoding::encode("今晚 23:00 例行维护"),
                urlencoding::encode(USER_DID)
            )))
            .unwrap(),
    )
    .await;
    assert_eq!(notice_ui.status, StatusCode::OK);
    assert!(notice_ui.body.contains("已发送给 1 位活跃用户"));

    let notice_bearer = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/notifications/system")
            .header(header::AUTHORIZATION, format!("Bearer {ADMIN_TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "title": "脚本测试通知",
                    "body": "来自 Bearer token",
                    "level": "warning",
                    "recipients": [USER_DID]
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(notice_bearer.status, StatusCode::OK);

    // 4. Invite codes: cross-site POST rejected, same-origin issue & revoke succeed.
    let evil_invite = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/invites/issue")
            .header(header::ORIGIN, "https://evil.example")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie_header)
            .body(Body::from("count=1&ttl_days=30"))
            .unwrap(),
    )
    .await;
    assert_eq!(evil_invite.status, StatusCode::FORBIDDEN);

    let issue_resp = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/invites/issue")
            .header("hx-request", "true")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie_header)
            .body(Body::from("count=2&ttl_days=14&note=spring-welcome"))
            .unwrap(),
    )
    .await;
    assert_eq!(issue_resp.status, StatusCode::OK);
    assert!(!issue_resp.body.contains("<!doctype html>"));
    assert!(issue_resp.body.contains("已签发 2 个邀请码"));
    assert!(issue_resp.body.contains("OC-"));

    let invite_id: String = fx.db.with_conn(|conn| {
        conn.query_row(
            "SELECT id FROM invite_codes ORDER BY created_at DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap()
    });
    let revoke_resp = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/invites/revoke")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie_header)
            .body(Body::from(format!(
                "id={}&reason=test-revoke",
                urlencoding::encode(&invite_id)
            )))
            .unwrap(),
    )
    .await;
    assert_eq!(revoke_resp.status, StatusCode::SEE_OTHER);
    assert_eq!(revoke_resp.location(), Some("/admin/ui/invites"));

    let (revoked_by, revoke_reason): (Option<String>, Option<String>) = fx.db.with_conn(|conn| {
        conn.query_row(
            "SELECT revoked_by, revoke_reason FROM invite_codes WHERE id = ?1",
            [&invite_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    });
    assert_eq!(revoked_by.as_deref(), Some(ADMIN_DID));
    assert_eq!(revoke_reason.as_deref(), Some("test-revoke"));

    // 5. Audit log page displays DID and token actors across actions.
    let audit_page = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/audit?limit=50")
            .header(header::COOKIE, &cookie_header)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(audit_page.status, StatusCode::OK);
    assert!(audit_page.body.contains("approveAppeal"));
    assert!(audit_page.body.contains("sendSystemNotice"));
    assert!(audit_page.body.contains("inviteIssue"));
    assert!(audit_page.body.contains("inviteRevoke"));
    assert!(audit_page.body.contains(ADMIN_DID));

    let audit_pairs: Vec<(String, String)> = fx.db.with_conn(|conn| {
        let mut stmt = conn
            .prepare("SELECT action, actor FROM moderation_audit_log ORDER BY id ASC")
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    });
    assert!(audit_pairs.contains(&("emitLabel".into(), "token".into())));
    assert!(audit_pairs.contains(&("negateLabel".into(), ADMIN_DID.into())));
    assert!(audit_pairs.contains(&("approveAppeal".into(), ADMIN_DID.into())));
    assert!(audit_pairs.contains(&("sendSystemNotice".into(), ADMIN_DID.into())));
    assert!(audit_pairs.contains(&("sendSystemNotice".into(), "token".into())));
    assert!(audit_pairs.contains(&("inviteIssue".into(), ADMIN_DID.into())));
    assert!(audit_pairs.contains(&("inviteRevoke".into(), ADMIN_DID.into())));

    // 6. Read-only admins page shows roster and has no POST mutation endpoint.
    let admins_page = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/admins")
            .header(header::COOKIE, &cookie_header)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(admins_page.status, StatusCode::OK);
    assert!(admins_page.body.contains(ADMIN_HANDLE));
    assert!(admins_page.body.contains(ADMIN_DID));
    assert!(admins_page.body.contains("script:test"));

    let admins_post = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/admins")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::COOKIE, &cookie_header)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(admins_post.status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn invite_issue_and_revoke_roll_back_atomically_when_audit_insert_fails() {
    let fx = setup().await;
    let cookie_header = format!("{ADMIN_COOKIE_NAME}={}", fx.admin_cookie);

    // Block inserts into moderation_audit_log to prove invite issue rolls back completely.
    fx.db.with_conn(|conn| {
        conn.execute_batch(
            "CREATE TRIGGER block_mod_audit BEFORE INSERT ON moderation_audit_log
             BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
        )
        .unwrap();
    });

    let failed_issue = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/invites/issue")
            .header("hx-request", "true")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie_header)
            .body(Body::from("count=2&ttl_days=30&note=should-rollback"))
            .unwrap(),
    )
    .await;
    assert_eq!(failed_issue.status, StatusCode::INTERNAL_SERVER_ERROR);

    let (codes_after_fail, invite_audits_after_fail): (i64, i64) = fx.db.with_conn(|conn| {
        (
            conn.query_row("SELECT COUNT(*) FROM invite_codes", [], |r| r.get(0))
                .unwrap(),
            conn.query_row("SELECT COUNT(*) FROM invite_audit_log", [], |r| r.get(0))
                .unwrap(),
        )
    });
    assert_eq!(
        codes_after_fail, 0,
        "invite_codes must roll back when audit fails"
    );
    assert_eq!(
        invite_audits_after_fail, 0,
        "invite_audit_log must roll back when audit fails"
    );

    // Drop trigger, issue 1 invite cleanly, then re-enable trigger and verify revoke rolls back.
    fx.db.with_conn(|conn| {
        conn.execute_batch("DROP TRIGGER block_mod_audit;").unwrap();
    });
    let ok_issue = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/invites/issue")
            .header("hx-request", "true")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie_header)
            .body(Body::from("count=1&ttl_days=30"))
            .unwrap(),
    )
    .await;
    assert_eq!(ok_issue.status, StatusCode::OK);
    let invite_id: String = fx.db.with_conn(|conn| {
        conn.query_row("SELECT id FROM invite_codes LIMIT 1", [], |r| r.get(0))
            .unwrap()
    });

    fx.db.with_conn(|conn| {
        conn.execute_batch(
            "CREATE TRIGGER block_mod_audit BEFORE INSERT ON moderation_audit_log
             BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
        )
        .unwrap();
    });
    let failed_revoke = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/invites/revoke")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &cookie_header)
            .body(Body::from(format!(
                "id={}&reason=should-rollback",
                urlencoding::encode(&invite_id)
            )))
            .unwrap(),
    )
    .await;
    assert_eq!(failed_revoke.status, StatusCode::INTERNAL_SERVER_ERROR);

    let (revoked_at, revoke_audits): (Option<String>, i64) = fx.db.with_conn(|conn| {
        (
            conn.query_row(
                "SELECT revoked_at FROM invite_codes WHERE id = ?1",
                [&invite_id],
                |r| r.get(0),
            )
            .unwrap(),
            conn.query_row(
                "SELECT COUNT(*) FROM invite_audit_log WHERE action = 'revoke'",
                [],
                |r| r.get(0),
            )
            .unwrap(),
        )
    });
    assert!(
        revoked_at.is_none(),
        "invite revoke must roll back when moderation_audit_log insert fails"
    );
    assert_eq!(
        revoke_audits, 0,
        "invite_audit_log revoke entry must roll back when moderation_audit_log insert fails"
    );
}

#[tokio::test]
async fn notice_broadcast_requires_explicit_confirmation_and_empty_recipients() {
    let fx = setup().await;
    let path = "/admin/ui/notices";
    for recipients in [
        "",
        "recipients=%20%0A",
        "recipients=%2C%0D%0A%2C",
        "recipients=did:plc:userbob&confirm_all=true",
        "recipients=%2C&confirm_all=true",
    ] {
        let data = format!("title=Test&level=info&body=Hello&{recipients}");
        for htmx in [false, true] {
            let resp = post_form(&fx, path, &data, htmx).await;
            assert_eq!(resp.status, StatusCode::BAD_REQUEST);
            assert_eq!(resp.body.contains("<!doctype html>"), !htmx);
            assert!(resp.body.contains("role=\"alert\""));
            assert!(resp.body.contains("全站发送"));
        }
    }
    fx.db.with_conn(|conn| {
        for sql in [
            "SELECT COUNT(*) FROM notifications",
            "SELECT COUNT(*) FROM moderation_audit_log WHERE action='sendSystemNotice'",
        ] {
            assert_eq!(conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        }
    });
    let sent = post_form(
        &fx,
        path,
        "title=Test&level=info&body=Hello&recipients=&confirm_all=true",
        true,
    )
    .await;
    assert_eq!(sent.status, StatusCode::OK);
    assert!(sent.body.contains("已发送给 2 位活跃用户"));
    fx.db.with_conn(|conn| {
        let scope: String = conn
            .query_row(
                "SELECT json_extract(details_json, '$.scope') FROM moderation_audit_log
             WHERE action='sendSystemNotice' AND actor=?1",
                [ADMIN_DID],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(scope, "all");
    });
}

#[tokio::test]
async fn invite_mutations_keep_the_list_filter_separate_from_the_issued_owner() {
    let fx = setup().await;
    let filter = "?status=active&did=did%3Aplc%3Auserbob";
    let issue = format!("/admin/ui/invites/issue{filter}");
    let first = post_form(&fx, &issue, "did=did:plc:userbob&note=target-batch", true).await;
    assert_eq!(first.status, StatusCode::OK);
    assert!(first.body.contains("target-batch"));
    let second = post_form(&fx, &issue, "did=did:plc:adminalice&note=other-batch", true).await;
    assert_eq!(second.status, StatusCode::OK);
    assert!(second.body.contains("已签发 1 个邀请码"));
    assert!(second.body.contains("target-batch"));
    assert!(!second.body.contains("other-batch"));
    let invalid = post_form(&fx, &issue, "did=unknown", true).await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert!(invalid.body.contains("target-batch"));
    assert!(!invalid.body.contains("other-batch"));
    let id: String = fx.db.with_conn(|conn| {
        conn.query_row(
            "SELECT id FROM invite_codes WHERE inviter_did=?1",
            [USER_DID],
            |r| r.get(0),
        )
        .unwrap()
    });
    let revoked = post_form(
        &fx,
        &format!("/admin/ui/invites/revoke{filter}"),
        &format!("id={id}"),
        false,
    )
    .await;
    assert_eq!(revoked.status, StatusCode::SEE_OTHER);
    assert_eq!(
        revoked.location(),
        Some(format!("/admin/ui/invites{filter}").as_str())
    );
    let full = post_form(
        &fx,
        "/admin/ui/invites/issue?status=revoked",
        "count=1&note=active-batch",
        false,
    )
    .await;
    assert_eq!(full.status, StatusCode::OK);
    assert!(full.body.contains("target-batch"));
    assert!(!full.body.contains("active-batch"));
    assert!(full.body.contains("仅显示一次"));
}
