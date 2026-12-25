use super::{
    RESERVED_SYSTEM_LABELS, build_labeler_service_view, extract_self_labels, get_view_labels,
    is_valid_label_val, validate_self_labels,
};
use crate::{
    account_state::{ACTIVE_LOCAL_USER_SQL, ensure_active_local_user_handle},
    config::Config,
    db::Db,
    error::{AppError, AppResult},
    views::{build_profile_basic, row_to_user},
    xrpc::auxiliary,
};
use axum::http::StatusCode;
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Value, json};

pub const LABELER_SERVICE_COLLECTION: &str = "app.bsky.labeler.service";
pub const MAX_LABELER_POLICIES: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedLabelerEntry {
    pub did: String,
    pub handle: String,
    pub note: Option<String>,
    pub has_service_record: bool,
    pub created_at: String,
    pub created_by: Option<String>,
}

pub fn is_trusted_labeler(conn: &Connection, did: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM trusted_labelers WHERE did = ?1)",
        params![did],
        |row| row.get(0),
    )
}

pub(crate) fn ensure_trusted_labeler(conn: &Connection, did: &str) -> AppResult<()> {
    if !is_trusted_labeler(conn, did)? {
        return Err(AppError::new(
            StatusCode::FORBIDDEN,
            "NotTrustedLabeler",
            "Account is not an authorized labeler",
        ));
    }
    Ok(())
}

pub fn is_active_labeler(conn: &Connection, cfg: &Config, did: &str) -> rusqlite::Result<bool> {
    if did == cfg.labeler_did() {
        return Ok(true);
    }
    conn.query_row(
        &format!(
            "SELECT EXISTS(
                SELECT 1
                FROM trusted_labelers tl
                JOIN users u ON u.did = tl.did
                JOIN aux_records ar ON ar.author_did = tl.did
                 AND ar.collection = ?2 AND ar.rkey = 'self'
                WHERE tl.did = ?1 AND {ACTIVE_LOCAL_USER_SQL}
            )"
        ),
        params![did, LABELER_SERVICE_COLLECTION],
        |row| row.get(0),
    )
}

pub(crate) fn validate_labeler_service_record(rkey: &str, record: &Value) -> AppResult<()> {
    if rkey != "self" {
        return Err(AppError::bad_request(
            "Labeler service record key must be self",
        ));
    }
    validate_self_labels(record).map_err(AppError::bad_request)?;

    let policies = record
        .get("policies")
        .and_then(Value::as_object)
        .ok_or_else(|| AppError::bad_request("Labeler service requires policies object"))?;

    let label_values = policies
        .get("labelValues")
        .and_then(Value::as_array)
        .ok_or_else(|| AppError::bad_request("policies.labelValues must be an array"))?;
    if label_values.len() > MAX_LABELER_POLICIES {
        return Err(AppError::bad_request(
            "policies.labelValues exceeds maximum of 100",
        ));
    }
    for val in label_values {
        let Some(s) = val.as_str() else {
            return Err(AppError::bad_request(
                "policies.labelValues entries must be strings",
            ));
        };
        if !is_valid_label_val(s) || RESERVED_SYSTEM_LABELS.contains(&s) {
            return Err(AppError::bad_request(format!(
                "Invalid or reserved label value in policies: {s}"
            )));
        }
    }

    if let Some(defs) = policies.get("labelValueDefinitions") {
        let Some(arr) = defs.as_array() else {
            return Err(AppError::bad_request(
                "policies.labelValueDefinitions must be an array",
            ));
        };
        if arr.len() > MAX_LABELER_POLICIES {
            return Err(AppError::bad_request(
                "policies.labelValueDefinitions exceeds maximum of 100",
            ));
        }
        for def in arr {
            validate_label_value_definition(def)?;
        }
    }

    for field in ["reasonTypes", "subjectTypes", "subjectCollections"] {
        if let Some(arr) = record.get(field) {
            let Some(items) = arr.as_array() else {
                return Err(AppError::bad_request(format!("{field} must be an array")));
            };
            if items.len() > 50 || !items.iter().all(Value::is_string) {
                return Err(AppError::bad_request(format!(
                    "Invalid {field} entries in labeler service record"
                )));
            }
        }
    }

    Ok(())
}

