use axum::{
    Router,
    body::Body,
    http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header},
};
use chrono::{Duration, Utc};
use jsonwebtoken::{EncodingKey, Header, encode};
use open_campus_server::{
    auth::{
        ACCESS_TOKEN_TTL_SECS, BLOB_COOKIE_NAME_DEV, BLOB_COOKIE_NAME_PROD, Claims, SCOPE_ACCESS,
        issue_tokens, revoke_session, verify_token,
    },
    cid::cid_from_bytes,
    config::{Config, RequireLogin},
    db::Db,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::path::PathBuf;
use tower::ServiceExt;

const ALICE: &str = "did:web:alice.test";
const LOCAL_POST: &str = "at://did:web:alice.test/app.bsky.feed.post/local1";
const CREATED_AT: &str = "2026-12-07T00:00:00Z";
const SAMPLE_PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

struct Fixture {
    app: Router,
    db: Db,
    jwt_secret: String,
    blob_cid: String,
    blob_dir: PathBuf,
    access_token: String,
    refresh_token: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.blob_dir);
    }
}

fn setup(mode: RequireLogin, is_production: bool) -> Fixture {
    let mut cfg = Config::from_env();
    cfg.require_login = mode;
    cfg.is_production = is_production;
    let blob_dir = std::env::temp_dir().join(format!("oc-blob-auth-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&blob_dir).unwrap();
    cfg.blob_dir = blob_dir.clone();
    let jwt_secret = cfg.jwt_secret.clone();

    let blob_cid = cid_from_bytes(SAMPLE_PNG);
    let blob_path = blob_dir.join(&blob_cid);
    std::fs::write(&blob_path, SAMPLE_PNG).unwrap();

    let db = Db::open_in_memory().unwrap();
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO users (did, handle, is_external, account_type, lifecycle_state, created_at)
             VALUES (?1, ?2, 0, 'active', 'active', ?3)",
            params![ALICE, "alice.campus.local", CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO posts (uri, rkey, cid, author_did, text, source, created_at)
             VALUES (?1, 'local1', 'bafkreilocal', ?2, '校园测试内容', 'local', ?3)",
            params![LOCAL_POST, ALICE, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO blobs (cid, mime_type, size, file_path, uploader_did, created_at)
             VALUES (?1, 'image/png', ?2, ?3, ?4, ?5)",
            params![
                blob_cid,
                SAMPLE_PNG.len() as i64,
                blob_path.to_string_lossy().as_ref(),
                ALICE,
                CREATED_AT,
            ],
        )
        .unwrap();
    });

    let app = build_router(AppState::new(cfg, db.clone()));
    let (access_token, refresh_token) = issue_tokens(ALICE, &jwt_secret).unwrap();
    Fixture {
        app,
        db,
        jwt_secret,
        blob_cid,
        blob_dir,
        access_token,
        refresh_token,
    }
}

struct ResponseData {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl ResponseData {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| {
            panic!(
                "expected JSON body (status {}), got {:?}: {e}",
                self.status,
                String::from_utf8_lossy(&self.body)
            )
        })
    }

    fn cache_control(&self) -> Option<&str> {
        self.headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
    }
}

async fn send_req(app: &Router, req: Request<Body>) -> ResponseData {
    let response = app.clone().oneshot(req).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    ResponseData {
        status,
        headers,
        body,
    }
}

async fn get_blob(app: &Router, cid: &str, bearer: Option<&str>, cookies: &[&str]) -> ResponseData {
    let mut builder = Request::builder()
        .method(Method::GET)
        .uri(format!("/blobs/{cid}"));
    if let Some(token) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    for cookie in cookies {
        builder = builder.header(header::COOKIE, *cookie);
    }
    send_req(app, builder.body(Body::empty()).unwrap()).await
}

