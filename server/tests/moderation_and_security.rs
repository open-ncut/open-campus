use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use open_campus_server::{
    auth::issue_tokens,
    config::{Config, DEFAULT_JWT_SECRET},
    db::Db,
    security::build_cors_layer,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tower::ServiceExt;
use urlencoding::encode;

const ALICE: &str = "did:web:alice.test";
const BOB: &str = "did:web:bob.test";
const CAROL: &str = "did:web:carol.test";
const DAN: &str = "did:web:dan.test";
const DAY: &str = "2026-01-01T00:00:00Z";
const SECRET: &str = "test-admin";
const MUTE: &str = "/xrpc/app.bsky.graph.muteActor";
const UNMUTE: &str = "/xrpc/app.bsky.graph.unmuteActor";
const MUTES: &str = "/xrpc/app.bsky.graph.getMutes";
const BLOCKS: &str = "/xrpc/app.bsky.graph.getBlocks";
const BLOCK: &str = "app.bsky.graph.block";
const CREATE: &str = "/xrpc/com.atproto.repo.createRecord";
const DELETE: &str = "/xrpc/com.atproto.repo.deleteRecord";
const APPLY: &str = "/xrpc/com.atproto.repo.applyWrites";
const REPORT: &str = "/xrpc/com.atproto.moderation.createReport";
const REPORTS: &str = "/admin/moderation/reports";
const ACTIONS: &str = "/admin/moderation/actions";
const AUDIT: &str = "/admin/moderation/audit";
const REPO_REF: &str = "com.atproto.admin.defs#repoRef";
const STRONG_REF: &str = "com.atproto.repo.strongRef";

struct Campus {
    app: Router,
    db: Db,
    alice: String,
    bob: String,
}

impl Campus {
    fn new(admin: Option<&str>, limit: u32) -> Self {
        let mut config = Config::from_env();
        config.admin_token = admin.map(str::to_owned);
        config.rate_limit_per_min = limit;
        let alice = issue_tokens(ALICE, &config.jwt_secret).unwrap().0;
        let bob = issue_tokens(BOB, &config.jwt_secret).unwrap().0;
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            for did in [ALICE, BOB, CAROL, DAN] {
                conn.execute(
                    "INSERT INTO users(did, handle, created_at) VALUES (?1, ?2, ?3)",
                    params![did, did.strip_prefix("did:web:").unwrap(), DAY],
                )
                .unwrap();
            }
            for (from, to) in [(ALICE, BOB), (BOB, ALICE)] {
                conn.execute(
                    "INSERT INTO follows(uri, rkey, follower_did, followee_did, created_at)
                    VALUES (?1, 'follow', ?2, ?3, ?4)",
                    params![
                        format!("at://{from}/app.bsky.graph.follow/follow"),
                        from,
                        to,
                        DAY
                    ],
                )
                .unwrap();
            }
        });
        let app = build_router(AppState::new(config, db.clone()));
        Self {
            app,
            db,
            alice,
            bob,
        }
    }

    fn post(&self, author: &str, key: &str, parent: Option<&str>) -> String {
        let uri = format!("at://{author}/app.bsky.feed.post/{key}");
        self.db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO posts(uri, rkey, cid, author_did, text, created_at, reply_parent_uri)
            VALUES (?1, ?2, 'cid', ?3, ?4, ?5, ?6)",
                params![uri, key, author, format!("classified {key}"), DAY, parent],
            )
            .unwrap()
        });
        uri
    }

    async fn call(&self, path: &str, token: &str, body: Option<Value>, expected: u16) -> Value {
        let mut req = if body.is_some() {
            Request::post(path)
        } else {
            Request::get(path)
        };
        if !token.is_empty() {
            req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let req = req
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 2_000_000).await.unwrap();
        assert_eq!(
            status.as_u16(),
            expected,
            "{path}: {}",
            String::from_utf8_lossy(&bytes)
        );
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
    }

    async fn get(&self, path: &str, token: &str) -> Value {
        self.call(path, token, None, 200).await
    }

    async fn write(&self, path: &str, token: &str, body: Value) -> Value {
        self.call(path, token, Some(body), 200).await
    }

    async fn assert_visible(&self, token: &str, author: &str, visible: bool) {
        for (path, field) in [
            ("/xrpc/app.bsky.feed.getTimeline", "feed"),
            (
                "/xrpc/app.bsky.feed.getFeed?feed=at://did:web:campus.test/app.bsky.feed.generator/all",
                "feed",
            ),
            (
                "/xrpc/app.bsky.feed.getFeed?feed=at://did:web:campus.test/app.bsky.feed.generator/local",
                "feed",
            ),
            (
                "/xrpc/app.bsky.feed.searchPosts?q=classified&sort=latest",
                "posts",
            ),
            (
                "/xrpc/app.bsky.feed.searchPosts?q=classified&sort=top",
                "posts",
            ),
        ] {
            let response = self.get(path, token).await;
            let found = response[field]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item.get("post").unwrap_or(item)["author"]["did"] == author);
            assert_eq!(found, visible, "{path}: {response}");
        }
    }

    async fn profile_viewer(&self, token: &str, did: &str) -> Value {
        self.get(
            &format!("/xrpc/app.bsky.actor.getProfile?actor={did}"),
            token,
        )
        .await["viewer"]
            .clone()
    }

    async fn assert_graph_pages(&self, path: &str, field: &str, expected: [&str; 2]) {
        let first = self.get(&format!("{path}?limit=1"), &self.alice).await;
        let cursor = encode(first["cursor"].as_str().unwrap());
        let last = self
            .get(&format!("{path}?limit=1&cursor={cursor}"), &self.alice)
            .await;
        assert_eq!(first[field].as_array().unwrap().len(), 1);
        assert_eq!(last[field].as_array().unwrap().len(), 1);
        assert_eq!(first[field][0]["did"], expected[0]);
        assert_eq!(last[field][0]["did"], expected[1]);
        assert!(last.get("cursor").is_none());
    }
}

