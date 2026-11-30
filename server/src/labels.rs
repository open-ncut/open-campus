use crate::config::Config;
use chrono::Utc;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const LABEL_MIRROR_DLXY: &str = "mirror-dlxy";
pub const LABEL_MIRROR_XYM: &str = "mirror-xym";
pub const LABEL_ANON_MIRROR: &str = "anon-mirror";
pub const LABEL_MIGRATED_DLXY: &str = "migrated-dlxy";
pub const LABEL_MIGRATED_XYM: &str = "migrated-xym";
pub const LABEL_SYNCED_DLXY: &str = "synced-dlxy";
pub const LABEL_SYNCED_XYM: &str = "synced-xym";

pub const LABEL_SPAM: &str = "spam";
pub const LABEL_SCAM: &str = "scam";
pub const LABEL_EXPIRED: &str = "expired";
pub const LABEL_TAKEDOWN: &str = "takedown";

pub fn mirror_label_for_platform(platform: &str) -> &'static str {
    match platform {
        "dlxy" => LABEL_MIRROR_DLXY,
        "xym" => LABEL_MIRROR_XYM,
        _ => LABEL_ANON_MIRROR,
    }
}

pub fn migrated_label_for_platform(platform: &str) -> Option<&'static str> {
    match platform {
        "dlxy" => Some(LABEL_MIGRATED_DLXY),
        "xym" => Some(LABEL_MIGRATED_XYM),
        _ => None,
    }
}

pub fn synced_post_label_for_platform(platform: &str) -> Option<&'static str> {
    match platform {
        "dlxy" => Some(LABEL_SYNCED_DLXY),
        "xym" => Some(LABEL_SYNCED_XYM),
        _ => None,
    }
}

/// Append a label transition only when it changes the latest state.
fn set_label(
    conn: &Connection,
    cfg: &Config,
    uri: &str,
    cid: Option<&str>,
    val: &str,
    negate: bool,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO labels (src_did, uri, cid, val, neg, created_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE ?5 <> COALESCE((
            SELECT neg FROM labels WHERE src_did = ?1 AND uri = ?2 AND val = ?4
            ORDER BY seq DESC LIMIT 1), 1)",
        params![
            cfg.labeler_did(),
            uri,
            cid,
            val,
            negate,
            Utc::now().to_rfc3339()
        ],
    )?;
    Ok(())
}

pub fn emit_label(
    conn: &Connection,
    cfg: &Config,
    uri: &str,
    cid: Option<&str>,
    val: &str,
) -> rusqlite::Result<()> {
    set_label(conn, cfg, uri, cid, val, false)
}

pub fn negate_label(conn: &Connection, cfg: &Config, uri: &str, val: &str) -> rusqlite::Result<()> {
    set_label(conn, cfg, uri, None, val, true)
}

