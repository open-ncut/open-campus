use crate::cid::{cid_from_bytes, encode_base32_lower};
use crate::config::Config;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const BASE58_ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
/// ATProto / multicodec varint prefix for P-256 compressed public key (0x1200).
const P256_MULTICODEC_PREFIX: [u8; 2] = [0x80, 0x24];

#[derive(Debug)]
pub struct PlcError(String);

impl std::fmt::Display for PlcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlcError {}

impl From<String> for PlcError {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for PlcError {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<rusqlite::Error> for PlcError {
    fn from(value: rusqlite::Error) -> Self {
        Self(format!("PLC database operation failed: {value}"))
    }
}

/// Compatibility bridge for callers that still surface PLC failures as strings.
impl From<PlcError> for String {
    fn from(value: PlcError) -> Self {
        value.0
    }
}

pub type PlcResult<T> = Result<T, PlcError>;

#[derive(Debug, Clone)]
pub struct PlcCreated {
    pub did: String,
    pub signing_key_enc: Vec<u8>,
    pub rotation_key_enc: Vec<u8>,
    pub did_doc: Value,
}

fn encode_base58btc(input: &[u8]) -> String {
    if input.is_empty() {
        return String::new();
    }
    let leading_zeros = input.iter().take_while(|&&b| b == 0).count();
    let mut digits = Vec::with_capacity(input.len() * 138 / 100 + 1);
    for &byte in input {
        let mut carry = u32::from(byte);
        for d in &mut digits {
            carry += u32::from(*d) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut out = String::with_capacity(leading_zeros + digits.len());
    for _ in 0..leading_zeros {
        out.push('1');
    }
    for &d in digits.iter().rev() {
        out.push(BASE58_ALPHABET[usize::from(d)] as char);
    }
    out
}

fn p256_uncompressed_to_did_key(uncompressed: &[u8]) -> PlcResult<String> {
    if uncompressed.len() != 65 || uncompressed[0] != 0x04 {
        return Err("Unexpected P-256 public key encoding".into());
    }
    let x = &uncompressed[1..33];
    let y_last = uncompressed[64];
    let prefix_byte = if (y_last & 1) == 0 { 0x02 } else { 0x03 };

    let mut multikey = Vec::with_capacity(2 + 33);
    multikey.extend_from_slice(&P256_MULTICODEC_PREFIX);
    multikey.push(prefix_byte);
    multikey.extend_from_slice(x);

    Ok(format!("did:key:z{}", encode_base58btc(&multikey)))
}

fn generate_p256_keypair(rng: &SystemRandom) -> PlcResult<(Vec<u8>, String)> {
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, rng)
        .map_err(|_| "Failed to generate P-256 keypair".to_string())?;
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), rng)
        .map_err(|_| "Failed to parse generated P-256 keypair".to_string())?;
    let did_key = p256_uncompressed_to_did_key(pair.public_key().as_ref())?;
    Ok((pkcs8.as_ref().to_vec(), did_key))
}

fn sign_with_pkcs8(pkcs8: &[u8], payload: &[u8], rng: &SystemRandom) -> PlcResult<String> {
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8, rng)
        .map_err(|_| "Failed to load P-256 signing key".to_string())?;
    let sig = pair
        .sign(rng, payload)
        .map_err(|_| "Failed to sign PLC operation".to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(sig.as_ref()))
}

pub fn encrypt_key_material(kek: &[u8; 32], plaintext: &[u8], aad: &[u8]) -> PlcResult<Vec<u8>> {
    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| "Failed to generate AEAD nonce".to_string())?;
    let unbound = UnboundKey::new(&AES_256_GCM, kek)
        .map_err(|_| "Failed to initialize AES-256-GCM key".to_string())?;
    let key = LessSafeKey::new(unbound);
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(aad),
        &mut in_out,
    )
    .map_err(|_| "Failed to encrypt key material".to_string())?;

    let mut out = Vec::with_capacity(NONCE_LEN + in_out.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&in_out);
    Ok(out)
}

pub fn decrypt_key_material(kek: &[u8; 32], blob: &[u8], aad: &[u8]) -> PlcResult<Vec<u8>> {
    if blob.len() <= NONCE_LEN {
        return Err("Encrypted key blob is truncated".into());
    }
    let (nonce_slice, ciphertext) = blob.split_at(NONCE_LEN);
    let nonce_arr: [u8; NONCE_LEN] = nonce_slice
        .try_into()
        .map_err(|_| "Invalid AEAD nonce length".to_string())?;
    let unbound = UnboundKey::new(&AES_256_GCM, kek)
        .map_err(|_| "Failed to initialize AES-256-GCM key".to_string())?;
    let key = LessSafeKey::new(unbound);
    let mut in_out = ciphertext.to_vec();
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_arr),
            Aad::from(aad),
            &mut in_out,
        )
        .map_err(|_| "Failed to decrypt key material".to_string())?;
    Ok(plain.to_vec())
}

/// Create a spec-compliant `did:plc:<24-base32>` identity with real P-256 keys,
/// record its signed genesis operation in `plc_operations`, and return encrypted keys + DID doc.
pub fn create_plc_identity(conn: &Connection, cfg: &Config, handle: &str) -> PlcResult<PlcCreated> {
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
                "endpoint": cfg.public_url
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

    let kek = cfg.derive_kek();
    let signing_key_enc = encrypt_key_material(&kek, &signing_pkcs8, did.as_bytes())?;
    let rotation_key_enc = encrypt_key_material(&kek, &rotation_pkcs8, did.as_bytes())?;

    let op_json = String::from_utf8(signed_bytes)
        .map_err(|e| format!("Invalid UTF-8 in PLC genesis op: {e}"))?;
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO plc_operations (did, cid, prev_cid, operation_json, nullified, created_at)
         VALUES (?1, ?2, NULL, ?3, 0, ?4)",
        params![did, cid, op_json, now],
    )
    .map_err(|e| format!("Failed to store PLC genesis op: {e}"))?;

    let did_doc = op_to_did_doc(&did, &signed_op, Some(&cfg.public_url));
    Ok(PlcCreated {
        did,
        signing_key_enc,
        rotation_key_enc,
        did_doc,
    })
}

/// Append a signed handle update operation to `plc_operations` for an existing `did:plc`.
pub fn append_plc_handle_update(
    conn: &Connection,
    cfg: &Config,
    did: &str,
    new_handle: &str,
) -> PlcResult<()> {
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
        let rng = SystemRandom::new();
        sign_with_pkcs8(&rotation_pkcs8, &unsigned_bytes, &rng)?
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

fn op_to_did_doc(did: &str, op: &Value, pds_override: Option<&str>) -> Value {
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

        // Update handle via signed rotation key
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
