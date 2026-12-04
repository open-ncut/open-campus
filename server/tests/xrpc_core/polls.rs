use crate::support::{json_body, test_app, test_app_with_db};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use chrono::{DateTime, Duration, Utc};
use open_campus_server::cid::cid_from_bytes;
use serde_json::{Value, json};
use tower::ServiceExt;

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let request = match body {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = json_body(response).await;
    (status, body)
}

async fn create_account(app: &Router, handle: &str) -> (String, String) {
    let (status, body) = call(
        app,
        "POST",
        "/xrpc/com.atproto.server.createAccount",
        None,
        Some(json!({
            "handle": handle,
            "email": format!("{handle}@campus.local"),
            "password": "password123"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["accessJwt"].as_str().unwrap().to_owned(),
        body["did"].as_str().unwrap().to_owned(),
    )
}

fn poll_embed(options: &[&str], closes_at: DateTime<Utc>) -> Value {
    json!({
        "$type": "social.opencampus.embed.poll",
        "options": options.iter().map(|text| json!({ "text": text })).collect::<Vec<_>>(),
        "closesAt": closes_at.to_rfc3339(),
    })
}

async fn create_poll_request(
    app: &Router,
    token: &str,
    did: &str,
    text: &str,
    embed: Value,
) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/xrpc/com.atproto.repo.createRecord",
        Some(token),
        Some(json!({
            "repo": did,
            "collection": "app.bsky.feed.post",
            "record": {
                "$type": "app.bsky.feed.post",
                "text": text,
                "embed": embed,
            }
        })),
    )
    .await
}

async fn create_poll(
    app: &Router,
    token: &str,
    did: &str,
    text: &str,
    options: &[&str],
) -> (String, String) {
    let (status, body) = create_poll_request(
        app,
        token,
        did,
        text,
        poll_embed(options, Utc::now() + Duration::hours(2)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    (
        body["uri"].as_str().unwrap().to_owned(),
        body["cid"].as_str().unwrap().to_owned(),
    )
}

async fn get_post(app: &Router, token: &str, uri: &str) -> Value {
    let path = format!(
        "/xrpc/app.bsky.feed.getPosts?uris={}",
        urlencoding::encode(uri)
    );
    let (status, body) = call(app, "GET", &path, Some(token), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["posts"]
        .as_array()
        .and_then(|posts| posts.first())
        .cloned()
        .unwrap_or_else(|| panic!("post not found: {uri}"))
}

async fn vote(app: &Router, token: &str, post: &str, option: i64) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/xrpc/social.opencampus.feed.votePoll",
        Some(token),
        Some(json!({ "post": post, "option": option })),
    )
    .await
}

async fn end_poll(app: &Router, token: &str, post: &str) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        "/xrpc/social.opencampus.feed.endPoll",
        Some(token),
        Some(json!({ "post": post })),
    )
    .await
}

fn rkey(uri: &str) -> &str {
    uri.rsplit('/').next().unwrap()
}

async fn upload_blob(app: &Router, token: &str, mime: &str, data: Vec<u8>) -> Value {
    let request = Request::builder()
        .method("POST")
        .uri("/xrpc/com.atproto.repo.uploadBlob")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, mime)
        .body(Body::from(data))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = json_body(response).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["blob"].clone()
}

fn option_with_image(text: &str, blob: Value, aspect_ratio: Option<(u32, u32)>) -> Value {
    let mut image = json!({ "image": blob });
    if let Some((width, height)) = aspect_ratio {
        image["aspectRatio"] = json!({ "width": width, "height": height });
    }
    json!({ "text": text, "image": image })
}

fn poll_embed_options(options: Vec<Value>, closes_at: DateTime<Utc>) -> Value {
    json!({
        "$type": "social.opencampus.embed.poll",
        "options": options,
        "closesAt": closes_at.to_rfc3339(),
    })
}

