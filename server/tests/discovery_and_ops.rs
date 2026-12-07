use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
    response::Response,
};
use chrono::{DateTime, Duration, FixedOffset, Utc};
use open_campus_server::{
    auth::issue_tokens,
    cid::cid_from_bytes,
    config::{Config, DiscoverMode},
    db::Db,
    labels::{LABEL_SYNCED, LABEL_SYNCED_DLXY, emit_label},
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashSet;
use tower::ServiceExt;
use urlencoding::encode;

const VIEWER: &str = "did:plc:viewer";
const FRIEND: &str = "did:plc:friend";
const MUTED: &str = "did:plc:muted";
const BLOCKER: &str = "did:plc:blocker";
const FEED: &str = "/xrpc/app.bsky.feed.getFeed?feed=hot-24h";
const DISCOVER: &str = "/xrpc/app.bsky.feed.getFeed?feed=discover";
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
        cfg.discover_mode = DiscoverMode::Ranked;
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

    fn add_user(&self, name: &str) -> String {
        let did = format!("did:plc:{name}");
        self.db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO users(did, handle, created_at) VALUES (?1, ?2, ?3)",
                params![did, format!("{name}.test"), Utc::now().to_rfc3339()],
            )
            .unwrap();
        });
        did
    }

    fn set_source(&self, uri: &str, source: &str, school: Option<i64>, key: Option<&str>) {
        self.db.with_conn(|conn| {
            conn.execute(
                "UPDATE posts SET source = ?2, school_id = ?3, source_key = ?4, external_id = ?1
                 WHERE uri = ?1",
                params![uri, source, school, key],
            )
            .unwrap();
        });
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

fn feed_uris(response: &Value) -> Vec<&str> {
    response["feed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["post"]["uri"].as_str().unwrap())
        .collect()
}

fn discover_continuation(response: &Value, limit: usize) -> String {
    let cursor = response["cursor"].as_str().unwrap();
    assert!(cursor.starts_with("discover-v1|"));
    format!("{DISCOVER}&limit={limit}&cursor={}", encode(cursor))
}

#[tokio::test]
async fn discover_uses_home_school_and_distinct_local_participants() {
    let c = Campus::new();
    let now = hours_ago(2);
    let reply_time = hours_ago(1);
    let cfg = Config::from_env();
    let school = cfg.xym_school_id as i64;
    let dlxy = cfg.dlxy_school_id as i64;
    let other_school = dlxy + 100;
    let local = c.post(FRIEND, "lost", &now, "寻校园卡", 0);
    let imported = c.post(FRIEND, "claimed", &now, "认领的同步贴", 100_000);
    c.set_source(&imported, "xym", Some(school), None);
    let broad = c.post(&c.add_user("broad"), "broad", &now, "校园闲聊", 50_000);
    c.set_source(&broad, "xym", Some(school), None);
    let repeated = c.post(&c.add_user("repeat"), "repeat", &now, "校园分享", 50_000);
    c.set_source(&repeated, "xym", Some(school), None);

    let shadow = c.add_user("external");
    c.db.with_conn(|conn| {
        conn.execute("UPDATE users SET is_external = 1 WHERE did = ?1", [&shadow]).unwrap();
        for (key, id, enabled) in [("disabled", dlxy, false), ("other", other_school, true)] {
            conn.execute(
                "INSERT INTO sync_sources
                    (source_key, driver, school_id, school_name, display_name, feed_rkey, enabled, pinned, updated_at)
                 VALUES (?1, 'dlxy', ?2, 'test', ?1, ?1, ?3, 1, ?4)",
                params![key, id, enabled, now],
            )
            .unwrap();
        }
    });
    let unrelated = c.post(&shadow, "other", &now, "外校帖", 999_999);
    c.set_source(&unrelated, "dlxy", Some(other_school), Some("other"));
    let disabled = c.post(&shadow, "disabled", &now, "停用来源", 999_999);
    c.set_source(&disabled, "dlxy", None, Some("disabled"));
    let unknown = c.post(&shadow, "unknown", &now, "旧的未知来源", 999_999);
    c.set_source(&unknown, "xym", None, None);

    for (index, (actor, target, synced)) in [
        (VIEWER, &broad, false),
        (FRIEND, &broad, false),
        (VIEWER, &repeated, false),
        (VIEWER, &repeated, false),
        (FRIEND, &imported, false), // self reply
        (VIEWER, &imported, true),
        (&shadow, &imported, false),
    ]
    .into_iter()
    .enumerate()
    {
        let reply = c.post(
            actor,
            &format!("reply-{index}"),
            &reply_time,
            "follow-up",
            0,
        );
        if synced {
            c.set_source(&reply, "xym", Some(school), None);
        }
        c.db.with_conn(|conn| {
            conn.execute(
                "UPDATE posts SET reply_root_uri = ?1, reply_parent_uri = ?1 WHERE uri = ?2",
                params![target, reply],
            )
            .unwrap();
        });
    }
    c.db.with_conn(|conn| {
        for table in ["likes", "reposts"] {
            conn.execute(
                &format!(
                    "INSERT INTO {table}(uri,rkey,user_did,post_uri,created_at)
                    VALUES ('reaction','reaction',?1,?2,?3)"
                ),
                params![VIEWER, repeated, reply_time],
            )
            .unwrap();
        }
    });

    let ranked = c.get(DISCOVER, true).await;
    assert_eq!(feed_uris(&ranked), [broad, repeated, local, imported]);
    let end = c.get(&discover_continuation(&ranked, 30), true).await;
    assert!(feed_uris(&end).is_empty());
    assert!(end.get("cursor").is_none());
}

#[tokio::test]
async fn discover_reserves_organic_slots_and_keeps_the_snapshot_when_paging() {
    let c = Campus::new();
    let school = Config::from_env().xym_school_id as i64;
    let original_time = hours_ago(46);
    let now = hours_ago(1);
    let mut originals = Vec::new();
    for n in 0..9 {
        let author = if n == 8 {
            FRIEND.to_owned()
        } else {
            c.add_user(&format!("original{n}"))
        };
        let time = if n < 2 { &now } else { &original_time };
        originals.push(c.post(&author, &format!("p{n}"), time, "校园原创", 0));
    }
    for n in 0..4 {
        originals.push(c.post(FRIEND, &format!("burst{n}"), &now, "校园原创", 0));
        let author = c.add_user(&format!("mirror{n}"));
        let mirror = c.post(&author, "mirror", &now, "墙上动态", 100_000);
        c.set_source(&mirror, "xym", Some(school), None);
    }
    let whole = c.get(&format!("{DISCOVER}&limit=100"), true).await;
    let ordered = feed_uris(&whole);
    assert!(ordered.len() > 10);
    let head = &ordered[..10];
    assert!(
        head.iter()
            .filter(|uri| originals.iter().any(|p| p == **uri))
            .count()
            >= 5
    );
    assert!(
        head.iter()
            .filter(|uri| uri.starts_with(&format!("at://{FRIEND}/")))
            .count()
            <= 2
    );
    for index in [2, 7] {
        assert!(originals.iter().any(|uri| uri == head[index]));
        assert_eq!(
            whole["feed"][index]["post"]["record"]["createdAt"].as_str(),
            Some(now.as_str())
        );
    }

    let first = c.get(&format!("{DISCOVER}&limit=3"), true).await;
    assert_eq!(feed_uris(&first), ordered[..3]);
    let rest_path = discover_continuation(&first, 100);
    assert_eq!(
        c.response(&rest_path, &[]).await.status(),
        StatusCode::BAD_REQUEST
    );
    let removed = ordered[3];
    let hidden = ordered[4];
    let hidden_did = hidden.split('/').nth(2).unwrap();
    c.db.with_conn(|conn| {
        conn.execute("DELETE FROM posts WHERE uri = ?1", [removed])
            .unwrap();
        conn.execute(
            "INSERT INTO mutes(user_did,subject_did,created_at) VALUES (?1,?2,?3)",
            params![VIEWER, hidden_did, now],
        )
        .unwrap();
    });
    let new = c.post(
        &c.add_user("new-post"),
        "fresh",
        &hours_ago(0),
        "刚发的原创",
        0,
    );
    // Mid-snapshot paging does not inject newly arrived posts ahead of pending snapshot items.
    let rest = c.get(&rest_path, true).await;
    let expected = ordered[3..]
        .iter()
        .copied()
        .filter(|uri| *uri != removed && uri.split('/').nth(2) != Some(hidden_did))
        .collect::<Vec<_>>();
    let rest_uris = feed_uris(&rest);
    assert_eq!(rest_uris, expected);
    // Retrying the same cursor stays idempotent.
    assert_eq!(c.get(&rest_path, true).await, rest);
    // Once the snapshot is exhausted, newly arrived posts can be resumed.
    let after_exhausted = c.get(&discover_continuation(&rest, 30), true).await;
    assert_eq!(feed_uris(&after_exhausted), [new.as_str()]);
    let newer = c.post(VIEWER, "newer", &hours_ago(0), "下一批的新帖", 0);
    let next = c
        .get(&discover_continuation(&after_exhausted, 30), true)
        .await;
    assert_eq!(feed_uris(&next), [newer.as_str()]);
}

#[tokio::test]
async fn discover_reads_historical_originals_after_its_first_week() {
    let c = Campus::new();
    let school = Config::from_env().xym_school_id as i64;
    let older: Vec<_> = (0..4)
        .map(|n| {
            c.post(
                &c.add_user(&format!("older{n}")),
                "old",
                &hours_ago(90 + n),
                "在校动态",
                0,
            )
        })
        .collect();
    let historical = c.post(
        &c.add_user("historical"),
        "historical",
        &hours_ago(169),
        "往期校园动态",
        0,
    );
    let mirror = c.post(VIEWER, "local-sync", &hours_ago(2), "本校动态", 1_000);
    c.set_source(&mirror, "xym", Some(school), None);
    let stale_sync = c.post(VIEWER, "stale-sync", &hours_ago(49), "旧同步贴", 1_000);
    c.set_source(&stale_sync, "xym", Some(school), None);
    let link = c.post(FRIEND, "link", &hours_ago(5), "https://example.test", 0);
    let recent = c.get(DISCOVER, true).await;
    assert_eq!(
        feed_uris(&recent),
        [&mirror, &link, &older[0], &older[1], &older[2], &older[3]]
    );
    let history = c.get(&discover_continuation(&recent, 30), true).await;
    assert_eq!(feed_uris(&history), [&historical]);
    let end = c.get(&discover_continuation(&history, 30), true).await;
    assert!(feed_uris(&end).is_empty());
    assert!(end.get("cursor").is_none());
}

#[tokio::test]
async fn discover_keeps_author_overflow_and_resumes_an_exhausted_cursor() {
    let c = Campus::new();
    let recent = hours_ago(4);
    let originals: Vec<_> = (0..5)
        .map(|n| c.post(FRIEND, &format!("post-{n}"), &recent, "校园原创", 0))
        .collect();

    let first_page = c.get(DISCOVER, true).await;
    let uris = feed_uris(&first_page);
    assert_eq!(uris.len(), 5);
    assert_eq!(
        uris.into_iter().map(str::to_owned).collect::<HashSet<_>>(),
        originals.into_iter().collect()
    );
    let path = discover_continuation(&first_page, 30);

    let auth = format!("Bearer {}", c.token);
    let end = c
        .response(&path, &[(header::AUTHORIZATION.as_str(), &auth)])
        .await;
    assert_eq!(end.status(), StatusCode::OK);
    assert_eq!(end.headers()[header::CACHE_CONTROL], "private, no-store");
    let end: Value =
        serde_json::from_slice(&to_bytes(end.into_body(), 1_000_000).await.unwrap()).unwrap();
    assert!(feed_uris(&end).is_empty());
    assert!(end.get("cursor").is_none());
    let first = c.response(DISCOVER, &[]).await;
    assert_eq!(first.headers()[header::CACHE_CONTROL], "private, no-store");

    let incoming = c.post(FRIEND, "synced", &hours_ago(12), "新同步的校园动态", 0);
    c.set_source(
        &incoming,
        "xym",
        Some(Config::from_env().xym_school_id as i64),
        None,
    );
    let next = c.get(&path, true).await;
    assert_eq!(feed_uris(&next), [&incoming]);
    assert_eq!(c.get(&path, true).await, next);
    let new_end = c.get(&discover_continuation(&next, 30), true).await;
    assert!(feed_uris(&new_end).is_empty());
}

#[tokio::test]
async fn discover_can_page_past_three_hundred_posts() {
    let c = Campus::new();
    let historical = hours_ago(180);
    let originals: HashSet<_> = (0..306)
        .map(|n| {
            let author = c.add_user(&format!("author-{n}"));
            c.post(&author, "post", &historical, "校园原创", 0)
        })
        .collect();
    let mut page = c.get(&format!("{DISCOVER}&limit=100"), true).await;
    let mut delivered = HashSet::new();
    for expected_size in [100, 100, 100, 6] {
        let uris = feed_uris(&page);
        assert_eq!(uris.len(), expected_size);
        for uri in uris {
            assert!(delivered.insert(uri.to_owned()));
        }
        page = c.get(&discover_continuation(&page, 100), true).await;
    }
    assert_eq!(delivered, originals);
    assert!(feed_uris(&page).is_empty());
    assert!(page.get("cursor").is_none());
}

#[tokio::test]
async fn discover_migrates_the_old_default_feed_entry_without_repinning() {
    let c = Campus::new();
    let cfg = Config::from_env();
    let path = "/xrpc/app.bsky.actor.getPreferences";
    let discover = cfg.feed_uri("discover");
    let all = cfg.feed_uri("all");
    assert_eq!(
        c.get(path, true).await["preferences"][0]["items"][0]["value"],
        "following"
    );
    let stored = json!([{
        "$type": "app.bsky.actor.defs#savedFeedsPrefV2",
        "items": [
            {"id":"custom", "type":"feed", "value":all, "pinned":true},
            {"id":"feed-all", "type":"feed", "value":all, "pinned":false},
            {"id":"timeline", "type":"timeline", "value":"following", "pinned":true}
        ]
    }]);
    c.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO user_preferences VALUES (?1,?2,?3)",
            params![VIEWER, stored.to_string(), hours_ago(1)],
        )
        .unwrap();
    });
    let actual = c.get(path, true).await;
    let mut expected = stored;
    expected[0]["items"][1]["value"] = json!(discover);
    assert_eq!(actual["preferences"], expected);
}

