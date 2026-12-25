use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use chrono::{Duration, Utc};
use jsonwebtoken::{EncodingKey, Header, encode};
use open_campus_server::{
    admin,
    auth::{
        ADMIN_COOKIE_NAME, ADMIN_SESSION_TTL_SECS, Claims, SCOPE_ADMIN, hash_password, issue_tokens,
    },
    config::{Config, RequireLogin},
    db::Db,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::json;
use tower::ServiceExt;

const ADMIN_DID: &str = "did:plc:adminalice";
const ADMIN_HANDLE: &str = "alice.campus.local";
const ADMIN_PASSWORD: &str = "PrimaryAdminPass#2026";
const USER_DID: &str = "did:plc:normalbob";
const USER_HANDLE: &str = "bob.campus.local";
const USER_PASSWORD: &str = "NormalUserPass#2026";
const APP_PASSWORD_PLAIN: &str = "abcd-efgh-ijkl-mnop";
const PRIV_APP_PASSWORD_PLAIN: &str = "qrst-uvwx-yz12-3456";
const PUBLIC_URL: &str = "https://campus.example.edu";
const CREATED_AT: &str = "2026-12-11T00:00:00Z";

struct Fixture {
    app: Router,
    db: Db,
    jwt_secret: String,
    admin_token: String,
}

fn setup(is_production: bool) -> Fixture {
    setup_with_admin_origin(is_production, None)
}

fn setup_with_admin_origin(is_production: bool, admin_origin: Option<&str>) -> Fixture {
    let mut cfg = Config::from_env();
    cfg.is_production = is_production;
    cfg.require_login = if is_production {
        RequireLogin::On
    } else {
        RequireLogin::Off
    };
    cfg.public_url = if is_production {
        PUBLIC_URL.to_string()
    } else {
        "http://localhost:3000".to_string()
    };
    cfg.admin_origin = admin_origin.map(str::to_owned);
    cfg.domain = "campus.local".to_string();
    cfg.admin_token = Some("bearer-script-token".to_string());
    cfg.blob_dir = std::env::temp_dir().join(format!("oc-admin-auth-{}", uuid::Uuid::new_v4()));
    let jwt_secret = cfg.jwt_secret.clone();
    let admin_token = cfg.admin_token.clone().unwrap();

    let db = Db::open_in_memory().unwrap();
    let admin_hash = hash_password(ADMIN_PASSWORD).unwrap();
    let user_hash = hash_password(USER_PASSWORD).unwrap();
    let app_pw_hash = hash_password(APP_PASSWORD_PLAIN).unwrap();
    let priv_app_pw_hash = hash_password(PRIV_APP_PASSWORD_PLAIN).unwrap();

    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO users (did, handle, email, password_hash, is_external, account_type, lifecycle_state, created_at)
             VALUES (?1, ?2, 'alice@campus.local', ?3, 0, 'active', 'active', ?4)",
            params![ADMIN_DID, ADMIN_HANDLE, admin_hash, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO users (did, handle, email, password_hash, is_external, account_type, lifecycle_state, created_at)
             VALUES (?1, ?2, 'bob@campus.local', ?3, 0, 'active', 'active', ?4)",
            params![USER_DID, USER_HANDLE, user_hash, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO app_passwords (id, user_did, name, password_hash, privileged, created_at)
             VALUES ('ap-1', ?1, 'cli-reader', ?2, 0, ?3)",
            params![ADMIN_DID, app_pw_hash, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO app_passwords (id, user_did, name, password_hash, privileged, created_at)
             VALUES ('ap-2', ?1, 'cli-privileged', ?2, 1, ?3)",
            params![ADMIN_DID, priv_app_pw_hash, CREATED_AT],
        )
        .unwrap();
    });

    admin::add_admin(&db, ADMIN_DID, Some("initial admin"), "script:setup").unwrap();

    let app = build_router(AppState::new(cfg, db.clone()));
    Fixture {
        app,
        db,
        jwt_secret,
        admin_token,
    }
}

struct Resp {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Resp {
    fn set_cookies(&self) -> Vec<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_owned))
            .collect()
    }

    fn admin_cookie_value(&self) -> Option<String> {
        for raw in self.set_cookies() {
            if let Some(rest) = raw.strip_prefix(&format!("{ADMIN_COOKIE_NAME}=")) {
                let value = rest.split(';').next().unwrap_or_default();
                if !value.is_empty() {
                    return Some(value.to_owned());
                }
            }
        }
        None
    }

    fn location(&self) -> Option<&str> {
        self.headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok())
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

