use chrono::Utc;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};

const RFC4648_LOWER: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
const TID_CHARS: &[u8; 32] = b"234567abcdefghijklmnopqrstuvwxyz";

static LAST_TID_US: AtomicU64 = AtomicU64::new(0);

/// Generate a valid CIDv1 (raw codec 0x55 + sha2-256 multihash) in multibase base32lower (`bafkrei...`).
pub fn cid_from_bytes(data: &[u8]) -> String {
    let hash = Sha256::digest(data);
    let mut raw = Vec::with_capacity(36);
    raw.extend_from_slice(&[0x01, 0x55, 0x12, 0x20]);
    raw.extend_from_slice(&hash);
    let mut out = String::with_capacity(60);
    out.push('b');
    encode_base32(&raw, RFC4648_LOWER, &mut out);
    out
}

/// Generate an ATProto-compatible 13-character sortable TID.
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

/// Encode bytes as unpadded RFC 4648 lowercase base32 (`a-z2-7`).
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

/// Verify that `cid` is a canonical CIDv1 (raw codec 0x55 + sha2-256) in multibase base32lower.
/// A 36-byte CIDv1 encodes to 58 base32 chars (`'b'` + 58 = 59 chars total); RFC 4648 canonical
/// encoding requires the 2 unused trailing bits of the final char to be zero.
#[allow(dead_code)]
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
    (last_idx & 0b11) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cid_has_valid_prefix() {
        for input in [
            b"".as_slice(),
            b"hello open campus",
            b"at://did:web:campus.local/app.bsky.feed.generator/all",
        ] {
            let cid = cid_from_bytes(input);
            assert!(cid.starts_with("bafkrei"));
            assert_eq!(cid.len(), 59);
            assert!(
                is_valid_cid_v1_raw(&cid),
                "generated CID must be canonical: {cid}"
            );
        }
    }

    #[test]
    fn cid_contract_matches_campus_sync() {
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
            assert_eq!(cid_from_bytes(input), expected);
        }
    }

    #[test]
    fn rejects_non_canonical_base32_cid_padding() {
        assert!(is_valid_cid_v1_raw(
            "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku"
        ));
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
    fn tid_is_13_chars_and_monotonic() {
        let a = next_tid();
        let b = next_tid();
        assert_eq!(a.len(), 13);
        assert_eq!(b.len(), 13);
        assert!(b > a);
    }
}
