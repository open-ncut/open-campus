use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use chrono::{DateTime, Duration, FixedOffset, Utc};
use open_campus_server::{
    auth::issue_tokens, cid::cid_from_bytes, config::Config, db::Db, state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::{Value, json};
use tower::ServiceExt;
use urlencoding::encode;

const VIEWER: &str = "did:plc:viewer";
const FRIEND: &str = "did:plc:friend";
const MUTED: &str = "did:plc:muted";
const BLOCKER: &str = "did:plc:blocker";
const FEED: &str = "/xrpc/app.bsky.feed.getFeed?feed=hot-24h";
const TRENDS: &str = "/xrpc/app.bsky.unspecced.getTrends";
const TOPICS: &str = "/xrpc/app.bsky.unspecced.getTrendingTopics";

struct Campus {
    db: Db,
    app: Router,
    token: String,
}

impl Campus {
    fn new() -> Self {
        let mut cfg = Config::from_env();
        cfg.public_url = "https://campus.test".to_owned();
        cfg.sync_stale_minutes = 15;
        let db = Db::open_in_memory().unwrap();
        let token = issue_tokens(VIEWER, &cfg.jwt_secret).unwrap().0;
        let app = build_router(AppState::new(cfg, db.clone()));
        db.with_conn(|conn| {
            for did in [VIEWER, FRIEND, MUTED, BLOCKER] {
                conn.execute(
                    "INSERT INTO users(did, handle, created_at) VALUES (?1, ?2, ?3)",
                    params![
                        did,
                        format!("{}.test", did.rsplit(':').next().unwrap()),
                        Utc::now().to_rfc3339()
                    ],
                )
                .unwrap();
            }
            conn.execute(
                "INSERT INTO mutes(user_did, subject_did, created_at) VALUES (?1, ?2, 'now')",
                [VIEWER, MUTED],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO blocks VALUES ('block', 'rkey', ?1, ?2, 'now')",
                [BLOCKER, VIEWER],
            )
            .unwrap();
        });
        Self { db, app, token }
    }

    fn post(&self, did: &str, rkey: &str, time: &str, text: &str, likes: i64) -> String {
        let uri = format!("at://{did}/app.bsky.feed.post/{rkey}");
        self.db.with_conn(|conn| {
            conn.execute("INSERT INTO posts(uri, author_did, rkey, cid, created_at, text, external_like_count)
                VALUES (?1, ?2, ?3, 'cid', ?4, ?5, ?6)", params![uri, did, rkey, time, text, likes]).unwrap();
        });
        uri
    }

    async fn response(&self, path: &str, headers: &[(&str, &str)]) -> Response {
        let mut req = Request::get(path);
        for &(k, v) in headers {
            req = req.header(k, v);
        }
        self.app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap()
    }

    async fn get(&self, path: &str, signed_in: bool) -> Value {
        let bearer = format!("Bearer {}", self.token);
        let headers = [(header::AUTHORIZATION.as_str(), bearer.as_str())];
        let response = self
            .response(path, if signed_in { &headers } else { &[] })
            .await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        serde_json::from_slice(&to_bytes(response.into_body(), 1_000_000).await.unwrap()).unwrap()
    }
}

fn hours_ago(hours: i64) -> String {
    (Utc::now() - Duration::hours(hours)).to_rfc3339()
}

#[tokio::test]
async fn configured_feed_shares_selection_with_atom_and_anchors_pagination() {
    const RULES: &str = r##"
        [[feeds]]
        key = "lost-and-found"
        display_name = "校园失物招领"
        school = { dlxy = 12, xym = 3 }
        source = "xym"
        tag = " #CAFÉ "
        hours = 48
        sort = "oldest"
    "##;
    let mut c = Campus::new();
    let mut cfg = Config::from_env();
    cfg.set_feed_rules(RULES).unwrap();
    let feed_uri = cfg.feed_uri("lost-and-found");
    let feed_path = format!("/xrpc/app.bsky.feed.getFeed?feed={}", encode(&feed_uri));
    c.app = build_router(AppState::new(cfg.clone(), c.db.clone()));
    c.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO sync_sources(source_key,driver,school_id,school_name,display_name,feed_rkey,updated_at)
             VALUES ('colliding-source','dlxy',12,'school','原来源','lost-and-found','now')",
            [],
        )
        .unwrap();
    });
    let post = |did, key, time: &str, text, (source, school)| {
        let uri = c.post(did, key, time, text, 0);
        c.db.with_conn(|conn| {
            conn.execute(
                "UPDATE posts SET source = ?1, school_id = ?2 WHERE uri = ?3",
                params![source, school, uri],
            )
            .unwrap();
        });
        uri
    };
    let first_time = Utc::now() - Duration::hours(4);
    let second_time = first_time + Duration::nanoseconds(1);
    let first = post(
        FRIEND,
        "zzz",
        &first_time
            .with_timezone(&FixedOffset::east_opt(8 * 3600).unwrap())
            .to_rfc3339(),
        "#Café found",
        ("xym", 3),
    );
    let second = post(
        FRIEND,
        "aaa",
        &second_time
            .with_timezone(&FixedOffset::west_opt(7 * 3600).unwrap())
            .to_rfc3339(),
        "found",
        ("xym", 3),
    );
    let third = post(MUTED, "third", &hours_ago(1), "#café", ("xym", 3));
    let other_source = post(FRIEND, "dlxy", &hours_ago(3), "#café", ("dlxy", 12));
    post(FRIEND, "other-school", &hours_ago(3), "#café", ("xym", 12));
    post(FRIEND, "other-tag", &hours_ago(3), "#caféine", ("xym", 3));
    post(FRIEND, "expired", &hours_ago(49), "#café", ("xym", 3));
    c.db.with_conn(|conn| {
        let facets = json!([{"features":[{"$type":"app.bsky.richtext.facet#tag","tag":"cAfÉ"}]}]);
        conn.execute(
            "UPDATE posts SET facets_json = ?1 WHERE uri = ?2",
            params![facets.to_string(), second],
        )
        .unwrap();
    });

    for path in [
        "/xrpc/app.bsky.unspecced.getSuggestedFeeds",
        "/xrpc/app.bsky.feed.getFeedGenerators",
        "/xrpc/app.bsky.feed.getActorFeeds",
    ] {
        let result = c.get(path, false).await;
        let matching: Vec<_> = result["feeds"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|feed| feed["uri"] == feed_uri)
            .collect();
        assert_eq!(matching.len(), 1, "{path}");
        assert_eq!(matching[0]["displayName"], "校园失物招领");
    }
    let generator = c
        .get(
            &format!(
                "/xrpc/app.bsky.feed.getFeedGenerator?feed={}",
                encode(&feed_uri)
            ),
            false,
        )
        .await;
    assert_eq!(generator["view"]["displayName"], "校园失物招领");
    let handle = generator["view"]["creator"]["handle"].as_str().unwrap();
    let resolved = c
        .get(
            &format!(
                "/xrpc/com.atproto.identity.resolveHandle?handle={}",
                encode(handle)
            ),
            false,
        )
        .await;
    assert_eq!(resolved["did"], generator["view"]["creator"]["did"]);

    let feed_ids = |response: &Value| {
        response["feed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["post"]["uri"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let page = c.get(&format!("{feed_path}&limit=2"), false).await;
    assert_eq!(feed_ids(&page), [first.clone(), second.clone()]);
    let atom = c.response("/feeds/lost-and-found.xml?limit=2", &[]).await;
    assert_eq!(atom.status(), StatusCode::OK);
    let xml =
        String::from_utf8(to_bytes(atom.into_body(), 100_000).await.unwrap().to_vec()).unwrap();
    assert!(xml.contains("Open Campus · 校园失物招领"));
    let atom_ids: Vec<_> = xml
        .split("<entry><id>")
        .skip(1)
        .map(|entry| entry.split_once("</id>").unwrap().0)
        .collect();
    assert_eq!(atom_ids, feed_ids(&page));
    assert_eq!(
        feed_ids(&c.get(&feed_path, true).await),
        [first.clone(), second.clone()]
    );

    let cursor = page["cursor"].as_str().unwrap();
    let anchor = DateTime::parse_from_rfc3339(cursor.split('|').nth(1).unwrap()).unwrap();
    post(
        FRIEND,
        "after-anchor",
        &(anchor + Duration::nanoseconds(1)).to_rfc3339(),
        "#café",
        ("xym", 3),
    );
    let next_path = format!("{feed_path}&limit=2&cursor={}", encode(cursor));
    let last = c.get(&next_path, false).await;
    assert_eq!(feed_ids(&last), [third]);
    assert!(last.get("cursor").is_none());

    cfg.set_feed_rules(&RULES.replace("source = \"xym\"", ""))
        .unwrap();
    c.app = build_router(AppState::new(cfg, c.db.clone()));
    assert_eq!(
        c.response(&next_path, &[]).await.status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        feed_ids(&c.get(&format!("{feed_path}&limit=3"), false).await),
        [first, second, other_source]
    );
}

#[tokio::test]
async fn hot_feed_filters_before_seeking_across_score_and_timestamp_ties() {
    let c = Campus::new();
    let time = hours_ago(1);
    let first = c.post(FRIEND, "weighted", &hours_ago(12), "winner", 0);
    let second = c.post(FRIEND, "z", &time, "tie", 4);
    let third = c.post(FRIEND, "a", &time, "tie", 4);
    c.post(FRIEND, "expired", &hours_ago(25), "", 100);
    c.post(FRIEND, "future", &hours_ago(-1), "", 100);
    c.post(MUTED, "hidden", &time, "", 99);
    c.post(BLOCKER, "hidden", &time, "", 98);
    let reply = c.post(VIEWER, "reply", &time, "", 100);
    c.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET reply_parent_uri = ?1 WHERE uri = ?2",
            [&first, &reply],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO reposts(uri, rkey, user_did, post_uri, created_at) VALUES ('rp', 'r', ?1, ?2, ?3)",
            params![VIEWER, first, time],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO likes(uri, rkey, user_did, post_uri, created_at) VALUES ('like', 'l', ?1, ?2, ?3)",
            params![VIEWER, first, time],
        )
        .unwrap();
    });
    let page = c.get(&format!("{FEED}&limit=2"), true).await;
    assert_eq!(page["feed"].as_array().unwrap().len(), 2);
    assert_eq!(page["feed"][0]["post"]["uri"], first);
    assert_eq!(page["feed"][1]["post"]["uri"], second);
    let cursor = page["cursor"].as_str().unwrap();
    assert_eq!(cursor, format!("4|{time}|{second}"));
    let last = c
        .get(&format!("{FEED}&limit=2&cursor={}", encode(cursor)), true)
        .await;
    assert_eq!(last["feed"].as_array().unwrap().len(), 1);
    assert_eq!(last["feed"][0]["post"]["uri"], third);
    assert!(last.get("cursor").is_none());
    assert_eq!(
        c.response(&format!("{FEED}&cursor=garbage"), &[])
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    let suggested = c
        .get("/xrpc/app.bsky.unspecced.getSuggestedFeeds", false)
        .await;
    assert!(
        suggested["feeds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["displayName"] == "今日校园热门")
    );
}

#[tokio::test]
async fn trends_merge_facets_and_hashtags_and_respect_visibility() {
    let c = Campus::new();
    let early = hours_ago(45);
    let time = hours_ago(2);
    c.post(VIEWER, "early", &early, "#二手 #二手 #Market #market", 0);
    let tagged = c.post(FRIEND, "facet", &time, "#二手！#Café_2-a #Café_2-a", 3);
    c.post(FRIEND, "old", &hours_ago(49), "#过期", 20);
    c.post(MUTED, "muted", &time, "#隐藏", 20);
    c.post(BLOCKER, "blocked", &time, "#隐藏", 20);
    let facets = json!([{"features":[
        {"$type":"app.bsky.richtext.facet#tag","tag":"Market"},
        {"$type":"app.bsky.richtext.facet#tag","tag":"二手"},
        {"$type":"app.bsky.richtext.facet#link","tag":"ignore"}]}]);
    c.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET facets_json = ?1 WHERE uri = ?2",
            params![facets.to_string(), tagged],
        )
        .unwrap()
    });
    let trends = c.get(TRENDS, true).await;
    let trends = trends["trends"].as_array().unwrap();
    assert_eq!(trends.len(), 3);
    for (trend, tag) in trends.iter().zip(["market", "二手", "café_2-a"]) {
        assert_eq!(trend["topic"], tag);
        assert_eq!(trend["link"], format!("/search?q=%23{}", encode(tag)));
        assert_eq!(trend["status"], "hot");
    }
    assert_eq!(trends[0]["displayName"], "#Market");
    assert_eq!(trends[0]["startedAt"], early);
    assert_eq!(trends[1]["postCount"], 2);
    assert_eq!(trends[1]["actors"].as_array().unwrap().len(), 2);
    assert_eq!(trends[1]["actors"][0]["did"], FRIEND);
    assert_eq!(trends[1]["actors"][0]["handle"], "friend.test");
    assert_eq!(trends[2]["postCount"], 1);
    let topics = c
        .get(&format!("{TOPICS}?viewer={VIEWER}&limit=1"), false)
        .await;
    assert_eq!(
        topics,
        json!({"topics":[{"topic":"market","displayName":"#Market","link":"/search?q=%23market"}],"suggested":[]})
    );
    assert_eq!(
        c.get(&format!("{TOPICS}?viewer={MUTED}"), true).await["topics"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    for path in [TRENDS, TOPICS] {
        for limit in [0, 26] {
            assert_eq!(
                c.response(&format!("{path}?limit={limit}"), &[])
                    .await
                    .status(),
                StatusCode::BAD_REQUEST
            );
        }
    }
}

#[tokio::test]
async fn trends_limit_distinct_actors_and_omit_status_for_cold_topics() {
    let c = Campus::new();
    let time = hours_ago(1);
    for did in [VIEWER, FRIEND, MUTED, BLOCKER] {
        c.post(did, "a", &time, "#校园", 0);
    }
    c.post(FRIEND, "b", &time, "#校园 #一次", 0);
    let trends = c.get(TRENDS, false).await;
    assert_eq!(trends["trends"][0]["postCount"], 5);
    let actors = trends["trends"][0]["actors"].as_array().unwrap();
    let dids: std::collections::HashSet<_> = actors
        .iter()
        .map(|actor| actor["did"].as_str().unwrap())
        .collect();
    assert_eq!((actors.len(), dids.len()), (3, 3));
    assert!(trends["trends"][1].get("status").is_none());
}

#[tokio::test]
async fn atom_escapes_xml_localizes_enclosures_and_revalidates_the_representation() {
    let c = Campus::new();
    let uri = c.post(
        FRIEND,
        "xml",
        &hours_ago(1),
        "<>&\"'\u{1}\n// TODO: https://ncut.edu.cn/notice?a=1&b=2",
        3,
    );
    let cid = cid_from_bytes(b"local image");
    let images = json!([{"cid":cid, "url":"https://external.test/image.png"},
        {"cid":"https://external.test/bad"}, {"url":"https://external.test/other.jpg"}]);
    c.db.with_conn(|conn| {
        conn.execute("UPDATE posts SET images_json = ?1 WHERE uri = ?2", params![images.to_string(), uri]).unwrap();
        conn.execute("INSERT INTO sync_sources(source_key,driver,school_id,school_name,display_name,feed_rkey,updated_at)
            VALUES ('source','xym',99,'school','school','custom','now')", []).unwrap();
        conn.execute("UPDATE posts SET source_key = 'source' WHERE uri = ?1", [&uri]).unwrap();
    });
    for name in ["all", "hot-24h", "custom"] {
        let path = format!("/feeds/{name}.xml");
        let response = c.response(&path, &[]).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/atom+xml; charset=utf-8"
        );
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=60"
        );
        let etag = response.headers()[header::ETAG]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(etag.starts_with('"') && etag.ends_with('"'));
        let xml = String::from_utf8(
            to_bytes(response.into_body(), 100_000)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        for expected in [
            "<feed xmlns=\"http://www.w3.org/2005/Atom\">",
            "<title>&lt;&gt;&amp;&quot;&apos;</title>",
            "<author><name>friend.test</name></author>",
            "<summary type=\"text\">&lt;&gt;&amp;&quot;&apos;\n// TODO: https://ncut.edu.cn/notice?a=1&amp;b=2</summary>",
            &format!("<entry><id>{uri}</id>"),
            &format!("<link rel=\"enclosure\" href=\"https://campus.test/blobs/{cid}\"/>"),
        ] {
            assert!(xml.contains(expected), "{xml} missing {expected}");
        }
        assert_eq!(xml.matches("rel=\"enclosure\"").count(), 1);
        assert!(!xml.contains("external.test"));
        assert!(xml.ends_with("</entry>\n</feed>\n"));
        let cached = c.response(&path, &[("if-none-match", &etag)]).await;
        assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(cached.headers()[header::ETAG], etag);
        assert!(to_bytes(cached.into_body(), 1).await.unwrap().is_empty());
    }
    for path in ["/feeds/unknown.xml", "/feeds/all"] {
        assert_eq!(c.response(path, &[]).await.status(), StatusCode::NOT_FOUND);
    }
    c.db.with_conn(|conn| {
        conn.execute("UPDATE sync_sources SET enabled=0", [])
            .unwrap()
    });
    assert_eq!(
        c.response("/feeds/custom.xml", &[]).await.status(),
        StatusCode::NOT_FOUND
    );
    for limit in [0, 51] {
        assert_eq!(
            c.response(&format!("/feeds/all.xml?limit={limit}"), &[])
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
    }
}

#[tokio::test]
async fn atom_external_only_images_emit_no_enclosures() {
    let c = Campus::new();
    let uri = c.post(FRIEND, "external", &hours_ago(1), "photo", 0);
    let images = json!([{"url": "https://external.test/legacy.jpg"},
                        {"cid": "https://external.test/invalid-cid"}]);
    c.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET images_json = ?1 WHERE uri = ?2",
            params![images.to_string(), uri],
        )
        .unwrap();
    });
    let response = c.response("/feeds/all.xml", &[]).await;
    assert_eq!(response.status(), StatusCode::OK);
    let xml = String::from_utf8(
        to_bytes(response.into_body(), 100_000)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(xml.contains(&format!("<entry><id>{uri}</id>")));
    assert!(!xml.contains("rel=\"enclosure\""));
}