/// Return currently active ATProto `com.atproto.label.defs#label` entries for a URI/DID.
pub fn get_active_labels(conn: &Connection, uri: &str) -> Vec<Value> {
    let mut stmt = match conn.prepare(
        "SELECT src_did, uri, cid, val, neg, created_at
         FROM labels
         WHERE uri = ?1
         ORDER BY seq ASC",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };

    type LabelRecord = (String, String, Option<String>, String, i64, String);
    let rows: Vec<LabelRecord> = stmt
        .query_map(params![uri], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .ok()
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default();

    let mut latest: HashMap<(String, String), LabelRecord> = HashMap::new();
    let mut order: Vec<(String, String)> = Vec::new();
    for rec in rows {
        let key = (rec.0.clone(), rec.3.clone());
        if !latest.contains_key(&key) {
            order.push(key.clone());
        }
        latest.insert(key, rec);
    }

    order
        .into_iter()
        .filter_map(|k| latest.remove(&k))
        .filter(|rec| rec.4 == 0)
        .map(|(src, uri, cid, val, _neg, cts)| {
            let mut obj = json!({
                "ver": 1,
                "src": src,
                "uri": uri,
                "val": val,
                "cts": cts,
            });
            if let Some(c) = cid {
                obj["cid"] = json!(c);
            }
            obj
        })
        .collect()
}

const LABELS: &[(&str, &str, &str)] = &[
    (
        LABEL_MIRROR_DLXY,
        "哆啦校圈镜像 · 待认领",
        "此账号内容自动同步自哆啦校圈，原账号本人可通过口令验证认领迁移或一键下架。",
    ),
    (
        LABEL_MIRROR_XYM,
        "校园喵镜像 · 待认领",
        "此账号内容自动同步自「校园喵」，原账号本人可通过口令验证认领迁移或一键下架。",
    ),
    (
        LABEL_ANON_MIRROR,
        "旧平台匿名帖",
        "同步自旧平台的匿名发帖内容，不可认领。",
    ),
    (
        LABEL_MIGRATED_DLXY,
        "哆啦校圈老用户",
        "已完成哆啦校圈账号认领并平滑迁移至 Open Campus。",
    ),
    (
        LABEL_MIGRATED_XYM,
        "校园喵老用户",
        "已完成「校园喵」账号认领并平滑迁移至 Open Campus。",
    ),
    (
        LABEL_SYNCED_DLXY,
        "同步自哆啦校圈",
        "双轨并行期间从哆啦校圈自动同步的内容。",
    ),
    (
        LABEL_SYNCED_XYM,
        "同步自校园喵",
        "双轨并行期间从「校园喵」自动同步的内容。",
    ),
    (LABEL_SPAM, "垃圾信息", "重复发布或未经请求的推广内容。"),
    (LABEL_SCAM, "诈骗风险", "含有欺诈或诱骗信息。"),
    (LABEL_EXPIRED, "信息已过期", "此信息已失效。"),
    (LABEL_TAKEDOWN, "内容下架", "此内容已被管理员下架。"),
];

pub fn is_known_label(val: &str) -> bool {
    LABELS.iter().any(|&(id, _, _)| id == val)
}

pub fn build_labeler_service_view(cfg: &Config) -> Value {
    let labeler_did = cfg.labeler_did();
    let now = "2026-01-01T00:00:00Z";
    let defs: Vec<_> = LABELS
        .iter()
        .map(|&(id, name, description)| label_def(id, name, description))
        .collect();
    let values: Vec<_> = LABELS.iter().map(|&(id, _, _)| id).collect();

    let uri = format!("at://{labeler_did}/app.bsky.labeler.service/self");
    let cid = crate::cid::cid_from_bytes(uri.as_bytes());
    json!({
        "$type": "app.bsky.labeler.defs#labelerViewDetailed",
        "uri": uri,
        "cid": cid,
        "creator": {
            "did": labeler_did,
            "handle": format!("labeler.{}", cfg.domain),
            "displayName": "Open Campus 校园标识服务",
            "description": "标识镜像账号来源、已迁移老用户与同步帖状态",
            "labels": [],
            "createdAt": now
        },
        "policies": {
            "labelValues": values,
            "labelValueDefinitions": defs
        },
        "likeCount": 0,
        "indexedAt": now,
        "labels": []
    })
}

fn label_def(identifier: &str, name: &str, description: &str) -> Value {
    let alert = matches!(identifier, LABEL_SCAM | LABEL_TAKEDOWN);
    json!({
        "identifier": identifier,
        "severity": if alert { "alert" } else { "inform" },
        "blurs": if alert { "content" } else { "none" },
        "defaultSetting": "warn",
        "adultOnly": false,
        "locales": [
            {
                "lang": "zh-Hans",
                "name": name,
                "description": description
            },
            {
                "lang": "en",
                "name": name,
                "description": description
            }
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labeler_service_view_has_canonical_cid() {
        let cfg = Config::from_env();
        let view = build_labeler_service_view(&cfg);
        let cid = view["cid"].as_str().unwrap();
        assert!(
            crate::cid::is_valid_cid_v1_raw(cid),
            "labeler view has invalid CID: {cid}"
        );
    }
}
