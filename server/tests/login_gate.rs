use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode},
};
use open_campus_server::{
    auth::{SCOPE_ACCESS, anonymous_allowed, issue_tokens, revoke_session, verify_token},
    config::{Config, RequireLogin},
    db::Db,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::Value;
use tower::ServiceExt;

const ALICE: &str = "did:web:alice.test";
const LOCAL_POST: &str = "at://did:web:alice.test/app.bsky.feed.post/local1";
const CREATED_AT: &str = "2026-12-07T00:00:00Z";

fn test_app(mode: RequireLogin) -> (Router, String, String, Db, String) {
    let mut cfg = Config::from_env();
    cfg.require_login = mode;
    cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
    let jwt_secret = cfg.jwt_secret.clone();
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
    });
    let app = build_router(AppState::new(cfg, db.clone()));
    let (access_token, refresh_token) = issue_tokens(ALICE, &jwt_secret).unwrap();
    (app, access_token, refresh_token, db, jwt_secret)
}

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, bytes)
}

async fn get_json(app: &Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    let (status, bytes) = send(app, Method::GET, uri, token).await;
    let body = serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        panic!(
            "expected JSON body for {uri} (status {status}), got {:?}: {e}",
            String::from_utf8_lossy(&bytes)
        )
    });
    (status, body)
}

fn assert_gate_unauthorized(status: StatusCode, body: &Value, path: &str) {
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "expected 401 from login gate for {path}, got {status} with body {body}"
    );
    assert_eq!(
        body["error"], "AuthenticationRequired",
        "unexpected error code for {path}: {body}"
    );
    assert_eq!(
        body["message"], "Authentication required",
        "unexpected error message for {path}: {body}"
    );
}

