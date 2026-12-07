use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use chrono::{Duration, Utc};
use jsonwebtoken::{EncodingKey, Header, encode};
use open_campus_server::{
    auth::{
        Claims, SCOPE_VIDEO_LIMITS, SCOPE_VIDEO_UPLOAD, issue_tokens, revoke_session,
        try_revoke_jti, verify_token, video_service_token_scope,
    },
    config::{Config, RequireLogin},
    db::Db,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::Value;
use std::path::PathBuf;
use tower::ServiceExt;

const ALICE: &str = "did:web:alice.test";
const LOCAL_POST: &str = "at://did:web:alice.test/app.bsky.feed.post/local1";
const CREATED_AT: &str = "2026-12-07T00:00:00Z";
const SERVICE_DID: &str = "did:web:campus.local";

struct Fixture {
    app: Router,
    db: Db,
    jwt_secret: String,
    blob_dir: PathBuf,
    access_token: String,
    refresh_token: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.blob_dir);
    }
}

fn setup(mode: RequireLogin) -> Fixture {
    let mut cfg = Config::from_env();
    cfg.require_login = mode;
    cfg.service_did = SERVICE_DID.to_owned();
    let blob_dir = std::env::temp_dir().join(format!("oc-video-gate-{}", uuid::Uuid::new_v4()));
    cfg.blob_dir = blob_dir.clone();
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
    Fixture {
        app,
        db,
        jwt_secret,
        blob_dir,
        access_token,
        refresh_token,
    }
}

fn mint_service_token(secret: &str, scope: &str, ttl: Duration) -> (String, Claims) {
    let now = Utc::now();
    let exp = now + ttl;
    let claims = Claims {
        sub: ALICE.to_owned(),
        scope: scope.to_owned(),
        iat: (now - Duration::seconds(5)).timestamp().max(0) as usize,
        exp: exp.timestamp().max(0) as usize,
        jti: uuid::Uuid::new_v4().to_string(),
        sid: uuid::Uuid::new_v4().to_string(),
        app_password: false,
        privileged: true,
        session_version: 0,
        app_password_id: None,
    };
    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .unwrap();
    (token, claims)
}

async fn send(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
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

fn parse_json(status: StatusCode, bytes: &[u8], context: &str) -> Value {
    serde_json::from_slice(bytes).unwrap_or_else(|e| {
        panic!(
            "expected JSON body for {context} (status {status}), got {:?}: {e}",
            String::from_utf8_lossy(bytes)
        )
    })
}

fn assert_gate_unauthorized(status: StatusCode, bytes: &[u8], context: &str) {
    let body = parse_json(status, bytes, context);
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "expected 401 from login gate for {context}, got {status} with body {body}"
    );
    assert_eq!(
        body["error"], "AuthenticationRequired",
        "unexpected error code for {context}: {body}"
    );
    assert_eq!(
        body["message"], "Authentication required",
        "expected login gate message for {context}, got: {body}"
    );
}