async fn export_repo(app: &Router, did: &str) -> Vec<u8> {
    let request = Request::builder()
        .method("GET")
        .uri(format!("/xrpc/com.atproto.sync.getRepo?did={did}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    to_bytes(response.into_body(), 32 << 20)
        .await
        .unwrap()
        .to_vec()
}

async fn import_repo(app: &Router, token: &str, archive: Vec<u8>) -> (StatusCode, Value) {
    let request = Request::builder()
        .method("POST")
        .uri("/xrpc/com.atproto.repo.importRepo")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/vnd.ipld.car")
        .header(header::CONTENT_LENGTH, archive.len())
        .body(Body::from(archive))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn poll_hides_results_until_the_viewer_votes() {
    let app = test_app();
    let (alice_token, alice_did) = create_account(&app, "poll-alice").await;
    let (bob_token, _) = create_account(&app, "poll-bob").await;
    let (uri, _) = create_poll(
        &app,
        &alice_token,
        &alice_did,
        "Where should we eat?",
        &["一食堂", "二食堂"],
    )
    .await;

    let post = get_post(&app, &bob_token, &uri).await;
    let poll = &post["embed"];
    assert_eq!(poll["$type"], "social.opencampus.embed.poll#view");
    assert_eq!(poll["showResults"], false);
    assert!(poll["totalVotes"].is_null());
    assert!(poll["options"][0]["votes"].is_null());

    let (status, body) = vote(&app, &bob_token, &uri, 0).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["poll"]["showResults"], true);
    assert_eq!(body["poll"]["viewerVote"], 0);
    assert_eq!(body["poll"]["totalVotes"], 1);

    let post = get_post(&app, &bob_token, &uri).await;
    assert_eq!(post["embed"]["showResults"], true);
    assert_eq!(post["embed"]["totalVotes"], 1);

    // Authors do not get an early preview either.
    let post = get_post(&app, &alice_token, &uri).await;
    assert_eq!(post["embed"]["showResults"], false);
}

#[tokio::test]
async fn vote_is_single_and_author_can_end_the_poll() {
    let app = test_app();
    let (alice_token, alice_did) = create_account(&app, "poll-owner").await;
    let (bob_token, _) = create_account(&app, "poll-voter").await;
    let (uri, _) = create_poll(&app, &alice_token, &alice_did, "Pick one", &["A", "B"]).await;

    let (status, body) = vote(&app, &bob_token, &uri, 0).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Same option is idempotent; a different option is rejected.
    let (status, _) = vote(&app, &bob_token, &uri, 0).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = vote(&app, &bob_token, &uri, 1).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "PollAlreadyVoted");

    let (status, body) = end_poll(&app, &bob_token, &uri).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"], "PollNotAuthor");

    let (status, body) = end_poll(&app, &alice_token, &uri).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["poll"]["isClosed"], true);
    assert_eq!(body["poll"]["showResults"], true);

    let post = get_post(&app, &bob_token, &uri).await;
    assert_eq!(post["embed"]["isClosed"], true);

    let (status, body) = vote(&app, &bob_token, &uri, 1).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "PollClosed");
}

#[tokio::test]
async fn poll_validation_rejects_bad_options_and_durations() {
    let app = test_app();
    let (token, did) = create_account(&app, "poll-invalid").await;

    let cases = [
        (
            "one option",
            poll_embed(&["only"], Utc::now() + Duration::hours(2)),
        ),
        (
            "five options",
            poll_embed(&["1", "2", "3", "4", "5"], Utc::now() + Duration::hours(2)),
        ),
        (
            "too long",
            poll_embed(
                &["a".repeat(26).as_str(), "b"],
                Utc::now() + Duration::hours(2),
            ),
        ),
        (
            "duplicate",
            poll_embed(&["same", "same"], Utc::now() + Duration::hours(2)),
        ),
        (
            "too short",
            poll_embed(&["a", "b"], Utc::now() + Duration::minutes(30)),
        ),
        (
            "too long duration",
            poll_embed(&["a", "b"], Utc::now() + Duration::hours(169)),
        ),
    ];

    for (name, embed) in cases {
        let (status, body) = create_poll_request(&app, &token, &did, name, embed).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}: {body}");
        assert_eq!(body["error"], "PollInvalid", "{name}: {body}");
    }

    let (status, body) = create_poll_request(
        &app,
        &token,
        &did,
        "",
        poll_embed(&["a", "b"], Utc::now() + Duration::hours(2)),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "PollInvalid");

    let nested = json!({
        "$type": "app.bsky.embed.recordWithMedia",
        "record": {
            "$type": "app.bsky.embed.record",
            "record": {
                "uri": "at://did:web:example/app.bsky.feed.post/abc",
                "cid": "bafy"
            }
        },
        "media": poll_embed(&["a", "b"], Utc::now() + Duration::hours(2))
    });
    let (status, body) = create_poll_request(&app, &token, &did, "nested", nested).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "PollInvalid");
}

