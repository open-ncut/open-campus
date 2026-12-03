use atrium_repo::{Repository, blockstore::CarStore};
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use ipld_core::ipld::Ipld;
use open_campus_server::{
    cid::cid_from_bytes, config::Config, db::Db, plc::decrypt_key_material, state::AppState,
    xrpc::build_router,
};
use p256::{
    SecretKey,
    ecdsa::{Signature, SigningKey, signature::Verifier},
    pkcs8::DecodePrivateKey,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::io::Cursor;
use tower::ServiceExt;

const TIME: &str = "2025-02-01T00:00:00Z";

fn field<'a>(record: &'a Ipld, name: &str) -> &'a Ipld {
    let Ipld::Map(record) = record else {
        panic!("repository record is not a map");
    };
    record.get(name).unwrap()
}

async fn json_call(app: &Router, route: &str, session: Option<&str>, body: Value) -> Value {
    let mut request =
        Request::post(format!("/xrpc/{route}")).header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = session {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1_048_576).await.unwrap();
    assert_eq!(
        status,
        StatusCode::OK,
        "{route}: {}",
        String::from_utf8_lossy(&bytes)
    );
    serde_json::from_slice(&bytes).unwrap()
}

async fn create_account(app: &Router, config: &Config, name: &str) -> Value {
    json_call(
        app,
        "com.atproto.server.createAccount",
        None,
        json!({
            "handle": format!("{name}.{}", config.domain),
            "email": format!("private-mail-{name}@example.test"),
            "password": "Generated-test-password-42",
        }),
    )
    .await
}

