use super::{
    Campus, Config, DISCOVER, DiscoverMode, FRIEND, build_router, discover_continuation, feed_uris,
    hours_ago,
};
use open_campus_server::{
    config::{TranslateConfig, TranslateProvider},
    state::AppState,
};
use rusqlite::params;

const RULES: &str = r#"
[tags.ad]
description = "招揽服务或交易，正常讨论除外"
hide_in = ["discover"]
"#;

pub(super) fn configure(cfg: &mut Config) {
    cfg.translate = Some(TranslateConfig {
        provider: TranslateProvider::Gemini,
        url: "http://127.0.0.1:1/mock".into(),
        token: Some("mock".into()),
        curl: "curl".into(),
    });
    cfg.set_post_tags(RULES).unwrap();
    cfg.discover_include_synced = true;
}

// Feed tests supply completed classifications. Worker tests cover generation.
pub(super) fn tag(c: &Campus, uri: &str, hidden: bool) {
    let mut cfg = Config::from_env();
    configure(&mut cfg);
    let tags = if hidden { r#"["ad"]"# } else { "[]" };
    c.db.with_conn(|conn| {
        conn.execute(
            "INSERT OR REPLACE INTO post_tag_cache
            (post_uri, text_hash, config_hash, tags_json, hide_discover, retry_after)
            SELECT uri, post_text_hash(text), ?2, ?3, ?4, 0 FROM posts WHERE uri = ?1",
            params![uri, cfg.discover_tag_version(), tags, hidden],
        )
        .unwrap();
    });
}

#[tokio::test]
async fn discover_respects_explicit_opt_out_in_both_modes() {
    let mut cfg = Config::from_env();
    configure(&mut cfg);
    cfg.discover_include_synced = false;
    let mut c = Campus::with_config(|c| *c = cfg.clone());
    let local = c.post(FRIEND, "local", &hours_ago(3), "站内原创", 0);
    let dlxy = c.post(FRIEND, "dlxy", &hours_ago(2), "哆啦校圈同步", 100_000);
    c.set_source(&dlxy, "dlxy", Some(cfg.dlxy_school_id as i64), None);
    let xym = c.post(FRIEND, "xym", &hours_ago(1), "校园喵同步", 100_000);
    c.set_source(&xym, "xym", Some(cfg.xym_school_id as i64), None);

    let ranked = c.get(DISCOVER, true).await;
    assert_eq!(feed_uris(&ranked), [local.as_str()]);

    let mut chronological_cfg = cfg.clone();
    chronological_cfg.discover_mode = DiscoverMode::Chronological;
    chronological_cfg.discover_include_synced = false;
    c.app = build_router(AppState::new(chronological_cfg, c.db.clone()));
    let chronological = c.get(DISCOVER, true).await;
    assert_eq!(feed_uris(&chronological), [local.as_str()]);

    let all = c.get("/xrpc/app.bsky.feed.getFeed?feed=all", true).await;
    assert_eq!(
        feed_uris(&all),
        [xym.as_str(), dlxy.as_str(), local.as_str()]
    );
}

#[tokio::test]
async fn discover_curates_only_mirrors_and_preserves_source_feeds() {
    let mut c = Campus::with_synced_discover();
    let mut cfg = Config::from_env();
    let time = hours_ago(2);
    let local = c.post(FRIEND, "local", &time, "出闲置台灯，30元自提", 0);
    let mut discussions = Vec::new();
    for (source, school, feed, text, ad) in [
        (
            "dlxy",
            cfg.dlxy_school_id,
            "campus-wall",
            "大家怎么看最近的代课广告？",
            "接代课，20元一节",
        ),
        (
            "xym",
            cfg.xym_school_id,
            "xym",
            "学校的闲置教室可以自习吗？",
            "出闲置台灯，30元自提",
        ),
    ] {
        let discussion = c.post(&c.add_user(source), "chat", &time, text, 100_000);
        let listing = c.post(
            &c.add_user(&format!("{source}-ad")),
            "ad",
            &hours_ago(1),
            ad,
            100_000,
        );
        for uri in [&discussion, &listing] {
            c.set_source(uri, source, Some(school as i64), None);
        }
        tag(&c, &listing, true);
        let raw = c
            .get(&format!("/xrpc/app.bsky.feed.getFeed?feed={feed}"), true)
            .await;
        assert_eq!(feed_uris(&raw), [&listing, &discussion]);
        discussions.push(discussion);
    }
    let all = c.get("/xrpc/app.bsky.feed.getFeed?feed=all", true).await;
    assert_eq!(feed_uris(&all).len(), 5);
    let uri = urlencoding::encode(&cfg.feed_uri("discover")).into_owned();
    let path = format!("/xrpc/app.bsky.feed.getFeed?feed={uri}");
    let page = c.get(&path, true).await;
    let posts = feed_uris(&page);
    assert_eq!(posts.len(), 3);
    assert_eq!(posts[0], local);
    assert!(discussions.iter().all(|p| posts.contains(&p.as_str())));
    assert_eq!(feed_uris(&c.get(&path, false).await), [&local]);

    let skeleton = c
        .get(
            &format!("/xrpc/app.bsky.feed.getFeedSkeleton?feed={uri}"),
            true,
        )
        .await;
    let uris: Vec<_> = skeleton["feed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["post"].as_str().unwrap())
        .collect();
    assert_eq!(uris, posts);

    configure(&mut cfg);
    cfg.discover_mode = DiscoverMode::Chronological;
    c.app = build_router(AppState::new(cfg, c.db.clone()));
    let chronological = c.get(&format!("{path}&limit=2"), true).await;
    assert_eq!(feed_uris(&chronological).len(), 2);
    assert!(feed_uris(&chronological).iter().all(|p| posts.contains(p)));
    assert!(chronological["cursor"].is_string());
}

#[tokio::test]
async fn discover_rechecks_updated_mirrors_before_page_limit() {
    let c = Campus::with_synced_discover();
    let school = Config::from_env().dlxy_school_id as i64;
    let first = c.post(FRIEND, "local", &hours_ago(1), "原创校园故事", 0);
    let mut mirrors = Vec::new();
    for i in 2..=3 {
        let author = c.add_user(&format!("mirror{i}"));
        let uri = c.post(&author, "update", &hours_ago(i), "分享期末复习经验", 0);
        c.set_source(&uri, "dlxy", Some(school), None);
        mirrors.push(uri);
    }
    let page = c.get(&format!("{DISCOVER}&limit=1"), true).await;
    assert_eq!(feed_uris(&page), [&first]);
    c.db.with_conn(|conn| {
        conn.execute(
            "UPDATE posts SET text='跑腿接单，代取快递，私聊' WHERE uri=?1",
            [&mirrors[0]],
        )
        .unwrap();
    });
    let next = discover_continuation(&page, 1);
    let result = c.get(&next, true).await;
    assert_eq!(feed_uris(&result), [&mirrors[1]]);
    assert_eq!(c.get(&next, true).await, result);
}

#[tokio::test]
async fn discover_chronological_keeps_pinned_and_legacy_sources_with_current_tags_only() {
    let mut c = Campus::with_synced_discover();
    let mut cfg = Config::from_env();
    configure(&mut cfg);
    let school = cfg.dlxy_school_id as i64 + 100;
    c.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO sync_sources
             (source_key, driver, school_id, school_name, display_name, feed_rkey, enabled, pinned, updated_at)
             VALUES ('other','dlxy',?1,'test','other','other',1,1,?2)",
            params![school, hours_ago(1)],
        ).unwrap();
    });
    let pinned = c.post(FRIEND, "pinned", &hours_ago(1), "外校置顶源", 0);
    let legacy = c.post(FRIEND, "legacy", &hours_ago(2), "没有学校字段", 0);
    let stale = c.post(FRIEND, "stale", &hours_ago(49), "超过时限", 0);
    let local = c.post(FRIEND, "local", &hours_ago(120), "长期保留原创", 0);
    c.set_source(&pinned, "dlxy", Some(school), Some("other"));
    c.set_source(&legacy, "xym", None, None);
    c.set_source(&stale, "xym", None, None);
    assert_eq!(feed_uris(&c.get(DISCOVER, true).await), [&local]);
    cfg.discover_mode = DiscoverMode::Chronological;
    c.app = build_router(AppState::new(cfg.clone(), c.db.clone()));
    assert_eq!(
        feed_uris(&c.get(DISCOVER, true).await),
        [&pinned, &legacy, &local]
    );
    cfg.set_post_tags(&RULES.replace("招揽", "提供")).unwrap();
    c.app = build_router(AppState::new(cfg, c.db.clone()));
    assert_eq!(feed_uris(&c.get(DISCOVER, true).await), [&local]);
    assert_eq!(
        feed_uris(&c.get("/xrpc/app.bsky.feed.getFeed?feed=all", true).await),
        [&pinned, &legacy, &stale, &local]
    );
}

