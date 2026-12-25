use serde_json::{Value, json};
use std::collections::HashSet;

pub const SELF_LABELS_TYPE: &str = "com.atproto.label.defs#selfLabels";
pub const MAX_SELF_LABELS: usize = 10;
pub const MAX_LABEL_VAL_LEN: usize = 128;

/// System-level enforcement labels that neither authors (via selfLabels) nor
/// third-party community labelers may emit.
pub const RESERVED_SYSTEM_LABELS: &[&str] = &["!takedown", "!suspend", "!hide", "!no-promote"];

/// Validate ATProto label value identifier syntax:
/// optional leading `!` followed by 1..=128 bytes of lowercase ASCII letters, digits, or `-`.
pub fn is_valid_label_val(val: &str) -> bool {
    if val.is_empty() || val.len() > MAX_LABEL_VAL_LEN {
        return false;
    }
    let body = val.strip_prefix('!').unwrap_or(val);
    !body.is_empty()
        && body
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `val` is allowed as an author self-label.
/// Matches Bluesky AppView rules: `!`-prefixed system values are restricted to
/// `!warn` and `!no-unauthenticated`.
pub fn is_allowed_self_label_val(val: &str) -> bool {
    if !is_valid_label_val(val) {
        return false;
    }
    if val.starts_with('!') {
        return matches!(val, "!warn" | "!no-unauthenticated");
    }
    true
}

/// Validate an optional `record["labels"]` field (`com.atproto.label.defs#selfLabels`).
pub fn validate_self_labels(record: &Value) -> Result<(), &'static str> {
    let Some(labels) = record.get("labels") else {
        return Ok(());
    };
    if labels.is_null() {
        return Ok(());
    }
    let Some(obj) = labels.as_object() else {
        return Err("Invalid labels object");
    };
    if obj.get("$type").and_then(Value::as_str) != Some(SELF_LABELS_TYPE) {
        return Err("Unsupported labels $type");
    }
    let Some(values) = obj.get("values").and_then(Value::as_array) else {
        return Err("labels.values must be an array");
    };
    if values.len() > MAX_SELF_LABELS {
        return Err("Too many self-labels (maximum 10)");
    }
    for entry in values {
        let Some(val) = entry.get("val").and_then(Value::as_str) else {
            return Err("Each self-label must have a string val");
        };
        if !is_allowed_self_label_val(val) {
            return Err("Invalid or disallowed self-label value");
        }
    }
    Ok(())
}

/// Extract valid author self-labels from a stored record JSON and render them as
/// ATProto `com.atproto.label.defs#label` entries with `src = author_did`.
pub fn extract_self_labels(
    record: &Value,
    author_did: &str,
    uri: &str,
    cid: Option<&str>,
    cts: &str,
) -> Vec<Value> {
    let Some(labels) = record.get("labels").and_then(Value::as_object) else {
        return Vec::new();
    };
    if labels.get("$type").and_then(Value::as_str) != Some(SELF_LABELS_TYPE) {
        return Vec::new();
    }
    let Some(values) = labels.get("values").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in values {
        let Some(val) = entry.get("val").and_then(Value::as_str) else {
            continue;
        };
        if !is_allowed_self_label_val(val) || !seen.insert(val) {
            continue;
        }
        let mut obj = json!({
            "ver": 1,
            "src": author_did,
            "uri": uri,
            "val": val,
            "cts": cts,
        });
        if let Some(cid) = cid {
            obj["cid"] = json!(cid);
        }
        out.push(obj);
        if out.len() >= MAX_SELF_LABELS {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_allowed_and_rejects_disallowed_self_labels() {
        let valid = json!({
            "labels": {
                "$type": SELF_LABELS_TYPE,
                "values": [
                    { "val": "bot" },
                    { "val": "!no-unauthenticated" },
                    { "val": "porn" },
                    { "val": "graphic-media" },
                    { "val": "!warn" }
                ]
            }
        });
        assert!(validate_self_labels(&valid).is_ok());
        assert!(validate_self_labels(&json!({})).is_ok());

        for bad in [
            "!takedown",
            "!hide",
            "!suspend",
            "!no-promote",
            "UPPER",
            "",
            "bad space",
        ] {
            let rec = json!({
                "labels": {
                    "$type": SELF_LABELS_TYPE,
                    "values": [{ "val": bad }]
                }
            });
            assert!(
                validate_self_labels(&rec).is_err(),
                "expected rejection for {bad:?}"
            );
        }

        let too_many = json!({
            "labels": {
                "$type": SELF_LABELS_TYPE,
                "values": (0..11).map(|i| json!({ "val": format!("tag-{i}") })).collect::<Vec<_>>()
            }
        });
        assert!(validate_self_labels(&too_many).is_err());

        let too_long = json!({
            "labels": {
                "$type": SELF_LABELS_TYPE,
                "values": [{ "val": "a".repeat(129) }]
            }
        });
        assert!(validate_self_labels(&too_long).is_err());

        let wrong_type = json!({
            "labels": {
                "$type": "com.example.other",
                "values": [{ "val": "bot" }]
            }
        });
        assert!(validate_self_labels(&wrong_type).is_err());
    }

    #[test]
    fn extracts_deduplicated_self_labels_with_author_src() {
        let rec = json!({
            "labels": {
                "$type": SELF_LABELS_TYPE,
                "values": [
                    { "val": "porn" },
                    { "val": "porn" },
                    { "val": "!takedown" },
                    { "val": "!warn" }
                ]
            }
        });
        let extracted = extract_self_labels(
            &rec,
            "did:plc:alice",
            "at://did:plc:alice/app.bsky.feed.post/abc",
            Some("bafy123"),
            "2026-12-25T00:00:00Z",
        );
        assert_eq!(extracted.len(), 2);
        assert_eq!(extracted[0]["src"], "did:plc:alice");
        assert_eq!(extracted[0]["val"], "porn");
        assert_eq!(extracted[0]["cid"], "bafy123");
        assert_eq!(extracted[1]["val"], "!warn");
    }
}
