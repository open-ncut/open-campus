use crate::cid::cid_from_bytes;
use crate::config::Config;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
pub use campus_core::plc::{PlcCreated, decrypt_key_material, encrypt_key_material};
use campus_core::plc::{op_to_did_doc, sign_plc_operation};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Create a spec-compliant `did:plc:<24-base32>` identity with real P-256 keys,
/// record its signed genesis operation in `plc_operations`, and return encrypted keys + DID doc.
pub fn create_plc_identity(
    conn: &Connection,
    cfg: &Config,
    handle: &str,
) -> Result<PlcCreated, String> {
    let kek = cfg.derive_kek();
    campus_core::plc::create_plc_identity(conn, &cfg.public_url, &kek, handle)
}

/// Append a signed handle update operation to `plc_operations` for an existing `did:plc`.
pub fn append_plc_handle_update(
    conn: &Connection,
    cfg: &Config,
    did: &str,
    new_handle: &str,
) -> Result<(), String> {
    if !did.starts_with("did:plc:") {
        return Ok(());
    }
    let latest: Option<(String, String)> = conn
        .query_row(
            "SELECT cid, operation_json FROM plc_operations
             WHERE did = ?1 AND nullified = 0
             ORDER BY seq DESC LIMIT 1",
            params![did],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| format!("Failed to query latest PLC op: {e}"))?;

    let Some((prev_cid, latest_json)) = latest else {
        return Ok(());
    };
    let latest_op: Value = serde_json::from_str(&latest_json)
        .map_err(|e| format!("Invalid stored PLC op JSON: {e}"))?;

    let rotation_key_enc: Option<Vec<u8>> = conn
        .query_row(
            "SELECT rotation_key_enc FROM users WHERE did = ?1",
            params![did],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| format!("Failed to query rotation key: {e}"))?
        .flatten();

    let unsigned_op = json!({
        "type": "plc_operation",
        "rotationKeys": latest_op.get("rotationKeys").cloned().unwrap_or_else(|| json!([])),
        "verificationMethods": latest_op.get("verificationMethods").cloned().unwrap_or_else(|| json!({})),
        "alsoKnownAs": [format!("at://{new_handle}")],
        "services": {
            "atproto_pds": {
                "type": "AtprotoPersonalDataServer",
                "endpoint": cfg.public_url
            }
        },
        "prev": prev_cid
    });
    let unsigned_bytes = serde_json::to_vec(&unsigned_op)
        .map_err(|e| format!("Failed to serialize PLC update op: {e}"))?;

    let sig = if let Some(enc) = rotation_key_enc {
        let kek = cfg.derive_kek();
        let rotation_pkcs8 = decrypt_key_material(&kek, &enc, did.as_bytes())?;
        sign_plc_operation(&rotation_pkcs8, &unsigned_bytes)?
    } else {
        // Fallback for legacy migrated accounts without rotation keys.
        URL_SAFE_NO_PAD.encode(Sha256::digest(&unsigned_bytes))
    };

    let mut signed_op = unsigned_op;
    signed_op["sig"] = json!(sig);
    let signed_bytes = serde_json::to_vec(&signed_op)
        .map_err(|e| format!("Failed to serialize signed PLC update op: {e}"))?;
    let cid = cid_from_bytes(&signed_bytes);
    let op_json = String::from_utf8(signed_bytes)
        .map_err(|e| format!("Invalid UTF-8 in PLC update op: {e}"))?;
    let now = Utc::now().to_rfc3339();

    conn.execute(
        "INSERT INTO plc_operations (did, cid, prev_cid, operation_json, nullified, created_at)
         VALUES (?1, ?2, ?3, ?4, 0, ?5)",
        params![did, cid, prev_cid, op_json, now],
    )
    .map_err(|e| format!("Failed to insert PLC update op: {e}"))?;

    Ok(())
}