#[tokio::test]
async fn on_mode_allows_matching_video_service_tokens_and_blocks_anonymous() {
    let f = setup(RequireLogin::On);
    let (limits_token, _) =
        mint_service_token(&f.jwt_secret, SCOPE_VIDEO_LIMITS, Duration::minutes(1));
    let (upload_token, _) =
        mint_service_token(&f.jwt_secret, SCOPE_VIDEO_UPLOAD, Duration::minutes(10));

    // Anonymous getUploadLimits -> login gate 401.
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.getUploadLimits",
        None,
    )
    .await;
    assert_gate_unauthorized(status, &bytes, "anonymous getUploadLimits");

    // Limits-scope token on getUploadLimits -> 200 (not 401).
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.getUploadLimits",
        Some(&limits_token),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "limits token should pass getUploadLimits: {:?}",
        String::from_utf8_lossy(&bytes)
    );
    let body = parse_json(status, &bytes, "limits token getUploadLimits");
    assert!(body["canUpload"].is_boolean());

    // Upload-scope token on startUpload with empty body -> reaches Axum/handler (not 401).
    let (status, bytes) = send(
        &f.app,
        Method::POST,
        "/xrpc/app.bsky.video.startUpload",
        Some(&upload_token),
    )
    .await;
    assert_ne!(
        status,
        StatusCode::UNAUTHORIZED,
        "upload token should pass gate on startUpload: {:?}",
        String::from_utf8_lossy(&bytes)
    );
    assert!(
        matches!(
            status,
            StatusCode::BAD_REQUEST
                | StatusCode::UNSUPPORTED_MEDIA_TYPE
                | StatusCode::UNPROCESSABLE_ENTITY
                | StatusCode::SERVICE_UNAVAILABLE
        ),
        "unexpected status for startUpload with empty body: {status}"
    );

    // Upload-scope token on uploadPart, finishUpload, abortUpload -> not 401.
    for path in [
        "/xrpc/app.bsky.video.uploadPart",
        "/xrpc/app.bsky.video.finishUpload",
        "/xrpc/app.bsky.video.abortUpload",
    ] {
        let (status, bytes) = send(&f.app, Method::POST, path, Some(&upload_token)).await;
        assert_ne!(
            status,
            StatusCode::UNAUTHORIZED,
            "upload token should pass gate on {path}: {:?}",
            String::from_utf8_lossy(&bytes)
        );
    }

    // Upload-scope token on getUploadStatus with missing jobId -> not 401.
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.getUploadStatus",
        Some(&upload_token),
    )
    .await;
    assert_ne!(
        status,
        StatusCode::UNAUTHORIZED,
        "upload token should pass gate on getUploadStatus: {:?}",
        String::from_utf8_lossy(&bytes)
    );
}

#[tokio::test]
async fn on_mode_rejects_mismatched_scope_wrong_route_and_content_routes_at_gate() {
    let f = setup(RequireLogin::On);
    let (limits_token, _) =
        mint_service_token(&f.jwt_secret, SCOPE_VIDEO_LIMITS, Duration::minutes(1));
    let (upload_token, _) =
        mint_service_token(&f.jwt_secret, SCOPE_VIDEO_UPLOAD, Duration::minutes(10));

    // Limits-scope token on upload endpoints -> login gate 401.
    for (method, path) in [
        (Method::POST, "/xrpc/app.bsky.video.startUpload"),
        (Method::POST, "/xrpc/app.bsky.video.uploadPart"),
        (Method::POST, "/xrpc/app.bsky.video.finishUpload"),
        (Method::POST, "/xrpc/app.bsky.video.abortUpload"),
        (Method::GET, "/xrpc/app.bsky.video.getUploadStatus"),
    ] {
        let (status, bytes) = send(&f.app, method, path, Some(&limits_token)).await;
        assert_gate_unauthorized(status, &bytes, &format!("limits token on {path}"));
    }

    // Upload-scope token on getUploadLimits -> login gate 401.
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.getUploadLimits",
        Some(&upload_token),
    )
    .await;
    assert_gate_unauthorized(status, &bytes, "upload token on getUploadLimits");

    // Service tokens on content/feed routes and access-only video routes -> login gate 401.
    for (label, token) in [
        ("upload token", upload_token.as_str()),
        ("limits token", limits_token.as_str()),
    ] {
        for path in [
            "/xrpc/app.bsky.feed.getFeed?feed=all",
            "/xrpc/app.bsky.actor.getProfile?actor=alice.campus.local",
            "/xrpc/app.bsky.video.getJobStatus?jobId=missing",
            "/xrpc/com.atproto.server.getServiceAuth?aud=did:web:campus.local&lxm=app.bsky.video.getUploadLimits",
        ] {
            let (status, bytes) = send(&f.app, Method::GET, path, Some(token)).await;
            assert_gate_unauthorized(status, &bytes, &format!("{label} on {path}"));
        }
    }

    // Wrong HTTP method on video routes with otherwise matching scope -> login gate 401.
    let (status, bytes) = send(
        &f.app,
        Method::POST,
        "/xrpc/app.bsky.video.getUploadLimits",
        Some(&limits_token),
    )
    .await;
    assert_gate_unauthorized(status, &bytes, "POST getUploadLimits with limits token");

    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.startUpload",
        Some(&upload_token),
    )
    .await;
    assert_gate_unauthorized(status, &bytes, "GET startUpload with upload token");

    let (status, bytes) = send(
        &f.app,
        Method::POST,
        "/xrpc/app.bsky.video.getUploadStatus",
        Some(&upload_token),
    )
    .await;
    assert_gate_unauthorized(status, &bytes, "POST getUploadStatus with upload token");

    // Refresh token must not be accepted on video endpoints.
    for (method, path) in [
        (Method::GET, "/xrpc/app.bsky.video.getUploadLimits"),
        (Method::POST, "/xrpc/app.bsky.video.startUpload"),
        (Method::GET, "/xrpc/app.bsky.video.getUploadStatus"),
    ] {
        let (status, bytes) = send(&f.app, method, path, Some(&f.refresh_token)).await;
        assert_gate_unauthorized(status, &bytes, &format!("refresh token on {path}"));
    }
}

