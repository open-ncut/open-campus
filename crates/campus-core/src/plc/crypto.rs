use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};

const BASE58_ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
/// `ATProto` / multicodec varint prefix for P-256 compressed public key (0x1200).
const P256_MULTICODEC_PREFIX: [u8; 2] = [0x80, 0x24];

/// Derive the PLC key-encryption key from the site secret (`HMAC-SHA256(secret, "open-campus:plc-kek:v1")`).
#[must_use]
pub fn derive_kek_from_secret(secret: &str) -> [u8; 32] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, b"open-campus:plc-kek:v1");
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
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

fn p256_uncompressed_to_did_key(uncompressed: &[u8]) -> Result<String, String> {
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

pub(super) fn generate_p256_keypair(rng: &SystemRandom) -> Result<(Vec<u8>, String), String> {
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, rng)
        .map_err(|_| "Failed to generate P-256 keypair".to_owned())?;
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), rng)
        .map_err(|_| "Failed to parse generated P-256 keypair".to_owned())?;
    let did_key = p256_uncompressed_to_did_key(pair.public_key().as_ref())?;
    Ok((pkcs8.as_ref().to_vec(), did_key))
}

pub fn sign_plc_operation(pkcs8: &[u8], payload: &[u8]) -> Result<String, String> {
    let rng = SystemRandom::new();
    sign_with_pkcs8(pkcs8, payload, &rng)
}

pub(super) fn sign_with_pkcs8(
    pkcs8: &[u8],
    payload: &[u8],
    rng: &SystemRandom,
) -> Result<String, String> {
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8, rng)
        .map_err(|_| "Failed to load P-256 signing key".to_owned())?;
    let sig = pair
        .sign(rng, payload)
        .map_err(|_| "Failed to sign PLC operation".to_owned())?;
    Ok(URL_SAFE_NO_PAD.encode(sig.as_ref()))
}

pub fn encrypt_key_material(
    kek: &[u8; 32],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, String> {
    let rng = SystemRandom::new();
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut nonce_bytes)
        .map_err(|_| "Failed to generate AEAD nonce".to_owned())?;
    let unbound = UnboundKey::new(&AES_256_GCM, kek)
        .map_err(|_| "Failed to initialize AES-256-GCM key".to_owned())?;
    let key = LessSafeKey::new(unbound);
    let mut in_out = plaintext.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(aad),
        &mut in_out,
    )
    .map_err(|_| "Failed to encrypt key material".to_owned())?;

    let mut out = Vec::with_capacity(NONCE_LEN + in_out.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&in_out);
    Ok(out)
}

pub fn decrypt_key_material(kek: &[u8; 32], blob: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    if blob.len() <= NONCE_LEN {
        return Err("Encrypted key blob is truncated".into());
    }
    let (nonce_slice, ciphertext) = blob.split_at(NONCE_LEN);
    let nonce_arr: [u8; NONCE_LEN] = nonce_slice
        .try_into()
        .map_err(|_| "Invalid AEAD nonce length".to_owned())?;
    let unbound = UnboundKey::new(&AES_256_GCM, kek)
        .map_err(|_| "Failed to initialize AES-256-GCM key".to_owned())?;
    let key = LessSafeKey::new(unbound);
    let mut in_out = ciphertext.to_vec();
    let plain = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_arr),
            Aad::from(aad),
            &mut in_out,
        )
        .map_err(|_| "Failed to decrypt key material".to_owned())?;
    Ok(plain.to_vec())
}