#[tokio::test]
async fn legacy_default_feeds_move_following_first_and_drop_mirrors() {
    let c = Campus::new();
    let cfg = Config::from_env();
    let path = "/xrpc/app.bsky.actor.getPreferences";
    let discover = cfg.feed_uri("discover");
    let campus_wall = cfg.feed_uri("campus-wall");
    let xym = cfg.feed_uri("xym");
    let store = |items: Value| {
        c.db.with_conn(|conn| {
            conn.execute(
                "INSERT OR REPLACE INTO user_preferences VALUES (?1,?2,?3)",
                params![
                    VIEWER,
                    json!([{
                        "$type": "app.bsky.actor.defs#savedFeedsPrefV2",
                        "items": items,
                    }])
                    .to_string(),
                    hours_ago(1)
                ],
            )
            .unwrap();
        });
    };

    store(json!([
        {"id":"feed-discover", "type":"feed", "value":discover.clone(), "pinned":true},
        {"id":"feed-campus-wall", "type":"feed", "value":campus_wall, "pinned":true},
        {"id":"feed-xym", "type":"feed", "value":xym, "pinned":true},
        {"id":"feed-following", "type":"timeline", "value":"following", "pinned":true}
    ]));
    let actual = c.get(path, true).await;
    let items = actual["preferences"][0]["items"].as_array().unwrap();
    // Following is the default landing tab now; mirrored feeds stay discoverable
    // in the feed browser but are no longer default tabs.
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["value"], "following");
    assert_eq!(items[1]["value"], discover);

    store(json!([
        {"id":"custom", "type":"feed", "value":"at://did:web:campus.local/app.bsky.feed.generator/custom", "pinned":true},
        {"id":"feed-following", "type":"timeline", "value":"following", "pinned":true},
        {"id":"feed-discover", "type":"feed", "value":discover, "pinned":true}
    ]));
    let actual = c.get(path, true).await;
    assert_eq!(actual["preferences"][0]["items"][0]["id"], "custom");
}

