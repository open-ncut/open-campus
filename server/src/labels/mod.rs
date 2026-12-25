mod context;
mod self_labels;
mod service;

pub use campus_core::labels::{
    LABEL_ANON_MIRROR, LABEL_MIGRATED_DLXY, LABEL_MIGRATED_XYM, LABEL_MIRROR_DLXY,
    LABEL_MIRROR_XYM, LABEL_SYNCED, LABEL_SYNCED_DLXY, LABEL_SYNCED_XYM,
    migrated_label_for_platform, mirror_label_for_platform,
};
pub use context::{AcceptedLabelers, MAX_ACCEPTED_LABELERS, parse_accept_labelers_headers};
pub(crate) use context::{
    accept_labelers_middleware, current_accepted_labelers, effective_labeler_dids,
    scope_blocking_accepted_labelers,
};
pub use self_labels::{
    MAX_LABEL_VAL_LEN, MAX_SELF_LABELS, RESERVED_SYSTEM_LABELS, SELF_LABELS_TYPE,
    extract_self_labels, is_allowed_self_label_val, is_valid_label_val, validate_self_labels,
};
pub use service::{
    LABELER_SERVICE_COLLECTION, MAX_LABELER_POLICIES, TrustedLabelerEntry, add_trusted_labeler,
    add_trusted_labeler_conn, is_active_labeler, is_trusted_labeler, list_trusted_labelers,
    list_trusted_labelers_conn, remove_trusted_labeler, remove_trusted_labeler_conn,
};
pub(crate) use service::{
    declared_label_values, ensure_trusted_labeler, labeler_service_view,
    validate_labeler_service_record,
};

use crate::config::Config;
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params, types::Value as SqlValue};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const LABEL_SPAM: &str = "spam";
pub const LABEL_SCAM: &str = "scam";
pub const LABEL_EXPIRED: &str = "expired";
pub const LABEL_TAKEDOWN: &str = "takedown";

pub fn emit_label(
    conn: &Connection,
    cfg: &Config,
    uri: &str,
    cid: Option<&str>,
    val: &str,
) -> rusqlite::Result<()> {
    let now = Utc::now().to_rfc3339();
    campus_core::labels::emit_label(conn, &cfg.labeler_did(), uri, cid, val, &now).map(|_| ())
}

pub fn negate_label(conn: &Connection, cfg: &Config, uri: &str, val: &str) -> rusqlite::Result<()> {
    let now = Utc::now().to_rfc3339();
    campus_core::labels::negate_label(conn, &cfg.labeler_did(), uri, val, &now).map(|_| ())
}

/// Append a label event (supporting optional `exp`) when the latest state for
/// `(src_did, uri, val)` differs in `neg`, `cid`, or `exp`.
#[allow(clippy::too_many_arguments)]
pub fn set_label_with_exp(
    conn: &Connection,
    src_did: &str,
    uri: &str,
    cid: Option<&str>,
    val: &str,
    negate: bool,
    exp: Option<&str>,
    now: &str,
) -> rusqlite::Result<bool> {
    let neg_int = i64::from(negate);
    let latest: Option<(i64, Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT neg, cid, exp FROM labels
             WHERE src_did = ?1 AND uri = ?2 AND val = ?3
             ORDER BY seq DESC LIMIT 1",
            params![src_did, uri, val],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;

    let already_same = match latest {
        Some((prev_neg, prev_cid, prev_exp)) => {
            if negate {
                prev_neg == 1
            } else {
                prev_neg == 0 && prev_cid.as_deref() == cid && prev_exp.as_deref() == exp
            }
        }
        None => negate,
    };
    if already_same {
        return Ok(false);
    }

    conn.execute(
        "INSERT INTO labels (src_did, uri, cid, val, neg, created_at, exp)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![src_did, uri, cid, val, neg_int, now, exp],
    )?;
    Ok(true)
}

type LabelRecord = (
    String,
    String,
    Option<String>,
    String,
    i64,
    String,
    Option<String>,
);

fn is_expired(exp: Option<&str>, now: DateTime<Utc>) -> bool {
    exp.and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .is_some_and(|dt| dt.with_timezone(&Utc) <= now)
}

fn reduce_active_labels(rows: Vec<LabelRecord>) -> Vec<Value> {
    let now = Utc::now();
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
        .filter(|rec| rec.4 == 0 && !is_expired(rec.6.as_deref(), now))
        .map(|(src, uri, cid, val, _neg, cts, exp)| {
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
            if let Some(e) = exp {
                obj["exp"] = json!(e);
            }
            obj
        })
        .collect()
}

/// Return currently active ATProto `com.atproto.label.defs#label` entries for a URI/DID
/// filtered to the given labeler `sources`.
pub fn get_active_labels_for_sources(
    conn: &Connection,
    uri: &str,
    sources: &[String],
) -> Vec<Value> {
    if sources.is_empty() {
        return Vec::new();
    }
    let placeholders = (0..sources.len())
        .map(|i| format!("?{}", i + 2))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT src_did, uri, cid, val, neg, created_at, exp
         FROM labels
         WHERE uri = ?1 AND src_did IN ({placeholders})
         ORDER BY seq ASC"
    );
    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    let mut bound: Vec<SqlValue> = Vec::with_capacity(1 + sources.len());
    bound.push(SqlValue::Text(uri.to_owned()));
    for src in sources {
        bound.push(SqlValue::Text(src.clone()));
    }
    let rows: Vec<LabelRecord> = stmt
        .query_map(rusqlite::params_from_iter(bound), |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })
        .ok()
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default();

    reduce_active_labels(rows)
}

