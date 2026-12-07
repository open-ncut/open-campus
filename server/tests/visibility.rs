use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use open_campus_server::{
    auth::issue_tokens, config::Config, db::Db, state::AppState, xrpc::build_router,
};
use rusqlite::params;
use serde_json::Value;
use tower::ServiceExt;

fn test_config() -> Config {
    let mut cfg = Config::from_env();
    cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
    cfg
}

async fn json_body(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

const ALICE: &str = "did:web:alice.test";
const SHADOW: &str = "did:web:shadow.test";
const LOCAL_POST: &str = "at://did:web:alice.test/app.bsky.feed.post/local1";
const EXTERNAL_POST: &str = "at://did:web:shadow.test/app.bsky.feed.post/external1";
const CREATED_AT: &str = "2026-12-05T00:00:00Z";

fn app_with_mixed_posts() -> (Router, String) {
    let cfg = test_config();
    let dlxy_school_id = cfg.dlxy_school_id;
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
            "INSERT INTO users (did, handle, is_external, account_type, lifecycle_state, created_at)
             VALUES (?1, ?2, 1, 'shadow', 'shadow', ?3)",
            params![SHADOW, "shadow.dlxy.campus.local", CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO posts (uri, rkey, cid, author_did, text, source, created_at)
             VALUES (?1, 'local1', 'bafkreilocal', ?2, '本地内容测试', 'local', ?3)",
            params![LOCAL_POST, ALICE, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO follows (uri, rkey, follower_did, followee_did, created_at)
             VALUES ('at://did:web:alice.test/app.bsky.graph.follow/f1', 'f1', ?1, ?2, ?3)",
            params![ALICE, SHADOW, CREATED_AT],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO posts (uri, rkey, cid, author_did, text, source, school_id, external_id, created_at)
             VALUES (?1, 'external1', 'bafkreiexternal', ?2, '外部内容测试', 'dlxy', ?3, 'dlxy:post:1', ?4)",
            params![EXTERNAL_POST, SHADOW, dlxy_school_id as i64, CREATED_AT],
        )
        .unwrap();
    });
    let app = build_router(AppState::new(cfg, db));
    let token = issue_tokens(ALICE, &jwt_secret).unwrap().0;
    (app, token)
}

async fn get(app: &Router, path: &str, token: Option<&str>) -> (StatusCode, Value) {
    let mut request = Request::get(path);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    (status, json_body(response).await)
}

fn feed_uris(body: &Value) -> Vec<&str> {
    body["feed"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["post"]["uri"].as_str())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn anonymous_feed_only_contains_local_posts() {
    let (app, token) = app_with_mixed_posts();

    let (status, body) = get(&app, "/xrpc/app.bsky.feed.getFeed?feed=all", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(feed_uris(&body), vec![LOCAL_POST]);

    let (status, body) = get(&app, "/xrpc/app.bsky.feed.getFeed?feed=all", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(feed_uris(&body), vec![EXTERNAL_POST, LOCAL_POST]);
}

#[tokio::test]
async fn anonymous_search_only_returns_local_posts() {
    let (app, token) = app_with_mixed_posts();

    let (status, body) = get(
        &app,
        "/xrpc/app.bsky.feed.searchPosts?q=%E5%86%85%E5%AE%B9",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let uris: Vec<&str> = body["posts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|post| post["uri"].as_str())
        .collect();
    assert_eq!(uris, vec![LOCAL_POST]);

    let (status, body) = get(
        &app,
        "/xrpc/app.bsky.feed.searchPosts?q=%E5%86%85%E5%AE%B9",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let uris: Vec<&str> = body["posts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|post| post["uri"].as_str())
        .collect();
    assert!(uris.contains(&LOCAL_POST));
    assert!(uris.contains(&EXTERNAL_POST));
}

#[tokio::test]
async fn anonymous_external_thread_link_requires_login() {
    let (app, token) = app_with_mixed_posts();
    let path = format!(
        "/xrpc/app.bsky.feed.getPostThread?uri={}",
        urlencoding::encode(EXTERNAL_POST)
    );

    let (status, _) = get(&app, &path, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, body) = get(&app, &path, Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["thread"]["post"]["uri"], EXTERNAL_POST);
}

#[tokio::test]
async fn anonymous_cannot_open_external_profile_or_author_feed() {
    let (app, token) = app_with_mixed_posts();

    let (status, _) = get(
        &app,
        "/xrpc/app.bsky.actor.getProfile?actor=shadow.dlxy.campus.local",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = get(
        &app,
        "/xrpc/app.bsky.actor.getProfile?actor=shadow.dlxy.campus.local",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = get(
        &app,
        "/xrpc/app.bsky.feed.getAuthorFeed?actor=shadow.dlxy.campus.local",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(feed_uris(&body).is_empty());

    let (status, body) = get(
        &app,
        "/xrpc/app.bsky.feed.getAuthorFeed?actor=shadow.dlxy.campus.local",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(feed_uris(&body), vec![EXTERNAL_POST]);
}

#[tokio::test]
async fn anonymous_follow_lists_hide_external_accounts() {
    let (app, token) = app_with_mixed_posts();
    let path = "/xrpc/app.bsky.graph.getFollows?actor=alice.campus.local";

    let (status, body) = get(&app, path, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["follows"].as_array().unwrap().is_empty());

    let (status, body) = get(&app, path, Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["follows"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn anonymous_actor_search_hides_external_accounts() {
    let (app, token) = app_with_mixed_posts();

    let (status, body) = get(&app, "/xrpc/app.bsky.actor.searchActors?q=shadow", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body["actors"].as_array().unwrap().is_empty());

    let (status, body) = get(
        &app,
        "/xrpc/app.bsky.actor.searchActors?q=shadow",
        Some(&token),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["actors"].as_array().unwrap().len(), 1);
}