#[tokio::test]
async fn discover_shadow_compares_ranked_results_without_changing_the_served_order() {
    let mut c = Campus::new();
    let mut cfg = Config::from_env();
    cfg.discover_mode = DiscoverMode::Ranked;
    c.app = build_router(AppState::new(cfg.clone(), c.db.clone()));
    let original = c.post(FRIEND, "original", &hours_ago(5), "原创新帖", 0);
    let mirror = c.post(VIEWER, "sync", &hours_ago(2), "本校同步", 0);
    c.set_source(&mirror, "xym", Some(cfg.xym_school_id as i64), None);

    let ranked = c.get(&format!("{DISCOVER}&limit=1"), true).await;
    assert_eq!(feed_uris(&ranked), [original.as_str()]);
    let before_restart = ranked["cursor"].as_str().unwrap();

    cfg.discover_mode = DiscoverMode::Shadow;
    c.app = build_router(AppState::new(cfg, c.db.clone()));
    let shadow = c.get(DISCOVER, true).await;
    assert_eq!(feed_uris(&shadow), [&mirror, &original]);
    assert!(
        c.response(DISCOVER, &[])
            .await
            .headers()
            .get(header::CACHE_CONTROL)
            .is_none()
    );
    let path = format!("{DISCOVER}&cursor={}", encode(before_restart));
    let response = c.response(&path, &[]).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 2048).await.unwrap()).unwrap();
    assert_eq!(body["error"], "InvalidDiscoverCursor");
}