async fn post_json(
    app: &Router,
    uri: &str,
    bearer: Option<&str>,
    cookies: &[&str],
    payload: Option<Value>,
) -> ResponseData {
    let mut builder = Request::builder().method(Method::POST).uri(uri);
    if let Some(token) = bearer {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    for cookie in cookies {
        builder = builder.header(header::COOKIE, *cookie);
    }
    let body = match payload {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    send_req(app, builder.body(body).unwrap()).await
}

#[derive(Debug)]
struct ParsedSetCookie {
    name: String,
    value: String,
    attrs: Vec<String>,
}

impl ParsedSetCookie {
    fn has_attr(&self, expected: &str) -> bool {
        self.attrs
            .iter()
            .any(|attr| attr.eq_ignore_ascii_case(expected))
    }
}

fn parse_set_cookie(headers: &HeaderMap, expected_name: &str) -> ParsedSetCookie {
    for raw in headers.get_all(header::SET_COOKIE) {
        let s = raw.to_str().expect("Set-Cookie header should be ASCII");
        let mut parts = s.split(';').map(str::trim);
        let first = parts.next().unwrap_or_default();
        if let Some((name, value)) = first.split_once('=')
            && name == expected_name
        {
            return ParsedSetCookie {
                name: name.to_owned(),
                value: value.to_owned(),
                attrs: parts.map(str::to_owned).collect(),
            };
        }
    }
    panic!(
        "Set-Cookie with name `{expected_name}` not found in {:?}",
        headers
            .get_all(header::SET_COOKIE)
            .iter()
            .collect::<Vec<_>>()
    );
}

fn assert_auth_required(res: &ResponseData, context: &str) {
    assert_eq!(
        res.status,
        StatusCode::UNAUTHORIZED,
        "expected 401 for {context}, got {} with body {:?}",
        res.status,
        String::from_utf8_lossy(&res.body)
    );
    let body = res.json();
    assert_eq!(
        body["error"], "AuthenticationRequired",
        "unexpected error code for {context}: {body}"
    );
    assert_eq!(
        body["message"], "Authentication required",
        "unexpected error message for {context}: {body}"
    );
}

#[tokio::test]
async fn off_mode_allows_anonymous_blob_reads_with_private_no_store() {
    let f = setup(RequireLogin::Off, false);
    let res = get_blob(&f.app, &f.blob_cid, None, &[]).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, SAMPLE_PNG);
    assert_eq!(res.cache_control(), Some("private, no-store"));
}

#[tokio::test]
async fn shadow_mode_allows_anonymous_blob_reads() {
    let f = setup(RequireLogin::Shadow, false);
    let res = get_blob(&f.app, &f.blob_cid, None, &[]).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, SAMPLE_PNG);
    assert_eq!(res.cache_control(), Some("private, no-store"));
}

