use crate::{
    auth::{normalize_handle, validate_handle, validate_handle_syntax},
    config::Config,
    plc::{build_service_did_doc, resolve_plc_did_doc},
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/xrpc/com.atproto.identity.resolveDid", get(resolve_did))
        .route(
            "/xrpc/com.atproto.identity.resolveIdentity",
            get(resolve_identity),
        )
        .route(
            "/xrpc/com.atproto.temp.checkHandleAvailability",
            get(check_handle_availability),
        )
}

pub(in crate::xrpc) fn handle_taken(
    conn: &Connection,
    handle: &str,
    except: Option<&str>,
) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM users WHERE lower(handle) = lower(?1) AND (?2 IS NULL OR did != ?2)
            UNION ALL
            SELECT 1 FROM handle_aliases WHERE lower(old_handle) = lower(?1) AND (?2 IS NULL OR did != ?2)
        )",
        params![handle, except],
        |row| row.get(0),
    )
}

pub(super) fn handle_did(
    conn: &Connection,
    config: &Config,
    handle: &str,
) -> rusqlite::Result<Option<String>> {
    let handle = normalize_handle(handle, &config.domain);
    if handle == config.service_handle() {
        return Ok(Some(config.service_did.clone()));
    }
    conn.query_row(
        "SELECT COALESCE(merged_into_did, did) FROM users WHERE lower(handle) = ?1
         UNION ALL
         SELECT did FROM handle_aliases WHERE lower(old_handle) = ?1
         LIMIT 1",
        [handle],
        |row| row.get(0),
    )
    .optional()
}

pub(in crate::xrpc) fn local_did_doc(
    conn: &Connection,
    config: &Config,
    did: &str,
) -> Option<Value> {
    if did == config.service_did {
        return Some(build_service_did_doc(config));
    }
    resolve_plc_did_doc(conn, config, did)
}

pub(in crate::xrpc) fn verified_handle(
    conn: &Connection,
    config: &Config,
    did: &str,
    doc: &Value,
) -> rusqlite::Result<Option<String>> {
    let Some(aka) = doc.get("alsoKnownAs").and_then(Value::as_array) else {
        return Ok(None);
    };
    for handle in aka
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|uri| uri.strip_prefix("at://"))
        .filter(|handle| validate_handle_syntax(handle).is_ok())
    {
        if handle_did(conn, config, handle)?.as_deref() == Some(did) {
            return Ok(Some(handle.to_owned()));
        }
    }
    Ok(None)
}

#[derive(Debug, Deserialize)]
pub struct ResolveHandleQuery {
    pub handle: String,
}

pub async fn resolve_handle(
    State(state): State<AppState>,
    Query(query): Query<ResolveHandleQuery>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .read(move |conn| {
            let did =
                handle_did(conn, &state.config, &query.handle)?.ok_or_else(handle_not_found)?;
            Ok(Json(json!({ "did": did })))
        })
        .await
}

fn handle_not_found() -> XrpcError {
    XrpcError::bad_request_with_code("HandleNotFound", "Unable to resolve handle")
}

fn did_not_found() -> XrpcError {
    XrpcError::bad_request_with_code("DidNotFound", "Unable to resolve DID")
}

#[derive(Deserialize)]
struct ResolveDidQuery {
    did: String,
}

async fn resolve_did(
    State(state): State<AppState>,
    Query(query): Query<ResolveDidQuery>,
) -> XrpcResult<Json<Value>> {
    if !crate::xrpc::record_uri::valid_did(&query.did) {
        return Err(XrpcError::bad_request("Invalid DID"));
    }
    state
        .db
        .read(move |conn| {
            let doc = local_did_doc(conn, &state.config, &query.did).ok_or_else(did_not_found)?;
            Ok(Json(json!({ "didDoc": doc })))
        })
        .await
}

#[derive(Deserialize)]
struct IdentityQuery {
    identifier: String,
}

async fn resolve_identity(
    State(state): State<AppState>,
    Query(query): Query<IdentityQuery>,
) -> XrpcResult<Json<Value>> {
    state
        .db
        .read(move |conn| {
            let did = if query.identifier.starts_with("did:") {
                if !crate::xrpc::record_uri::valid_did(&query.identifier) {
                    return Err(XrpcError::bad_request("Invalid DID"));
                }
                query.identifier
            } else {
                handle_did(conn, &state.config, &query.identifier)?.ok_or_else(handle_not_found)?
            };
            let doc = local_did_doc(conn, &state.config, &did).ok_or_else(did_not_found)?;
            let handle = verified_handle(conn, &state.config, &did, &doc)?
                .unwrap_or_else(|| "handle.invalid".into());
            Ok(Json(json!({ "did": did, "handle": handle, "didDoc": doc })))
        })
        .await
}

#[derive(Deserialize)]
struct CheckHandleQuery {
    handle: String,
    email: Option<String>,
}

async fn check_handle_availability(
    State(state): State<AppState>,
    Query(query): Query<CheckHandleQuery>,
) -> XrpcResult<Json<Value>> {
    if let Some(email) = query.email {
        super::account::normalize_email(&email)?;
    }
    let handle = normalize_handle(&query.handle, &state.config.domain);
    validate_handle_syntax(&handle).map_err(XrpcError::bad_request)?;
    const NSID: &str = "com.atproto.temp.checkHandleAvailability";
    state.db.read(move |conn| {
        let domain = &state.config.domain;
        let result = if validate_handle(&handle, domain).is_ok() && !handle_taken(conn, &handle, None)? {
            json!({ "$type": concat!("com.atproto.temp.checkHandleAvailability", "#resultAvailable") })
        } else {
            let label = handle.split('.').next().expect("validated handle has a label");
            let base = &label[..label.len().min(53)];
            let mut suggestions = Vec::new();
            for i in 2..=20 {
                let mut candidate = format!("{base}-{i}.{domain}");
                if validate_handle(&candidate, domain).is_err() {
                    candidate = format!("campus-{base}-{i}.{domain}");
                }
                if validate_handle(&candidate, domain).is_ok() && !handle_taken(conn, &candidate, None)? {
                    suggestions.push(json!({ "handle": candidate, "method": "numericSuffix" }));
                    if suggestions.len() == 3 {
                        break;
                    }
                }
            }
            json!({ "$type": format!("{NSID}#resultUnavailable"), "suggestions": suggestions })
        };
        Ok(Json(json!({ "handle": handle, "result": result })))
    }).await
}
