use chrono::Utc;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};

const RFC4648_LOWER: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
pub const TID_CHARS: &[u8; 32] = b"234567abcdefghijklmnopqrstuvwxyz";

static LAST_TID_US: AtomicU64 = AtomicU64::new(0);

/// Generate a canonical `CIDv1` (raw codec 0x55 + sha2-256 multihash) in multibase base32lower (`bafkrei...`).
#[must_use]
pub fn cid_from_bytes(data: &[u8]) -> String {
    cid_from_sha256(&Sha256::digest(data).into())
}

/// Generate a canonical `CIDv1` (raw codec 0x55 + sha2-256 multihash) from a precomputed SHA-256 digest.
#[must_use]
pub fn cid_from_sha256(hash: &[u8; 32]) -> String {
    let mut raw = Vec::with_capacity(36);
    raw.extend_from_slice(&[0x01, 0x55, 0x12, 0x20]);
    raw.extend_from_slice(hash);
    let mut out = String::with_capacity(60);
    out.push('b');
    encode_base32(&raw, RFC4648_LOWER, &mut out);
    out
}

/// Generate an `ATProto`-compatible 13-character sortable TID.
#[must_use]
pub fn next_tid() -> String {
    let now_us = Utc::now().timestamp_micros().max(0) as u64;
    let ts = loop {
        let prev = LAST_TID_US.load(Ordering::Relaxed);
        let next = if now_us > prev { now_us } else { prev + 1 };
        if LAST_TID_US
            .compare_exchange(prev, next, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
        {
            break next;
        }
    };
    let val: u64 = (ts << 10) | (ts & 0x3ff);
    let mut buf = [0u8; 13];
    for i in (0..13).rev() {
        let shift = (12 - i) * 5;
        let idx = ((val >> shift) & 0x1f) as usize;
        buf[i] = TID_CHARS[idx];
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// Validate that `id` is a canonical 13-character `ATProto` TID (`[234567a-z]{13}`, high bit 0).
#[must_use]
pub fn is_valid_tid(id: &str) -> bool {
    id.len() == 13 && id.as_bytes()[0] <= b'b' && id.bytes().all(|byte| TID_CHARS.contains(&byte))
}

/// Encode bytes as unpadded RFC 4648 lowercase base32 (`a-z2-7`).
#[must_use]
pub fn encode_base32_lower(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 8).div_ceil(5));
    encode_base32(input, RFC4648_LOWER, &mut out);
    out
}

fn encode_base32(input: &[u8], alphabet: &[u8; 32], out: &mut String) {
    let mut buffer: u32 = 0;
    let mut bits_left: u8 = 0;
    for &byte in input {
        buffer = (buffer << 8) | u32::from(byte);
        bits_left += 8;
        while bits_left >= 5 {
            bits_left -= 5;
            let idx = ((buffer >> bits_left) & 0x1f) as usize;
            out.push(alphabet[idx] as char);
        }
    }
    if bits_left > 0 {
        let idx = ((buffer << (5 - bits_left)) & 0x1f) as usize;
        out.push(alphabet[idx] as char);
    }
}

/// Verify that `cid` is a canonical `CIDv1` (raw codec 0x55 + sha2-256) in multibase base32lower.
/// A 36-byte `CIDv1` encodes to 58 base32 chars (`'b'` + 58 = 59 chars total); RFC 4648 canonical
/// encoding requires the 2 unused trailing bits of the final char to be zero.
#[must_use]
pub fn is_valid_cid_v1_raw(cid: &str) -> bool {
    let bytes = cid.as_bytes();
    if bytes.len() != 59 || !cid.starts_with("bafkrei") {
        return false;
    }
    let Some(seventh_idx) = RFC4648_LOWER.iter().position(|&c| c == bytes[7]) else {
        return false;
    };
    if seventh_idx >= 8 {
        return false;
    }
    if !bytes[1..].iter().all(|b| RFC4648_LOWER.contains(b)) {
        return false;
    }
    let Some(last_idx) = RFC4648_LOWER.iter().position(|&c| c == bytes[58]) else {
        return false;
    };
    last_idx.trailing_zeros() >= 2
}

/// Extract a validated local `CIDv1` raw reference from `raw`.
///
/// Accepts only:
/// - bare `<cid>`
/// - `cid:<cid>`
/// - `/blobs/<cid>` (with optional `?query` or `#fragment`)
/// - `{public_url}/blobs/<cid>` (with optional `?query` or `#fragment`)
///
/// Always validates [`is_valid_cid_v1_raw`] and rejects third-party origins.
#[must_use]
pub fn extract_local_blob_cid<'a>(raw: &'a str, public_url: &str) -> Option<&'a str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let clean = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    if is_valid_cid_v1_raw(clean) {
        return Some(clean);
    }
    if let Some(cid) = clean.strip_prefix("cid:") {
        return is_valid_cid_v1_raw(cid).then_some(cid);
    }
    if let Some(cid) = clean.strip_prefix("/blobs/") {
        return is_valid_cid_v1_raw(cid).then_some(cid);
    }
    let base = public_url.trim().trim_end_matches('/');
    if !base.is_empty()
        && let Some(cid) = clean
            .strip_prefix(base)
            .and_then(|rest| rest.strip_prefix("/blobs/"))
    {
        return is_valid_cid_v1_raw(cid).then_some(cid);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cid_vectors_and_canonical_validation() {
        let vectors = [
            (
                b"".as_slice(),
                "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku",
            ),
            (
                b"hello".as_slice(),
                "bafkreibm6jg3ux5qumhcn2b3flc3tyu6dmlb4xa7u5bf44yegnrjhc4yeq",
            ),
            (
                b"open-campus".as_slice(),
                "bafkreicj2kkqqwmvta3hkqlbwqxhjqql2yhwhzlksdg2ygnej77po7ur7q",
            ),
            (
                b"at://did:web:campus.local/app.bsky.feed.post/abc".as_slice(),
                "bafkreigbzyxtl6zjiu2xzzdyft74ngefalvjpksljof4khy4tkpdcybrva",
            ),
        ];
        for (input, expected) in vectors {
            let cid = cid_from_bytes(input);
            assert_eq!(cid, expected);
            assert!(is_valid_cid_v1_raw(&cid));
        }

        let mut wrong_len = vectors[0].1.to_owned();
        wrong_len.replace_range(7..8, "o");
        assert!(!is_valid_cid_v1_raw(&wrong_len));

        for bad in [
            "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvykv",
            "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvykw",
            "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvykx",
            "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvylb",
            "",
        ] {
            assert!(!is_valid_cid_v1_raw(bad), "expected invalid CID: {bad}");
        }
    }

    #[test]
    fn tid_generation_and_validation() {
        let a = next_tid();
        let b = next_tid();
        assert!(is_valid_tid(&a));
        assert!(is_valid_tid(&b));
        assert!(b > a);
        assert!(!is_valid_tid("c234567890123"));
        assert!(!is_valid_tid("223456789012"));
        assert!(!is_valid_tid("223456789012!"));
    }

    #[test]
    fn extract_local_blob_cid_rejects_foreign_hosts() {
        let cid = cid_from_bytes(b"local-blob");
        let base = "https://campus.example.edu/";
        assert_eq!(extract_local_blob_cid(&cid, base), Some(cid.as_str()));
        assert_eq!(
            extract_local_blob_cid(&format!("cid:{cid}"), base),
            Some(cid.as_str())
        );
        assert_eq!(
            extract_local_blob_cid(&format!("/blobs/{cid}?v=1#frag"), base),
            Some(cid.as_str())
        );
        assert_eq!(
            extract_local_blob_cid(&format!("https://campus.example.edu/blobs/{cid}?x=1"), base),
            Some(cid.as_str())
        );
        assert_eq!(
            extract_local_blob_cid(&format!("https://evil.example/blobs/{cid}"), base),
            None
        );
        assert_eq!(extract_local_blob_cid("cid:not-a-valid-cid", base), None);
        assert_eq!(extract_local_blob_cid("/blobs/not-a-valid-cid", base), None);
    }
}