/// Resolve a `did:plc` into a standard W3C / ATProto DID Document.
pub fn resolve_plc_did_doc(conn: &Connection, cfg: &Config, did: &str) -> Option<Value> {
    let latest_json: Option<String> = conn
        .query_row(
            "SELECT operation_json FROM plc_operations
             WHERE did = ?1 AND nullified = 0
             ORDER BY seq DESC LIMIT 1",
            params![did],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten();

    if let Some(op_str) = latest_json
        && let Ok(op) = serde_json::from_str::<Value>(&op_str)
    {
        return Some(op_to_did_doc(did, &op, Some(&cfg.public_url)));
    }

    // Fallback: synthesize a valid DID doc if user exists without a stored op yet.
    let handle: String = conn
        .query_row(
            "SELECT handle FROM users WHERE did = ?1",
            params![did],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()?;

    Some(json!({
        "@context": [
            "https://www.w3.org/ns/did/v1",
            "https://w3id.org/security/multikey/v1"
        ],
        "id": did,
        "alsoKnownAs": [format!("at://{handle}")],
        "verificationMethod": [],
        "service": [{
            "id": "#atproto_pds",
            "type": "AtprotoPersonalDataServer",
            "serviceEndpoint": cfg.public_url
        }]
    }))
}

pub fn resolve_plc_audit_log(conn: &Connection, did: &str) -> Vec<Value> {
    let mut stmt = match conn.prepare(
        "SELECT cid, operation_json, nullified, created_at
         FROM plc_operations
         WHERE did = ?1
         ORDER BY seq ASC",
    ) {
        Ok(s) => s,
        Err(_) => return vec![],
    };
    stmt.query_map(params![did], |r| {
        let cid: String = r.get(0)?;
        let op_str: String = r.get(1)?;
        let nullified: i64 = r.get(2)?;
        let created_at: String = r.get(3)?;
        Ok((cid, op_str, nullified != 0, created_at))
    })
    .ok()
    .map(|rows| {
        rows.filter_map(Result::ok)
            .filter_map(|(cid, op_str, nullified, created_at)| {
                let op: Value = serde_json::from_str(&op_str).ok()?;
                Some(json!({
                    "did": did,
                    "operation": op,
                    "cid": cid,
                    "nullified": nullified,
                    "createdAt": created_at,
                }))
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Standard `did:web:<domain>` DID Document for `GET /.well-known/did.json`.
pub fn build_service_did_doc(cfg: &Config) -> Value {
    json!({
        "@context": ["https://www.w3.org/ns/did/v1"],
        "id": cfg.service_did,
        "alsoKnownAs": [format!("at://{}", cfg.service_handle())],
        "service": [
            {
                "id": "#atproto_pds",
                "type": "AtprotoPersonalDataServer",
                "serviceEndpoint": cfg.public_url
            },
            {
                "id": "#bsky_fg",
                "type": "BskyFeedGenerator",
                "serviceEndpoint": cfg.public_url
            },
            {
                "id": "#bsky_appview",
                "type": "BskyAppView",
                "serviceEndpoint": cfg.public_url
            },
            {
                "id": "#atproto_labeler",
                "type": "AtprotoLabeler",
                "serviceEndpoint": cfg.public_url
            }
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn creates_valid_did_plc_and_resolves_doc_and_handle_updates() {
        let db = Db::open_in_memory().unwrap();
        let cfg = Config::from_env();

        let created = db.with_conn(|conn| {
            let c = create_plc_identity(conn, &cfg, "alice.campus.local").unwrap();
            conn.execute(
                "INSERT INTO users (did, handle, signing_key_enc, rotation_key_enc, created_at)
                 VALUES (?1, 'alice.campus.local', ?2, ?3, '2026-01-01T00:00:00Z')",
                params![c.did, c.signing_key_enc, c.rotation_key_enc],
            )
            .unwrap();
            c
        });

        assert!(created.did.starts_with("did:plc:"));
        let suffix = created.did.strip_prefix("did:plc:").unwrap();
        assert_eq!(suffix.len(), 24);
        assert!(
            suffix
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7')),
            "did:plc suffix must be valid RFC 4648 lowercase base32: {suffix}"
        );
        assert_eq!(created.did_doc["id"], created.did);
        assert_eq!(
            created.did_doc["service"][0]["serviceEndpoint"],
            cfg.public_url
        );
        assert!(
            created.did_doc["verificationMethod"][0]["publicKeyMultibase"]
                .as_str()
                .unwrap()
                .starts_with("zDn")
        );

        db.with_conn(|conn| {
            append_plc_handle_update(conn, &cfg, &created.did, "alice-new.campus.local").unwrap();
            let doc = resolve_plc_did_doc(conn, &cfg, &created.did).unwrap();
            assert_eq!(doc["alsoKnownAs"][0], "at://alice-new.campus.local");
            let log = resolve_plc_audit_log(conn, &created.did);
            assert_eq!(log.len(), 2);
            assert_eq!(log[1]["operation"]["prev"], log[0]["cid"]);
        });
    }

    #[test]
    fn resolve_plc_did_doc_tracks_runtime_public_url() {
        let db = Db::open_in_memory().unwrap();
        let mut cfg = Config::from_env();
        cfg.public_url = "http://localhost:3000".into();

        let created =
            db.with_conn(|conn| create_plc_identity(conn, &cfg, "bob.campus.local").unwrap());
        cfg.public_url = "https://campus.example.edu".into();
        let resolved = db.with_conn(|conn| resolve_plc_did_doc(conn, &cfg, &created.did).unwrap());
        assert_eq!(
            resolved["service"][0]["serviceEndpoint"],
            "https://campus.example.edu"
        );
    }

    #[test]
    fn envelope_encryption_round_trips_and_checks_aad() {
        let cfg = Config::from_env();
        let kek = cfg.derive_kek();
        let secret = b"super-secret-pkcs8-bytes";
        let enc = encrypt_key_material(&kek, secret, b"did:plc:abc").unwrap();
        let dec = decrypt_key_material(&kek, &enc, b"did:plc:abc").unwrap();
        assert_eq!(dec, secret);
        assert!(decrypt_key_material(&kek, &enc, b"did:plc:other").is_err());
    }
}
