use crate::config::Config;
use campus_core::feeds::{
    FEED_ALL, FEED_CAMPUS_WALL, FEED_DISCOVER, FEED_HOT_24H, FEED_LOCAL, FEED_XYM,
    is_builtin_feed_rkey,
};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Value, json};

struct FeedGeneratorSpec {
    rkey: &'static str,
    display_name: &'static str,
    description: &'static str,
}

const FEED_GENERATOR_SPECS: &[FeedGeneratorSpec] = &[
    FeedGeneratorSpec {
        rkey: FEED_DISCOVER,
        display_name: "发现",
        description: "发现本校的新鲜动态和站内原创",
    },
    FeedGeneratorSpec {
        rkey: FEED_ALL,
        display_name: "全部动态",
        description: "站内原创、哆啦校圈与校园喵的全部最新动态",
    },
    FeedGeneratorSpec {
        rkey: FEED_CAMPUS_WALL,
        display_name: "哆啦校圈 (dlxy)",
        description: "来自哆啦校圈的实时同步内容",
    },
    FeedGeneratorSpec {
        rkey: FEED_XYM,
        display_name: "校园喵 (xym)",
        description: "来自校园喵「校园社区」的实时同步内容",
    },
    FeedGeneratorSpec {
        rkey: FEED_HOT_24H,
        display_name: "今日校园热门",
        description: "近 24 小时校园高互动动态",
    },
    FeedGeneratorSpec {
        rkey: FEED_LOCAL,
        display_name: "站内原创",
        description: "Open Campus 本地注册用户的原创帖子",
    },
];

pub(crate) fn is_builtin_feed(key: &str) -> bool {
    is_builtin_feed_rkey(key)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedGeneratorView {
    pub uri: String,
    pub cid: String,
    pub did: String,
    pub creator: Value,
    pub display_name: String,
    pub description: String,
    pub like_count: i64,
    pub indexed_at: String,
    pub labels: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(rename = "$type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewer: Option<Value>,
}

pub fn build_feed_generators_for_db(conn: &Connection, cfg: &Config) -> Vec<FeedGeneratorView> {
    let now = "2026-01-01T00:00:00Z";
    let creator = json!({
        "did": cfg.service_did,
        "handle": cfg.service_handle(),
        "displayName": "Open Campus",
        "labels": []
    });

    type DynamicSourceRow = (String, String, String, Option<String>);
    let dynamic_rows: Vec<DynamicSourceRow> = conn
        .prepare(
            "SELECT feed_rkey, display_name, description, avatar_cid
             FROM sync_sources
             WHERE enabled = 1 AND feed_rkey NOT IN ('discover', 'hot-24h')
             ORDER BY pinned DESC, driver ASC, school_id ASC",
        )
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .ok()
                .map(|it| it.filter_map(Result::ok).collect())
        })
        .unwrap_or_default();

    let mut out = Vec::new();
    let mut emitted_rkeys = std::collections::HashSet::new();

    for spec in FEED_GENERATOR_SPECS {
        emitted_rkeys.insert(spec.rkey.to_string());
        if let Some((_, display_name, description, avatar_cid)) = dynamic_rows
            .iter()
            .find(|(rkey, _, _, _)| rkey == spec.rkey)
        {
            out.push(build_generator_view(
                cfg,
                &creator,
                now,
                spec.rkey,
                display_name,
                description,
                avatar_cid.as_deref(),
            ));
        } else {
            out.push(build_generator_view(
                cfg,
                &creator,
                now,
                spec.rkey,
                spec.display_name,
                spec.description,
                None,
            ));
        }
    }

    for rule in cfg.feed_rules.values() {
        emitted_rkeys.insert(rule.key.clone());
        out.push(build_generator_view(
            cfg,
            &creator,
            now,
            &rule.key,
            &rule.display_name,
            &rule.description,
            None,
        ));
    }

    for (rkey, display_name, description, avatar_cid) in dynamic_rows {
        if emitted_rkeys.insert(rkey.clone()) {
            out.push(build_generator_view(
                cfg,
                &creator,
                now,
                &rkey,
                &display_name,
                &description,
                avatar_cid.as_deref(),
            ));
        }
    }

    out
}

fn build_generator_view(
    cfg: &Config,
    creator: &Value,
    indexed_at: &str,
    rkey: &str,
    display_name: &str,
    description: &str,
    avatar_cid: Option<&str>,
) -> FeedGeneratorView {
    let uri = cfg.feed_uri(rkey);
    let cid = crate::cid::cid_from_bytes(uri.as_bytes());
    FeedGeneratorView {
        uri,
        cid,
        did: cfg.service_did.clone(),
        creator: creator.clone(),
        display_name: display_name.to_owned(),
        description: description.to_owned(),
        like_count: 0,
        indexed_at: indexed_at.to_owned(),
        labels: Vec::new(),
        avatar: avatar_cid.and_then(|cid| cfg.local_asset_url(cid)),
        kind: None,
        viewer: None,
    }
}

pub fn default_preferences(cfg: &Config) -> Value {
    json!([
        {
            "$type": "app.bsky.actor.defs#savedFeedsPrefV2",
            "items": [
                {
                    "id": "feed-following",
                    "type": "timeline",
                    "value": "following",
                    "pinned": true
                },
                {
                    "id": "feed-discover",
                    "type": "feed",
                    "value": cfg.feed_uri("discover"),
                    "pinned": true
                }
            ]
        }
    ])
}