#[tokio::test]
async fn discover_rejects_missing_failed_and_stale_cache_even_with_explicit_opt_in() {
    let mut c = Campus::with_synced_discover();
    let mut cfg = Config::from_env();
    configure(&mut cfg);
    let local = c.post(FRIEND, "local", &hours_ago(2), "站内内容", 0);
    let mirror = c.post(FRIEND, "sync", &hours_ago(1), "镜像主帖", 0);
    c.set_source(&mirror, "xym", Some(cfg.xym_school_id as i64), None);
    assert_eq!(feed_uris(&c.get(DISCOVER, true).await).len(), 2);
    let mut missing = cfg.clone();
    missing.translate = None;
    c.app = build_router(AppState::new(missing, c.db.clone()));
    assert_eq!(feed_uris(&c.get(DISCOVER, true).await), [&local]);
    let mut changed = cfg.clone();
    changed
        .set_post_tags(&RULES.replace("[\"discover\"]", "[]"))
        .unwrap();
    c.app = build_router(AppState::new(changed, c.db.clone()));
    assert_eq!(feed_uris(&c.get(DISCOVER, true).await), [&local]);
    c.app = build_router(AppState::new(cfg, c.db.clone()));
    for sql in [
        "UPDATE post_tag_cache SET tags_json=NULL,hide_discover=NULL",
        "DELETE FROM post_tag_cache",
    ] {
        c.db.with_conn(|conn| conn.execute(sql, []).unwrap());
        assert_eq!(feed_uris(&c.get(DISCOVER, true).await), [&local]);
    }
}

