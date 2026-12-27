use super::{
    Campus, Config, DISCOVER, DiscoverMode, FRIEND, build_router, discover_continuation, feed_uris,
    hours_ago,
};
use open_campus_server::state::AppState;

#[tokio::test]
async fn discover_respects_explicit_opt_out_in_both_modes() {
    let mut c = Campus::with_config(|cfg| cfg.discover_include_synced = false);
    let cfg = Config::from_env();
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

    cfg.discover_mode = DiscoverMode::Chronological;
    cfg.discover_include_synced = true;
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