#[tokio::test]
async fn discover_ranks_external_engagement_and_demotes_low_value_synced_posts() {
    let c = Campus::new();
    let school = Config::from_env().xym_school_id as i64;
    let dlxy = Config::from_env().dlxy_school_id as i64;

    let hot_synced = c.post(
        &c.add_user("hot-sync"),
        "hot-sync",
        &hours_ago(6),
        "早上七点半的图书馆真的太美了",
        34,
    );
    c.set_source(&hot_synced, "xym", Some(school), None);

    let normal_synced = c.post(
        &c.add_user("normal-sync"),
        "normal-sync",
        &hours_ago(1),
        "有人在用新的Android SDK吗",
        0,
    );
    c.set_source(&normal_synced, "dlxy", Some(dlxy), None);

    let dk_spam = c.post(
        &c.add_user("dk-spam"),
        "dk-spam",
        &hours_ago(0),
        "找明天56节dk女 有偿",
        0,
    );
    c.set_source(&dk_spam, "dlxy", Some(dlxy), None);

    let ranked = c.get(DISCOVER, true).await;
    assert_eq!(
        feed_uris(&ranked),
        [
            hot_synced.as_str(),
            normal_synced.as_str(),
            dk_spam.as_str()
        ]
    );
}

#[tokio::test]
async fn discover_is_page_size_invariant_and_spaces_repeated_authors() {
    let c = Campus::new();
    let school = Config::from_env().xym_school_id as i64;
    let now = hours_ago(2);

    // One prolific local author with engagement + other authors competing in the same band.
    for n in 0..4 {
        let uri = c.post(FRIEND, &format!("burst-{n}"), &now, "校园日常分享", 0);
        c.db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO likes(uri,rkey,user_did,post_uri,created_at)
                 VALUES (?1,?1,?2,?3,?4)",
                params![format!("like-{n}"), VIEWER, uri, hours_ago(1)],
            )
            .unwrap();
        });
    }
    for n in 0..12 {
        let did = c.add_user(&format!("other-{n}"));
        let uri = c.post(&did, "post", &now, "普通校园动态", 0);
        c.set_source(&uri, "xym", Some(school), None);
    }

    let single = c.get(&format!("{DISCOVER}&limit=100"), true).await;
    let single_uris: Vec<String> = feed_uris(&single).into_iter().map(str::to_owned).collect();

    let mut paged_uris = Vec::new();
    let mut path = format!("{DISCOVER}&limit=5");
    for _ in 0..10 {
        let page = c.get(&path, true).await;
        let uris = feed_uris(&page);
        if uris.is_empty() {
            break;
        }
        paged_uris.extend(uris.into_iter().map(str::to_owned));
        let Some(cursor) = page["cursor"].as_str() else {
            break;
        };
        path = format!("{DISCOVER}&limit=5&cursor={}", encode(cursor));
    }

    assert_eq!(paged_uris, single_uris);

    // In the head where other authors compete, repeated posts from the same author are spaced apart.
    let head_authors: Vec<&str> = single_uris[..10]
        .iter()
        .map(|uri| uri.split('/').nth(2).unwrap())
        .collect();
    assert_eq!(head_authors.iter().filter(|&&a| a == FRIEND).count(), 2);
    for pair in head_authors.windows(2) {
        assert_ne!(
            pair[0], pair[1],
            "adjacent posts share author in {head_authors:?}"
        );
    }
}