#[tokio::test]
async fn discover_orders_both_new_originals_before_equally_fresh_capped_mirrors() {
    let c = Campus::with_synced_discover();
    let now = hours_ago(1);
    let school = Config::from_env().xym_school_id as i64;
    let a = c.post(FRIEND, "a", &now, "原创一", 0);
    let b = c.post(&c.add_user("writer"), "b", &now, "原创二", 0);
    for i in 0..9 {
        let uri = c.post(
            &c.add_user(&format!("mirror{i}")),
            "post",
            &now,
            "热门镜像",
            100_000,
        );
        c.set_source(&uri, "xym", Some(school), None);
    }
    let result = c.get(DISCOVER, true).await;
    let posts = feed_uris(&result);
    assert_eq!(posts.len(), 11);
    assert!(posts[..2].contains(&a.as_str()) && posts[..2].contains(&b.as_str()));

    // A lower-scoring, older original should not push both new originals
    // back to the exploration positions behind lower-scoring mirrors.
    c.post(
        &c.add_user("archive"),
        "old",
        &hours_ago(90),
        "更早的原创",
        0,
    );
    let result = c.get(DISCOVER, true).await;
    let posts = feed_uris(&result);
    assert!(posts[..2].contains(&a.as_str()) && posts[..2].contains(&b.as_str()));
}