#[test]
fn v2_database_upgrades_without_reinstalling_search_or_losing_bookmarks() {
    let path = std::env::temp_dir().join(format!("moderation-v2-{}.sqlite", uuid::Uuid::new_v4()));
    let conn = Connection::open(&path).unwrap();
    for sql in [
        include_str!("../src/db/schema.sql"),
        include_str!("../src/db/v2_bookmarks.sql"),
        include_str!("../src/db/posts_fts.sql"),
    ] {
        conn.execute_batch(sql).unwrap();
    }
    conn.execute_batch("PRAGMA user_version=2;
        INSERT INTO users(did, handle, created_at) VALUES ('did:web:test', 'user.test', 'today');
        INSERT INTO posts(uri,rkey,cid,author_did,text,created_at) VALUES ('uri','key','cid','did:web:test','archived','today');
        INSERT INTO bookmarks VALUES ('did:web:test','uri','cid','today');").unwrap();
    drop(conn);
    for _ in 0..2 {
        Db::open(&path).unwrap().with_conn(|conn| {
            assert_eq!(conn.pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0)).unwrap(), 3);
            for (sql, expected) in [
                ("SELECT COUNT(*) FROM sqlite_schema WHERE type='table' AND name IN ('mutes','blocks','moderation_reports','moderation_audit_log')", 4),
                ("SELECT COUNT(*) FROM bookmarks", 1),
                ("SELECT COUNT(*) FROM posts_fts WHERE posts_fts MATCH 'archived'", 1),
            ] { assert_eq!(conn.query_row(sql, [], |r| r.get::<_, usize>(0)).unwrap(), expected); }
        });
    }
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn mute_scope_replaces_in_place_and_only_full_mutes_hide_authors() {
    let c = Campus::new(None, 0);
    c.post(BOB, "bob", None);
    c.assert_visible(&c.alice, BOB, true).await;
    c.call(MUTE, "", Some(json!({"actor":BOB})), 401).await;
    c.call(MUTES, "", None, 401).await;
    c.call(MUTE, &c.alice, Some(json!({"actor":ALICE})), 400)
        .await;
    c.call(MUTE, &c.alice, Some(json!({"actor":"missing.test"})), 404)
        .await;
    for actor in [BOB, CAROL, DAN] {
        c.write(MUTE, &c.alice, json!({"actor":actor})).await;
    }
    c.assert_visible(&c.alice, BOB, false).await;
    c.assert_visible("", BOB, true).await;
    assert_eq!(c.profile_viewer(&c.alice, BOB).await["muted"], true);
    c.db.with_conn(|conn| {
        conn.execute("UPDATE mutes SET created_at = ?1", [DAY])
            .unwrap()
    });
    for flag in ["onlyQuoteposts", "onlyReposts"] {
        c.write(MUTE, &c.alice, json!({"actor":"bob.test",flag:true}))
            .await;
        c.assert_graph_pages(MUTES, "mutes", [DAN, CAROL]).await;
        c.assert_visible(&c.alice, BOB, true).await;
        assert_eq!(c.profile_viewer(&c.alice, BOB).await["muted"], false);
    }
    c.write(MUTE, &c.alice, json!({"actor":BOB})).await;
    assert_eq!(
        c.get(MUTES, &c.alice).await["mutes"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    for actor in [BOB, BOB, "missing.test"] {
        assert_eq!(
            c.write(UNMUTE, &c.alice, json!({"actor":actor})).await,
            json!({})
        );
    }
    c.assert_visible(&c.alice, BOB, true).await;
    for query in ["limit=0", "limit=101", "cursor=bad"] {
        c.call(&format!("{MUTES}?{query}"), &c.alice, None, 400)
            .await;
    }
}

fn block_input(did: &str, key: &str) -> Value {
    json!({"repo":ALICE,"collection":BLOCK,"rkey":key,"record":{"$type":BLOCK,"subject":did,"createdAt":DAY}})
}

#[tokio::test]
async fn block_records_support_repo_reads_writes_and_graph_keysets() {
    let c = Campus::new(None, 0);
    let created = c.write(CREATE, &c.alice, block_input(BOB, "bob")).await;
    for subject in [ALICE, BOB, "bob.test", "did:web:unknown.test"] {
        c.call(CREATE, &c.alice, Some(block_input(subject, "another")), 400)
            .await;
    }
    c.write(APPLY, &c.alice, json!({"repo":ALICE,"writes":[{
        "$type":"com.atproto.repo.applyWrites#create","collection":BLOCK,"rkey":"carol","value":block_input(CAROL,"carol")["record"]
    }]})).await;
    c.assert_graph_pages(BLOCKS, "blocks", [CAROL, BOB]).await;
    let record = c
        .get(
            &format!(
                "/xrpc/com.atproto.repo.getRecord?repo=alice.test&collection={BLOCK}&rkey=bob"
            ),
            "",
        )
        .await;
    assert_eq!(record["uri"], created["uri"]);
    assert_eq!(record["cid"], created["cid"]);
    assert_eq!(record["value"]["subject"], BOB);
    let path = format!(
        "/xrpc/com.atproto.repo.listRecords?repo=alice.test&collection={BLOCK}&limit=1&reverse=true"
    );
    let first = c.get(&path, "").await;
    assert_eq!(first["records"][0], record);
    let last = c
        .get(
            &format!("{path}&cursor={}", first["cursor"].as_str().unwrap()),
            "",
        )
        .await;
    assert_eq!(last["records"][0]["value"]["subject"], CAROL);
    assert!(last.get("cursor").is_none());
    c.write(
        DELETE,
        &c.alice,
        json!({"repo":ALICE,"collection":BLOCK,"rkey":"carol"}),
    )
    .await;
    let delete =
        json!({"$type":"com.atproto.repo.applyWrites#delete","collection":BLOCK,"rkey":"bob"});
    c.call(APPLY, &c.alice, Some(json!({"repo":ALICE,"writes":[delete, {
        "$type":"com.atproto.repo.applyWrites#create","collection":BLOCK,"value":{"subject":ALICE}
    }]})), 400).await;
    assert_eq!(c.get(BLOCKS, &c.alice).await["blocks"][0]["did"], BOB);
    c.write(APPLY, &c.alice, json!({"repo":ALICE,"writes":[delete]}))
        .await;
    assert_eq!(c.get(BLOCKS, &c.alice).await["blocks"], json!([]));
}

fn assert_blocked(post: &Value, uri: &str, author: &str, blocked_by: bool) {
    assert_eq!(post["$type"], "app.bsky.feed.defs#blockedPost");
    assert_eq!(post["blocked"], true);
    assert_eq!(post["uri"], uri);
    assert_eq!(post["author"]["did"], author);
    assert_eq!(post["author"]["viewer"]["blockedBy"], blocked_by);
    assert!(post.get("record").is_none());
    assert!(post.get("embed").is_none());
}

#[tokio::test]
async fn either_block_direction_hides_results_bookmarks_and_thread_nodes() {
    let c = Campus::new(None, 0);
    let alice = c.post(ALICE, "alice", None);
    let bob = c.post(BOB, "bob", None);
    let reply = c.post(BOB, "reply", Some(&alice));
    for (token, uri) in [(&c.alice, &bob), (&c.bob, &alice)] {
        c.write(
            "/xrpc/app.bsky.bookmark.createBookmark",
            token,
            json!({"uri":uri,"cid":"cid"}),
        )
        .await;
    }
    c.assert_visible(&c.bob, ALICE, true).await;
    let block = c.write(CREATE, &c.alice, block_input(BOB, "first")).await;
    assert_eq!(
        c.profile_viewer(&c.alice, BOB).await["blocking"],
        block["uri"]
    );
    assert_eq!(c.profile_viewer(&c.bob, ALICE).await["blockedBy"], true);
    for (token, uri, author, blocked_by) in
        [(&c.alice, &bob, BOB, false), (&c.bob, &alice, ALICE, true)]
    {
        c.assert_visible(token, author, false).await;
        let saved = c.get("/xrpc/app.bsky.bookmark.getBookmarks", token).await;
        let item = &saved["bookmarks"][0]["item"];
        assert_blocked(item, uri, author, blocked_by);
        if !blocked_by {
            assert_eq!(item["author"]["viewer"]["blocking"], block["uri"]);
        }
        let v1 = c
            .get(
                &format!("/xrpc/app.bsky.feed.getPostThread?uri={}", encode(uri)),
                token,
            )
            .await;
        assert_blocked(&v1["thread"], uri, author, blocked_by);
        let v2 = c
            .get(
                &format!(
                    "/xrpc/app.bsky.unspecced.getPostThreadV2?anchor={}",
                    encode(uri)
                ),
                token,
            )
            .await;
        assert_eq!(
            v2["thread"][0]["value"]["$type"],
            "app.bsky.unspecced.defs#threadItemBlocked"
        );
        assert_blocked(&v2["thread"][0]["value"]["post"], uri, author, blocked_by);
    }
    let root = c
        .get(
            &format!("/xrpc/app.bsky.feed.getPostThread?uri={}", encode(&alice)),
            &c.alice,
        )
        .await;
    assert_blocked(&root["thread"]["replies"][0], &reply, BOB, false);
    let child = c
        .get(
            &format!("/xrpc/app.bsky.feed.getPostThread?uri={}", encode(&reply)),
            &c.bob,
        )
        .await;
    assert_blocked(&child["thread"]["parent"], &alice, ALICE, true);
    c.assert_visible("", BOB, true).await;
}

fn account_report() -> Value {
    json!({"reasonType":"com.atproto.moderation.defs#reasonSpam",
        "subject":{"$type":REPO_REF,"did":BOB},
        "modTool":{"name":"campus-test","meta":{"version":1}}})
}

#[tokio::test]
async fn reports_validate_subjects_reasons_and_list_by_status_and_id() {
    let c = Campus::new(Some(SECRET), 0);
    c.call(REPORT, "", Some(account_report()), 401).await;
    for change in [
        json!({"reasonType":"  "}),
        json!({"reason":"校".repeat(2001)}),
        json!({"subject":{"$type":REPO_REF,"did":"bob.test"}}),
        json!({"subject":{"$type":"other","uri":"unknown"}}),
        json!({"subject":{"$type":STRONG_REF,"uri":"https://bob.test/post","cid":"cid"}}),
        json!({"subject":{"$type":STRONG_REF,"uri":"at://bob.test/app.bsky.feed.post/key","cid":""}}),
    ] {
        let mut body = account_report();
        body.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        c.call(REPORT, &c.alice, Some(body), 400).await;
    }
    let repo = c.write(REPORT, &c.alice, account_report()).await;
    assert_eq!(repo["subject"], account_report()["subject"]);
    assert_eq!(repo["reportedBy"], ALICE);
    assert!(repo.get("reason").is_none());
    assert!(chrono::DateTime::parse_from_rfc3339(repo["createdAt"].as_str().unwrap()).is_ok());
    let reason = "校".repeat(2000);
    let record = c
        .write(
            REPORT,
            &c.bob,
            json!({"reasonType":"other","reason":reason,
        "subject":{"$type":STRONG_REF,"uri":"at://bob.test/app.bsky.feed.post/key","cid":"cid"}}),
        )
        .await;
    assert_eq!(record["reason"], reason);
    assert_eq!(
        record["subject"]["uri"],
        format!("at://{BOB}/app.bsky.feed.post/key")
    );
    assert_eq!(record["subject"]["cid"], "cid");
    let page = c.get(&format!("{REPORTS}?limit=1"), SECRET).await;
    assert_eq!(page["reports"][0]["id"], record["id"]);
    let page = c
        .get(
            &format!(
                "{REPORTS}?limit=1&cursor={}",
                page["cursor"].as_str().unwrap()
            ),
            SECRET,
        )
        .await;
    assert_eq!(page["reports"][0]["id"], repo["id"]);
    assert_eq!(page["reports"][0]["modTool"], account_report()["modTool"]);
    assert!(page.get("cursor").is_none());
    c.write(
        ACTIONS,
        SECRET,
        json!({"action":"dismissReport","reportId":repo["id"],"note":"duplicate"}),
    )
    .await;
    let open = c.get(REPORTS, SECRET).await;
    assert_eq!(open["reports"].as_array().unwrap().len(), 1);
    assert_eq!(open["reports"][0]["id"], record["id"]);
    let dismissed = c.get(&format!("{REPORTS}?status=dismissed"), SECRET).await;
    assert_eq!(dismissed["reports"][0]["resolutionNote"], "duplicate");
    let audit = c.get(AUDIT, SECRET).await;
    assert_eq!(audit["audit"][0]["reportId"], repo["id"]);
    assert_eq!(audit["audit"][0]["action"], "dismissReport");
    for invalid in ["status=unknown", "limit=0", "cursor=bad"] {
        c.call(&format!("{REPORTS}?{invalid}"), SECRET, None, 400)
            .await;
    }
}

#[tokio::test]
async fn admin_auth_precedes_body_and_query_validation() {
    for (admin, denied) in [(None, 503), (Some(SECRET), 401)] {
        let c = Campus::new(admin, 0);
        for token in ["", "wrong", &c.alice] {
            c.call(&format!("{REPORTS}?status=invalid"), token, None, denied)
                .await;
            c.call(AUDIT, token, None, denied).await;
            c.call(ACTIONS, token, Some(json!({})), denied).await;
        }
        for path in [
            "/admin/sync/status",
            "/admin/sync/xym/status",
            "/admin/sync/status/all",
        ] {
            c.call(path, "", None, if admin.is_some() { 401 } else { 200 })
                .await;
            c.get(path, SECRET).await;
        }
    }
}

#[tokio::test]
async fn moderation_labels_update_views_and_atomic_audit_history() {
    let c = Campus::new(Some(SECRET), 0);
    let cfg = Config::from_env();
    let policies = &open_campus_server::labels::build_labeler_service_view(&cfg)["policies"];
    for (label, severity, blurs) in [
        ("spam", "inform", "none"),
        ("scam", "alert", "content"),
        ("expired", "inform", "none"),
        ("takedown", "alert", "content"),
    ] {
        let def = policies["labelValueDefinitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["identifier"] == label)
            .unwrap();
        assert_eq!(def["severity"], severity);
        assert_eq!(def["blurs"], blurs);
        assert!(
            policies["labelValues"]
                .as_array()
                .unwrap()
                .contains(&json!(label))
        );
    }
    let uri = c.post(BOB, "example", None);
    let id = c.write(REPORT, &c.alice, account_report()).await["id"].clone();
    c.call(
        ACTIONS,
        SECRET,
        Some(json!({"action":"emitLabel","target":uri,"label":"unknown"})),
        400,
    )
    .await;
    c.write(
        ACTIONS,
        SECRET,
        json!({"action":"emitLabel","target":"at://bob.test/app.bsky.feed.post/example",
        "cid":"cid","label":"scam","report_id":id,"note":"reviewed"}),
    )
    .await;
    let read = format!("/xrpc/app.bsky.feed.getPosts?uris={}", encode(&uri));
    assert_eq!(
        c.get(&read, "").await["posts"][0]["labels"][0]["val"],
        "scam"
    );
    let resolved = c.get(&format!("{REPORTS}?status=resolved"), SECRET).await;
    assert_eq!(resolved["reports"][0]["resolvedBy"], "admin");
    assert_eq!(resolved["reports"][0]["resolutionNote"], "reviewed");
    c.write(
        ACTIONS,
        SECRET,
        json!({"action":"negateLabel","target":uri,"label":"scam","reportId":id}),
    )
    .await;
    assert_eq!(c.get(&read, "").await["posts"][0]["labels"], json!([]));
    let audit = c.get(AUDIT, SECRET).await;
    assert_eq!(audit["audit"].as_array().unwrap().len(), 2);
    assert_eq!(audit["audit"][0]["action"], "negateLabel");
    assert_eq!(audit["audit"][1]["target"], uri);
    assert_eq!(
        audit["audit"][1]["details"],
        json!({"label":"scam","note":"reviewed","cid":"cid"})
    );
    assert_eq!(
        c.get(&format!("{AUDIT}?limit=1"), SECRET).await["audit"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn takedown_commits_suppression_fts_deletion_report_and_audit_together() {
    let c = Campus::new(Some(SECRET), 0);
    let uri = c.post(BOB, "mirrored", None);
    c.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET external_id = 'xym:post:1' WHERE uri = ?1",
            [&uri],
        )
        .unwrap()
    });
    let report = c.write(REPORT, &c.alice, account_report()).await;
    let action = json!({"action":"takedownPost","uri":"at://bob.test/app.bsky.feed.post/mirrored","reportId":report["id"]});
    let check = |removed: bool| {
        c.db.with_conn(|conn| {
        for (sql, exists) in [
            ("SELECT COUNT(*) FROM posts", !removed),
            ("SELECT COUNT(*) FROM posts_fts WHERE posts_fts MATCH 'mirrored'", !removed),
            ("SELECT COUNT(*) FROM suppressed_external_items WHERE external_id = 'xym:post:1'", removed),
            ("SELECT COUNT(*) FROM moderation_audit_log", removed),
            ("SELECT COUNT(*) FROM moderation_reports WHERE status='resolved'", removed),
        ] {
            assert_eq!(conn.query_row(sql,[],|r| r.get::<_, usize>(0)).unwrap(),usize::from(exists),"{sql}");
        }
    })
    };
    c.db.with_conn(|conn| {
        conn.execute_batch(
            "CREATE TRIGGER audit_unavailable BEFORE INSERT ON moderation_audit_log
        BEGIN SELECT RAISE(ABORT,'audit unavailable'); END;",
        )
        .unwrap()
    });
    c.call(ACTIONS, SECRET, Some(action.clone()), 500).await;
    check(false);
    c.db.with_conn(|conn| {
        conn.execute_batch("DROP TRIGGER audit_unavailable")
            .unwrap()
    });
    c.write(ACTIONS, SECRET, action).await;
    check(true);
    let audit = c.get(AUDIT, SECRET).await;
    assert_eq!(audit["audit"][0]["target"], uri);
    assert_eq!(audit["audit"][0]["reportId"], report["id"]);
    assert_eq!(audit["audit"][0]["action"], "takedownPost");
}

#[test]
fn public_or_production_startup_requires_a_non_default_strong_secret() {
    let mut cfg = Config::from_env();
    for (url, local) in [
        ("http://localhost:3000", true),
        ("http://127.0.0.1", true),
        ("http://[::1]:3000/path", true),
        ("https://localhost.example.edu", false),
        ("http://127.0.0.1@example.org", false),
        ("invalid", false),
    ] {
        cfg.public_url = url.into();
        for production in [true, false] {
            cfg.is_production = production;
            for secret in ["short", DEFAULT_JWT_SECRET] {
                cfg.jwt_secret = secret.into();
                assert_eq!(
                    cfg.validate_security().is_ok(),
                    local && !production,
                    "{url}"
                );
            }
            cfg.jwt_secret = "a".repeat(32);
            assert!(cfg.validate_security().is_ok());
        }
    }
}

async fn cors_origin(cfg: &Config, origin: &str) -> Option<String> {
    let app = Router::new()
        .route("/", axum::routing::get(|| async {}))
        .layer(build_cors_layer(cfg));
    let req = Request::get("/")
        .header(header::ORIGIN, origin)
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(req).await.unwrap();
    response
        .headers()
        .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .map(|v| v.to_str().unwrap().to_owned())
}

#[tokio::test]
async fn cors_limits_public_requests_to_parsed_origins() {
    let mut cfg = Config::from_env();
    cfg.is_production = false;
    cfg.allowed_origins.clear();
    cfg.public_url = "http://localhost:3000".into();
    let other = "https://viewer.test";
    assert_eq!(cors_origin(&cfg, other).await.as_deref(), Some("*"));
    cfg.public_url = "https://campus.test/path".into();
    assert_eq!(
        cors_origin(&cfg, "https://campus.test").await.as_deref(),
        Some("https://campus.test")
    );
    assert_eq!(cors_origin(&cfg, other).await, None);
    cfg.is_production = true;
    cfg.allowed_origins = vec![other.into(), "*".into(), "https://ignored.test/path".into()];
    assert_eq!(cors_origin(&cfg, other).await.as_deref(), Some(other));
    assert_eq!(cors_origin(&cfg, "https://campus.test").await, None);
    assert_eq!(cors_origin(&cfg, "https://ignored.test").await, None);
}

#[tokio::test]
async fn limiter_shares_write_budget_per_viewer_and_keeps_read_access() {
    let c = Campus::new(None, 1);
    c.write(MUTE, &c.alice, json!({"actor":BOB})).await;
    for path in [
        MUTE,
        REPORT,
        CREATE,
        APPLY,
        "/xrpc/app.bsky.bookmark.createBookmark",
        "/xrpc/com.atproto.server.createSession",
        "/xrpc/com.atproto.server.createAccount",
    ] {
        let err = c.call(path, &c.alice, Some(json!({})), 429).await;
        assert_eq!(err["error"], "RateLimitExceeded");
        assert!(err["message"].is_string());
    }
    c.get(MUTES, &c.alice).await;
    c.write(MUTE, &c.bob, json!({"actor":ALICE})).await;
    for (xff, status) in [
        ("192.0.2.1", StatusCode::UNAUTHORIZED),
        ("192.0.2.88, 192.0.2.1", StatusCode::TOO_MANY_REQUESTS),
        ("192.0.2.2", StatusCode::UNAUTHORIZED),
    ] {
        let req = Request::post(MUTE)
            .header("x-forwarded-for", xff)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({"actor":BOB}).to_string()))
            .unwrap();
        assert_eq!(c.app.clone().oneshot(req).await.unwrap().status(), status);
    }
}

#[test]
fn server_rejects_insecure_production_environment_before_opening_the_database() {
    let path = std::env::temp_dir().join(format!("unused-{}.sqlite", uuid::Uuid::new_v4()));
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_open-campus-server"))
        .env("OPEN_CAMPUS_PUBLIC_URL", "http://localhost")
        .env("OPEN_CAMPUS_ENV", "PrOd")
        .env("OPEN_CAMPUS_DB_PATH", &path)
        .env_remove("OPEN_CAMPUS_JWT_SECRET")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("OPEN_CAMPUS_JWT_SECRET"));
    assert!(!path.exists());
}