#[tokio::test]
async fn on_mode_requires_valid_cookie_or_bearer_access_token() {
    let f = setup(RequireLogin::On, false);

    // No credential -> 401 AuthenticationRequired
    let anon = get_blob(&f.app, &f.blob_cid, None, &[]).await;
    assert_auth_required(&anon, "anonymous blob read");

    // Valid cookie -> 200 with Cache-Control: private, no-store
    let cookie = format!("{BLOB_COOKIE_NAME_DEV}={}", f.access_token);
    let by_cookie = get_blob(&f.app, &f.blob_cid, None, &[&cookie]).await;
    assert_eq!(by_cookie.status, StatusCode::OK);
    assert_eq!(by_cookie.body, SAMPLE_PNG);
    assert_eq!(by_cookie.cache_control(), Some("private, no-store"));

    // Multiple Cookie headers with extra cookies -> 200
    let multi_cookie = get_blob(
        &f.app,
        &f.blob_cid,
        None,
        &["theme=dark; other=1", &format!("foo=bar; {cookie}; baz=2")],
    )
    .await;
    assert_eq!(multi_cookie.status, StatusCode::OK);
    assert_eq!(multi_cookie.body, SAMPLE_PNG);

    // Valid Bearer access token -> 200
    let by_bearer = get_blob(&f.app, &f.blob_cid, Some(&f.access_token), &[]).await;
    assert_eq!(by_bearer.status, StatusCode::OK);
    assert_eq!(by_bearer.body, SAMPLE_PNG);
    assert_eq!(by_bearer.cache_control(), Some("private, no-store"));

    // Refresh token in cookie -> 401
    let refresh_cookie = format!("{BLOB_COOKIE_NAME_DEV}={}", f.refresh_token);
    let by_refresh_cookie = get_blob(&f.app, &f.blob_cid, None, &[&refresh_cookie]).await;
    assert_auth_required(&by_refresh_cookie, "refresh token in cookie");

    // Refresh token in bearer -> 401
    let by_refresh_bearer = get_blob(&f.app, &f.blob_cid, Some(&f.refresh_token), &[]).await;
    assert_auth_required(&by_refresh_bearer, "refresh token in bearer");

    // Garbage / malformed cookie -> 401 (never 500)
    for bad in [
        format!("{BLOB_COOKIE_NAME_DEV}=not-a-jwt"),
        format!("{BLOB_COOKIE_NAME_DEV}="),
        ";;;===;broken".to_owned(),
        "other=value".to_owned(),
    ] {
        let res = get_blob(&f.app, &f.blob_cid, None, &[&bad]).await;
        assert_auth_required(&res, &format!("garbage cookie `{bad}`"));
    }

    // Non-UTF-8 Cookie header must be treated as absent (401, not 500).
    let mut bad_req = Request::builder()
        .method(Method::GET)
        .uri(format!("/blobs/{}", f.blob_cid))
        .body(Body::empty())
        .unwrap();
    bad_req.headers_mut().insert(
        header::COOKIE,
        HeaderValue::from_bytes(b"oc_blob=\xff\xfe").unwrap(),
    );
    let non_utf8 = send_req(&f.app, bad_req).await;
    assert_auth_required(&non_utf8, "non-UTF-8 cookie header");
}

#[tokio::test]
async fn on_mode_rejects_expired_revoked_version_bumped_and_deactivated_sessions() {
    let f = setup(RequireLogin::On, false);

    // Expired access token (well past default JWT leeway) -> 401
    let past = Utc::now() - Duration::hours(2);
    let expired_claims = Claims {
        sub: ALICE.to_owned(),
        scope: SCOPE_ACCESS.to_owned(),
        iat: (past - Duration::hours(1)).timestamp() as usize,
        exp: past.timestamp() as usize,
        jti: uuid::Uuid::new_v4().to_string(),
        sid: uuid::Uuid::new_v4().to_string(),
        app_password: false,
        privileged: true,
        session_version: 0,
        app_password_id: None,
    };
    let expired_jwt = encode(
        &Header::default(),
        &expired_claims,
        &EncodingKey::from_secret(f.jwt_secret.as_bytes()),
    )
    .unwrap();
    let expired_cookie = format!("{BLOB_COOKIE_NAME_DEV}={expired_jwt}");
    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, None, &[&expired_cookie]).await,
        "expired token in cookie",
    );
    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, Some(&expired_jwt), &[]).await,
        "expired token in bearer",
    );

    // Revoked session -> 401
    let (revoked_access, _) = issue_tokens(ALICE, &f.jwt_secret).unwrap();
    let revoked_cookie = format!("{BLOB_COOKIE_NAME_DEV}={revoked_access}");
    assert_eq!(
        get_blob(&f.app, &f.blob_cid, None, &[&revoked_cookie])
            .await
            .status,
        StatusCode::OK
    );
    let claims = verify_token(&revoked_access, &f.jwt_secret, SCOPE_ACCESS).unwrap();
    revoke_session(&f.db, &claims);
    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, None, &[&revoked_cookie]).await,
        "revoked session cookie",
    );
    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, Some(&revoked_access), &[]).await,
        "revoked session bearer",
    );

    // Deactivated user (even while session_version still matches) -> 401
    let (active_access, _) = issue_tokens(ALICE, &f.jwt_secret).unwrap();
    let active_cookie = format!("{BLOB_COOKIE_NAME_DEV}={active_access}");
    assert_eq!(
        get_blob(&f.app, &f.blob_cid, None, &[&active_cookie])
            .await
            .status,
        StatusCode::OK
    );
    f.db.with_conn(|conn| {
        conn.execute(
            "UPDATE users SET lifecycle_state = 'deactivated' WHERE did = ?1",
            params![ALICE],
        )
        .unwrap();
    });
    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, None, &[&active_cookie]).await,
        "deactivated user cookie",
    );
    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, Some(&active_access), &[]).await,
        "deactivated user bearer",
    );

    // Reactivate user and bump session_version (password reset invalidation path) -> 401
    f.db.with_conn(|conn| {
        conn.execute(
            "UPDATE users SET lifecycle_state = 'active' WHERE did = ?1",
            params![ALICE],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO account_session_versions (user_did, version) VALUES (?1, 1)
             ON CONFLICT(user_did) DO UPDATE SET version = version + 1",
            params![ALICE],
        )
        .unwrap();
    });
    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, None, &[&active_cookie]).await,
        "session version bumped cookie",
    );
    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, Some(&active_access), &[]).await,
        "session version bumped bearer",
    );
}