#[tokio::test]
async fn on_mode_access_token_reaches_video_handlers_and_works_on_job_and_service_auth() {
    let f = setup(RequireLogin::On);

    // Access token passes the login gate on getUploadLimits and reaches the handler
    // (which rejects SCOPE_ACCESS via video::service_owner with its own message).
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.getUploadLimits",
        Some(&f.access_token),
    )
    .await;
    let body = parse_json(status, &bytes, "access token on getUploadLimits");
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        body["message"], "A valid video service token is required",
        "access token should pass login gate and reach upload_limits handler, got: {body}"
    );

    // Access token works on getJobStatus (reaches handler -> 404 for unknown job, not 401).
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.getJobStatus?jobId=missing",
        Some(&f.access_token),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "access token on getJobStatus should reach handler: {:?}",
        String::from_utf8_lossy(&bytes)
    );

    // Access token works on getServiceAuth and mints a working limits token.
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        &format!(
            "/xrpc/com.atproto.server.getServiceAuth?aud={SERVICE_DID}&lxm=app.bsky.video.getUploadLimits"
        ),
        Some(&f.access_token),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "access token on getServiceAuth should succeed: {:?}",
        String::from_utf8_lossy(&bytes)
    );
    let minted = parse_json(status, &bytes, "getServiceAuth")["token"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.getUploadLimits",
        Some(&minted),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "minted limits token should pass getUploadLimits: {:?}",
        String::from_utf8_lossy(&bytes)
    );
}

#[tokio::test]
async fn on_mode_rejects_revoked_and_expired_service_tokens_at_gate() {
    let f = setup(RequireLogin::On);

    // Revoked by JTI -> login gate 401.
    let (limits_token, limits_claims) =
        mint_service_token(&f.jwt_secret, SCOPE_VIDEO_LIMITS, Duration::minutes(5));
    assert!(verify_token(&limits_token, &f.jwt_secret, SCOPE_VIDEO_LIMITS).is_some());
    assert!(try_revoke_jti(&f.db, &limits_claims));
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.getUploadLimits",
        Some(&limits_token),
    )
    .await;
    assert_gate_unauthorized(status, &bytes, "jti-revoked limits token");

    // Revoked via parent session revocation -> login gate 401.
    let (upload_token, upload_claims) =
        mint_service_token(&f.jwt_secret, SCOPE_VIDEO_UPLOAD, Duration::minutes(10));
    revoke_session(&f.db, &upload_claims);
    let (status, bytes) = send(
        &f.app,
        Method::POST,
        "/xrpc/app.bsky.video.startUpload",
        Some(&upload_token),
    )
    .await;
    assert_gate_unauthorized(status, &bytes, "session-revoked upload token");

    // Expired service token (well past default JWT leeway) -> login gate 401.
    let (expired_limits, _) =
        mint_service_token(&f.jwt_secret, SCOPE_VIDEO_LIMITS, -Duration::hours(1));
    let (status, bytes) = send(
        &f.app,
        Method::GET,
        "/xrpc/app.bsky.video.getUploadLimits",
        Some(&expired_limits),
    )
    .await;
    assert_gate_unauthorized(status, &bytes, "expired limits token");
}

