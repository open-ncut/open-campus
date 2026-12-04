use super::{XrpcError, XrpcResult, record_uri::valid_did};
use crate::cid::cid_from_bytes;
use axum::http::StatusCode;
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub(super) const COLLECTION: &str = "app.bsky.graph.verification";

fn not_trusted_verifier() -> XrpcError {
    XrpcError {
        status: StatusCode::FORBIDDEN,
        error: "NotTrustedVerifier".into(),
        message: "Account is not a trusted verifier".into(),
    }
}

pub(super) fn ensure_trusted(conn: &Connection, issuer_did: &str) -> XrpcResult<()> {
    let is_trusted: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM trusted_verifiers WHERE did = ?1)",
        params![issuer_did],
        |r| r.get(0),
    )?;
    if !is_trusted {
        return Err(not_trusted_verifier());
    }
    Ok(())
}

pub(super) fn index_create(
    conn: &Connection,
    issuer_did: &str,
    rkey: &str,
    uri: &str,
    cid: &str,
    record: &Value,
    created_at: &str,
) -> XrpcResult<String> {
    ensure_trusted(conn, issuer_did)?;

    let subject_did = record
        .get("subject")
        .and_then(Value::as_str)
        .filter(|s| valid_did(s))
        .ok_or_else(|| XrpcError::bad_request("Verification subject must be a valid DID"))?;

    if subject_did == issuer_did {
        return Err(XrpcError::bad_request("Cannot verify yourself"));
    }

    let (handle_snapshot, display_name_snapshot): (String, String) = conn
        .query_row(
            "SELECT handle, COALESCE(display_name, '')
             FROM users
             WHERE did = ?1
               AND is_external = 0
               AND account_type = 'active'
               AND lifecycle_state = 'active'
               AND merged_into_did IS NULL",
            params![subject_did],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| {
            XrpcError::bad_request("Verification subject must be an active local account")
        })?;

    let inserted = conn.execute(
        "INSERT INTO verifications (uri, issuer_did, subject_did, handle_snapshot, display_name_snapshot, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT DO NOTHING",
        params![
            uri,
            issuer_did,
            subject_did,
            handle_snapshot,
            display_name_snapshot,
            created_at
        ],
    )?;
    if inserted == 0 {
        return Err(XrpcError::bad_request(
            "Verification already exists for this issuer and subject",
        ));
    }

    let record_json: String = conn
        .query_row(
            "SELECT record_json
             FROM aux_records
             WHERE author_did = ?1 AND collection = ?2 AND rkey = ?3",
            params![issuer_did, COLLECTION, rkey],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| {
            let mut value = record.clone();
            if let Some(obj) = value.as_object_mut() {
                obj.insert("$type".into(), json!(COLLECTION));
            }
            value.to_string()
        });

    conn.execute(
        "INSERT INTO notifications (recipient_did, author_did, reason, reason_subject, record_uri, record_cid, record_json, created_at)
         VALUES (?1, ?2, 'verified', NULL, ?3, ?4, ?5, ?6)",
        params![subject_did, issuer_did, uri, cid, record_json, created_at],
    )?;

    Ok(subject_did.to_owned())
}

pub(super) fn unindex_delete(
    conn: &Connection,
    issuer_did: &str,
    rkey: &str,
) -> XrpcResult<Option<String>> {
    let uri = format!("at://{issuer_did}/{COLLECTION}/{rkey}");
    let existing: Option<(String, String, String, String)> = conn
        .query_row(
            "SELECT subject_did, handle_snapshot, display_name_snapshot, created_at
             FROM verifications
             WHERE uri = ?1 AND issuer_did = ?2",
            params![uri, issuer_did],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;

    let Some((subject_did, handle_snapshot, display_name_snapshot, original_created_at)) = existing
    else {
        return Ok(None);
    };

    let (record_cid, record_json) = conn
        .query_row(
            "SELECT cid, record_json
             FROM aux_records
             WHERE author_did = ?1 AND collection = ?2 AND rkey = ?3",
            params![issuer_did, COLLECTION, rkey],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
        .unwrap_or_else(|| {
            let fallback = json!({
                "$type": COLLECTION,
                "subject": subject_did,
                "handle": handle_snapshot,
                "displayName": display_name_snapshot,
                "createdAt": original_created_at,
            })
            .to_string();
            (cid_from_bytes(fallback.as_bytes()), fallback)
        });

    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO notifications (recipient_did, author_did, reason, reason_subject, record_uri, record_cid, record_json, created_at)
         VALUES (?1, ?2, 'unverified', NULL, ?3, ?4, ?5, ?6)",
        params![subject_did, issuer_did, uri, record_cid, record_json, now],
    )?;

    conn.execute(
        "DELETE FROM verifications WHERE uri = ?1 AND issuer_did = ?2",
        params![uri, issuer_did],
    )?;

    Ok(Some(subject_did))
}

pub(super) fn write_audit(
    conn: &Connection,
    action: &str,
    issuer_did: &str,
    subject_did: Option<&str>,
    uri: &str,
    app_password_id: Option<&str>,
    details: Value,
) -> XrpcResult<()> {
    let details_json = details.to_string();
    let created_at = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO verification_audit_log (action, issuer_did, subject_did, uri, app_password_id, details_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            action,
            issuer_did,
            subject_did,
            uri,
            app_password_id,
            details_json,
            created_at
        ],
    )?;
    Ok(())
}
