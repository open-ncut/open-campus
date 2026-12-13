mod crypto;

pub use crypto::{
    decrypt_key_material, derive_kek_from_secret, encrypt_key_material, sign_plc_operation,
};

use crate::cid::{cid_from_bytes, encode_base32_lower};
use chrono::Utc;
use crypto::{generate_p256_keypair, sign_with_pkcs8};
use ring::rand::SystemRandom;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const DEFAULT_JWT_SECRET: &str = "open-campus-dev-secret-change-in-production";

#[derive(Debug, Clone)]
pub struct PlcCreated {
    pub did: String,
    pub signing_key_enc: Vec<u8>,
    pub rotation_key_enc: Vec<u8>,
    pub did_doc: Value,
}

/// Canonical `did:web` identifier for the campus labeler service.
#[must_use]
pub fn labeler_did(domain: &str) -> String {
    format!("did:web:labeler.{domain}")
}

/// Create a spec-compliant `did:plc:<24-base32>` identity with P-256 keys,
/// record its signed genesis operation in `plc_operations`, and return encrypted keys + DID doc.
pub fn create_plc_identity(
    conn: &Connection,
    public_url: &str,
    kek: &[u8; 32],
    handle: &str,
) -> Result<PlcCreated, String> {
    create_plc_identity_at(conn, public_url, kek, handle, &Utc::now().to_rfc3339())
}

pub fn create_plc_identity_at(
    conn: &Connection,
    public_url: &str,
    kek: &[u8; 32],
    handle: &str,
    now: &str,
) -> Result<PlcCreated, String> {
    let rng = SystemRandom::new();
    let (signing_pkcs8, signing_did_key) = generate_p256_keypair(&rng)?;
    let (rotation_pkcs8, rotation_did_key) = generate_p256_keypair(&rng)?;

    let unsigned_op = json!({
        "type": "plc_operation",
        "rotationKeys": [rotation_did_key],
        "verificationMethods": {
            "atproto": signing_did_key
        },
        "alsoKnownAs": [format!("at://{handle}")],
        "services": {
            "atproto_pds": {
                "type": "AtprotoPersonalDataServer",
                "endpoint": public_url
            }
        },
        "prev": Value::Null
    });
    let unsigned_bytes = serde_json::to_vec(&unsigned_op)
        .map_err(|e| format!("Failed to serialize PLC genesis op: {e}"))?;
    let sig = sign_with_pkcs8(&rotation_pkcs8, &unsigned_bytes, &rng)?;

    let mut signed_op = unsigned_op;
    signed_op["sig"] = json!(sig);
    let signed_bytes = serde_json::to_vec(&signed_op)
        .map_err(|e| format!("Failed to serialize signed PLC genesis op: {e}"))?;

    let digest = Sha256::digest(&signed_bytes);
    let b32 = encode_base32_lower(&digest);
    let did = format!("did:plc:{}", &b32[..24]);
    let cid = cid_from_bytes(&signed_bytes);

    let signing_key_enc = encrypt_key_material(kek, &signing_pkcs8, did.as_bytes())?;
    let rotation_key_enc = encrypt_key_material(kek, &rotation_pkcs8, did.as_bytes())?;

    let op_json = String::from_utf8(signed_bytes)
        .map_err(|e| format!("Invalid UTF-8 in PLC genesis op: {e}"))?;
    conn.execute(
        "INSERT INTO plc_operations (did, cid, prev_cid, operation_json, nullified, created_at)
         VALUES (?1, ?2, NULL, ?3, 0, ?4)",
        params![did, cid, op_json, now],
    )
    .map_err(|e| format!("Failed to store PLC genesis op: {e}"))?;

    let did_doc = op_to_did_doc(&did, &signed_op, Some(public_url));
    Ok(PlcCreated {
        did,
        signing_key_enc,
        rotation_key_enc,
        did_doc,
    })
}

#[must_use]
pub fn op_to_did_doc(did: &str, op: &Value, pds_override: Option<&str>) -> Value {
    let mut verification_methods = Vec::new();
    if let Some(atproto_key) = op
        .pointer("/verificationMethods/atproto")
        .and_then(Value::as_str)
    {
        let multibase = atproto_key.strip_prefix("did:key:").unwrap_or(atproto_key);
        verification_methods.push(json!({
            "id": format!("{did}#atproto"),
            "type": "Multikey",
            "controller": did,
            "publicKeyMultibase": multibase
        }));
    }

    let mut services = Vec::new();
    if let Some(stored_endpoint) = op
        .pointer("/services/atproto_pds/endpoint")
        .and_then(Value::as_str)
    {
        let endpoint = pds_override
            .filter(|s| !s.is_empty())
            .unwrap_or(stored_endpoint);
        services.push(json!({
            "id": "#atproto_pds",
            "type": "AtprotoPersonalDataServer",
            "serviceEndpoint": endpoint
        }));
    }

    json!({
        "@context": [
            "https://www.w3.org/ns/did/v1",
            "https://w3id.org/security/multikey/v1",
            "https://w3id.org/security/suites/secp256k1-2019/v1"
        ],
        "id": did,
        "alsoKnownAs": op.get("alsoKnownAs").cloned().unwrap_or_else(|| json!([])),
        "verificationMethod": verification_methods,
        "service": services
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kek_vector_and_envelope_round_trip() {
        let kek = derive_kek_from_secret("test-key-secret");
        assert_eq!(
            hex::encode(kek),
            "4a57e42f211e1a0cea7f22b4c6a7bf2695bdad3943f74dfecbc823d6a4bca870"
        );
        let enc = encrypt_key_material(&kek, b"secret-pkcs8", b"did:plc:abc").unwrap();
        assert_eq!(
            decrypt_key_material(&kek, &enc, b"did:plc:abc").unwrap(),
            b"secret-pkcs8"
        );
        assert!(decrypt_key_material(&kek, &enc, b"did:plc:other").is_err());
        assert_eq!(labeler_did("campus.local"), "did:web:labeler.campus.local");
    }
}
