use crate::{
    auth::{AuthViewer, OptionalViewer},
    labels::{
        RESERVED_SYSTEM_LABELS, add_trusted_labeler_conn, declared_label_values,
        ensure_trusted_labeler, get_labeler_active_labels, is_valid_label_val,
        labeler_service_view, list_trusted_labelers_conn, remove_trusted_labeler_conn,
        set_label_with_exp,
    },
    state::AppState,
    views::try_resolve_at_uri,
    xrpc::{XrpcError, XrpcResult, actor::parse_multi_param, record_uri},
};
use axum::{
    Json,
    extract::{Path, RawQuery, State},
};
use chrono::{DateTime, Utc};
use rusqlite::{params, types::Value as SqlValue};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

const MAX_SERVICES_DIDS: usize = 50;
const MAX_QUERY_PATTERNS: usize = 50;
const MAX_QUERY_SOURCES: usize = 50;
const MAX_QUERY_LIMIT: usize = 250;
const DEFAULT_QUERY_LIMIT: usize = 50;
const MAX_EMIT_OPS: usize = 20;

fn parse_single_param(raw: Option<&str>, key: &str) -> Option<String> {
    parse_multi_param(raw, key).into_iter().next()
}

fn parse_bool_param(raw: Option<&str>, key: &str) -> Option<bool> {
    let val = parse_single_param(raw, key)?;
    match val.trim().to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

pub async fn get_services(
    State(state): State<AppState>,
    OptionalViewer(viewer): OptionalViewer,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let mut dids = Vec::new();
    let mut seen = HashSet::new();
    for did in parse_multi_param(raw.as_deref(), "dids") {
        if seen.insert(did.clone()) {
            dids.push(did);
            if dids.len() >= MAX_SERVICES_DIDS {
                break;
            }
        }
    }
    let detailed_param = parse_bool_param(raw.as_deref(), "detailed");
    let cfg = state.config.clone();

    let views = state
        .db
        .read(move |conn| {
            if dids.is_empty() {
                let detailed = detailed_param.unwrap_or(true);
                let mut views = Vec::new();
                if let Some(view) = labeler_service_view(
                    conn,
                    &cfg,
                    &cfg.labeler_did(),
                    viewer.as_deref(),
                    detailed,
                )? {
                    views.push(view);
                }
                return Ok(views);
            }

            let detailed = detailed_param.unwrap_or(false);
            let mut views = Vec::new();
            for did in &dids {
                if let Some(view) =
                    labeler_service_view(conn, &cfg, did, viewer.as_deref(), detailed)?
                {
                    views.push(view);
                }
            }
            Ok(views)
        })
        .await?;

    Ok(Json(json!({ "views": views })))
}

pub async fn query_labels(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let patterns: Vec<String> = parse_multi_param(raw.as_deref(), "uriPatterns")
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .take(MAX_QUERY_PATTERNS)
        .collect();
    if patterns.is_empty() {
        return Err(XrpcError::bad_request("uriPatterns is required"));
    }

    let sources: Vec<String> = parse_multi_param(raw.as_deref(), "sources")
        .into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .take(MAX_QUERY_SOURCES)
        .collect();
    for src in &sources {
        if !record_uri::valid_did(src) {
            return Err(XrpcError::bad_request(format!("Invalid source DID: {src}")));
        }
    }

    let limit = match parse_single_param(raw.as_deref(), "limit") {
        Some(raw_limit) => {
            let parsed = raw_limit
                .parse::<usize>()
                .map_err(|_| XrpcError::bad_request("Invalid limit"))?;
            if !(1..=MAX_QUERY_LIMIT).contains(&parsed) {
                return Err(XrpcError::bad_request("limit must be between 1 and 250"));
            }
            parsed
        }
        None => DEFAULT_QUERY_LIMIT,
    };

    let cursor_seq: Option<i64> = match parse_single_param(raw.as_deref(), "cursor") {
        Some(raw_cursor) => {
            let parsed = raw_cursor
                .parse::<i64>()
                .map_err(|_| XrpcError::bad_request("Invalid cursor"))?;
            if parsed < 0 {
                return Err(XrpcError::bad_request("Invalid cursor"));
            }
            Some(parsed)
        }
        None => None,
    };

    state
        .db
        .read(move |conn| {
            let mut clauses: Vec<String> = Vec::new();
            let mut bound: Vec<SqlValue> = Vec::new();

            if let Some(seq) = cursor_seq {
                bound.push(SqlValue::Integer(seq));
                clauses.push(format!("seq > ?{}", bound.len()));
            }

            if !sources.is_empty() {
                let mut ph = Vec::with_capacity(sources.len());
                for src in sources {
                    bound.push(SqlValue::Text(src));
                    ph.push(format!("?{}", bound.len()));
                }
                clauses.push(format!("src_did IN ({})", ph.join(", ")));
            }

            let match_all = patterns.iter().any(|p| p == "*");
            if !match_all {
                let mut uri_ors = Vec::with_capacity(patterns.len());
                for pat in patterns {
                    if let Some(prefix) = pat.strip_suffix('*') {
                        bound.push(SqlValue::Text(prefix.to_owned()));
                        let idx = bound.len();
                        uri_ors.push(format!("substr(uri, 1, length(?{idx})) = ?{idx}"));
                    } else {
                        bound.push(SqlValue::Text(pat));
                        uri_ors.push(format!("uri = ?{}", bound.len()));
                    }
                }
                clauses.push(format!("({})", uri_ors.join(" OR ")));
            }

            let where_sql = if clauses.is_empty() {
                String::new()
            } else {
                format!("WHERE {}", clauses.join(" AND "))
            };

            bound.push(SqlValue::Integer((limit + 1) as i64));
            let limit_idx = bound.len();
            let sql = format!(
                "SELECT seq, src_did, uri, cid, val, neg, created_at, exp
                 FROM labels
                 {where_sql}
                 ORDER BY seq ASC
                 LIMIT ?{limit_idx}"
            );

            let mut stmt = conn.prepare(&sql)?;
            let mut rows: Vec<(i64, Value)> = stmt
                .query_map(rusqlite::params_from_iter(bound), |r| {
                    let seq: i64 = r.get(0)?;
                    let src: String = r.get(1)?;
                    let uri: String = r.get(2)?;
                    let cid: Option<String> = r.get(3)?;
                    let val: String = r.get(4)?;
                    let neg: i64 = r.get(5)?;
                    let cts: String = r.get(6)?;
                    let exp: Option<String> = r.get(7)?;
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
                    if neg != 0 {
                        obj["neg"] = json!(true);
                    }
                    if let Some(e) = exp {
                        obj["exp"] = json!(e);
                    }
                    Ok((seq, obj))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let next_cursor = if rows.len() > limit {
                rows.truncate(limit);
                rows.last().map(|(seq, _)| seq.to_string())
            } else {
                None
            };
            let labels: Vec<Value> = rows.into_iter().map(|(_, obj)| obj).collect();
            let mut out = json!({ "labels": labels });
            if let Some(cursor) = next_cursor {
                out["cursor"] = json!(cursor);
            }
            Ok(Json(out))
        })
        .await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmitLabelsInput {
    pub subject: String,
    pub cid: Option<String>,
    #[serde(default)]
    pub create_label_vals: Vec<String>,
    #[serde(default)]
    pub negate_label_vals: Vec<String>,
    pub exp: Option<String>,
}

pub async fn emit_labels(
    State(state): State<AppState>,
    AuthViewer(labeler_did): AuthViewer,
    Json(body): Json<EmitLabelsInput>,
) -> XrpcResult<Json<Value>> {
    let total_ops = body.create_label_vals.len() + body.negate_label_vals.len();
    if total_ops == 0 {
        return Err(XrpcError::bad_request(
            "At least one createLabelVals or negateLabelVals entry is required",
        ));
    }
    if total_ops > MAX_EMIT_OPS {
        return Err(XrpcError::bad_request(
            "Too many label operations in a single request (maximum 20)",
        ));
    }

    let exp = match body.exp.as_deref() {
        Some(raw) => {
            let parsed = DateTime::parse_from_rfc3339(raw)
                .map_err(|_| XrpcError::bad_request("Invalid exp timestamp"))?
                .with_timezone(&Utc);
            if parsed <= Utc::now() {
                return Err(XrpcError::bad_request(
                    "exp timestamp must be in the future",
                ));
            }
            Some(parsed.to_rfc3339())
        }
        None => None,
    };

    let create_set: HashSet<&str> = body.create_label_vals.iter().map(String::as_str).collect();
    for val in &body.negate_label_vals {
        if create_set.contains(val.as_str()) {
            return Err(XrpcError::bad_request(format!(
                "Label cannot be both created and negated in one call: {val}"
            )));
        }
    }

    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            ensure_trusted_labeler(&tx, &labeler_did)?;
            let declared: HashSet<String> = declared_label_values(&tx, &labeler_did)?
                .into_iter()
                .collect();

            let subject = if record_uri::valid_did(&body.subject) {
                body.subject.clone()
            } else {
                record_uri::collection(&body.subject)?;
                try_resolve_at_uri(&tx, &body.subject)?
            };

            for val in body
                .create_label_vals
                .iter()
                .chain(body.negate_label_vals.iter())
            {
                if !is_valid_label_val(val) || RESERVED_SYSTEM_LABELS.contains(&val.as_str()) {
                    return Err(XrpcError::bad_request(format!(
                        "Invalid or reserved label value: {val}"
                    )));
                }
                if !declared.contains(val) {
                    return Err(XrpcError::bad_request(format!(
                        "Label value is not declared in labeler service policies: {val}"
                    )));
                }
            }

            let now = Utc::now().to_rfc3339();
            for val in &body.create_label_vals {
                let changed = set_label_with_exp(
                    &tx,
                    &labeler_did,
                    &subject,
                    body.cid.as_deref(),
                    val,
                    false,
                    exp.as_deref(),
                    &now,
                )?;
                if changed {
                    let details = json!({ "cid": body.cid, "exp": exp }).to_string();
                    tx.execute(
                        "INSERT INTO labeler_audit_log (action, labeler_did, target, label, actor, details_json, created_at)
                         VALUES ('emit-label', ?1, ?2, ?3, ?1, ?4, ?5)",
                        params![labeler_did, subject, val, details, now],
                    )?;
                }
            }
            for val in &body.negate_label_vals {
                let changed = set_label_with_exp(
                    &tx,
                    &labeler_did,
                    &subject,
                    None,
                    val,
                    true,
                    None,
                    &now,
                )?;
                if changed {
                    tx.execute(
                        "INSERT INTO labeler_audit_log (action, labeler_did, target, label, actor, details_json, created_at)
                         VALUES ('negate-label', ?1, ?2, ?3, ?1, '{}', ?4)",
                        params![labeler_did, subject, val, now],
                    )?;
                }
            }

            let active = get_labeler_active_labels(&tx, &subject, &labeler_did);
            tx.commit()?;
            Ok(Json(json!({ "labels": active })))
        })
        .await
}

pub async fn admin_list_labelers(State(state): State<AppState>) -> XrpcResult<Json<Value>> {
    let labelers = state
        .db
        .read(|conn| Ok(list_trusted_labelers_conn(conn)?))
        .await?;
    Ok(Json(json!({ "labelers": labelers })))
}

#[derive(Debug, Deserialize)]
pub struct AdminAddLabelerInput {
    pub did: String,
    pub note: Option<String>,
}

pub async fn admin_add_labeler(
    State(state): State<AppState>,
    Json(body): Json<AdminAddLabelerInput>,
) -> XrpcResult<Json<Value>> {
    if !record_uri::valid_did(&body.did) {
        return Err(XrpcError::bad_request("Invalid DID"));
    }
    let did = body.did.clone();
    let note = body.note.clone();
    let handle = state
        .db
        .write(move |conn| {
            add_trusted_labeler_conn(conn, &did, note.as_deref(), "token")
                .map_err(XrpcError::bad_request)
        })
        .await?;
    Ok(Json(json!({
        "did": body.did,
        "handle": handle,
        "note": body.note,
    })))
}

pub async fn admin_remove_labeler(
    State(state): State<AppState>,
    Path(did): Path<String>,
) -> XrpcResult<Json<Value>> {
    let target = did.clone();
    state
        .db
        .write(move |conn| {
            remove_trusted_labeler_conn(conn, &target, "token").map_err(|msg| {
                if msg.starts_with("trusted labeler not found:") {
                    XrpcError::not_found(msg)
                } else {
                    XrpcError::bad_request(msg)
                }
            })
        })
        .await?;
    Ok(Json(json!({ "removed": did })))
}