#[tokio::test]
async fn atom_applies_page_limits_and_changes_etag_when_a_post_changes() {
    let c = Campus::new();
    let time = hours_ago(1);
    for n in 0..51 {
        c.post(FRIEND, &format!("{n:02}"), &time, "original", 0);
    }
    for (query, count) in [("", 30), ("?limit=1", 1), ("?limit=50", 50)] {
        let response = c.response(&format!("/feeds/all.xml{query}"), &[]).await;
        let xml = String::from_utf8(
            to_bytes(response.into_body(), 100_000)
                .await
                .unwrap()
                .to_vec(),
        )
        .unwrap();
        assert_eq!(xml.matches("<entry>").count(), count);
    }
    let path = "/feeds/all.xml?limit=1";
    let etag = c.response(path, &[]).await.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_owned();
    c.db.with_conn(|conn| {
        conn.execute("UPDATE posts SET text = 'revised' WHERE rkey = '50'", [])
            .unwrap()
    });
    let revised = c.response(path, &[("if-none-match", &etag)]).await;
    assert_eq!(revised.status(), StatusCode::OK);
    assert_ne!(revised.headers()[header::ETAG], etag);
}

#[tokio::test]
async fn health_distinguishes_stale_failed_and_unavailable_databases() {
    let c = Campus::new();
    let empty = c.get("/health", false).await;
    assert_eq!(
        empty,
        json!({
            "status": "ok", "service": "open-campus", "db": "ok",
            "sync": {"enabledSources": 0, "staleSources": 0, "failingSources": 0, "latestSyncedAt": null}
        })
    );
    c.db.with_conn(|conn| conn.execute("INSERT INTO sync_sources(source_key, driver, school_id, school_name, display_name, feed_rkey, updated_at)
        VALUES ('source','xym',3,'school','name','feed','now')", []).unwrap());
    let missing = c.get("/health", false).await;
    assert_eq!(missing["status"], "degraded");
    assert_eq!(missing["sync"]["staleSources"], 1);
    let fresh = Utc::now().to_rfc3339();
    c.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO sync_state(source,last_synced_at) VALUES ('source', ?1)",
            [&fresh],
        )
        .unwrap()
    });
    let ok = c.get("/health", false).await;
    assert_eq!(ok["status"], "ok");
    assert_eq!(ok["sync"]["latestSyncedAt"], fresh);
    c.db.with_conn(|conn| {
        conn.execute("UPDATE sync_state SET last_synced_at=?1", [hours_ago(1)])
            .unwrap()
    });
    let stale = c.get("/health", false).await;
    assert_eq!(stale["status"], "degraded");
    assert_eq!(stale["sync"]["staleSources"], 1);
    c.db.with_conn(|conn| {
        conn.execute("UPDATE sync_state SET last_synced_at=?1", [&fresh]).unwrap();
        conn.execute("INSERT INTO sync_runs(source_key,started_at,finished_at,status) VALUES ('source',?1,?1,'error')", [&fresh]).unwrap();
    });
    let failed = c.get("/health", false).await;
    assert_eq!(failed["status"], "degraded");
    assert_eq!(failed["sync"]["failingSources"], 1);
    c.db.with_conn(|conn| {
        conn.execute("INSERT INTO sync_runs(source_key,started_at,finished_at,status) VALUES ('source',?1,?1,'ok')", [&fresh]).unwrap();
    });
    assert_eq!(c.get("/health", false).await["status"], "ok");
    c.db.with_conn(|conn| {
        conn.execute("UPDATE sync_state SET last_error='upstream'", [])
            .unwrap()
    });
    assert_eq!(c.get("/health", false).await["sync"]["failingSources"], 1);
    c.db.with_conn(|conn| conn.execute("DROP TABLE sync_runs", []).unwrap());
    let down = c.response("/health", &[]).await;
    assert_eq!(down.status(), StatusCode::SERVICE_UNAVAILABLE);
    let body: Value =
        serde_json::from_slice(&to_bytes(down.into_body(), 1000).await.unwrap()).unwrap();
    assert_eq!(
        body,
        json!({"status":"error","db":"error","service":"open-campus"})
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wal_pool_serves_eight_readers_and_a_writer_and_recovers_from_a_panic() {
    use std::time::Duration;
    use tokio::{sync::oneshot, time::timeout};

    let dir = std::env::temp_dir().join(format!("oc-wal-{}", uuid::Uuid::new_v4()));
    let db = Db::open(&dir.join("test.db")).unwrap();
    db.write(|conn| Ok(conn.execute("CREATE TABLE counter(value INTEGER)", [])?))
        .await
        .unwrap();
    // Losing a checkout here would prevent the fourth reader below from starting.
    assert!(
        db.read::<_, ()>(|_| panic!("test checkout unwind"))
            .await
            .is_err()
    );

    let deadline = Duration::from_secs(10);
    let mut readers = tokio::task::JoinSet::new();
    let mut ready = Vec::new();
    let mut release = Vec::new();
    for _ in 0..4 {
        let (started, wait_for_start) = oneshot::channel();
        let (resume, wait_for_write) = std::sync::mpsc::channel();
        let db = db.clone();
        readers.spawn(async move {
            db.read(move |conn| {
                assert_eq!(
                    conn.pragma_query_value(None, "journal_mode", |row| row.get::<_, String>(0))?,
                    "wal"
                );
                assert!(conn.pragma_query_value(None, "query_only", |row| row.get::<_, bool>(0))?);
                let count =
                    || conn.query_row("SELECT count(*) FROM counter", [], |r| r.get::<_, i64>(0));
                assert_eq!(count()?, 0);
                started.send(()).unwrap();
                wait_for_write.recv_timeout(deadline).unwrap();
                assert_eq!(
                    count()?,
                    0,
                    "reader keeps its snapshot across the writer commit"
                );
                Ok(())
            })
            .await
        });
        ready.push(wait_for_start);
        release.push(resume);
    }
    for start in ready {
        timeout(deadline, start).await.unwrap().unwrap();
    }
    for _ in 0..4 {
        let db = db.clone();
        readers.spawn(async move {
            db.read(|conn| {
                assert_eq!(
                    conn.query_row("SELECT value FROM counter", [], |row| row.get::<_, i64>(0))?,
                    42
                );
                Ok(())
            })
            .await
        });
    }
    timeout(
        deadline,
        db.write(|conn| Ok(conn.execute("INSERT INTO counter VALUES (42)", [])?)),
    )
    .await
    .unwrap()
    .unwrap();
    for resume in release {
        resume.send(()).unwrap();
    }
    timeout(deadline, async {
        while let Some(result) = readers.join_next().await {
            result.unwrap().unwrap();
        }
    })
    .await
    .unwrap();
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