#[tokio::test]
async fn on_mode_rejects_revoked_app_password_credential() {
    let f = setup(RequireLogin::On, false);

    // Create a fresh account via XRPC.
    let created = post_json(
        &f.app,
        "/xrpc/com.atproto.server.createAccount",
        None,
        &[],
        Some(json!({
            "handle": "apppwd.campus.local",
            "email": "apppwd@example.test",
            "password": "primary-password-123"
        })),
    )
    .await;
    assert_eq!(created.status, StatusCode::OK);
    let primary_jwt = created.json()["accessJwt"].as_str().unwrap().to_owned();

    // Create an app password and log in with it.
    let app_pwd_res = post_json(
        &f.app,
        "/xrpc/com.atproto.server.createAppPassword",
        Some(&primary_jwt),
        &[],
        Some(json!({ "name": "tablet", "privileged": false })),
    )
    .await;
    assert_eq!(app_pwd_res.status, StatusCode::OK);
    let app_password = app_pwd_res.json()["password"].as_str().unwrap().to_owned();

    let session_res = post_json(
        &f.app,
        "/xrpc/com.atproto.server.createSession",
        None,
        &[],
        Some(json!({
            "identifier": "apppwd.campus.local",
            "password": app_password
        })),
    )
    .await;
    assert_eq!(session_res.status, StatusCode::OK);
    let app_jwt = session_res.json()["accessJwt"].as_str().unwrap().to_owned();
    let app_cookie = parse_set_cookie(&session_res.headers, BLOB_COOKIE_NAME_DEV);
    assert_eq!(app_cookie.value, app_jwt);

    let cookie_header = format!("{}={}", app_cookie.name, app_cookie.value);
    assert_eq!(
        get_blob(&f.app, &f.blob_cid, None, &[&cookie_header])
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        get_blob(&f.app, &f.blob_cid, Some(&app_jwt), &[])
            .await
            .status,
        StatusCode::OK
    );

    // Revoke the app password -> both cookie and bearer immediately fail with 401.
    let revoke_res = post_json(
        &f.app,
        "/xrpc/com.atproto.server.revokeAppPassword",
        Some(&primary_jwt),
        &[],
        Some(json!({ "name": "tablet" })),
    )
    .await;
    assert_eq!(revoke_res.status, StatusCode::OK);

    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, None, &[&cookie_header]).await,
        "revoked app password cookie",
    );
    assert_auth_required(
        &get_blob(&f.app, &f.blob_cid, Some(&app_jwt), &[]).await,
        "revoked app password bearer",
    );
}

