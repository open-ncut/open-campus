use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use open_campus_server::{config::Config, db::Db, labels, state::AppState, xrpc};
use serde_json::{Value, json};
use tower::ServiceExt;

const ADMIN_TOKEN: &str = "test-admin-secret-token";

fn setup_app() -> (Router, Db, AppState) {
    let mut cfg = Config::from_env();
    cfg.blob_dir = std::env::temp_dir().join(format!("oc-blobs-{}", uuid::Uuid::new_v4()));
    cfg.admin_token = Some(ADMIN_TOKEN.to_owned());
    let db = Db::open_in_memory().unwrap();
    let state = AppState::new(cfg, db.clone());
    let app = xrpc::build_router(state.clone());
    (app, db, state)
}

async fn json_body(res: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

async fn register_user(app: &Router, handle: &str, email: &str) -> (String, String) {
    let res = app
        .clone()
        .oneshot(
            Request::post("/xrpc/com.atproto.server.createAccount")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "handle": handle,
                        "email": email,
                        "password": "password123"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "register {handle} failed");
    let body = json_body(res).await;
    (
        body["did"].as_str().unwrap().to_owned(),
        body["accessJwt"].as_str().unwrap().to_owned(),
    )
}

async fn post_json(app: &Router, path: &str, token: &str, payload: Value) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(
            Request::post(path)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let body = json_body(res).await;
    (status, body)
}

async fn get_json(
    app: &Router,
    path: &str,
    token: Option<&str>,
    accept_labelers: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::get(path);
    if let Some(t) = token {
        builder = builder.header("authorization", format!("Bearer {t}"));
    }
    if let Some(hdr) = accept_labelers {
        builder = builder.header("atproto-accept-labelers", hdr);
    }
    let res = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let body = json_body(res).await;
    (status, body)
}

#[tokio::test]
async fn profile_post_and_list_self_labels_round_trip_and_reject_reserved() {
    let (app, _db, _state) = setup_app();
    let (alice_did, alice_jwt) =
        register_user(&app, "alice.campus.local", "alice@campus.local").await;

    // 1. Profile self-labels: bot + !no-unauthenticated
    let (status, _) = post_json(
        &app,
        "/xrpc/com.atproto.repo.putRecord",
        &alice_jwt,
        json!({
            "repo": alice_did,
            "collection": "app.bsky.actor.profile",
            "rkey": "self",
            "record": {
                "$type": "app.bsky.actor.profile",
                "displayName": "Alice Bot",
                "labels": {
                    "$type": "com.atproto.label.defs#selfLabels",
                    "values": [
                        { "val": "bot" },
                        { "val": "!no-unauthenticated" }
                    ]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, profile) = get_json(
        &app,
        &format!("/xrpc/app.bsky.actor.getProfile?actor={alice_did}"),
        Some(&alice_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let profile_labels = profile["labels"].as_array().unwrap();
    assert!(
        profile_labels
            .iter()
            .any(|l| l["val"] == "bot" && l["src"] == alice_did),
        "missing bot self-label: {profile_labels:?}"
    );
    assert!(
        profile_labels
            .iter()
            .any(|l| l["val"] == "!no-unauthenticated" && l["src"] == alice_did),
        "missing !no-unauthenticated self-label: {profile_labels:?}"
    );

    // Reserved system label on profile is rejected
    let (status, _) = post_json(
        &app,
        "/xrpc/com.atproto.repo.putRecord",
        &alice_jwt,
        json!({
            "repo": alice_did,
            "collection": "app.bsky.actor.profile",
            "rkey": "self",
            "record": {
                "$type": "app.bsky.actor.profile",
                "labels": {
                    "$type": "com.atproto.label.defs#selfLabels",
                    "values": [{ "val": "!takedown" }]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 2. Post self-labels: create + read + author carries profile self-labels + update
    let (status, created) = post_json(
        &app,
        "/xrpc/com.atproto.repo.createRecord",
        &alice_jwt,
        json!({
            "repo": alice_did,
            "collection": "app.bsky.feed.post",
            "record": {
                "$type": "app.bsky.feed.post",
                "text": "Sensitive campus art",
                "createdAt": "2026-12-25T00:00:00Z",
                "labels": {
                    "$type": "com.atproto.label.defs#selfLabels",
                    "values": [{ "val": "porn" }, { "val": "!warn" }]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let post_uri = created["uri"].as_str().unwrap().to_owned();
    let post_rkey = post_uri.rsplit('/').next().unwrap().to_owned();

    let (status, posts_res) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.feed.getPosts?uris={}",
            urlencoding::encode(&post_uri)
        ),
        Some(&alice_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let post = &posts_res["posts"][0];
    let post_labels = post["labels"].as_array().unwrap();
    assert!(
        post_labels
            .iter()
            .any(|l| l["val"] == "porn" && l["src"] == alice_did)
    );
    assert!(
        post_labels
            .iter()
            .any(|l| l["val"] == "!warn" && l["src"] == alice_did)
    );
    assert!(
        post["author"]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["val"] == "bot" && l["src"] == alice_did),
        "post author should carry profile self-labels"
    );

    // Update post to remove self-labels
    let (status, _) = post_json(
        &app,
        "/xrpc/com.atproto.repo.putRecord",
        &alice_jwt,
        json!({
            "repo": alice_did,
            "collection": "app.bsky.feed.post",
            "rkey": post_rkey,
            "record": {
                "$type": "app.bsky.feed.post",
                "text": "Updated without self-labels",
                "createdAt": "2026-12-25T00:00:00Z"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, posts_res) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.feed.getPosts?uris={}",
            urlencoding::encode(&post_uri)
        ),
        Some(&alice_jwt),
        None,
    )
    .await;
    assert!(
        posts_res["posts"][0]["labels"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Reserved self-label on post is rejected
    let (status, _) = post_json(
        &app,
        "/xrpc/com.atproto.repo.createRecord",
        &alice_jwt,
        json!({
            "repo": alice_did,
            "collection": "app.bsky.feed.post",
            "record": {
                "$type": "app.bsky.feed.post",
                "text": "bad label",
                "createdAt": "2026-12-25T00:00:00Z",
                "labels": {
                    "$type": "com.atproto.label.defs#selfLabels",
                    "values": [{ "val": "!hide" }]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Remove profile self-labels via putRecord
    let (status, _) = post_json(
        &app,
        "/xrpc/com.atproto.repo.putRecord",
        &alice_jwt,
        json!({
            "repo": alice_did,
            "collection": "app.bsky.actor.profile",
            "rkey": "self",
            "record": {
                "$type": "app.bsky.actor.profile",
                "displayName": "Alice Human"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, profile) = get_json(
        &app,
        &format!("/xrpc/app.bsky.actor.getProfile?actor={alice_did}"),
        Some(&alice_jwt),
        None,
    )
    .await;
    assert!(profile["labels"].as_array().unwrap().is_empty());

    // 3. List self-labels
    let (status, created_list) = post_json(
        &app,
        "/xrpc/com.atproto.repo.createRecord",
        &alice_jwt,
        json!({
            "repo": alice_did,
            "collection": "app.bsky.graph.list",
            "record": {
                "$type": "app.bsky.graph.list",
                "purpose": "app.bsky.graph.defs#curatelist",
                "name": "Art Club",
                "createdAt": "2026-12-25T00:00:00Z",
                "labels": {
                    "$type": "com.atproto.label.defs#selfLabels",
                    "values": [{ "val": "nudity" }]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let list_uri = created_list["uri"].as_str().unwrap().to_owned();
    let (status, list_view) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.graph.getList?list={}",
            urlencoding::encode(&list_uri)
        ),
        Some(&alice_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        list_view["list"]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["val"] == "nudity" && l["src"] == alice_did)
    );
}

#[tokio::test]
async fn bot_self_label_follows_profile_edits_on_profiles_and_existing_posts() {
    let (app, db, state) = setup_app();
    let (alice_did, alice_jwt) =
        register_user(&app, "alice.campus.local", "alice@campus.local").await;
    let (bob_did, bob_jwt) = register_user(&app, "bob.campus.local", "bob@campus.local").await;

    // Create an existing post before toggling the bot self-label.
    let (status, created) = post_json(
        &app,
        "/xrpc/com.atproto.repo.createRecord",
        &bob_jwt,
        json!({
            "repo": bob_did,
            "collection": "app.bsky.feed.post",
            "record": {
                "$type": "app.bsky.feed.post",
                "text": "existing post",
                "createdAt": "2026-12-25T00:00:00Z"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let post_uri = created["uri"].as_str().unwrap().to_owned();
    let posts_url = format!(
        "/xrpc/app.bsky.feed.getPosts?uris={}",
        urlencoding::encode(&post_uri)
    );
    let profile_url = format!("/xrpc/app.bsky.actor.getProfile?actor={bob_did}");

    // Emit a platform label on bob; self-label edits must preserve it.
    db.with_conn(|conn| labels::emit_label(conn, &state.config, &bob_did, None, "spam"))
        .unwrap();

    let (status, initial_profile) = get_json(&app, &profile_url, Some(&bob_jwt), None).await;
    assert_eq!(status, StatusCode::OK);
    let original = initial_profile["labels"].clone();
    assert_eq!(original.as_array().unwrap().len(), 1);
    assert_eq!(original[0]["val"], "spam");

    // Put profile with pronouns (verifying reused profile_record populates details)
    // and duplicated bot self-label with a spoofed src.
    let (status, _) = post_json(
        &app,
        "/xrpc/com.atproto.repo.putRecord",
        &bob_jwt,
        json!({
            "repo": bob_did,
            "collection": "app.bsky.actor.profile",
            "rkey": "self",
            "record": {
                "$type": "app.bsky.actor.profile",
                "displayName": "Campus updates",
                "pronouns": "they/them",
                "labels": {
                    "$type": "com.atproto.label.defs#selfLabels",
                    "values": [
                        { "val": "bot", "src": alice_did },
                        { "val": "bot" }
                    ]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, owner) = get_json(&app, &profile_url, Some(&bob_jwt), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(owner["pronouns"], "they/them");
    let labels_arr = owner["labels"].as_array().unwrap();
    assert_eq!(
        labels_arr.len(),
        2,
        "expected spam + deduplicated bot: {labels_arr:?}"
    );
    assert!(labels_arr.contains(&original[0]));
    let bot = labels_arr.iter().find(|l| l["val"] == "bot").unwrap();
    assert_eq!(bot["src"], bob_did);
    assert_eq!(
        bot["uri"],
        format!("at://{bob_did}/app.bsky.actor.profile/self")
    );
    assert!(bot["cid"].as_str().is_some_and(|c| !c.is_empty()));
    assert!(chrono::DateTime::parse_from_rfc3339(bot["cts"].as_str().unwrap()).is_ok());

    // Another account viewing bob's existing post sees the updated author labels,
    // while the post's own labels remain untouched.
    let (status, viewed) = get_json(&app, &posts_url, Some(&alice_jwt), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(viewed["posts"][0]["author"]["labels"], owner["labels"]);
    assert_eq!(viewed["posts"][0]["labels"], json!([]));

    // Removing self-labels reverts both profile and existing post author labels.
    let (status, _) = post_json(
        &app,
        "/xrpc/com.atproto.repo.putRecord",
        &bob_jwt,
        json!({
            "repo": bob_did,
            "collection": "app.bsky.actor.profile",
            "rkey": "self",
            "record": {
                "$type": "app.bsky.actor.profile",
                "displayName": "Campus updates"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, after_profile) = get_json(&app, &profile_url, Some(&bob_jwt), None).await;
    assert_eq!(after_profile["labels"], original);
    let (_, after_viewed) = get_json(&app, &posts_url, Some(&alice_jwt), None).await;
    assert_eq!(after_viewed["posts"][0]["author"]["labels"], original);
}