#[tokio::test]
async fn discover_exploration_skips_authors_already_engaged_in_head() {
    let c = Campus::new();
    let now = hours_ago(2);
    let engaged_author = c.add_user("engaged-author");
    let unengaged_author = c.add_user("unengaged-author");

    let engaged_post = c.post(&engaged_author, "engaged", &now, "有互动的原创", 0);
    let _second_unengaged_same_author =
        c.post(&engaged_author, "second", &now, "同作者零互动原创", 0);
    let fresh_other_author = c.post(&unengaged_author, "fresh", &now, "新作者零互动原创", 0);

    // Give engaged_post a local like from VIEWER.
    c.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO likes(uri,rkey,user_did,post_uri,created_at)
             VALUES ('like-1','like-1',?1,?2,?3)",
            params![VIEWER, engaged_post, hours_ago(1)],
        )
        .unwrap();
    });

    // Add enough other authors so head is populated.
    for n in 0..8 {
        let did = c.add_user(&format!("filler-{n}"));
        c.post(&did, "p", &hours_ago(3 + n), "校园动态", 0);
    }

    let ranked = c.get(&format!("{DISCOVER}&limit=10"), true).await;
    let uris = feed_uris(&ranked);
    assert_eq!(uris[0], engaged_post);
    // Position 2 (exploration) should pick fresh_other_author, not engaged_author's 2nd post.
    assert_eq!(uris[2], fresh_other_author);
    let authors: Vec<&str> = uris
        .iter()
        .map(|uri| uri.split('/').nth(2).unwrap())
        .collect();
    for pair in authors.windows(2) {
        assert_ne!(pair[0], pair[1], "adjacent posts share author: {authors:?}");
    }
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
    let third_author = c.add_user("third");
    let third = post(&third_author, "third", &hours_ago(1), "#café", ("xym", 3));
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
        // External-source feeds require a session.
        let result = c.get(path, true).await;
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
            true,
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
    let page = c.get(&format!("{feed_path}&limit=2"), true).await;
    assert_eq!(feed_ids(&page), [first.clone(), second.clone()]);
    // Atom is an anonymous channel, so an external-only feed has no entries.
    let atom = c.response("/feeds/lost-and-found.xml?limit=2", &[]).await;
    assert_eq!(atom.status(), StatusCode::OK);
    let xml =
        String::from_utf8(to_bytes(atom.into_body(), 100_000).await.unwrap().to_vec()).unwrap();
    assert!(xml.contains("Open Campus · 校园失物招领"));
    assert!(!xml.contains("<entry>"));
    assert_eq!(
        feed_ids(&c.get(&feed_path, true).await),
        [first.clone(), second.clone(), third.clone()]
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
    let last = c.get(&next_path, true).await;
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
        feed_ids(&c.get(&format!("{feed_path}&limit=3"), true).await),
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

#[tokio::test]
async fn feed_synthesizes_synced_label_for_external_posts_only() {
    let c = Campus::new();
    let cfg = Config::from_env();
    let time = hours_ago(1);

    let local = c.post(FRIEND, "local-post", &time, "站内原创帖", 0);
    let dlxy = c.post(
        &c.add_user("dlxy-author"),
        "dlxy-post",
        &time,
        "校圈同步帖",
        0,
    );
    c.set_source(&dlxy, "dlxy", Some(cfg.dlxy_school_id as i64), None);
    let xym = c.post(
        &c.add_user("xym-author"),
        "xym-post",
        &time,
        "校园喵同步帖",
        0,
    );
    c.set_source(&xym, "xym", Some(cfg.xym_school_id as i64), None);

    c.db.with_conn(|conn| {
        emit_label(conn, &cfg, &dlxy, None, LABEL_SYNCED_DLXY).unwrap();
        emit_label(conn, &cfg, &xym, None, LABEL_SYNCED).unwrap();
    });

    let response = c.get("/xrpc/app.bsky.feed.getFeed?feed=all", true).await;
    let feed = response["feed"].as_array().unwrap();
    let labels_for = |uri: &str| -> Vec<&Value> {
        feed.iter()
            .find(|item| item["post"]["uri"] == uri)
            .expect("post should be present in feed")["post"]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .collect()
    };

    let local_labels = labels_for(&local);
    assert!(
        !local_labels.iter().any(|l| l["val"] == LABEL_SYNCED),
        "local post should not have synced label: {local_labels:?}"
    );

    let dlxy_labels = labels_for(&dlxy);
    assert!(
        dlxy_labels.iter().any(|l| l["val"] == LABEL_SYNCED_DLXY),
        "dlxy post should keep synced-dlxy label: {dlxy_labels:?}"
    );
    let dlxy_synced: Vec<_> = dlxy_labels
        .iter()
        .filter(|l| l["val"] == LABEL_SYNCED)
        .collect();
    assert_eq!(dlxy_synced.len(), 1);
    assert_eq!(
        *dlxy_synced[0],
        &json!({
            "ver": 1,
            "src": cfg.labeler_did(),
            "uri": dlxy,
            "val": LABEL_SYNCED,
            "cts": time,
        })
    );

    let xym_labels = labels_for(&xym);
    assert_eq!(
        xym_labels
            .iter()
            .filter(|l| l["val"] == LABEL_SYNCED)
            .count(),
        1,
        "pre-existing synced label should not be duplicated: {xym_labels:?}"
    );
}