#[tokio::test]
async fn off_and_shadow_modes_remain_permissive_for_video_and_content() {
    for mode in [RequireLogin::Off, RequireLogin::Shadow] {
        let f = setup(mode);
        let (limits_token, _) =
            mint_service_token(&f.jwt_secret, SCOPE_VIDEO_LIMITS, Duration::minutes(1));

        // Anonymous feed still succeeds.
        let (status, bytes) = send(
            &f.app,
            Method::GET,
            "/xrpc/app.bsky.feed.getFeed?feed=all",
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "anonymous feed in {mode:?} should succeed: {:?}",
            String::from_utf8_lossy(&bytes)
        );

        // Anonymous getUploadLimits passes through the gate and reaches the handler.
        let (status, bytes) = send(
            &f.app,
            Method::GET,
            "/xrpc/app.bsky.video.getUploadLimits",
            None,
        )
        .await;
        let body = parse_json(
            status,
            &bytes,
            "anonymous getUploadLimits in permissive mode",
        );
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            body["message"], "A valid video service token is required",
            "in {mode:?}, anonymous getUploadLimits should reach handler instead of login gate"
        );

        // Limits-scope token still works.
        let (status, bytes) = send(
            &f.app,
            Method::GET,
            "/xrpc/app.bsky.video.getUploadLimits",
            Some(&limits_token),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "limits token in {mode:?} should succeed: {:?}",
            String::from_utf8_lossy(&bytes)
        );
    }
}

#[test]
fn video_service_token_scope_matrix_is_exact() {
    assert_eq!(
        video_service_token_scope(&Method::GET, "/xrpc/app.bsky.video.getUploadLimits"),
        Some(SCOPE_VIDEO_LIMITS)
    );
    for (method, path) in [
        (Method::POST, "/xrpc/app.bsky.video.startUpload"),
        (Method::POST, "/xrpc/app.bsky.video.uploadPart"),
        (Method::POST, "/xrpc/app.bsky.video.finishUpload"),
        (Method::POST, "/xrpc/app.bsky.video.abortUpload"),
        (Method::GET, "/xrpc/app.bsky.video.getUploadStatus"),
    ] {
        assert_eq!(
            video_service_token_scope(&method, path),
            Some(SCOPE_VIDEO_UPLOAD),
            "expected upload scope for {method} {path}"
        );
    }

    for (method, path) in [
        (Method::POST, "/xrpc/app.bsky.video.getUploadLimits"),
        (Method::GET, "/xrpc/app.bsky.video.getUploadLimits-evil"),
        (Method::GET, "/xrpc/app.bsky.video.getUploadLimits/extra"),
        (Method::GET, "/xrpc/app.bsky.video.startUpload"),
        (Method::GET, "/xrpc/app.bsky.video.uploadPart"),
        (Method::GET, "/xrpc/app.bsky.video.finishUpload"),
        (Method::GET, "/xrpc/app.bsky.video.abortUpload"),
        (Method::POST, "/xrpc/app.bsky.video.getUploadStatus"),
        (Method::GET, "/xrpc/app.bsky.video.getJobStatus"),
        (Method::GET, "/xrpc/com.atproto.server.getServiceAuth"),
        (Method::GET, "/xrpc/app.bsky.feed.getFeed"),
        (Method::GET, "/blobs/bafkrei123456"),
    ] {
        assert_eq!(
            video_service_token_scope(&method, path),
            None,
            "expected no video service scope for {method} {path}"
        );
    }
}