#[tokio::test]
async fn poll_cannot_be_updated() {
    let app = test_app();
    let (token, did) = create_account(&app, "poll-immutable").await;
    let (uri, _) = create_poll(&app, &token, &did, "Original", &["A", "B"]).await;

    let (status, body) = call(
        &app,
        "POST",
        "/xrpc/com.atproto.repo.putRecord",
        Some(&token),
        Some(json!({
            "repo": did,
            "collection": "app.bsky.feed.post",
            "rkey": rkey(&uri),
            "record": {
                "$type": "app.bsky.feed.post",
                "text": "Changed",
                "embed": poll_embed(&["A", "C"], Utc::now() + Duration::hours(2)),
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "PollImmutable");
}

#[tokio::test]
async fn poll_quota_limits_active_and_daily_creates() {
    let app = test_app();
    let (token, did) = create_account(&app, "poll-quota").await;

    let mut polls = Vec::new();
    for index in 0..3 {
        let (uri, _) = create_poll(&app, &token, &did, &format!("Poll {index}"), &["A", "B"]).await;
        polls.push(uri);
    }

    let (status, body) = create_poll_request(
        &app,
        &token,
        &did,
        "Fourth active poll",
        poll_embed(&["A", "B"], Utc::now() + Duration::hours(2)),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["error"], "PollLimitReached");

    for poll in &polls {
        let (status, body) = end_poll(&app, &token, poll).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    for index in 0..2 {
        let (uri, _) = create_poll(
            &app,
            &token,
            &did,
            &format!("Later poll {index}"),
            &["A", "B"],
        )
        .await;
        assert!(!uri.is_empty());
    }

    let (status, body) = create_poll_request(
        &app,
        &token,
        &did,
        "Sixth poll of the day",
        poll_embed(&["A", "B"], Utc::now() + Duration::hours(2)),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["error"], "PollLimitReached");
}

#[tokio::test]
async fn expired_poll_shows_results_and_rejects_votes() {
    let (app, db) = test_app_with_db();
    let (token, did) = create_account(&app, "poll-expired").await;
    let (uri, _) = create_poll(&app, &token, &did, "Expiring", &["A", "B"]).await;

    let past = (Utc::now() - Duration::minutes(1)).to_rfc3339();
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE polls SET closes_at = ?1 WHERE uri = ?2",
            [past.as_str(), uri.as_str()],
        )
        .unwrap();
    });

    let post = get_post(&app, &token, &uri).await;
    assert_eq!(post["embed"]["isClosed"], true);
    assert_eq!(post["embed"]["showResults"], true);

    let (status, body) = vote(&app, &token, &uri, 0).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "PollClosed");
}

#[tokio::test]
async fn deleting_a_poll_deletes_its_votes() {
    let (app, db) = test_app_with_db();
    let (owner_token, owner_did) = create_account(&app, "poll-delete-owner").await;
    let (voter_token, _) = create_account(&app, "poll-delete-voter").await;
    let (uri, _) = create_poll(&app, &owner_token, &owner_did, "Delete me", &["A", "B"]).await;

    let (status, body) = vote(&app, &voter_token, &uri, 1).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = call(
        &app,
        "POST",
        "/xrpc/com.atproto.repo.deleteRecord",
        Some(&owner_token),
        Some(json!({
            "repo": owner_did,
            "collection": "app.bsky.feed.post",
            "rkey": rkey(&uri),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    db.with_conn(|conn| {
        let polls: i64 = conn
            .query_row(
                "SELECT count(*) FROM polls WHERE uri = ?1",
                [uri.as_str()],
                |row| row.get(0),
            )
            .unwrap();
        let votes: i64 = conn
            .query_row(
                "SELECT count(*) FROM poll_votes WHERE poll_uri = ?1",
                [uri.as_str()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(polls, 0);
        assert_eq!(votes, 0);
    });
}

#[tokio::test]
async fn blocked_users_cannot_vote() {
    let app = test_app();
    let (alice_token, alice_did) = create_account(&app, "poll-block-alice").await;
    let (bob_token, bob_did) = create_account(&app, "poll-block-bob").await;
    let (uri, _) = create_poll(&app, &alice_token, &alice_did, "Blocked", &["A", "B"]).await;

    let (status, body) = call(
        &app,
        "POST",
        "/xrpc/com.atproto.repo.createRecord",
        Some(&bob_token),
        Some(json!({
            "repo": bob_did,
            "collection": "app.bsky.graph.block",
            "record": {
                "$type": "app.bsky.graph.block",
                "subject": alice_did,
                "createdAt": "2026-01-01T00:00:00Z"
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = vote(&app, &bob_token, &uri, 0).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"], "PollNotFound");
}

#[tokio::test]
async fn quoted_poll_is_visible_but_read_only() {
    let app = test_app();
    let (alice_token, alice_did) = create_account(&app, "poll-quote-alice").await;
    let (bob_token, bob_did) = create_account(&app, "poll-quote-bob").await;
    let (uri, cid) = create_poll(&app, &alice_token, &alice_did, "Quote me", &["A", "B"]).await;

    let (status, body) = call(
        &app,
        "POST",
        "/xrpc/com.atproto.repo.createRecord",
        Some(&bob_token),
        Some(json!({
            "repo": bob_did,
            "collection": "app.bsky.feed.post",
            "record": {
                "$type": "app.bsky.feed.post",
                "text": "Look at this poll",
                "embed": {
                    "$type": "app.bsky.embed.record",
                    "record": { "uri": uri, "cid": cid }
                }
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let quote_uri = body["uri"].as_str().unwrap();

    let quote = get_post(&app, &bob_token, quote_uri).await;
    assert_eq!(quote["embed"]["$type"], "app.bsky.embed.record#view");
    let quoted_poll = &quote["embed"]["record"]["embeds"][0];
    assert_eq!(quoted_poll["$type"], "social.opencampus.embed.poll#view");
    assert_eq!(quoted_poll["showResults"], false);
}

#[tokio::test]
async fn poll_with_option_images_returns_images_before_and_after_voting() {
    let app = test_app();
    let (alice_token, alice_did) = create_account(&app, "poll-img-alice").await;
    let (bob_token, _) = create_account(&app, "poll-img-bob").await;

    let jpeg = upload_blob(&app, &alice_token, "image/jpeg", b"jpeg-opt-1".to_vec()).await;
    let png = upload_blob(&app, &alice_token, "image/png", b"png-opt-2".to_vec()).await;
    let webp = upload_blob(&app, &alice_token, "image/webp", b"webp-opt-3".to_vec()).await;
    let max_size_jpeg = upload_blob(&app, &alice_token, "image/jpeg", vec![0xAB; 2_000_000]).await;

    let jpeg_cid = jpeg["ref"]["$link"].as_str().unwrap().to_owned();
    let png_cid = png["ref"]["$link"].as_str().unwrap().to_owned();
    let webp_cid = webp["ref"]["$link"].as_str().unwrap().to_owned();
    let max_cid = max_size_jpeg["ref"]["$link"].as_str().unwrap().to_owned();

    // 4 options with images (covering JPEG/PNG/WebP, 2 MB boundary, with and without aspectRatio).
    let embed_four = poll_embed_options(
        vec![
            option_with_image("一食堂", jpeg.clone(), Some((1200, 900))),
            option_with_image("二食堂", png, None),
            option_with_image("三食堂", webp, Some((800, 800))),
            option_with_image("四食堂", max_size_jpeg, Some((10_000, 1))),
        ],
        Utc::now() + Duration::hours(2),
    );
    let (status, body) =
        create_poll_request(&app, &alice_token, &alice_did, "哪家食堂？", embed_four).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let uri = body["uri"].as_str().unwrap().to_owned();

    // Before voting: images are returned, but vote counts stay hidden.
    let post = get_post(&app, &bob_token, &uri).await;
    let poll = &post["embed"];
    assert_eq!(poll["$type"], "social.opencampus.embed.poll#view");
    assert_eq!(poll["showResults"], false);
    assert!(poll["totalVotes"].is_null());
    assert!(poll["viewerVote"].is_null());
    assert!(poll["options"][0]["votes"].is_null());

    assert_eq!(poll["options"][0]["text"], "一食堂");
    assert!(
        poll["options"][0]["image"]["thumb"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/blobs/{jpeg_cid}"))
    );
    assert_eq!(
        poll["options"][0]["image"]["thumb"],
        poll["options"][0]["image"]["fullsize"]
    );
    assert_eq!(
        poll["options"][0]["image"]["aspectRatio"],
        json!({ "width": 1200, "height": 900 })
    );

    assert!(
        poll["options"][1]["image"]["thumb"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/blobs/{png_cid}"))
    );
    assert!(poll["options"][1]["image"]["aspectRatio"].is_null());

    assert!(
        poll["options"][2]["image"]["thumb"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/blobs/{webp_cid}"))
    );
    assert!(
        poll["options"][3]["image"]["thumb"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/blobs/{max_cid}"))
    );

    // After voting: both images and vote counts are returned.
    let (status, vote_body) = vote(&app, &bob_token, &uri, 0).await;
    assert_eq!(status, StatusCode::OK, "{vote_body}");
    assert_eq!(vote_body["poll"]["showResults"], true);
    assert_eq!(vote_body["poll"]["viewerVote"], 0);
    assert_eq!(vote_body["poll"]["totalVotes"], 1);
    assert_eq!(vote_body["poll"]["options"][0]["votes"], 1);
    assert!(
        vote_body["poll"]["options"][0]["image"]["thumb"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/blobs/{jpeg_cid}"))
    );

    // Ending the poll also preserves option images in the returned view.
    let (status, end_body) = end_poll(&app, &alice_token, &uri).await;
    assert_eq!(status, StatusCode::OK, "{end_body}");
    assert_eq!(end_body["poll"]["isClosed"], true);
    assert_eq!(end_body["poll"]["totalVotes"], 1);
    assert!(
        end_body["poll"]["options"][0]["image"]["thumb"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/blobs/{jpeg_cid}"))
    );

    // Mixed poll with 1 image option and 1 text-only option.
    let embed_one = poll_embed_options(
        vec![
            option_with_image("With photo", jpeg, Some((640, 480))),
            json!({ "text": "Text only" }),
        ],
        Utc::now() + Duration::hours(2),
    );
    let (status, body) =
        create_poll_request(&app, &alice_token, &alice_did, "Mixed poll", embed_one).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mixed_uri = body["uri"].as_str().unwrap();
    let mixed = get_post(&app, &bob_token, mixed_uri).await;
    assert!(mixed["embed"]["options"][0]["image"].is_object());
    assert!(mixed["embed"]["options"][1]["image"].is_null());
}

#[tokio::test]
async fn poll_allows_deduplicated_blob_initially_uploaded_by_another_user() {
    let (app, db) = test_app_with_db();
    let (alice_token, alice_did) = create_account(&app, "poll-dedup-alice").await;
    let (bob_token, bob_did) = create_account(&app, "poll-dedup-bob").await;

    let shared_bytes = b"identical-poll-option-image-bytes".to_vec();
    let bob_blob = upload_blob(&app, &bob_token, "image/jpeg", shared_bytes.clone()).await;
    let alice_blob = upload_blob(&app, &alice_token, "image/jpeg", shared_bytes).await;

    let bob_cid = bob_blob["ref"]["$link"].as_str().unwrap().to_owned();
    let alice_cid = alice_blob["ref"]["$link"].as_str().unwrap().to_owned();
    assert_eq!(bob_cid, alice_cid);

    db.with_conn(|conn| {
        let uploader: String = conn
            .query_row(
                "SELECT uploader_did FROM blobs WHERE cid = ?1",
                [alice_cid.as_str()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(uploader, bob_did);
    });

    let (status, body) = create_poll_request(
        &app,
        &alice_token,
        &alice_did,
        "Shared image poll",
        poll_embed_options(
            vec![
                option_with_image("一食堂", alice_blob, Some((800, 600))),
                json!({ "text": "二食堂" }),
            ],
            Utc::now() + Duration::hours(2),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let uri = body["uri"].as_str().unwrap();

    let post = get_post(&app, &bob_token, uri).await;
    let poll = &post["embed"];
    assert_eq!(poll["$type"], "social.opencampus.embed.poll#view");
    assert!(
        poll["options"][0]["image"]["thumb"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/blobs/{alice_cid}"))
    );
    assert_eq!(
        poll["options"][0]["image"]["thumb"],
        poll["options"][0]["image"]["fullsize"]
    );
    assert_eq!(
        poll["options"][0]["image"]["aspectRatio"],
        json!({ "width": 800, "height": 600 })
    );
}

#[tokio::test]
async fn poll_image_validation_rejects_invalid_blobs_and_aspect_ratios() {
    let (app, db) = test_app_with_db();
    let (alice_token, alice_did) = create_account(&app, "poll-img-val-a").await;

    let valid_blob = upload_blob(&app, &alice_token, "image/png", b"valid-png".to_vec()).await;
    let gif_blob = upload_blob(&app, &alice_token, "image/gif", b"gif-data".to_vec()).await;
    let video_blob = upload_blob(&app, &alice_token, "video/mp4", b"mp4-data".to_vec()).await;
    let oversized_blob = upload_blob(&app, &alice_token, "image/jpeg", vec![0xCD; 2_000_001]).await;
    let missing_cid = cid_from_bytes(b"never-uploaded-blob");
    let missing_blob = json!({
        "$type": "blob",
        "ref": { "$link": missing_cid },
        "mimeType": "image/png",
        "size": 128
    });

    // Zero-size blob row directly in DB to verify lower size bound.
    let zero_cid = cid_from_bytes(b"zero-size-blob");
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO blobs (cid, mime_type, size, file_path, uploader_did, created_at)
             VALUES (?1, 'image/png', 0, '/tmp/zero', ?2, '2026-01-01T00:00:00Z')",
            rusqlite::params![zero_cid, alice_did],
        )
        .unwrap();
    });
    let zero_blob = json!({
        "$type": "blob",
        "ref": { "$link": zero_cid },
        "mimeType": "image/png",
        "size": 0
    });

    let closes = Utc::now() + Duration::hours(2);
    let cases = [
        (
            "missing blob",
            poll_embed_options(
                vec![
                    option_with_image("A", missing_blob, None),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "invalid cid format",
            poll_embed_options(
                vec![
                    json!({
                        "text": "A",
                        "image": {
                            "image": { "$type": "blob", "ref": { "$link": "not-a-cid" } }
                        }
                    }),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "non-object image",
            poll_embed_options(
                vec![
                    json!({ "text": "A", "image": "https://evil.example/a.jpg" }),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "disallowed mime gif",
            poll_embed_options(
                vec![
                    option_with_image("A", gif_blob, None),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "disallowed mime video",
            poll_embed_options(
                vec![
                    option_with_image("A", video_blob, None),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "oversized over 2MB",
            poll_embed_options(
                vec![
                    option_with_image("A", oversized_blob, None),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "zero size blob",
            poll_embed_options(
                vec![
                    option_with_image("A", zero_blob, None),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "aspectRatio zero width",
            poll_embed_options(
                vec![
                    json!({
                        "text": "A",
                        "image": { "image": valid_blob.clone(), "aspectRatio": { "width": 0, "height": 100 } }
                    }),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "aspectRatio negative height",
            poll_embed_options(
                vec![
                    json!({
                        "text": "A",
                        "image": { "image": valid_blob.clone(), "aspectRatio": { "width": 100, "height": -1 } }
                    }),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "aspectRatio float dimension",
            poll_embed_options(
                vec![
                    json!({
                        "text": "A",
                        "image": { "image": valid_blob.clone(), "aspectRatio": { "width": 100.5, "height": 100 } }
                    }),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "aspectRatio missing height",
            poll_embed_options(
                vec![
                    json!({
                        "text": "A",
                        "image": { "image": valid_blob.clone(), "aspectRatio": { "width": 100 } }
                    }),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "aspectRatio exceeds upper bound",
            poll_embed_options(
                vec![
                    json!({
                        "text": "A",
                        "image": { "image": valid_blob.clone(), "aspectRatio": { "width": 10_001, "height": 100 } }
                    }),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
        (
            "aspectRatio non-object",
            poll_embed_options(
                vec![
                    json!({
                        "text": "A",
                        "image": { "image": valid_blob, "aspectRatio": "16:9" }
                    }),
                    json!({ "text": "B" }),
                ],
                closes,
            ),
        ),
    ];

    for (name, embed) in cases {
        let (status, body) = create_poll_request(&app, &alice_token, &alice_did, name, embed).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}: {body}");
        assert_eq!(body["error"], "PollInvalid", "{name}: {body}");
    }
}

#[tokio::test]
async fn poll_with_images_cannot_be_updated_via_put_record_or_apply_writes() {
    let app = test_app();
    let (token, did) = create_account(&app, "poll-img-immutable").await;
    let img_a = upload_blob(&app, &token, "image/jpeg", b"immutable-a".to_vec()).await;
    let img_b = upload_blob(&app, &token, "image/jpeg", b"immutable-b".to_vec()).await;

    let (status, body) = create_poll_request(
        &app,
        &token,
        &did,
        "Original image poll",
        poll_embed_options(
            vec![
                option_with_image("A", img_a, Some((400, 400))),
                json!({ "text": "B" }),
            ],
            Utc::now() + Duration::hours(2),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let uri = body["uri"].as_str().unwrap().to_owned();

    // putRecord attempting to replace the option image must return PollImmutable.
    let (status, body) = call(
        &app,
        "POST",
        "/xrpc/com.atproto.repo.putRecord",
        Some(&token),
        Some(json!({
            "repo": did,
            "collection": "app.bsky.feed.post",
            "rkey": rkey(&uri),
            "record": {
                "$type": "app.bsky.feed.post",
                "text": "Changed image",
                "embed": poll_embed_options(
                    vec![
                        option_with_image("A", img_b.clone(), Some((400, 400))),
                        json!({ "text": "B" }),
                    ],
                    Utc::now() + Duration::hours(2),
                ),
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "PollImmutable");

    // applyWrites#update must also return PollImmutable.
    let (status, body) = call(
        &app,
        "POST",
        "/xrpc/com.atproto.repo.applyWrites",
        Some(&token),
        Some(json!({
            "repo": did,
            "writes": [{
                "$type": "com.atproto.repo.applyWrites#update",
                "collection": "app.bsky.feed.post",
                "rkey": rkey(&uri),
                "value": {
                    "$type": "app.bsky.feed.post",
                    "text": "Changed via applyWrites",
                    "embed": poll_embed_options(
                        vec![
                            option_with_image("A", img_b, Some((400, 400))),
                            json!({ "text": "B" }),
                        ],
                        Utc::now() + Duration::hours(2),
                    ),
                }
            }]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "PollImmutable");
}

#[tokio::test]
async fn imported_poll_drops_invalid_or_missing_images_without_blocking_import() {
    let (app, db) = test_app_with_db();
    let (alice_token, alice_did) = create_account(&app, "poll-import-alice").await;

    let kept_blob = upload_blob(&app, &alice_token, "image/jpeg", b"import-kept".to_vec()).await;
    let missing_blob =
        upload_blob(&app, &alice_token, "image/png", b"import-missing".to_vec()).await;
    let bad_mime_blob = upload_blob(
        &app,
        &alice_token,
        "image/webp",
        b"import-bad-mime".to_vec(),
    )
    .await;
    let bad_aspect_blob = upload_blob(
        &app,
        &alice_token,
        "image/png",
        b"import-bad-aspect".to_vec(),
    )
    .await;

    let kept_cid = kept_blob["ref"]["$link"].as_str().unwrap().to_owned();
    let missing_cid = missing_blob["ref"]["$link"].as_str().unwrap().to_owned();
    let bad_mime_cid = bad_mime_blob["ref"]["$link"].as_str().unwrap().to_owned();

    let (status, body) = create_poll_request(
        &app,
        &alice_token,
        &alice_did,
        "Imported poll",
        poll_embed_options(
            vec![
                option_with_image("Kept", kept_blob, Some((800, 600))),
                option_with_image("Missing", missing_blob, Some((400, 400))),
                option_with_image("BadMime", bad_mime_blob, Some((400, 400))),
                option_with_image("BadAspectRatio", bad_aspect_blob, Some((400, 400))),
            ],
            Utc::now() + Duration::hours(2),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let uri = body["uri"].as_str().unwrap().to_owned();

    // Corrupt the stored record's fourth option aspectRatio before exporting so the CAR archive
    // exercises Import-mode filtering of invalid aspectRatio metadata.
    db.with_conn(|conn| {
        let raw: String = conn
            .query_row(
                "SELECT record_json FROM post_records WHERE uri = ?1",
                [uri.as_str()],
                |row| row.get(0),
            )
            .unwrap();
        let mut record: Value = serde_json::from_str(&raw).unwrap();
        record["embed"]["options"][3]["image"]["aspectRatio"] =
            json!({ "width": 0, "height": 100 });
        conn.execute(
            "UPDATE post_records SET record_json = ?1 WHERE uri = ?2",
            rusqlite::params![record.to_string(), uri],
        )
        .unwrap();
    });

    // Export the repository archive, then delete the poll and corrupt/remove blobs before re-importing.
    let archive = export_repo(&app, &alice_did).await;
    let (status, body) = call(
        &app,
        "POST",
        "/xrpc/com.atproto.repo.deleteRecord",
        Some(&alice_token),
        Some(json!({
            "repo": alice_did,
            "collection": "app.bsky.feed.post",
            "rkey": rkey(&uri),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    db.with_conn(|conn| {
        conn.execute("DELETE FROM blobs WHERE cid = ?1", [missing_cid.as_str()])
            .unwrap();
        conn.execute(
            "UPDATE blobs SET mime_type = 'image/gif' WHERE cid = ?1",
            [bad_mime_cid.as_str()],
        )
        .unwrap();
    });

    // Import must succeed and preserve the poll row despite missing/invalid option images.
    let (status, body) = import_repo(&app, &alice_token, archive).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let post = get_post(&app, &alice_token, &uri).await;
    let poll = &post["embed"];
    assert_eq!(poll["$type"], "social.opencampus.embed.poll#view");
    assert_eq!(poll["options"].as_array().unwrap().len(), 4);

    // Valid blob still renders with aspectRatio.
    assert_eq!(poll["options"][0]["text"], "Kept");
    assert!(
        poll["options"][0]["image"]["thumb"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/blobs/{kept_cid}"))
    );
    assert_eq!(
        poll["options"][0]["image"]["aspectRatio"],
        json!({ "width": 800, "height": 600 })
    );

    // Missing blob, disallowed MIME, and invalid aspectRatio drop only their image; text remains.
    assert_eq!(poll["options"][1]["text"], "Missing");
    assert!(poll["options"][1]["image"].is_null());

    assert_eq!(poll["options"][2]["text"], "BadMime");
    assert!(poll["options"][2]["image"].is_null());

    assert_eq!(poll["options"][3]["text"], "BadAspectRatio");
    assert!(poll["options"][3]["image"].is_null());

    // The imported poll remains votable.
    let (status, vote_body) = vote(&app, &alice_token, &uri, 1).await;
    assert_eq!(status, StatusCode::OK, "{vote_body}");
    assert_eq!(vote_body["poll"]["viewerVote"], 1);
    assert_eq!(vote_body["poll"]["totalVotes"], 1);
}

#[tokio::test]
async fn legacy_poll_without_images_omits_image_field() {
    let app = test_app();
    let (token, did) = create_account(&app, "poll-legacy").await;
    let (uri, _) = create_poll(&app, &token, &did, "Legacy poll", &["Yes", "No"]).await;

    let post = get_post(&app, &token, &uri).await;
    let poll = &post["embed"];
    assert_eq!(poll["$type"], "social.opencampus.embed.poll#view");
    assert_eq!(poll["options"][0]["text"], "Yes");
    assert!(poll["options"][0].get("image").is_none());
    assert_eq!(poll["options"][1]["text"], "No");
    assert!(poll["options"][1].get("image").is_none());
}