#[tokio::test]
async fn on_mode_unknown_cid_returns_404_when_authenticated_and_401_when_anonymous() {
    let f = setup(RequireLogin::On, false);
    let unknown_cid = cid_from_bytes(b"definitely-not-stored-anywhere");

    // Without credential -> 401 (never leak existence or CID validity)
    assert_auth_required(
        &get_blob(&f.app, &unknown_cid, None, &[]).await,
        "unknown valid CID without credential",
    );
    assert_auth_required(
        &get_blob(&f.app, "not-a-valid-cid", None, &[]).await,
        "invalid CID without credential",
    );

    // With valid credential -> 404, not 401
    let cookie = format!("{BLOB_COOKIE_NAME_DEV}={}", f.access_token);
    let missing = get_blob(&f.app, &unknown_cid, None, &[&cookie]).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    let invalid = get_blob(&f.app, "not-a-valid-cid", Some(&f.access_token), &[]).await;
    assert_eq!(invalid.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn session_endpoints_set_and_clear_blob_cookie_in_dev_and_prod() {
    for (is_production, expected_name) in
        [(false, BLOB_COOKIE_NAME_DEV), (true, BLOB_COOKIE_NAME_PROD)]
    {
        let f = setup(RequireLogin::On, is_production);

        // createAccount sets cookie and preserves JSON response fields.
        let created = post_json(
            &f.app,
            "/xrpc/com.atproto.server.createAccount",
            None,
            &[],
            Some(json!({
                "handle": "cookieuser.campus.local",
                "email": "cookieuser@example.test",
                "password": "secret-password-123"
            })),
        )
        .await;
        assert_eq!(created.status, StatusCode::OK);
        let created_json = created.json();
        let created_access = created_json["accessJwt"].as_str().unwrap().to_owned();
        let created_cookie = parse_set_cookie(&created.headers, expected_name);
        assert_eq!(created_cookie.value, created_access);
        assert!(created_cookie.has_attr("Path=/"));
        assert!(created_cookie.has_attr("HttpOnly"));
        assert!(created_cookie.has_attr("SameSite=Lax"));
        assert!(created_cookie.has_attr(&format!("Max-Age={ACCESS_TOKEN_TTL_SECS}")));
        assert_eq!(created_cookie.has_attr("Secure"), is_production);

        // createSession sets cookie with matching attributes.
        let login = post_json(
            &f.app,
            "/xrpc/com.atproto.server.createSession",
            None,
            &[],
            Some(json!({
                "identifier": "cookieuser.campus.local",
                "password": "secret-password-123"
            })),
        )
        .await;
        assert_eq!(login.status, StatusCode::OK);
        let login_json = login.json();
        let login_access = login_json["accessJwt"].as_str().unwrap().to_owned();
        let login_refresh = login_json["refreshJwt"].as_str().unwrap().to_owned();
        let login_cookie = parse_set_cookie(&login.headers, expected_name);
        assert_eq!(login_cookie.value, login_access);
        assert!(login_cookie.has_attr("Path=/"));
        assert!(login_cookie.has_attr("HttpOnly"));
        assert!(login_cookie.has_attr("SameSite=Lax"));
        assert!(login_cookie.has_attr(&format!("Max-Age={ACCESS_TOKEN_TTL_SECS}")));
        assert_eq!(login_cookie.has_attr("Secure"), is_production);

        // The cookie works on /blobs/{cid}; the wrong environment's cookie name does not.
        let good_header = format!("{expected_name}={}", login_cookie.value);
        assert_eq!(
            get_blob(&f.app, &f.blob_cid, None, &[&good_header])
                .await
                .status,
            StatusCode::OK
        );
        let wrong_name = if is_production {
            BLOB_COOKIE_NAME_DEV
        } else {
            BLOB_COOKIE_NAME_PROD
        };
        let wrong_header = format!("{wrong_name}={}", login_cookie.value);
        assert_auth_required(
            &get_blob(&f.app, &f.blob_cid, None, &[&wrong_header]).await,
            "wrong cookie name for environment",
        );

        // refreshSession rotates accessJwt and updates Set-Cookie.
        let refreshed = post_json(
            &f.app,
            "/xrpc/com.atproto.server.refreshSession",
            Some(&login_refresh),
            &[],
            None,
        )
        .await;
        assert_eq!(refreshed.status, StatusCode::OK);
        let refreshed_json = refreshed.json();
        let refreshed_access = refreshed_json["accessJwt"].as_str().unwrap().to_owned();
        let refreshed_refresh = refreshed_json["refreshJwt"].as_str().unwrap().to_owned();
        let refreshed_cookie = parse_set_cookie(&refreshed.headers, expected_name);
        assert_eq!(refreshed_cookie.value, refreshed_access);
        assert!(refreshed_cookie.has_attr("Path=/"));
        assert!(refreshed_cookie.has_attr("HttpOnly"));
        assert!(refreshed_cookie.has_attr("SameSite=Lax"));
        assert!(refreshed_cookie.has_attr(&format!("Max-Age={ACCESS_TOKEN_TTL_SECS}")));
        assert_eq!(refreshed_cookie.has_attr("Secure"), is_production);

        // deleteSession clears the cookie with Max-Age=0 and revokes the session.
        let logout = post_json(
            &f.app,
            "/xrpc/com.atproto.server.deleteSession",
            Some(&refreshed_refresh),
            &[],
            None,
        )
        .await;
        assert_eq!(logout.status, StatusCode::OK);
        assert_eq!(logout.json(), json!({}));
        let cleared = parse_set_cookie(&logout.headers, expected_name);
        assert!(cleared.value.is_empty());
        assert!(cleared.has_attr("Path=/"));
        assert!(cleared.has_attr("HttpOnly"));
        assert!(cleared.has_attr("SameSite=Lax"));
        assert!(cleared.has_attr("Max-Age=0"));
        assert_eq!(cleared.has_attr("Secure"), is_production);

        let revoked_header = format!("{expected_name}={refreshed_access}");
        assert_auth_required(
            &get_blob(&f.app, &f.blob_cid, None, &[&revoked_header]).await,
            "cookie after deleteSession",
        );
    }
}

#[tokio::test]
async fn xrpc_responses_carry_no_store_including_gate_401() {
    let f = setup(RequireLogin::On, false);

    // Anonymous content request blocked by login gate -> 401 + Cache-Control: no-store
    let gate_401 = send_req(
        &f.app,
        Request::builder()
            .method(Method::GET)
            .uri("/xrpc/app.bsky.feed.getFeed?feed=all")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_auth_required(&gate_401, "xrpc login gate 401");
    assert_eq!(gate_401.cache_control(), Some("no-store"));

    // Authenticated content request -> 200 + Cache-Control: no-store
    let content_ok = send_req(
        &f.app,
        Request::builder()
            .method(Method::GET)
            .uri("/xrpc/app.bsky.feed.getFeed?feed=all")
            .header(header::AUTHORIZATION, format!("Bearer {}", f.access_token))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(content_ok.status, StatusCode::OK);
    assert_eq!(content_ok.cache_control(), Some("no-store"));

    // Authenticated XRPC 4xx response -> Cache-Control: no-store
    let xrpc_404 = send_req(
        &f.app,
        Request::builder()
            .method(Method::GET)
            .uri("/xrpc/app.bsky.actor.getProfile?actor=does-not-exist.campus.local")
            .header(header::AUTHORIZATION, format!("Bearer {}", f.access_token))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(xrpc_404.status, StatusCode::NOT_FOUND);
    assert_eq!(xrpc_404.cache_control(), Some("no-store"));

    // Allowlisted XRPC endpoint also gets Cache-Control: no-store
    let describe = send_req(
        &f.app,
        Request::builder()
            .method(Method::GET)
            .uri("/xrpc/com.atproto.server.describeServer")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(describe.status, StatusCode::OK);
    assert_eq!(describe.cache_control(), Some("no-store"));
}