#[tokio::test]
async fn off_mode_allows_anonymous_feed() {
    let (app, _, _, _, _) = test_app(RequireLogin::Off);
    let (status, body) = get_json(&app, "/xrpc/app.bsky.feed.getFeed?feed=all", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["feed"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn shadow_mode_allows_anonymous_feed() {
    let (app, _, _, _, _) = test_app(RequireLogin::Shadow);
    let (status, body) = get_json(&app, "/xrpc/app.bsky.feed.getFeed?feed=all", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["feed"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn on_mode_blocks_anonymous_content_routes_with_stable_401() {
    let (app, _, _, _, _) = test_app(RequireLogin::On);

    let thread_uri = format!(
        "/xrpc/app.bsky.feed.getPostThread?uri={}",
        urlencoding::encode(LOCAL_POST)
    );
    let get_record_uri = format!(
        "/xrpc/com.atproto.repo.getRecord?repo={}&collection=app.bsky.feed.post&rkey=local1",
        urlencoding::encode(ALICE)
    );
    let list_records_uri = format!(
        "/xrpc/com.atproto.repo.listRecords?repo={}&collection=app.bsky.feed.post",
        urlencoding::encode(ALICE)
    );
    let get_repo_uri = format!(
        "/xrpc/com.atproto.sync.getRepo?did={}",
        urlencoding::encode(ALICE)
    );

    let blocked_paths = [
        "/xrpc/app.bsky.feed.getFeed?feed=all",
        "/xrpc/app.bsky.feed.searchPosts?q=%E6%A0%A1%E5%9B%AD",
        "/xrpc/app.bsky.actor.getProfile?actor=alice.campus.local",
        thread_uri.as_str(),
        get_record_uri.as_str(),
        list_records_uri.as_str(),
        get_repo_uri.as_str(),
        "/xrpc/app.openncut.share.resolveCard?id=abcd1234",
        "/feeds/all",
        "/xrpc/app.bsky.feed.getFeedSkeleton-evil",
        "/xrpc/unknown.content.method",
    ];

    for path in blocked_paths {
        let (status, body) = get_json(&app, path, None).await;
        assert_gate_unauthorized(status, &body, path);
    }
}

#[tokio::test]
async fn on_mode_allows_authenticated_feed_and_rejects_invalid_or_revoked_tokens() {
    let (app, access_token, refresh_token, db, jwt_secret) = test_app(RequireLogin::On);

    // Valid access token succeeds.
    let (status, body) = get_json(
        &app,
        "/xrpc/app.bsky.feed.getFeed?feed=all",
        Some(&access_token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["feed"].as_array().unwrap().len(), 1);

    // Garbage token is rejected by the gate.
    let (status, body) = get_json(
        &app,
        "/xrpc/app.bsky.feed.getFeed?feed=all",
        Some("not-a-valid-jwt"),
    )
    .await;
    assert_gate_unauthorized(status, &body, "invalid bearer token");

    // Refresh token (wrong scope) is rejected by the gate.
    let (status, body) = get_json(
        &app,
        "/xrpc/app.bsky.feed.getFeed?feed=all",
        Some(&refresh_token),
    )
    .await;
    assert_gate_unauthorized(status, &body, "refresh token used as access token");

    // Revoked access token is rejected by the gate.
    let claims = verify_token(&access_token, &jwt_secret, SCOPE_ACCESS).unwrap();
    revoke_session(&db, &claims);
    let (status, body) = get_json(
        &app,
        "/xrpc/app.bsky.feed.getFeed?feed=all",
        Some(&access_token),
    )
    .await;
    assert_gate_unauthorized(status, &body, "revoked access token");
}

#[tokio::test]
async fn on_mode_preserves_validate_account_session_version_check() {
    let (app, access_token, _, db, _) = test_app(RequireLogin::On);
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO account_session_versions (user_did, version) VALUES (?1, 1)",
            params![ALICE],
        )
        .unwrap();
    });

    let (status, body) = get_json(
        &app,
        "/xrpc/app.bsky.feed.getFeed?feed=all",
        Some(&access_token),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["message"], "Session has expired");
}

#[tokio::test]
async fn on_mode_allows_functional_and_migration_routes() {
    let (app, _, _, _, _) = test_app(RequireLogin::On);

    let (status, _) = get_json(&app, "/health", None).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = get_json(&app, "/.well-known/did.json", None).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = get_json(&app, "/xrpc/com.atproto.server.describeServer", None).await;
    assert_eq!(status, StatusCode::OK);

    // Migration shadow search must pass through the gate and succeed anonymously.
    let (status, body) = get_json(
        &app,
        "/xrpc/org.openncut.migration.searchShadow?q=test",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["shadows"].is_array());

    // Migration challenge POST with missing body must reach the handler (400/415/422), not the gate's 401.
    let (status, bytes) = send(
        &app,
        Method::POST,
        "/xrpc/org.openncut.migration.createChallenge",
        None,
    )
    .await;
    assert_ne!(
        status,
        StatusCode::UNAUTHORIZED,
        "migration route must not be blocked by login gate: {:?}",
        String::from_utf8_lossy(&bytes)
    );
}

#[tokio::test]
async fn on_mode_allows_options_preflight() {
    let (app, _, _, _, _) = test_app(RequireLogin::On);

    let (status, _) = send(
        &app,
        Method::OPTIONS,
        "/xrpc/app.bsky.feed.getFeed?feed=all",
        None,
    )
    .await;
    assert_ne!(status, StatusCode::UNAUTHORIZED);
}

#[test]
fn allowlist_exact_matches_and_rejects_prefix_traps() {
    // Allowed non-XRPC endpoints
    assert!(anonymous_allowed(&Method::GET, "/health"));
    assert!(anonymous_allowed(&Method::GET, "/.well-known/did.json"));
    assert!(anonymous_allowed(&Method::GET, "/.well-known/atproto-did"));
    assert!(anonymous_allowed(&Method::GET, "/plc/did:plc:abc123"));
    assert!(anonymous_allowed(&Method::GET, "/plc/did:plc:abc123/log"));
    assert!(anonymous_allowed(&Method::GET, "/admin/sync/status"));
    assert!(anonymous_allowed(
        &Method::POST,
        "/admin/moderation/actions"
    ));
    assert!(anonymous_allowed(&Method::POST, "/internal/push/lease"));
    assert!(anonymous_allowed(&Method::GET, "/blobs/bafkrei123456"));

    // Allowed XRPC queries (GET)
    for nsid in [
        "com.atproto.server.describeServer",
        "com.atproto.temp.checkHandleAvailability",
        "com.atproto.identity.resolveHandle",
        "com.atproto.identity.resolveDid",
        "com.atproto.identity.resolveIdentity",
        "app.bsky.unspecced.getConfig",
        "app.bsky.ageassurance.getConfig",
        "org.openncut.migration.searchShadow",
        "org.openncut.migration.listBindings",
    ] {
        let path = format!("/xrpc/{nsid}");
        assert!(
            anonymous_allowed(&Method::GET, &path),
            "expected GET {path} to be allowlisted"
        );
        assert!(
            !anonymous_allowed(&Method::POST, &path),
            "expected POST {path} to be denied"
        );
        assert!(
            !anonymous_allowed(&Method::GET, &format!("{path}-evil")),
            "expected prefix trap {path}-evil to be denied"
        );
        assert!(
            !anonymous_allowed(&Method::GET, &format!("{path}/extra")),
            "expected subpath trap {path}/extra to be denied"
        );
    }

    // Allowed XRPC procedures (POST)
    for nsid in [
        "com.atproto.server.createAccount",
        "com.atproto.server.createSession",
        "com.atproto.server.refreshSession",
        "com.atproto.server.deleteSession",
        "com.atproto.server.requestPasswordReset",
        "com.atproto.server.resetPassword",
        "com.atproto.server.requestEmailConfirmation",
        "com.atproto.server.confirmEmail",
        "com.atproto.server.requestAccountDelete",
        "org.openncut.migration.createChallenge",
        "org.openncut.migration.verifyAndApply",
        "org.openncut.migration.updateSyncMode",
    ] {
        let path = format!("/xrpc/{nsid}");
        assert!(
            anonymous_allowed(&Method::POST, &path),
            "expected POST {path} to be allowlisted"
        );
        assert!(
            !anonymous_allowed(&Method::GET, &path),
            "expected GET {path} to be denied"
        );
        assert!(
            !anonymous_allowed(&Method::POST, &format!("{path}-evil")),
            "expected prefix trap {path}-evil to be denied"
        );
    }

    // Denied content routes, wrong methods, prefix traps, and traversal attempts
    let denied = [
        (Method::POST, "/health"),
        (Method::GET, "/health/extra"),
        (Method::GET, "/health-evil"),
        (Method::POST, "/.well-known/did.json"),
        (Method::GET, "/.well-known/"),
        (Method::GET, "/.well-known-evil/did.json"),
        (Method::GET, "/.well-known/../xrpc/app.bsky.feed.getFeed"),
        (Method::POST, "/plc/did:plc:abc123"),
        (Method::GET, "/plc/"),
        (Method::GET, "/plc-evil/did:plc:abc123"),
        (Method::GET, "/plc/../xrpc/app.bsky.feed.getFeed"),
        (Method::GET, "/admin"),
        (Method::GET, "/admin/"),
        (Method::GET, "/admin-evil/status"),
        (Method::GET, "/admin/../xrpc/app.bsky.feed.getFeed"),
        (Method::POST, "/internal"),
        (Method::POST, "/internal/"),
        (Method::POST, "/internal-evil/push/lease"),
        (Method::POST, "/internal/../xrpc/app.bsky.feed.getFeed"),
        (Method::POST, "/blobs/bafkrei123456"),
        (Method::GET, "/blobs/"),
        (Method::GET, "/blobs/bafkrei123456/extra"),
        (Method::GET, "/blobs-evil/bafkrei123456"),
        (Method::GET, "/blobs/../xrpc/app.bsky.feed.getFeed"),
        (Method::GET, "/feeds/all"),
        (Method::GET, "/feeds/"),
        (Method::GET, "/xrpc/app.bsky.feed.getFeed"),
        (Method::GET, "/xrpc/app.bsky.feed.getFeedSkeleton-evil"),
        (Method::GET, "/xrpc/app.bsky.actor.getProfile"),
        (Method::GET, "/xrpc/com.atproto.server.getSession"),
        (Method::GET, "/xrpc/com.atproto.repo.getRecord"),
        (Method::GET, "/xrpc/com.atproto.repo.listRecords"),
        (Method::GET, "/xrpc/com.atproto.repo.describeRepo"),
        (Method::GET, "/xrpc/com.atproto.sync.getRepo"),
        (Method::GET, "/xrpc/com.atproto.sync.getBlob"),
        (Method::GET, "/xrpc/app.openncut.share.resolveCard"),
        (Method::GET, "/xrpc/org.openncut.migration.unknown"),
        (Method::GET, "/"),
        (Method::GET, "/unknown"),
    ];

    for (method, path) in denied {
        assert!(
            !anonymous_allowed(&method, path),
            "expected {method} {path} to be denied"
        );
    }
}
