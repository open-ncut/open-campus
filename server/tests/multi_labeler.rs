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
async fn multi_labeler_lifecycle_scoping_query_and_moderation_isolation() {
    let (app, db, state) = setup_app();
    let (labeler_did, labeler_jwt) =
        register_user(&app, "marketlabeler.campus.local", "ml@campus.local").await;
    let (bob_did, bob_jwt) = register_user(&app, "bob.campus.local", "bob@campus.local").await;

    let service_record = json!({
        "$type": "app.bsky.labeler.service",
        "createdAt": "2026-12-25T00:00:00Z",
        "policies": {
            "labelValues": ["campus-verified-seller", "sold-out"],
            "labelValueDefinitions": [
                {
                    "identifier": "campus-verified-seller",
                    "severity": "inform",
                    "blurs": "none",
                    "defaultSetting": "warn",
                    "locales": [
                        {
                            "lang": "zh-Hans",
                            "name": "认证二手卖家",
                            "description": "已通过校园二手认证"
                        }
                    ]
                }
            ]
        }
    });

    // 1. Untrusted user cannot publish app.bsky.labeler.service
    let (status, err) = post_json(
        &app,
        "/xrpc/com.atproto.repo.putRecord",
        &labeler_jwt,
        json!({
            "repo": labeler_did,
            "collection": "app.bsky.labeler.service",
            "rkey": "self",
            "record": service_record
        }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(err["error"], "NotTrustedLabeler");

    // 2. Admin grants trusted labeler status
    let (status, granted) = post_json(
        &app,
        "/admin/labelers",
        ADMIN_TOKEN,
        json!({
            "did": labeler_did,
            "note": "Campus second-hand market labeler"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(granted["did"], labeler_did);

    // List via admin endpoint
    let (status, listed) = get_json(&app, "/admin/labelers", Some(ADMIN_TOKEN), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["labelers"][0]["did"], labeler_did);
    assert_eq!(listed["labelers"][0]["hasServiceRecord"], false);

    // 3. Trusted labeler publishes app.bsky.labeler.service/self
    let (status, published) = post_json(
        &app,
        "/xrpc/com.atproto.repo.putRecord",
        &labeler_jwt,
        json!({
            "repo": labeler_did,
            "collection": "app.bsky.labeler.service",
            "rkey": "self",
            "record": service_record
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let service_uri = published["uri"].as_str().unwrap().to_owned();
    let service_cid = published["cid"].as_str().unwrap().to_owned();

    // Profile now advertises associated.labeler == true
    let (status, labeler_profile) = get_json(
        &app,
        &format!("/xrpc/app.bsky.actor.getProfile?actor={labeler_did}"),
        Some(&bob_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(labeler_profile["associated"]["labeler"], true);

    // 4. app.bsky.labeler.getServices supports detailed=true, detailed=false, multi-DID, and empty fallback
    let (status, detailed_res) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.labeler.getServices?dids={}&detailed=true",
            urlencoding::encode(&labeler_did)
        ),
        Some(&bob_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detailed_res["views"].as_array().unwrap().len(), 1);
    assert_eq!(
        detailed_res["views"][0]["$type"],
        "app.bsky.labeler.defs#labelerViewDetailed"
    );
    assert_eq!(
        detailed_res["views"][0]["policies"]["labelValues"][0],
        "campus-verified-seller"
    );

    let (status, basic_res) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.labeler.getServices?dids={}&detailed=false",
            urlencoding::encode(&labeler_did)
        ),
        Some(&bob_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        basic_res["views"][0]["$type"],
        "app.bsky.labeler.defs#labelerView"
    );
    assert!(basic_res["views"][0].get("policies").is_none());

    // Empty dids preserves backward compatibility (returns default campus labeler)
    let (status, default_res) = get_json(
        &app,
        "/xrpc/app.bsky.labeler.getServices",
        Some(&bob_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(default_res["views"].as_array().unwrap().len(), 1);
    assert_eq!(
        default_res["views"][0]["creator"]["did"],
        state.config.labeler_did()
    );

    // 5. Bob likes the labeler service -> likeCount, viewer.like, and getLikes all work
    let (status, like_res) = post_json(
        &app,
        "/xrpc/com.atproto.repo.createRecord",
        &bob_jwt,
        json!({
            "repo": bob_did,
            "collection": "app.bsky.feed.like",
            "record": {
                "$type": "app.bsky.feed.like",
                "subject": { "uri": service_uri, "cid": service_cid },
                "createdAt": "2026-12-25T00:01:00Z"
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let like_uri = like_res["uri"].as_str().unwrap().to_owned();

    let (_, liked_svc) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.labeler.getServices?dids={}&detailed=true",
            urlencoding::encode(&labeler_did)
        ),
        Some(&bob_jwt),
        None,
    )
    .await;
    assert_eq!(liked_svc["views"][0]["likeCount"], 1);
    assert_eq!(liked_svc["views"][0]["viewer"]["like"], like_uri);

    let (status, likes_list) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.feed.getLikes?uri={}",
            urlencoding::encode(&service_uri)
        ),
        Some(&bob_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(likes_list["likes"].as_array().unwrap().len(), 1);
    assert_eq!(likes_list["likes"][0]["actor"]["did"], bob_did);

    // 6. Bob creates a post with a self-label; community labeler emits declared label on Bob and Bob's post
    let (status, bob_post) = post_json(
        &app,
        "/xrpc/com.atproto.repo.createRecord",
        &bob_jwt,
        json!({
            "repo": bob_did,
            "collection": "app.bsky.feed.post",
            "record": {
                "$type": "app.bsky.feed.post",
                "text": "Selling mechanical keyboard",
                "createdAt": "2026-12-25T00:02:00Z",
                "labels": {
                    "$type": "com.atproto.label.defs#selfLabels",
                    "values": [{ "val": "!warn" }]
                }
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let post_uri = bob_post["uri"].as_str().unwrap().to_owned();
    let post_cid = bob_post["cid"].as_str().unwrap().to_owned();

    // Undeclared or reserved label emission is rejected
    let (status, _) = post_json(
        &app,
        "/xrpc/org.openncut.labeler.emitLabels",
        &labeler_jwt,
        json!({
            "subject": post_uri,
            "createLabelVals": ["undeclared-val"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = post_json(
        &app,
        "/xrpc/org.openncut.labeler.emitLabels",
        &labeler_jwt,
        json!({
            "subject": post_uri,
            "createLabelVals": ["!takedown"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Emit declared labels on post and account
    let (status, emitted) = post_json(
        &app,
        "/xrpc/org.openncut.labeler.emitLabels",
        &labeler_jwt,
        json!({
            "subject": post_uri,
            "cid": post_cid,
            "createLabelVals": ["sold-out"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(emitted["labels"][0]["val"], "sold-out");
    assert_eq!(emitted["labels"][0]["src"], labeler_did);

    let (status, _) = post_json(
        &app,
        "/xrpc/org.openncut.labeler.emitLabels",
        &labeler_jwt,
        json!({
            "subject": bob_did,
            "createLabelVals": ["campus-verified-seller"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Also emit a default campus labeler label on the post
    db.with_conn(|conn| {
        labels::emit_label(
            conn,
            &state.config,
            &post_uri,
            Some(&post_cid),
            labels::LABEL_SPAM,
        )
    })
    .unwrap();

    // 7. Without atproto-accept-labelers: sees default campus label + self-label, NOT community labeler
    let (_, posts_without) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.feed.getPosts?uris={}",
            urlencoding::encode(&post_uri)
        ),
        Some(&bob_jwt),
        None,
    )
    .await;
    let labels_without = posts_without["posts"][0]["labels"].as_array().unwrap();
    assert!(
        labels_without
            .iter()
            .any(|l| l["val"] == "spam" && l["src"] == state.config.labeler_did())
    );
    assert!(
        labels_without
            .iter()
            .any(|l| l["val"] == "!warn" && l["src"] == bob_did)
    );
    assert!(
        !labels_without.iter().any(|l| l["val"] == "sold-out"),
        "unsubscribed community labeler should not appear without header"
    );

    // With atproto-accept-labelers: sees default + self-label + community labeler (on both post and author!)
    let accept_hdr = format!("{labeler_did};redact");
    let (_, posts_with) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.feed.getPosts?uris={}",
            urlencoding::encode(&post_uri)
        ),
        Some(&bob_jwt),
        Some(&accept_hdr),
    )
    .await;
    let labels_with = posts_with["posts"][0]["labels"].as_array().unwrap();
    assert!(
        labels_with
            .iter()
            .any(|l| l["val"] == "sold-out" && l["src"] == labeler_did),
        "subscribed community labeler label missing: {labels_with:?}"
    );
    assert!(
        posts_with["posts"][0]["author"]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["val"] == "campus-verified-seller" && l["src"] == labeler_did),
        "subscribed community labeler account label missing on post author"
    );

    // 8. Negating the label removes it from hydrated views
    let (status, _) = post_json(
        &app,
        "/xrpc/org.openncut.labeler.emitLabels",
        &labeler_jwt,
        json!({
            "subject": post_uri,
            "negateLabelVals": ["sold-out"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (_, posts_after_negate) = get_json(
        &app,
        &format!(
            "/xrpc/app.bsky.feed.getPosts?uris={}",
            urlencoding::encode(&post_uri)
        ),
        Some(&bob_jwt),
        Some(&accept_hdr),
    )
    .await;
    assert!(
        !posts_after_negate["posts"][0]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["val"] == "sold-out")
    );

    // 9. com.atproto.label.queryLabels supports uriPatterns, sources, limit, cursor
    let (status, q1) = get_json(
        &app,
        &format!(
            "/xrpc/com.atproto.label.queryLabels?uriPatterns={}&sources={}&limit=2",
            urlencoding::encode("*"),
            urlencoding::encode(&labeler_did)
        ),
        Some(&bob_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(q1["labels"].as_array().unwrap().len(), 2);
    let cursor = q1["cursor"].as_str().unwrap();

    let (status, q2) = get_json(
        &app,
        &format!(
            "/xrpc/com.atproto.label.queryLabels?uriPatterns={}&sources={}&limit=2&cursor={cursor}",
            urlencoding::encode("*"),
            urlencoding::encode(&labeler_did)
        ),
        Some(&bob_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(q2["labels"].as_array().unwrap().len(), 1);
    assert_eq!(q2["labels"][0]["neg"], true);
    assert!(q2.get("cursor").is_none());

    // Prefix pattern query
    let prefix = format!("at://{bob_did}/app.bsky.feed.post/*");
    let (status, q_prefix) = get_json(
        &app,
        &format!(
            "/xrpc/com.atproto.label.queryLabels?uriPatterns={}&sources={}",
            urlencoding::encode(&prefix),
            urlencoding::encode(&state.config.labeler_did())
        ),
        Some(&bob_jwt),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(q_prefix["labels"].as_array().unwrap().len(), 1);
    assert_eq!(q_prefix["labels"][0]["val"], "spam");

    // 10. Moderation admin report detail only sees default campus labeler labels
    let (status, report) = post_json(
        &app,
        "/xrpc/com.atproto.moderation.createReport",
        &bob_jwt,
        json!({
            "reasonType": "com.atproto.moderation.defs#reasonSpam",
            "subject": {
                "$type": "com.atproto.admin.defs#repoRef",
                "did": bob_did
            }
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let report_id = report["id"].as_i64().unwrap();

    // Bob has "campus-verified-seller" from community labeler, NOT from campus labeler
    let active_campus = db.with_conn(|conn| {
        labels::get_labeler_active_labels(conn, &bob_did, &state.config.labeler_did())
    });
    assert!(active_campus.is_empty());

    let active_community =
        db.with_conn(|conn| labels::get_labeler_active_labels(conn, &bob_did, &labeler_did));
    assert_eq!(active_community.len(), 1);
    assert_eq!(active_community[0]["val"], "campus-verified-seller");
    assert!(report_id > 0);

    // 11. Admin removes trusted labeler -> associated.labeler is no longer advertised
    let res = app
        .clone()
        .oneshot(
            Request::delete(format!(
                "/admin/labelers/{}",
                urlencoding::encode(&labeler_did)
            ))
            .header("authorization", format!("Bearer {ADMIN_TOKEN}"))
            .body(Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let (_, revoked_profile) = get_json(
        &app,
        &format!("/xrpc/app.bsky.actor.getProfile?actor={labeler_did}"),
        Some(&bob_jwt),
        None,
    )
    .await;
    assert!(revoked_profile["associated"].get("labeler").is_none());
}
