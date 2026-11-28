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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cid_has_valid_prefix() {
        let cid = cid_from_bytes(b"hello open campus");
        assert!(cid.starts_with("bafkrei"));
        assert_eq!(cid.len(), 59);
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