fn validate_label_value_definition(def: &Value) -> AppResult<()> {
    let Some(obj) = def.as_object() else {
        return Err(AppError::bad_request(
            "labelValueDefinitions entries must be objects",
        ));
    };
    let Some(id) = obj.get("identifier").and_then(Value::as_str) else {
        return Err(AppError::bad_request(
            "labelValueDefinition requires identifier",
        ));
    };
    if id.starts_with('!') || !is_valid_label_val(id) {
        return Err(AppError::bad_request(format!(
            "Invalid labelValueDefinition identifier: {id}"
        )));
    }
    if !matches!(
        obj.get("severity").and_then(Value::as_str),
        Some("inform" | "alert" | "none")
    ) {
        return Err(AppError::bad_request(
            "labelValueDefinition severity must be inform, alert, or none",
        ));
    }
    if !matches!(
        obj.get("blurs").and_then(Value::as_str),
        Some("content" | "media" | "none")
    ) {
        return Err(AppError::bad_request(
            "labelValueDefinition blurs must be content, media, or none",
        ));
    }
    let Some(locales) = obj.get("locales").and_then(Value::as_array) else {
        return Err(AppError::bad_request(
            "labelValueDefinition requires locales array",
        ));
    };
    if locales.is_empty() || locales.len() > 50 {
        return Err(AppError::bad_request(
            "labelValueDefinition locales must contain 1..=50 entries",
        ));
    }
    for locale in locales {
        let valid = locale.get("lang").and_then(Value::as_str).is_some()
            && locale.get("name").and_then(Value::as_str).is_some()
            && locale.get("description").and_then(Value::as_str).is_some();
        if !valid {
            return Err(AppError::bad_request(
                "Each labelValueDefinition locale requires lang, name, and description",
            ));
        }
    }
    Ok(())
}

pub(crate) fn declared_label_values(conn: &Connection, labeler_did: &str) -> AppResult<Vec<String>> {
    let Some((_, record)) = auxiliary::find(conn, labeler_did, LABELER_SERVICE_COLLECTION, "self")?
    else {
        return Err(AppError::bad_request(
            "Labeler has not published an app.bsky.labeler.service/self record",
        ));
    };
    let values = record
        .pointer("/policies/labelValues")
        .and_then(Value::as_array)
        .ok_or_else(|| AppError::bad_request("Labeler service record is missing policies.labelValues"))?;
    Ok(values
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect())
}

fn labeler_like_stats(
    conn: &Connection,
    uri: &str,
    viewer_did: Option<&str>,
) -> rusqlite::Result<(i64, Option<String>)> {
    let like_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM feed_likes WHERE feed_uri = ?1",
        params![uri],
        |row| row.get(0),
    )?;
    let viewer_like = viewer_did
        .and_then(|viewer| {
            conn.query_row(
                "SELECT uri FROM feed_likes WHERE feed_uri = ?1 AND user_did = ?2",
                params![uri, viewer],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
        });
    Ok((like_count, viewer_like))
}

pub(crate) fn labeler_service_view(
    conn: &Connection,
    cfg: &Config,
    did: &str,
    viewer_did: Option<&str>,
    detailed: bool,
) -> rusqlite::Result<Option<Value>> {
    let uri = format!("at://{did}/{LABELER_SERVICE_COLLECTION}/self");
    let (like_count, viewer_like) = labeler_like_stats(conn, &uri, viewer_did)?;

    if did == cfg.labeler_did() {
        let mut view = build_labeler_service_view(cfg);
        view["likeCount"] = json!(like_count);
        if let Some(like_uri) = viewer_like {
            view["viewer"] = json!({ "like": like_uri });
        }
        let labels = get_view_labels(conn, cfg, &uri);
        if !labels.is_empty() {
            view["labels"] = json!(labels);
        }
        if !detailed
            && let Some(obj) = view.as_object_mut()
        {
            obj.insert("$type".into(), json!("app.bsky.labeler.defs#labelerView"));
            obj.remove("policies");
        }
        return Ok(Some(view));
    }

    if !is_trusted_labeler(conn, did)? {
        return Ok(None);
    }
    let Some((cid, record)) = auxiliary::find(conn, did, LABELER_SERVICE_COLLECTION, "self")?
    else {
        return Ok(None);
    };
    let Some(user) = conn
        .query_row(
            &format!(
                "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at
                 FROM users WHERE did = ?1 AND {ACTIVE_LOCAL_USER_SQL}"
            ),
            params![did],
            row_to_user,
        )
        .optional()?
    else {
        return Ok(None);
    };

    let creator = build_profile_basic(conn, cfg, &user, viewer_did);
    let indexed_at = record
        .get("createdAt")
        .and_then(Value::as_str)
        .unwrap_or(&user.created_at)
        .to_owned();
    let mut labels = get_view_labels(conn, cfg, &uri);
    labels.extend(extract_self_labels(
        &record,
        did,
        &uri,
        Some(&cid),
        &indexed_at,
    ));

    let mut view = json!({
        "$type": if detailed {
            "app.bsky.labeler.defs#labelerViewDetailed"
        } else {
            "app.bsky.labeler.defs#labelerView"
        },
        "uri": uri,
        "cid": cid,
        "creator": creator,
        "likeCount": like_count,
        "indexedAt": indexed_at,
        "labels": labels,
    });
    if let Some(like_uri) = viewer_like {
        view["viewer"] = json!({ "like": like_uri });
    }
    if detailed {
        view["policies"] = record
            .get("policies")
            .cloned()
            .unwrap_or_else(|| json!({ "labelValues": [] }));
        for field in ["reasonTypes", "subjectTypes", "subjectCollections"] {
            if let Some(val) = record.get(field) {
                view[field] = val.clone();
            }
        }
    }

    Ok(Some(view))
}