/// Return active labels emitted by a single specific labeler DID (used by admin moderation).
pub fn get_labeler_active_labels(conn: &Connection, uri: &str, labeler_did: &str) -> Vec<Value> {
    get_active_labels_for_sources(conn, uri, &[labeler_did.to_owned()])
}

/// Return active labels for AppView hydration using the default campus labeler plus
/// any labelers requested via `atproto-accept-labelers`.
pub fn get_view_labels(conn: &Connection, cfg: &Config, uri: &str) -> Vec<Value> {
    let sources = effective_labeler_dids(cfg);
    get_active_labels_for_sources(conn, uri, &sources)
}

/// Return currently active ATProto `com.atproto.label.defs#label` entries across all sources.
pub fn get_active_labels(conn: &Connection, uri: &str) -> Vec<Value> {
    let mut stmt = match conn.prepare(
        "SELECT src_did, uri, cid, val, neg, created_at, exp
         FROM labels
         WHERE uri = ?1
         ORDER BY seq ASC",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };

    let rows: Vec<LabelRecord> = stmt
        .query_map(params![uri], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })
        .ok()
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default();

    reduce_active_labels(rows)
}

const LABELS: &[(&str, &str, &str)] = &[
    (LABEL_MIRROR_DLXY, "哆啦校圈", "同步自哆啦校圈的账号。"),
    (LABEL_MIRROR_XYM, "校园喵", "同步自校园喵的账号。"),
    (LABEL_ANON_MIRROR, "匿名帖", "同步自旧平台的匿名发帖内容。"),
    (LABEL_MIGRATED_DLXY, "哆啦校圈", "已关联哆啦校圈账号。"),
    (LABEL_MIGRATED_XYM, "校园喵", "已关联校园喵账号。"),
    (LABEL_SYNCED, "外部同步", "同步自外部校园平台的内容"),
    (LABEL_SYNCED_DLXY, "哆啦校圈", "同步自哆啦校圈的内容。"),
    (LABEL_SYNCED_XYM, "校园喵", "同步自校园喵的内容。"),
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
            "description": "Open Campus 校园内容标识服务",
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

fn is_silent_origin_label(identifier: &str) -> bool {
    matches!(
        identifier,
        LABEL_MIRROR_DLXY
            | LABEL_MIRROR_XYM
            | LABEL_ANON_MIRROR
            | LABEL_MIGRATED_DLXY
            | LABEL_MIGRATED_XYM
            | LABEL_SYNCED
            | LABEL_SYNCED_DLXY
            | LABEL_SYNCED_XYM
    )
}

fn label_def(identifier: &str, name: &str, description: &str) -> Value {
    let alert = matches!(identifier, LABEL_SCAM | LABEL_TAKEDOWN);
    let silent = is_silent_origin_label(identifier);
    json!({
        "identifier": identifier,
        "severity": if alert { "alert" } else if silent { "none" } else { "inform" },
        "blurs": if alert { "content" } else { "none" },
        "defaultSetting": if silent { "ignore" } else { "warn" },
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

    #[test]
    fn origin_labels_are_silent_and_claim_free() {
        let cfg = Config::from_env();
        let view = build_labeler_service_view(&cfg);
        let defs = view["policies"]["labelValueDefinitions"]
            .as_array()
            .unwrap();
        for def in defs {
            let id = def["identifier"].as_str().unwrap();
            let locales = def["locales"].as_array().unwrap();
            for locale in locales {
                let name = locale["name"].as_str().unwrap();
                let desc = locale["description"].as_str().unwrap();
                assert!(!name.contains("认领"), "label {id} name mentions claim");
                assert!(!desc.contains("认领"), "label {id} desc mentions claim");
            }
            if is_silent_origin_label(id) {
                assert_eq!(
                    def["severity"], "none",
                    "origin label {id} should be silent"
                );
                assert_eq!(
                    def["defaultSetting"], "ignore",
                    "origin label {id} should default to ignore"
                );
            } else {
                assert_eq!(
                    def["defaultSetting"], "warn",
                    "moderation label {id} should default to warn"
                );
            }
        }
    }
}