async fn get(app: &Router, path: &str) -> Response {
    app.clone()
        .oneshot(
            Request::get(format!("/xrpc/{path}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap()
}

async fn export(app: &Router, did: &str) -> Vec<u8> {
    let response = get(app, &format!("com.atproto.sync.getRepo?did={did}")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/vnd.ipld.car"
    );
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    to_bytes(response.into_body(), 32 << 20)
        .await
        .unwrap()
        .to_vec()
}

async fn import(app: &Router, token: Option<&str>, archive: Vec<u8>) -> (StatusCode, Value) {
    let mut request = Request::post("/xrpc/com.atproto.repo.importRepo")
        .header(header::CONTENT_TYPE, "application/vnd.ipld.car")
        .header(header::CONTENT_LENGTH, archive.len());
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(archive)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn write_post(app: &Router, did: &str, token: &str, rkey: &str, text: &str) {
    json_call(
        app,
        "com.atproto.repo.putRecord",
        Some(token),
        json!({
            "repo": did, "collection": "app.bsky.feed.post", "rkey": rkey,
            "record": {"$type": "app.bsky.feed.post", "createdAt": TIME, "text": text},
        }),
    )
    .await;
}

async fn remove(app: &Router, did: &str, token: &str, collection: &str, rkey: &str) {
    json_call(
        app,
        "com.atproto.repo.deleteRecord",
        Some(token),
        json!({"repo": did, "collection": collection, "rkey": rkey}),
    )
    .await;
}

async fn read(app: &Router, did: &str, collection: &str, rkey: &str) -> Response {
    get(
        app,
        &format!("com.atproto.repo.getRecord?repo={did}&collection={collection}&rkey={rkey}"),
    )
    .await
}

#[tokio::test]
async fn signed_export_round_trips_all_pages_and_keeps_private_data_out() {
    let config = Config::from_env();
    let db = Db::open_in_memory().unwrap();
    let app = build_router(AppState::new(config.clone(), db.clone()));
    let alice = create_account(&app, &config, "archive-owner").await;
    let bob = create_account(&app, &config, "archive-other").await;
    let did = alice["did"].as_str().unwrap();
    let other = bob["did"].as_str().unwrap();
    let token = alice["accessJwt"].as_str().unwrap();
    let blob_cid = cid_from_bytes(b"test");
    json_call(&app, "com.atproto.repo.putRecord", Some(token), json!({
        "repo": did, "collection": "app.bsky.actor.profile", "rkey": "self",
        "record": {"$type": "app.bsky.actor.profile", "displayName": "Campus Archive", "opaqueBytes": {"$bytes": "AQID"}},
    })).await;
    json_call(
        &app,
        "com.atproto.repo.createRecord",
        Some(token),
        json!({
            "repo": did, "collection": "app.bsky.graph.follow", "rkey": "follow",
            "record": {"$type": "app.bsky.graph.follow", "subject": other, "createdAt": TIME},
        }),
    )
    .await;
    json_call(&app, "com.atproto.repo.createRecord", Some(token), json!({
        "repo": did, "collection": "app.bsky.graph.list", "rkey": "library",
        "record": {"$type": "app.bsky.graph.list", "name": "Library", "purpose": "app.bsky.graph.defs#curatelist", "createdAt": TIME},
    })).await;
    json_call(&app, "app.bsky.actor.putPreferences", Some(token), json!({"preferences": [{"$type":"app.bsky.actor.defs#personalDetailsPref","birthDate":"private-preference-example"}]})).await;
    db.with_conn_mut(|conn| {
        let tx = conn.transaction().unwrap();
        for index in 0..105 {
            let key = format!("legacy-{index:03}");
            let uri = format!("at://{did}/app.bsky.feed.post/{key}");
            tx.execute(
                "INSERT INTO posts (uri,rkey,cid,author_did,text,created_at) VALUES (?1,?2,?3,?4,?5,?6)",
                params![uri, key, blob_cid, did, format!("Archived post {index}"), TIME],
            ).unwrap();
        }
        let uri = format!("at://{did}/app.bsky.feed.post/legacy-104");
        tx.execute("INSERT INTO post_records(uri,record_json) VALUES (?1,?2)", params![uri, json!({
            "$type": "app.bsky.feed.post", "text": "Archived post 104", "createdAt": TIME,
            "blobLink": {"$link": blob_cid}
        }).to_string()]).unwrap();
        tx.commit().unwrap();
    });

    let bytes = export(&app, did).await;
    for private in [
        "private-mail-archive-owner",
        "private-preference-example",
        "Generated-test-password-42",
    ] {
        assert!(
            !bytes
                .windows(private.len())
                .any(|w| w == private.as_bytes())
        );
    }
    let mut car = CarStore::open(Cursor::new(bytes)).await.unwrap();
    let root = car.roots().next().unwrap();
    assert_eq!(car.roots().count(), 1);
    assert_eq!(root.codec(), 0x71);
    let mut repo = Repository::open(&mut car, root).await.unwrap();
    let commit = repo.commit();
    let signature = Signature::from_slice(commit.sig()).unwrap();
    assert_eq!(signature.normalize_s(), signature);
    let encrypted = db.with_conn(|conn| {
        conn.query_row(
            "SELECT signing_key_enc FROM users WHERE did=?1",
            [did],
            |row| row.get::<_, Vec<u8>>(0),
        )
        .unwrap()
    });
    let pkcs8 = decrypt_key_material(&config.derive_kek(), &encrypted, did.as_bytes()).unwrap();
    let key = SigningKey::from(SecretKey::from_pkcs8_der(&pkcs8).unwrap());
    key.verifying_key()
        .verify(&commit.bytes(), &signature)
        .unwrap();

    let profile: Ipld = repo
        .get_raw("app.bsky.actor.profile/self")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        field(&profile, "displayName"),
        &Ipld::String("Campus Archive".to_owned())
    );
    assert_eq!(field(&profile, "opaqueBytes"), &Ipld::Bytes(vec![1, 2, 3]));
    assert!(
        repo.get_raw::<Ipld>("app.bsky.graph.follow/follow")
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        repo.get_raw::<Ipld>("app.bsky.graph.list/library")
            .await
            .unwrap()
            .is_some()
    );
    let legacy: Ipld = repo
        .get_raw("app.bsky.feed.post/legacy-000")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        field(&legacy, "text"),
        &Ipld::String("Archived post 0".to_owned())
    );
    let structured: Ipld = repo
        .get_raw("app.bsky.feed.post/legacy-104")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        field(&structured, "blobLink"),
        &Ipld::Link(blob_cid.parse().unwrap())
    );
    assert!(repo.export().await.unwrap().count() > 108);
}

#[tokio::test]
async fn inactive_accounts_and_incremental_archives_are_unavailable() {
    let config = Config::from_env();
    let db = Db::open_in_memory().unwrap();
    let app = build_router(AppState::new(config.clone(), db.clone()));
    let user = create_account(&app, &config, "archive-hidden").await;
    let did = user["did"].as_str().unwrap();
    let request = format!("com.atproto.sync.getRepo?did={did}");
    assert_eq!(
        get(&app, &format!("{request}&since=3jqfcqzm3fo2j"))
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE users SET lifecycle_state='deactivated' WHERE did=?1",
            [did],
        )
        .unwrap()
    });
    assert_eq!(get(&app, &request).await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn restore_requires_owner_verifies_archive_and_rolls_back_conflicting_records() {
    let config = Config::from_env();
    let db = Db::open_in_memory().unwrap();
    let app = build_router(AppState::new(config.clone(), db.clone()));
    let owner = create_account(&app, &config, "restore-owner").await;
    let other = create_account(&app, &config, "restore-other").await;
    let did = owner["did"].as_str().unwrap();
    let token = owner["accessJwt"].as_str().unwrap();
    let other_did = other["did"].as_str().unwrap();
    let other_token = other["accessJwt"].as_str().unwrap();
    let post = "app.bsky.feed.post";
    let follow = "app.bsky.graph.follow";
    write_post(&app, did, token, "alpha", "Restore this post").await;
    write_post(&app, did, token, "zulu", "Archived version").await;
    json_call(
        &app,
        "com.atproto.repo.createRecord",
        Some(token),
        json!({
            "repo": did, "collection": follow, "rkey": "archived-follow",
            "record": {"$type": follow, "subject": other_did, "createdAt": TIME},
        }),
    )
    .await;
    let backup = export(&app, did).await;

    remove(&app, did, token, post, "alpha").await;
    remove(&app, did, token, follow, "archived-follow").await;
    write_post(&app, did, token, "zulu", "New local version").await;
    assert_eq!(
        import(&app, None, backup.clone()).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        import(&app, Some(other_token), backup.clone()).await.0,
        StatusCode::BAD_REQUEST
    );
    let mut corrupted = backup.clone();
    *corrupted.last_mut().unwrap() ^= 1;
    let (status, failure) = import(&app, Some(token), corrupted).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(failure["error"], "InvalidRepo");
    let (status, failure) = import(&app, Some(token), backup.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(failure["error"], "RepoConflict");
    assert_eq!(
        read(&app, did, post, "alpha").await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        read(&app, did, follow, "archived-follow").await.status(),
        StatusCode::NOT_FOUND
    );

    remove(&app, did, token, post, "zulu").await;
    json_call(
        &app,
        "com.atproto.repo.createRecord",
        Some(token),
        json!({
            "repo": did, "collection": follow, "rkey": "current-follow",
            "record": {"$type": follow, "subject": other_did, "createdAt": TIME},
        }),
    )
    .await;
    assert_eq!(
        import(&app, Some(token), backup.clone()).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        read(&app, did, post, "alpha").await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        read(&app, did, follow, "current-follow").await.status(),
        StatusCode::OK
    );
    remove(&app, did, token, follow, "current-follow").await;

    let uri = format!("at://{did}/{post}/zulu");
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO moderation_inbox_removed_posts(uri,owner_did,post_json) VALUES (?1,?2,'{}')",
            params![uri, did],
        )
        .unwrap();
    });
    let (status, failure) = import(&app, Some(token), backup.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(failure["message"], "Post was removed by moderation");
    assert_eq!(
        read(&app, did, post, "alpha").await.status(),
        StatusCode::NOT_FOUND
    );
    db.with_conn(|conn| {
        conn.execute(
            "DELETE FROM moderation_inbox_removed_posts WHERE uri=?1",
            [&uri],
        )
        .unwrap();
    });

    for _ in 0..2 {
        let (status, body) = import(&app, Some(token), backup.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let archived = read(&app, did, post, "zulu").await;
    assert_eq!(archived.status(), StatusCode::OK);
    let record: Value =
        serde_json::from_slice(&to_bytes(archived.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(record["value"]["text"], "Archived version");
    assert_eq!(
        read(&app, did, post, "alpha").await.status(),
        StatusCode::OK
    );
    assert_eq!(
        read(&app, did, follow, "archived-follow").await.status(),
        StatusCode::OK
    );
    db.with_conn(|conn| {
        let count: i64 = conn
            .query_row(
                "SELECT count(*) FROM notifications WHERE author_did=?1",
                [did],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    });
}