pub fn list_trusted_labelers_conn(conn: &Connection) -> rusqlite::Result<Vec<TrustedLabelerEntry>> {
    let mut stmt = conn.prepare(
        "SELECT tl.did,
                COALESCE(u.handle, ''),
                tl.note,
                EXISTS(
                    SELECT 1 FROM aux_records ar
                    WHERE ar.author_did = tl.did
                      AND ar.collection = ?1
                      AND ar.rkey = 'self'
                ),
                tl.created_at,
                tl.created_by
         FROM trusted_labelers tl
         LEFT JOIN users u ON u.did = tl.did
         ORDER BY tl.created_at ASC, tl.did ASC",
    )?;
    let rows = stmt.query_map(params![LABELER_SERVICE_COLLECTION], |row| {
        Ok(TrustedLabelerEntry {
            did: row.get(0)?,
            handle: row.get(1)?,
            note: row.get(2)?,
            has_service_record: row.get(3)?,
            created_at: row.get(4)?,
            created_by: row.get(5)?,
        })
    })?;
    rows.collect()
}

pub fn list_trusted_labelers(db: &Db) -> Result<Vec<TrustedLabelerEntry>, String> {
    db.with_conn(list_trusted_labelers_conn)
        .map_err(|e| e.to_string())
}

pub fn add_trusted_labeler_conn(
    conn: &mut Connection,
    did: &str,
    note: Option<&str>,
    actor: &str,
) -> Result<String, String> {
    if actor.trim().is_empty() {
        return Err("actor must not be empty".into());
    }
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;

    let handle = ensure_active_local_user_handle(&tx, did, "trusted labeler")?;
    let now = Utc::now().to_rfc3339();
    tx.execute(
        "INSERT INTO trusted_labelers (did, note, created_at, created_by)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(did) DO UPDATE SET
             note = COALESCE(excluded.note, trusted_labelers.note),
             created_by = excluded.created_by",
        params![did, note, now, actor],
    )
    .map_err(|e| e.to_string())?;

    let details_json = json!({ "note": note }).to_string();
    tx.execute(
        "INSERT INTO labeler_audit_log (action, labeler_did, target, label, actor, details_json, created_at)
         VALUES ('trusted-labeler-add', ?1, NULL, NULL, ?2, ?3, ?4)",
        params![did, actor, details_json, now],
    )
    .map_err(|e| e.to_string())?;

    tx.commit().map_err(|e| e.to_string())?;
    Ok(handle)
}

pub fn add_trusted_labeler(
    db: &Db,
    did: &str,
    note: Option<&str>,
    actor: &str,
) -> Result<String, String> {
    db.with_conn_mut(|conn| add_trusted_labeler_conn(conn, did, note, actor))
}

pub fn remove_trusted_labeler_conn(
    conn: &mut Connection,
    did: &str,
    actor: &str,
) -> Result<(), String> {
    if actor.trim().is_empty() {
        return Err("actor must not be empty".into());
    }
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;

    let deleted = tx
        .execute("DELETE FROM trusted_labelers WHERE did = ?1", params![did])
        .map_err(|e| e.to_string())?;
    if deleted == 0 {
        return Err(format!("trusted labeler not found: {did}"));
    }

    let now = Utc::now().to_rfc3339();
    tx.execute(
        "INSERT INTO labeler_audit_log (action, labeler_did, target, label, actor, details_json, created_at)
         VALUES ('trusted-labeler-remove', ?1, NULL, NULL, ?2, '{}', ?3)",
        params![did, actor, now],
    )
    .map_err(|e| e.to_string())?;

    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn remove_trusted_labeler(db: &Db, did: &str, actor: &str) -> Result<(), String> {
    db.with_conn_mut(|conn| remove_trusted_labeler_conn(conn, did, actor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_labeler_service_record_policies() {
        let valid = json!({
            "$type": LABELER_SERVICE_COLLECTION,
            "createdAt": "2026-12-25T00:00:00Z",
            "policies": {
                "labelValues": ["campus-seller", "verified-club"],
                "labelValueDefinitions": [
                    {
                        "identifier": "campus-seller",
                        "severity": "inform",
                        "blurs": "none",
                        "locales": [
                            { "lang": "zh-Hans", "name": "认证卖家", "description": "通过二手认证" }
                        ]
                    }
                ]
            }
        });
        assert!(validate_labeler_service_record("self", &valid).is_ok());
        assert!(validate_labeler_service_record("other", &valid).is_err());

        let reserved = json!({
            "policies": { "labelValues": ["!takedown"] }
        });
        assert!(validate_labeler_service_record("self", &reserved).is_err());

        let bad_def = json!({
            "policies": {
                "labelValues": ["good"],
                "labelValueDefinitions": [
                    {
                        "identifier": "!bad",
                        "severity": "inform",
                        "blurs": "none",
                        "locales": [{ "lang": "en", "name": "x", "description": "y" }]
                    }
                ]
            }
        });
        assert!(validate_labeler_service_record("self", &bad_def).is_err());
    }
}