fn form_body(identifier: &str, password: &str) -> String {
    format!(
        "identifier={}&password={}",
        urlencoding::encode(identifier),
        urlencoding::encode(password)
    )
}

async fn post_login(
    app: &Router,
    identifier: &str,
    password: &str,
    origin: Option<&str>,
    referer: Option<&str>,
) -> Resp {
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri("/admin/ui/login")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    if let Some(referer) = referer {
        builder = builder.header(header::REFERER, referer);
    }
    let req = builder
        .body(Body::from(form_body(identifier, password)))
        .unwrap();
    send(app, req).await
}

#[tokio::test]
async fn admin_can_login_access_ui_and_logout_with_strict_cookie_attributes() {
    // Production mode (RequireLogin::On + Secure cookie).
    let fx = setup(true);

    // Unauthenticated GET /admin/ui/ redirects to login (not blocked by site-wide viewer gate).
    let unauth = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(unauth.status, StatusCode::SEE_OTHER);
    assert_eq!(unauth.location(), Some("/admin/ui/login"));

    // GET /admin/ui/login renders login form with no-store and strict CSP.
    let login_get = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/login")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(login_get.status, StatusCode::OK);
    assert_eq!(
        login_get
            .headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert!(
        login_get
            .headers
            .contains_key(header::CONTENT_SECURITY_POLICY)
    );

    // Normal admin login with primary password succeeds.
    let login = post_login(
        &fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        Some(PUBLIC_URL),
        None,
    )
    .await;
    assert_eq!(login.status, StatusCode::SEE_OTHER);
    assert_eq!(login.location(), Some("/admin/ui/"));

    let set_cookie = login
        .set_cookies()
        .into_iter()
        .next()
        .expect("oc_admin Set-Cookie");
    assert!(set_cookie.starts_with("oc_admin="), "cookie: {set_cookie}");
    assert!(set_cookie.contains("HttpOnly"), "cookie: {set_cookie}");
    assert!(set_cookie.contains("Secure"), "cookie: {set_cookie}");
    assert!(
        set_cookie.contains("SameSite=Strict"),
        "cookie: {set_cookie}"
    );
    assert!(set_cookie.contains("Path=/admin"), "cookie: {set_cookie}");
    assert!(
        set_cookie.contains(&format!("Max-Age={ADMIN_SESSION_TTL_SECS}")),
        "cookie: {set_cookie}"
    );
    let cookie_val = login.admin_cookie_value().unwrap();

    // Authenticated GET /admin/ui/ succeeds.
    let dash = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(header::COOKIE, format!("{ADMIN_COOKIE_NAME}={cookie_val}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(dash.status, StatusCode::OK);
    assert!(dash.body.contains(ADMIN_HANDLE));
    assert!(dash.body.contains("值班概览"));

    // Logout clears cookie and revokes JWT so replaying old cookie fails.
    let logout = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/logout")
            .header(header::ORIGIN, PUBLIC_URL)
            .header(header::COOKIE, format!("{ADMIN_COOKIE_NAME}={cookie_val}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(logout.status, StatusCode::SEE_OTHER);
    assert_eq!(logout.location(), Some("/admin/ui/login"));
    let cleared = logout.set_cookies().into_iter().next().unwrap();
    assert!(cleared.contains("oc_admin=;"));
    assert!(cleared.contains("Max-Age=0"));

    let replayed = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(header::COOKIE, format!("{ADMIN_COOKIE_NAME}={cookie_val}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(replayed.status, StatusCode::SEE_OTHER);
    assert_eq!(replayed.location(), Some("/admin/ui/login"));

    // Development mode omits Secure flag so http://localhost works.
    let dev_fx = setup(false);
    let dev_login = post_login(
        &dev_fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        Some("http://localhost:3000"),
        None,
    )
    .await;
    assert_eq!(dev_login.status, StatusCode::SEE_OTHER);
    let dev_cookie = dev_login.set_cookies().into_iter().next().unwrap();
    assert!(dev_cookie.contains("HttpOnly"));
    assert!(dev_cookie.contains("SameSite=Strict"));
    assert!(dev_cookie.contains("Path=/admin"));
    assert!(!dev_cookie.contains("Secure"));
}

#[tokio::test]
async fn app_password_login_and_app_password_claims_are_rejected() {
    let fx = setup(true);

    // Sanity check: the App Password genuinely works on normal XRPC createSession.
    let xrpc_resp = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/xrpc/com.atproto.server.createSession")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({
                    "identifier": ADMIN_HANDLE,
                    "password": APP_PASSWORD_PLAIN,
                })
                .to_string(),
            ))
            .unwrap(),
    )
    .await;
    assert_eq!(
        xrpc_resp.status,
        StatusCode::OK,
        "app password should be valid for XRPC: {}",
        xrpc_resp.body
    );
    let xrpc_json: serde_json::Value = serde_json::from_str(&xrpc_resp.body).unwrap();
    let app_pw_access_jwt = xrpc_json["accessJwt"].as_str().unwrap();

    // Non-privileged App Password rejected on admin login.
    let resp = post_login(
        &fx.app,
        ADMIN_HANDLE,
        APP_PASSWORD_PLAIN,
        Some(PUBLIC_URL),
        None,
    )
    .await;
    assert_eq!(resp.status, StatusCode::UNAUTHORIZED);
    assert!(resp.admin_cookie_value().is_none());

    // Privileged App Password ALSO rejected on admin login.
    let priv_resp = post_login(
        &fx.app,
        ADMIN_HANDLE,
        PRIV_APP_PASSWORD_PLAIN,
        Some(PUBLIC_URL),
        None,
    )
    .await;
    assert_eq!(priv_resp.status, StatusCode::UNAUTHORIZED);
    assert!(priv_resp.admin_cookie_value().is_none());

    // Stuffing an App Password's accessJwt into oc_admin cookie is rejected.
    let stuffed = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={app_pw_access_jwt}"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(stuffed.status, StatusCode::SEE_OTHER);
    assert_eq!(stuffed.location(), Some("/admin/ui/login"));

    // Defense-in-depth: even a signed SCOPE_ADMIN JWT with app_password=true is rejected.
    let now = Utc::now();
    let forged_app_pw_admin_claims = Claims {
        sub: ADMIN_DID.to_string(),
        scope: SCOPE_ADMIN.to_string(),
        iat: now.timestamp() as usize,
        exp: (now + Duration::seconds(600)).timestamp() as usize,
        jti: uuid::Uuid::new_v4().to_string(),
        sid: uuid::Uuid::new_v4().to_string(),
        app_password: true,
        privileged: true,
        session_version: 0,
        app_password_id: Some("ap-2".to_string()),
    };
    let forged_token = encode(
        &Header::default(),
        &forged_app_pw_admin_claims,
        &EncodingKey::from_secret(fx.jwt_secret.as_bytes()).unwrap(),
    )
    .unwrap();
    let rejected = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={forged_token}"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(rejected.status, StatusCode::SEE_OTHER);
    assert_eq!(rejected.location(), Some("/admin/ui/login"));
}

#[tokio::test]
async fn non_admin_account_is_rejected_even_with_valid_primary_password() {
    let fx = setup(true);

    let resp = post_login(&fx.app, USER_HANDLE, USER_PASSWORD, Some(PUBLIC_URL), None).await;
    assert_eq!(resp.status, StatusCode::FORBIDDEN);
    assert!(resp.admin_cookie_value().is_none());
}

#[tokio::test]
async fn cross_site_and_missing_origin_posts_are_rejected() {
    let fx = setup(true);

    // 1. Cross-site Origin on login POST -> 403.
    let evil_origin = post_login(
        &fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        Some("https://evil.example"),
        None,
    )
    .await;
    assert_eq!(evil_origin.status, StatusCode::FORBIDDEN);
    assert!(evil_origin.admin_cookie_value().is_none());

    // 2. Evil Origin + valid same-origin Referer -> STILL 403 (Origin takes precedence).
    let evil_origin_good_ref = post_login(
        &fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        Some("https://evil.example"),
        Some("https://campus.example.edu/admin/ui/login"),
    )
    .await;
    assert_eq!(evil_origin_good_ref.status, StatusCode::FORBIDDEN);
    assert!(evil_origin_good_ref.admin_cookie_value().is_none());

    // 3. Origin: null -> 403.
    let null_origin = post_login(&fx.app, ADMIN_HANDLE, ADMIN_PASSWORD, Some("null"), None).await;
    assert_eq!(null_origin.status, StatusCode::FORBIDDEN);
    assert!(null_origin.admin_cookie_value().is_none());

    // 4. Cross-site Referer without Origin -> 403.
    let evil_ref = post_login(
        &fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        None,
        Some("https://evil.example/admin/ui/login"),
    )
    .await;
    assert_eq!(evil_ref.status, StatusCode::FORBIDDEN);
    assert!(evil_ref.admin_cookie_value().is_none());

    // 5. Missing both Origin and Referer -> 403.
    let missing_both = post_login(&fx.app, ADMIN_HANDLE, ADMIN_PASSWORD, None, None).await;
    assert_eq!(missing_both.status, StatusCode::FORBIDDEN);
    assert!(missing_both.admin_cookie_value().is_none());

    // 6. Same-origin Referer without Origin succeeds.
    let same_ref = post_login(
        &fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        None,
        Some("https://campus.example.edu/admin/ui/login"),
    )
    .await;
    assert_eq!(same_ref.status, StatusCode::SEE_OTHER);
    let cookie_val = same_ref.admin_cookie_value().unwrap();

    // 7. Cross-site POST to /admin/ui/logout is also rejected -> 403 and session stays valid.
    let evil_logout = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/logout")
            .header(header::ORIGIN, "https://evil.example")
            .header(header::COOKIE, format!("{ADMIN_COOKIE_NAME}={cookie_val}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(evil_logout.status, StatusCode::FORBIDDEN);

    let still_ok = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(header::COOKIE, format!("{ADMIN_COOKIE_NAME}={cookie_val}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(still_ok.status, StatusCode::OK);
}

#[tokio::test]
async fn removing_admin_from_roster_immediately_invalidates_existing_cookie() {
    let fx = setup(true);

    // Log in as admin and verify access works.
    let login = post_login(
        &fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        Some(PUBLIC_URL),
        None,
    )
    .await;
    assert_eq!(login.status, StatusCode::SEE_OTHER);
    let cookie_val = login.admin_cookie_value().unwrap();

    let ok = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(header::COOKIE, format!("{ADMIN_COOKIE_NAME}={cookie_val}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(ok.status, StatusCode::OK);

    // Remove admin from `admins` table while cookie is still unexpired.
    admin::remove_admin(&fx.db, ADMIN_DID, "script:incident").unwrap();

    // Very next request with old cookie is immediately rejected and cookie is cleared.
    let rejected = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(header::COOKIE, format!("{ADMIN_COOKIE_NAME}={cookie_val}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(rejected.status, StatusCode::SEE_OTHER);
    assert_eq!(rejected.location(), Some("/admin/ui/login"));
    let cleared = rejected.set_cookies().into_iter().next().unwrap();
    assert!(cleared.contains("oc_admin=;"));
    assert!(cleared.contains("Max-Age=0"));

    // HTMX request with removed admin cookie gets 401 + HX-Redirect.
    let htmx_rejected = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header("hx-request", "true")
            .header(header::COOKIE, format!("{ADMIN_COOKIE_NAME}={cookie_val}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(htmx_rejected.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        htmx_rejected
            .headers
            .get("hx-redirect")
            .and_then(|v| v.to_str().ok()),
        Some("/admin/ui/login")
    );
}

#[tokio::test]
async fn session_version_bump_invalidates_admin_cookie_and_scopes_stay_isolated() {
    let fx = setup(true);

    let login = post_login(
        &fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        Some(PUBLIC_URL),
        None,
    )
    .await;
    assert_eq!(login.status, StatusCode::SEE_OTHER);
    let admin_cookie = login.admin_cookie_value().unwrap();

    // Admin JWT cannot be used as XRPC Bearer token or Bearer admin_token.
    let xrpc_with_admin_jwt = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/xrpc/app.bsky.feed.getFeed?feed=all")
            .header(header::AUTHORIZATION, format!("Bearer {admin_cookie}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(xrpc_with_admin_jwt.status, StatusCode::UNAUTHORIZED);

    let json_admin_with_cookie = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/moderation/reports")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={admin_cookie}"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(json_admin_with_cookie.status, StatusCode::UNAUTHORIZED);

    // Existing Bearer admin_token JSON API still works identically.
    let json_admin_ok = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/moderation/reports")
            .header(header::AUTHORIZATION, format!("Bearer {}", fx.admin_token))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(json_admin_ok.status, StatusCode::OK);

    // Normal user accessJwt stuffed into oc_admin cookie is rejected.
    let (normal_access, _) = issue_tokens(ADMIN_DID, &fx.jwt_secret).unwrap();
    let wrong_scope = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={normal_access}"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(wrong_scope.status, StatusCode::SEE_OTHER);
    assert_eq!(wrong_scope.location(), Some("/admin/ui/login"));

    // Bumping account_session_versions (password reset) invalidates admin cookie immediately.
    fx.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO account_session_versions (user_did, version) VALUES (?1, 1)",
            params![ADMIN_DID],
        )
        .unwrap();
    });
    let after_bump = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/ui/")
            .header(
                header::COOKIE,
                format!("{ADMIN_COOKIE_NAME}={admin_cookie}"),
            )
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(after_bump.status, StatusCode::SEE_OTHER);
    assert_eq!(after_bump.location(), Some("/admin/ui/login"));
}

#[tokio::test]
async fn forwarded_headers_on_admin_ui_return_404_while_bearer_admin_unchanged() {
    let fx = setup(true);

    // Every forwarding header variant must cause /admin/ui/* (login, static, protected) to return 404.
    for (hdr_name, hdr_val) in [
        ("x-forwarded-for", "203.0.113.10"),
        ("x-real-ip", "203.0.113.10"),
        ("forwarded", "for=203.0.113.10;proto=https"),
    ] {
        for path in [
            "/admin/ui/login",
            "/admin/ui/",
            "/admin/ui/static/admin.css",
            "/admin/ui/static/admin.js",
            "/admin/ui/static/htmx-2.0.4.min.js",
        ] {
            let resp = send(
                &fx.app,
                Request::builder()
                    .method(Method::GET)
                    .uri(path)
                    .header(hdr_name, hdr_val)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(
                resp.status,
                StatusCode::NOT_FOUND,
                "expected 404 for GET {path} with {hdr_name}: {hdr_val}"
            );
        }

        // POST /admin/ui/login with forwarding header also returns 404 (never sets cookie).
        let post_resp = send(
            &fx.app,
            Request::builder()
                .method(Method::POST)
                .uri("/admin/ui/login")
                .header(hdr_name, hdr_val)
                .header(header::ORIGIN, PUBLIC_URL)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(form_body(ADMIN_HANDLE, ADMIN_PASSWORD)))
                .unwrap(),
        )
        .await;
        assert_eq!(post_resp.status, StatusCode::NOT_FOUND);
        assert!(post_resp.admin_cookie_value().is_none());
    }

    // Existing Bearer /admin/* JSON endpoint behavior is unchanged.
    let bearer_resp = send(
        &fx.app,
        Request::builder()
            .method(Method::GET)
            .uri("/admin/moderation/reports")
            .header("x-forwarded-for", "127.0.0.1")
            .header(header::AUTHORIZATION, format!("Bearer {}", fx.admin_token))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(bearer_resp.status, StatusCode::OK);
}

#[tokio::test]
async fn admin_origin_allows_configured_loopback_tunnel_and_rejects_others() {
    let tunnel = "http://localhost:8443";
    let fx = setup_with_admin_origin(true, Some(tunnel));

    // POST with Origin matching OPEN_CAMPUS_ADMIN_ORIGIN succeeds in production and issues Secure cookie.
    let ok_login = post_login(&fx.app, ADMIN_HANDLE, ADMIN_PASSWORD, Some(tunnel), None).await;
    assert_eq!(ok_login.status, StatusCode::SEE_OTHER);
    assert_eq!(ok_login.location(), Some("/admin/ui/"));
    let set_cookie = ok_login.set_cookies().into_iter().next().unwrap();
    assert!(set_cookie.contains("Secure"));
    assert!(set_cookie.contains("SameSite=Strict"));
    let cookie_val = ok_login.admin_cookie_value().unwrap();

    // Logout POST with Origin matching OPEN_CAMPUS_ADMIN_ORIGIN also succeeds.
    let ok_logout = send(
        &fx.app,
        Request::builder()
            .method(Method::POST)
            .uri("/admin/ui/logout")
            .header(header::ORIGIN, tunnel)
            .header(header::COOKIE, format!("{ADMIN_COOKIE_NAME}={cookie_val}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(ok_logout.status, StatusCode::SEE_OTHER);

    // Different loopback port or foreign origin is rejected.
    let wrong_port = post_login(
        &fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        Some("http://localhost:9999"),
        None,
    )
    .await;
    assert_eq!(wrong_port.status, StatusCode::FORBIDDEN);
    assert!(wrong_port.admin_cookie_value().is_none());

    let evil = post_login(
        &fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        Some("https://evil.example"),
        None,
    )
    .await;
    assert_eq!(evil.status, StatusCode::FORBIDDEN);
    assert!(evil.admin_cookie_value().is_none());

    // Even if a non-loopback admin_origin is injected directly without validate_security(),
    // runtime CSRF verification still rejects it.
    let bad_fx = setup_with_admin_origin(true, Some("https://evil.example"));
    let still_rejected = post_login(
        &bad_fx.app,
        ADMIN_HANDLE,
        ADMIN_PASSWORD,
        Some("https://evil.example"),
        None,
    )
    .await;
    assert_eq!(still_rejected.status, StatusCode::FORBIDDEN);
    assert!(still_rejected.admin_cookie_value().is_none());
}
