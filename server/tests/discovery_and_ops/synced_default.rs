use super::{Campus, Config, DISCOVER, DiscoverMode, FRIEND, build_router, feed_uris, hours_ago};
use open_campus_server::state::AppState;

#[tokio::test]
async fn discover_hides_synced_posts_by_default_in_both_modes() {
    let mut c = Campus::new();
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
    c.app = build_router(AppState::new(chronological_cfg, c.db.clone()));
    let chronological = c.get(DISCOVER, true).await;
    assert_eq!(feed_uris(&chronological), [local.as_str()]);

    let all = c.get("/xrpc/app.bsky.feed.getFeed?feed=all", true).await;
    assert_eq!(
        feed_uris(&all),
        [xym.as_str(), dlxy.as_str(), local.as_str()]
    );
}
