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

#[path = "moderation_and_security/profile_labels.rs"]
mod profile_labels;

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
        campus_core::db::CORE_SCHEMA_SQL,
        campus_core::db::SYNC_SCHEMA_SQL,
        campus_core::db::BOOKMARKS_SCHEMA_SQL,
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
            assert_eq!(conn.pragma_query_value(None, "user_version", |r| r.get::<_, u32>(0)).unwrap(), 16);
            for (sql, expected) in [
                ("SELECT COUNT(*) FROM sqlite_schema WHERE type='table' AND name IN ('mutes','blocks','moderation_reports','moderation_audit_log')", 4),
                ("SELECT COUNT(*) FROM bookmarks", 1),
                ("SELECT COUNT(*) FROM posts_fts WHERE posts_fts MATCH 'archived'", 1),
            ] { assert_eq!(conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), expected); }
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
        for path in ["/admin/sync/status/all"] {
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
            assert_eq!(conn.query_row(sql,[],|r| r.get::<_, i64>(0)).unwrap(),if exists {1} else {0},"{sql}");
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

#[tokio::test]
async fn inbox_reports_are_private_filterable_and_marked_seen_monotonically() {
    const LIST: &str = "/xrpc/tools.ozone.inbox.listReports";
    const DETAIL: &str = "/xrpc/tools.ozone.inbox.getReport";
    const COUNTS: &str = "/xrpc/tools.ozone.inbox.getUnreadCount";
    const SEEN: &str = "/xrpc/tools.ozone.inbox.updateSeen";
    const NOTIFICATIONS: &str = "/xrpc/tools.ozone.inbox.listNotifications";
    let c = Campus::new(Some(SECRET), 0);
    let first = c.write(REPORT, &c.alice, account_report()).await;
    let second = c.write(REPORT, &c.alice, account_report()).await;
    let first_id = first["id"].as_i64().unwrap();
    let detail = format!("{DETAIL}?id={first_id}");
    c.call(LIST, "", None, 401).await;
    c.call(&format!("{LIST}?did={ALICE}"), &c.bob, None, 404)
        .await;
    c.call(&detail, &c.bob, None, 404).await;
    assert_eq!(c.get(LIST, &c.bob).await["reports"], json!([]));
    let private = c
        .app
        .clone()
        .oneshot(
            Request::get(&detail)
                .header(header::AUTHORIZATION, format!("Bearer {}", c.alice))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        private.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    assert_eq!(
        c.get(&detail, &c.alice).await["report"]["status"],
        "pending"
    );
    let page = c
        .get(
            &format!("{LIST}?limit=1&filter=pending&sortField=createdAt&sortDirection=asc"),
            &c.alice,
        )
        .await;
    assert_eq!(page["reports"][0]["id"], first["id"]);
    let cursor = encode(page["cursor"].as_str().unwrap());
    let next = c.get(&format!("{LIST}?limit=1&filter=pending&sortField=createdAt&sortDirection=asc&cursor={cursor}"), &c.alice).await;
    assert_eq!(next["reports"][0]["id"], second["id"]);
    assert!(next.get("cursor").is_none());
    c.write(
        ACTIONS,
        SECRET,
        json!({"action":"dismissReport","reportId":first_id,"note":"private moderator note"}),
    )
    .await;
    let closed = c.get(&detail, &c.alice).await;
    assert_eq!(closed["report"]["status"], "resolved");
    assert_eq!(closed["report"]["isRead"], false);
    assert_eq!(closed["resolution"]["outcome"], "noAction");
    assert!(!closed.to_string().contains("private moderator note"));
    assert_eq!(
        c.get(COUNTS, &c.alice).await["unreadCounts"],
        json!({"total":1,"reports":1,"subjects":0,"accountStatus":0})
    );
    c.write(SEEN, &c.alice, json!({"sections":["reports"]}))
        .await;
    c.write(SEEN, &c.alice, json!({"sections":["reports"],"seenAt":DAY}))
        .await;
    assert_eq!(c.get(&detail, &c.alice).await["report"]["isRead"], true);
    assert_eq!(c.get(COUNTS, &c.alice).await["unreadCounts"]["total"], 0);
    let event = c
        .get(&format!("{NOTIFICATIONS}?reasons=reportResolved"), &c.alice)
        .await;
    assert_eq!(event["notifications"][0]["target"]["reportId"], first_id);
    assert_eq!(event["notifications"][0]["isRead"], true);
}

#[tokio::test]
async fn inbox_appeal_is_owner_only_and_approval_restores_the_original_post() {
    const APPEAL: &str = "/xrpc/tools.ozone.inbox.appealActionedSubject";
    const INBOX: &str = "/xrpc/tools.ozone.inbox.listActionedSubjects";
    const ADMIN_APPEALS: &str = "/admin/moderation/appeals";
    const PUT: &str = "/xrpc/com.atproto.repo.putRecord";
    let c = Campus::new(Some(SECRET), 0);
    let record = json!({"$type":"app.bsky.feed.post","text":"restorable post","createdAt":DAY});
    let input =
        json!({"repo":BOB,"collection":"app.bsky.feed.post","rkey":"restore","record":record});
    let created = c.write(CREATE, &c.bob, input.clone()).await;
    let uri = created["uri"].as_str().unwrap();
    let posts = format!("/xrpc/app.bsky.feed.getPosts?uris={}", encode(uri));
    let detail = format!(
        "/xrpc/tools.ozone.inbox.getActionedSubject?subject={}",
        encode(uri)
    );
    let report = c.write(REPORT, &c.alice, json!({
        "subject":{"$type":STRONG_REF,"uri":uri,"cid":created["cid"]},
        "reasonType":"com.atproto.moderation.defs#reasonSpam","reason":"private reporter text",
    })).await;
    c.write(
        ACTIONS,
        SECRET,
        json!({"action":"takedownPost","uri":uri,"reportId":report["id"]}),
    )
    .await;
    assert_eq!(c.get(&posts, "").await["posts"], json!([]));
    c.call(PUT, &c.bob, Some(input.clone()), 400).await;
    c.call(CREATE, &c.bob, Some(input), 400).await;
    assert_eq!(c.get(INBOX, &c.alice).await["subjects"], json!([]));
    c.call(&detail, &c.alice, None, 404).await;
    let notice = c.get(&detail, &c.bob).await;
    assert_eq!(notice["record"]["text"], record["text"]);
    assert_eq!(notice["enforcement"]["state"], "removed");
    assert_eq!(
        notice["reports"]["reasonTypes"],
        json!(["com.atproto.moderation.defs#reasonSpam"])
    );
    assert!(!notice.to_string().contains("private reporter text"));
    assert!(notice["reports"].get("reportId").is_none());
    let action_id = notice["actions"][0]["id"].as_i64().unwrap();
    let appeal = json!({
        "subject":notice["subject"],"reason":"Please review this","action":{
            "$type":"tools.ozone.inbox.appealActionedSubject#actionRef","id":action_id,
        },
    });
    c.call(APPEAL, &c.alice, Some(appeal.clone()), 404).await;
    let invalid_subject =
        json!({"subject":{"$type":STRONG_REF,"uri":uri,"cid":"stale"},"reason":"retry"});
    assert_eq!(
        c.call(APPEAL, &c.bob, Some(invalid_subject), 400).await["error"],
        "InvalidAppealSubject"
    );
    let (first, second) = tokio::join!(
        c.write(APPEAL, &c.bob, appeal.clone()),
        c.write(APPEAL, &c.bob, appeal),
    );
    assert_eq!(first["appeal"]["state"], "pending");
    assert_eq!(second["appeal"]["state"], "pending");
    c.call(ADMIN_APPEALS, &c.bob, None, 401).await;
    let appeals = c.get(ADMIN_APPEALS, SECRET).await;
    assert_eq!(appeals["appeals"].as_array().unwrap().len(), 1);
    assert_eq!(appeals["appeals"][0]["reason"], "Please review this");
    let resolution = json!({"action":"resolveAppeal","actionId":action_id,"approved":true});
    c.write(ACTIONS, SECRET, resolution.clone()).await;
    c.write(ACTIONS, SECRET, resolution).await;
    c.call(
        ACTIONS,
        SECRET,
        Some(json!({"action":"resolveAppeal","actionId":action_id,"approved":false})),
        400,
    )
    .await;
    let restored = c.get(&posts, "").await;
    assert_eq!(restored["posts"][0]["cid"], created["cid"]);
    assert_eq!(restored["posts"][0]["record"]["text"], record["text"]);
    let after = c.get(&detail, &c.bob).await;
    assert_eq!(after["enforcement"]["state"], "none");
    assert_eq!(after["appeal"]["outcome"], "approved");
    assert_eq!(after["actions"][0]["type"], "contentRestored");
    assert_eq!(after["actions"][1]["type"], "contentRemoved");
    assert!(after["actions"][1]["reversedAt"].is_string());
    assert_eq!(
        c.get(&format!("{ADMIN_APPEALS}?status=pending"), SECRET)
            .await["appeals"],
        json!([])
    );
    let report_detail = c
        .get(
            &format!("/xrpc/tools.ozone.inbox.getReport?id={}", report["id"]),
            &c.alice,
        )
        .await;
    assert_eq!(
        report_detail["resolution"]["actionTaken"],
        "contentRestored"
    );
    assert!(!report_detail.to_string().contains("Please review this"));
    assert_eq!(
        c.get(AUDIT, SECRET).await["audit"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[tokio::test]
async fn inbox_account_standing_and_notification_preferences_are_account_scoped() {
    const STATUS: &str = "/xrpc/tools.ozone.inbox.getAccountStatus";
    const GET: &str = "/xrpc/tools.ozone.inbox.getNotificationPreferences";
    const PUT: &str = "/xrpc/tools.ozone.inbox.putNotificationPreferences";
    const EVENTS: &str = "/xrpc/tools.ozone.inbox.listNotifications";
    let c = Campus::new(Some(SECRET), 0);
    assert_eq!(c.get(STATUS, &c.alice).await["standing"], "good");
    assert_eq!(
        c.get(GET, &c.alice).await["preferences"],
        json!({"labels":true,"account":true,"reports":true})
    );
    c.write(PUT, &c.alice, json!({"account":false})).await;
    c.write(PUT, &c.alice, json!({"labels":false})).await;
    assert_eq!(
        c.get(GET, &c.alice).await["preferences"],
        json!({"labels":false,"account":false,"reports":true})
    );
    let action = json!({"action":"setAccountStanding","did":ALICE,"standing":"atRisk","note":"admin-only reason"});
    c.write(ACTIONS, SECRET, action.clone()).await;
    c.write(ACTIONS, SECRET, action).await;
    let changed = c.get(STATUS, &c.alice).await;
    assert_eq!(changed["standing"], "atRisk");
    assert!(!changed.to_string().contains("admin-only reason"));
    assert_eq!(c.get(STATUS, &c.bob).await["standing"], "good");
    assert_eq!(c.get(GET, &c.bob).await["preferences"]["account"], true);
    let events = c
        .get(
            &format!("{EVENTS}?section=accountStatus&unreadOnly=true"),
            &c.alice,
        )
        .await;
    assert_eq!(events["notifications"].as_array().unwrap().len(), 1);
    assert_eq!(
        events["notifications"][0]["target"]["previousStanding"],
        "good"
    );
    assert_eq!(events["notifications"][0]["target"]["standing"], "atRisk");
    assert_eq!(c.get(EVENTS, &c.bob).await["notifications"], json!([]));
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
            cfg.key_secret = "b".repeat(32);
            for secret in ["short", DEFAULT_JWT_SECRET] {
                cfg.jwt_secret = secret.into();
                assert_eq!(
                    cfg.validate_security().is_ok(),
                    local && !production,
                    "jwt_secret {url}"
                );
            }
            cfg.jwt_secret = "a".repeat(32);
            assert!(cfg.validate_security().is_ok());

            for key_secret in ["short", DEFAULT_JWT_SECRET, &cfg.jwt_secret.clone()] {
                cfg.key_secret = key_secret.into();
                assert_eq!(
                    cfg.validate_security().is_ok(),
                    local && !production,
                    "key_secret {url}"
                );
            }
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
    assert_eq!(cors_origin(&cfg, other).await.as_deref(), Some(other));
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
        "/xrpc/app.openncut.invite.create",
    ] {
        let err = c.call(path, &c.alice, Some(json!({})), 429).await;
        assert_eq!(err["error"], "RateLimitExceeded");
        assert!(err["message"].is_string());
    }
    // Auth session & invite/signup probe endpoints use dedicated limiters so
    // exhausting general writes does not cross-block logins/signups.
    for (path, expected) in [
        (
            "/xrpc/com.atproto.server.createSession",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "/xrpc/com.atproto.server.createAccount",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let req = Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json!({}).to_string()))
            .unwrap();
        assert_eq!(c.app.clone().oneshot(req).await.unwrap().status(), expected);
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

#[tokio::test]
async fn list_membership_drives_aggregate_mutes_and_blocks() {
    let campus = Campus::new(None, 100);
    let list = campus.write(CREATE, &campus.alice, json!({
        "repo": ALICE, "collection": "app.bsky.graph.list", "rkey": "campus-mod",
        "record": {"name": "Campus moderation", "purpose": "app.bsky.graph.defs#modlist", "createdAt": DAY},
    })).await;
    let list = list["uri"].as_str().unwrap();
    let writes = [CAROL, DAN, DAN].map(|actor| {
        json!({
            "$type": "com.atproto.repo.applyWrites#create", "collection": "app.bsky.graph.listitem",
            "value": {"list": list, "subject": actor, "createdAt": DAY},
        })
    });
    let members = campus
        .write(
            APPLY,
            &campus.alice,
            json!({
                "repo": ALICE, "writes": writes,
            }),
        )
        .await;
    let member = &members["results"][0]["uri"];
    let listed = campus
        .get(
            &format!("/xrpc/app.bsky.graph.getListsWithMembership?actor={CAROL}&purposes=modlist"),
            &campus.alice,
        )
        .await;
    assert_eq!(listed["listsWithMembership"][0]["listItem"]["uri"], *member);
    let path = format!("/xrpc/app.bsky.graph.getList?list={}&limit=1", encode(list));
    let page = campus.get(&path, "").await;
    assert_eq!(page["list"]["listItemCount"], 2);
    assert_eq!(page["items"][0]["subject"]["did"], DAN);
    let next = page["cursor"].as_str().unwrap();
    let second = campus
        .get(&format!("{path}&cursor={}", encode(next)), "")
        .await;
    assert_eq!(second["items"][0]["subject"]["did"], CAROL);
    assert!(second.get("cursor").is_none());
    let records = campus
        .get(
            &format!(
                "/xrpc/com.atproto.repo.listRecords?repo={ALICE}&collection=app.bsky.graph.listitem"
            ),
            "",
        )
        .await;
    assert_eq!(records["records"].as_array().unwrap().len(), 3);

    let post = campus.post(CAROL, "in-modlist", None);
    campus
        .write(
            CREATE,
            &campus.bob,
            json!({
                "repo": BOB, "collection": "app.bsky.graph.follow", "rkey": "follow-carol",
                "record": {"subject": CAROL, "createdAt": DAY},
            }),
        )
        .await;
    let profile_path = format!("/xrpc/app.bsky.actor.getProfile?actor={CAROL}");
    campus
        .write(
            "/xrpc/app.bsky.graph.muteActorList",
            &campus.bob,
            json!({"list": list}),
        )
        .await;
    let profile = campus.get(&profile_path, &campus.bob).await;
    assert_eq!(profile["viewer"]["muted"], true);
    assert_eq!(profile["viewer"]["mutedByList"]["uri"], list);
    campus.assert_visible(&campus.bob, CAROL, false).await;
    campus
        .write(
            "/xrpc/app.bsky.graph.unmuteActorList",
            &campus.bob,
            json!({"list": list}),
        )
        .await;
    campus.assert_visible(&campus.bob, CAROL, true).await;

    let block = campus
        .write(
            CREATE,
            &campus.bob,
            json!({
                "repo": BOB, "collection": "app.bsky.graph.listblock", "rkey": "block-list",
                "record": {"subject": list, "createdAt": DAY},
            }),
        )
        .await;
    let profile = campus.get(&profile_path, &campus.bob).await;
    assert_eq!(profile["viewer"]["blockingByList"]["uri"], list);
    let list_blocks = campus
        .get("/xrpc/app.bsky.graph.getListBlocks", &campus.bob)
        .await;
    assert_eq!(list_blocks["lists"][0]["viewer"]["blocked"], block["uri"]);
    let relationships = campus
        .get(
            &format!("/xrpc/app.bsky.graph.getRelationships?actor={CAROL}&others={BOB}"),
            "",
        )
        .await;
    assert_eq!(relationships["relationships"][0]["blockedByList"], list);
    let thread = campus
        .get(
            &format!("/xrpc/app.bsky.feed.getPostThread?uri={}", encode(&post)),
            &campus.bob,
        )
        .await;
    assert_eq!(thread["thread"]["$type"], "app.bsky.feed.defs#blockedPost");
    assert_eq!(
        thread["thread"]["author"]["viewer"]["blockingByList"]["uri"],
        list
    );
    campus
        .write(
            DELETE,
            &campus.bob,
            json!({
                "repo": BOB, "collection": "app.bsky.graph.listblock", "rkey": "block-list",
            }),
        )
        .await;
    campus.assert_visible(&campus.bob, CAROL, true).await;
}

#[tokio::test]
async fn reference_list_opt_outs_and_join_counts_flow_through_starter_packs() {
    let campus = Campus::new(None, 100);
    let list = campus.write(CREATE, &campus.alice, json!({
        "repo": ALICE, "collection": "app.bsky.graph.list", "rkey": "reference-list",
        "record": {"name": "Study groups", "purpose": "app.bsky.graph.defs#referencelist", "createdAt": DAY},
    })).await;
    let list = list["uri"].as_str().unwrap();
    campus
        .write(
            CREATE,
            &campus.alice,
            json!({
                "repo": ALICE, "collection": "app.bsky.graph.listitem", "rkey": "bob",
                "record": {"list": list, "subject": BOB, "createdAt": DAY},
            }),
        )
        .await;
    let pack = campus.write(CREATE, &campus.alice, json!({
        "repo": ALICE, "collection": "app.bsky.graph.starterpack", "rkey": "study",
        "record": {"name": "Study groups", "description": "Campus library starter pack", "list": list, "createdAt": DAY},
    })).await;
    let uri = pack["uri"].as_str().unwrap();
    let pack_path = format!(
        "/xrpc/app.bsky.graph.getStarterPack?starterPack={}",
        encode(uri)
    );
    let pack_before = campus.get(&pack_path, "").await;
    assert_eq!(
        pack_before["starterPack"]["listItemsSample"][0]["subject"]["did"],
        BOB
    );
    let search = campus
        .get("/xrpc/app.bsky.graph.searchStarterPacksV2?q=library", "")
        .await;
    assert_eq!(search["starterPacks"][0]["uri"], uri);

    let opt_out = campus
        .write(
            CREATE,
            &campus.bob,
            json!({
                "repo": BOB, "collection": "app.bsky.graph.referencelistoptout", "rkey": "opt-out",
                "record": {"subject": list, "createdAt": DAY},
            }),
        )
        .await;
    let list_path = format!("/xrpc/app.bsky.graph.getList?list={}", encode(list));
    let owner_view = campus.get(&list_path, &campus.alice).await;
    assert_eq!(owner_view["items"][0]["subjectOptedOut"], true);
    let member_view = campus.get(&list_path, &campus.bob).await;
    assert_eq!(
        member_view["list"]["viewer"]["referenceListOptOut"],
        opt_out["uri"]
    );
    assert_eq!(member_view["items"], json!([]));
    let pack_after = campus.get(&pack_path, "").await;
    assert_eq!(pack_after["starterPack"]["list"]["listItemCount"], 0);
    assert_eq!(pack_after["starterPack"]["listItemsSample"], json!([]));

    for _ in 0..2 {
        campus.write("/xrpc/com.atproto.repo.putRecord", &campus.bob, json!({
            "repo": BOB, "collection": "app.bsky.actor.profile", "rkey": "self",
            "record": {"displayName": "Bob", "joinedViaStarterPack": {"uri": uri, "cid": pack["cid"]}},
        })).await;
    }
    let pack_after_join = campus.get(&pack_path, "").await;
    assert_eq!(pack_after_join["starterPack"]["joinedAllTimeCount"], 1);
    assert_eq!(pack_after_join["starterPack"]["joinedWeekCount"], 1);
    let suggested = campus
        .get(
            "/xrpc/app.bsky.unspecced.getOnboardingSuggestedStarterPacks?limit=1",
            "",
        )
        .await;
    assert_eq!(suggested["starterPacks"][0]["uri"], uri);
    let notification_count: i64 = campus.db.with_conn(|conn| conn.query_row(
        "SELECT count(*) FROM notifications WHERE recipient_did = ?1 AND reason = 'starterpack-joined'",
        [ALICE], |row| row.get(0),
    )).unwrap();
    assert_eq!(notification_count, 1);
}

#[tokio::test]
async fn thread_mute_is_private_and_hides_reply_notifications() {
    let campus = Campus::new(None, 100);
    let root = campus.post(ALICE, "muted-root", None);
    let reply = campus.post(BOB, "muted-reply", Some(&root));
    campus.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET reply_root_uri = ?1 WHERE uri = ?2",
            params![root, reply],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO notifications(recipient_did, author_did, reason, reason_subject,
                                       record_uri, record_cid, record_json, created_at)
             VALUES (?1, ?2, 'reply', ?3, ?4, 'cid', '{}', ?5)",
            params![ALICE, BOB, root, reply, DAY],
        )
        .unwrap();
    });
    let list_path = "/xrpc/app.bsky.notification.listNotifications";
    let read_path = format!("/xrpc/app.bsky.feed.getPostThread?uri={}", encode(&reply));
    assert_eq!(
        campus.get(list_path, &campus.alice).await["notifications"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    campus
        .write(
            "/xrpc/app.bsky.graph.muteThread",
            &campus.alice,
            json!({"root": root}),
        )
        .await;
    let alice = campus.get(&read_path, &campus.alice).await;
    assert_eq!(alice["thread"]["post"]["viewer"]["threadMuted"], true);
    let bob = campus.get(&read_path, &campus.bob).await;
    assert_eq!(bob["thread"]["post"]["viewer"]["threadMuted"], false);
    assert_eq!(
        campus.get(list_path, &campus.alice).await["notifications"],
        json!([])
    );
    campus
        .write(
            "/xrpc/app.bsky.graph.unmuteThread",
            &campus.alice,
            json!({"root": root}),
        )
        .await;
    let alice = campus.get(&read_path, &campus.alice).await;
    assert_eq!(alice["thread"]["post"]["viewer"]["threadMuted"], false);
    assert_eq!(
        campus.get(list_path, &campus.alice).await["notifications"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn notification_views_preferences_and_activity_share_the_same_records() {
    let campus = Campus::new(None, 0);
    const NOTIFICATION: &str = "/xrpc/app.bsky.notification";
    let root = campus.post(ALICE, "notif-root", None);
    campus
        .write(
            &format!("{NOTIFICATION}.putActivitySubscription"),
            &campus.alice,
            json!({
                "subject": BOB,
                "activitySubscription": {"post": true, "reply": false},
            }),
        )
        .await;
    let profile = campus
        .get(
            &format!("/xrpc/app.bsky.actor.getProfile?actor={BOB}"),
            &campus.alice,
        )
        .await;
    assert_eq!(profile["viewer"]["activitySubscription"]["post"], true);
    let quote = campus.write(CREATE, &campus.bob, json!({
        "repo": BOB, "collection": "app.bsky.feed.post", "rkey": "quoted",
        "record": {
            "$type": "app.bsky.feed.post", "text": "@alice.test", "createdAt": DAY,
            "facets": [{"index": {"byteStart": 0, "byteEnd": 11}, "features": [
                {"$type": "app.bsky.richtext.facet#mention", "did": ALICE}
            ]}],
            "embed": {"$type": "app.bsky.embed.record", "record": {"uri": root, "cid": "cid"}},
        },
    })).await;

    let all = campus
        .get(
            &format!("{NOTIFICATION}.getGroupedNotifications"),
            &campus.alice,
        )
        .await;
    assert_eq!(all["groups"].as_array().unwrap().len(), 3);
    assert!(all["relatedViews"].as_array().unwrap().iter().any(|view| {
        view["$type"] == "app.bsky.feed.defs#postView" && view["uri"] == quote["uri"]
    }));
    assert_eq!(
        campus
            .get(&format!("{NOTIFICATION}.getUnreadCount"), &campus.alice)
            .await["count"],
        3
    );

    let first = campus
        .get(
            &format!("{NOTIFICATION}.getGroupedNotifications?feed=conversations&limit=1"),
            &campus.alice,
        )
        .await;
    let cursor = encode(first["cursor"].as_str().unwrap());
    let second = campus
        .get(
            &format!(
                "{NOTIFICATION}.getGroupedNotifications?feed=conversations&limit=1&cursor={cursor}"
            ),
            &campus.alice,
        )
        .await;
    assert_ne!(first["groups"][0]["id"], second["groups"][0]["id"]);
    assert!(second.get("cursor").is_none());

    let endpoint = format!("{NOTIFICATION}.putPreferencesV2");
    campus
        .write(
            &endpoint,
            &campus.alice,
            json!({"quote": {"list": false, "push": false, "include": "all"}}),
        )
        .await;
    assert_eq!(
        campus
            .get(&format!("{NOTIFICATION}.getUnreadCount"), &campus.alice)
            .await["count"],
        2
    );
    let filtered = campus
        .get(
            &format!("{NOTIFICATION}.listNotifications?reasons=quote&reasons=mention"),
            &campus.alice,
        )
        .await;
    assert_eq!(filtered["notifications"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["notifications"][0]["reason"], "mention");

    campus
        .call(
            &format!("{NOTIFICATION}.updateSeen"),
            &campus.alice,
            Some(json!({"seenAt": DAY})),
            204,
        )
        .await;
    let listed = campus
        .get(&format!("{NOTIFICATION}.listNotifications"), &campus.alice)
        .await;
    assert!(
        listed["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["isRead"] == true)
    );
    assert!(listed.get("seenAt").is_some());
    campus
        .call(
            &format!("{NOTIFICATION}.getGroupedNotifications"),
            "",
            None,
            401,
        )
        .await;
}

#[tokio::test]
async fn post_gates_control_new_interactions_and_hidden_thread_replies() {
    let campus = Campus::new(None, 0);
    let root = campus.post(ALICE, "gated", None);
    let reply = campus.post(BOB, "hidden-reply", Some(&root));
    let put = "/xrpc/com.atproto.repo.putRecord";
    let gate = campus
        .write(
            put,
            &campus.alice,
            json!({
                "repo": ALICE, "collection": "app.bsky.feed.threadgate", "rkey": "gated",
                "record": {"post": root, "createdAt": DAY, "allow": [], "hiddenReplies": [reply]},
            }),
        )
        .await;
    let thread = campus
        .get(
            &format!(
                "/xrpc/app.bsky.unspecced.getPostThreadV2?anchor={}",
                encode(&root)
            ),
            &campus.bob,
        )
        .await;
    assert_eq!(thread["threadgate"]["cid"], gate["cid"]);
    assert_eq!(thread["hasOtherReplies"], true);
    assert_eq!(thread["thread"].as_array().unwrap().len(), 1);
    assert_eq!(
        thread["thread"][0]["value"]["post"]["viewer"]["replyDisabled"],
        true
    );
    let other = campus
        .get(
            &format!(
                "/xrpc/app.bsky.unspecced.getPostThreadOtherV2?anchor={}",
                encode(&root)
            ),
            &campus.bob,
        )
        .await;
    assert_eq!(other["thread"][0]["uri"], reply);
    let rejected = campus
        .call(
            CREATE,
            &campus.bob,
            Some(json!({
                "repo": BOB, "collection": "app.bsky.feed.post",
                "record": {"text": "blocked reply", "reply": {"root": {"uri": root, "cid": "cid"},
                    "parent": {"uri": root, "cid": "cid"}}},
            })),
            400,
        )
        .await;
    assert_eq!(rejected["error"], "ReplyNotAllowed");

    let quoted = campus.write(CREATE, &campus.bob, json!({
        "repo": BOB, "collection": "app.bsky.feed.post",
        "record": {"text": "quote", "embed": {"$type": "app.bsky.embed.record", "record": {"uri": root, "cid": "cid"}}},
    })).await;
    campus
        .write(
            put,
            &campus.alice,
            json!({
                "repo": ALICE, "collection": "app.bsky.feed.postgate", "rkey": "gated",
                "record": {"post": root, "createdAt": DAY,
                    "embeddingRules": [{"$type": "app.bsky.feed.postgate#disableRule"}],
                    "detachedEmbeddingUris": [quoted["uri"]]},
            }),
        )
        .await;
    let quotes = campus
        .get(
            &format!("/xrpc/app.bsky.feed.getQuotes?uri={}", encode(&root)),
            &campus.alice,
        )
        .await;
    assert_eq!(quotes["posts"][0]["uri"], quoted["uri"]);
    assert_eq!(quotes["posts"][0]["embed"]["record"]["detached"], true);
    let rejected = campus.call(CREATE, &campus.bob, Some(json!({
        "repo": BOB, "collection": "app.bsky.feed.post",
        "record": {"text": "new quote", "embed": {"$type": "app.bsky.embed.record", "record": {"uri": root, "cid": "cid"}}},
    })), 400).await;
    assert_eq!(rejected["error"], "EmbeddingDisabled");

    let missing = campus.call(&format!("/xrpc/com.atproto.repo.getRecord?repo={ALICE}&collection=app.bsky.feed.postgate&rkey=missing"),
        &campus.alice, None, 404).await;
    assert_eq!(missing["error"], "RecordNotFound");
}

#[tokio::test]
async fn curation_list_feed_tracks_members_and_record_edits() {
    let campus = Campus::new(None, 100);
    campus.post(ALICE, "owner-post", None);
    let bob_post = campus.post(BOB, "selected-post", None);
    campus.post(CAROL, "other-post", None);
    let record = |name: &str| {
        json!({
            "repo": ALICE, "collection": "app.bsky.graph.list", "rkey": "study",
            "record": {"name": name, "purpose": "app.bsky.graph.defs#curatelist", "createdAt": DAY},
        })
    };
    let list = campus
        .write(CREATE, &campus.alice, record("Study group"))
        .await;
    let uri = list["uri"].as_str().unwrap();
    let member = campus
        .write(
            CREATE,
            &campus.alice,
            json!({
                "repo": ALICE, "collection": "app.bsky.graph.listitem", "rkey": "bob",
                "record": {"list": uri, "subject": BOB, "createdAt": DAY},
            }),
        )
        .await;
    let feed_path = format!("/xrpc/app.bsky.feed.getListFeed?list={}", encode(uri));
    let feed = campus.get(&feed_path, "").await;
    assert_eq!(feed["feed"].as_array().unwrap().len(), 1);
    assert_eq!(feed["feed"][0]["post"]["uri"], bob_post);
    let edit = campus
        .write(
            "/xrpc/com.atproto.repo.putRecord",
            &campus.alice,
            record("Study group news"),
        )
        .await;
    let view = campus
        .get(
            &format!("/xrpc/app.bsky.graph.getList?list={}", encode(uri)),
            "",
        )
        .await;
    assert_ne!(edit["cid"], list["cid"]);
    assert_eq!(view["list"]["cid"], edit["cid"]);
    assert_eq!(view["list"]["name"], "Study group news");
    assert_eq!(view["items"][0]["uri"], member["uri"]);

    campus
        .write(
            "/xrpc/app.bsky.graph.muteThread",
            &campus.alice,
            json!({"root": bob_post}),
        )
        .await;
    let quote = campus
        .write(
            CREATE,
            &campus.alice,
            json!({
                "repo": ALICE, "collection": "app.bsky.feed.post", "rkey": "quote-selected",
                "record": {"text": "Selected quote", "createdAt": DAY, "embed": {
                    "$type": "app.bsky.embed.record", "record": {"uri": bob_post, "cid": "cid"},
                }},
            }),
        )
        .await;
    campus.db.with_conn_mut(|conn| {
        let tx = conn.transaction().unwrap();
        open_campus_server::db::rehome_user_data_tx(&tx, BOB, CAROL, DAY).unwrap();
        tx.commit().unwrap();
    });
    let feed = campus.get(&feed_path, "").await;
    assert_eq!(feed["feed"].as_array().unwrap().len(), 2);
    assert!(
        feed["feed"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["post"]["author"]["did"] == CAROL)
    );
    let thread = campus
        .get(
            &format!(
                "/xrpc/app.bsky.feed.getPostThread?uri={}",
                encode(&bob_post)
            ),
            &campus.alice,
        )
        .await;
    assert_eq!(thread["thread"]["post"]["viewer"]["threadMuted"], true);
    assert_eq!(thread["thread"]["post"]["quoteCount"], 1);
    let quotes = campus
        .get(
            &format!("/xrpc/app.bsky.feed.getQuotes?uri={}", encode(&bob_post)),
            "",
        )
        .await;
    assert_eq!(quotes["posts"][0]["uri"], quote["uri"]);

    campus
        .write(
            DELETE,
            &campus.alice,
            json!({
                "repo": ALICE, "collection": "app.bsky.graph.listitem", "rkey": "bob",
            }),
        )
        .await;
    assert_eq!(campus.get(&feed_path, "").await["feed"], json!([]));
}

#[tokio::test]
async fn feed_likes_use_the_repo_record_and_viewer_state() {
    let campus = Campus::new(None, 0);
    let feed = Config::from_env().feed_uri("all");
    let get = format!(
        "/xrpc/app.bsky.feed.getFeedGenerator?feed={}",
        encode(&feed)
    );
    let original = campus.get(&get, &campus.alice).await;
    let like = campus
        .write(
            CREATE,
            &campus.alice,
            json!({
                "repo": ALICE, "collection": "app.bsky.feed.like", "rkey": "liked-feed",
                "record": {
                    "$type": "app.bsky.feed.like", "createdAt": DAY,
                    "subject": {"uri": feed, "cid": original["view"]["cid"]},
                },
            }),
        )
        .await;
    let alice_view = campus.get(&get, &campus.alice).await;
    let bob_view = campus.get(&get, &campus.bob).await;
    assert_eq!(alice_view["view"]["likeCount"], 1);
    assert_eq!(alice_view["view"]["viewer"]["like"], like["uri"]);
    assert_eq!(bob_view["view"]["likeCount"], 1);
    assert!(bob_view["view"].get("viewer").is_none());
    let path = format!(
        "/xrpc/com.atproto.repo.getRecord?repo={ALICE}&collection=app.bsky.feed.like&rkey=liked-feed"
    );
    let record = campus.get(&path, &campus.alice).await;
    assert_eq!(record["cid"], like["cid"]);
    assert_eq!(record["value"]["subject"]["uri"], feed);
    campus
        .write(
            DELETE,
            &campus.alice,
            json!({
                "repo": ALICE, "collection": "app.bsky.feed.like", "rkey": "liked-feed",
            }),
        )
        .await;
    let deleted = campus.get(&get, &campus.bob).await;
    assert_eq!(deleted["view"]["likeCount"], 0);
}

#[tokio::test]
async fn following_feed_paginates_reposts_and_respects_repost_only_mutes() {
    let campus = Campus::new(None, 0);
    let authored = campus.post(BOB, "authored", None);
    let shared = campus.post(CAROL, "shared", None);
    campus
        .write(
            CREATE,
            &campus.bob,
            json!({
                "repo": BOB, "collection": "app.bsky.feed.repost", "rkey": "shared",
                "record": {"subject": {"uri": shared, "cid": "cid"}},
            }),
        )
        .await;
    let first = campus
        .get("/xrpc/app.bsky.feed.getTimeline?limit=1", &campus.alice)
        .await;
    assert_eq!(first["feed"][0]["post"]["uri"], shared);
    assert_eq!(first["feed"][0]["reason"]["by"]["did"], BOB);
    let cursor = encode(first["cursor"].as_str().unwrap());
    let second = campus
        .get(
            &format!("/xrpc/app.bsky.feed.getTimeline?limit=1&cursor={cursor}"),
            &campus.alice,
        )
        .await;
    assert_eq!(second["feed"][0]["post"]["uri"], authored);
    campus
        .write(
            MUTE,
            &campus.alice,
            json!({"actor": BOB, "onlyReposts": true}),
        )
        .await;
    let timeline = campus
        .get("/xrpc/app.bsky.feed.getTimeline", &campus.alice)
        .await;
    assert_eq!(timeline["feed"].as_array().unwrap().len(), 1);
    assert_eq!(timeline["feed"][0]["post"]["uri"], authored);
}
