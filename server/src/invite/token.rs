use super::model::invalid_invite_code;
use crate::{config::Config, xrpc::XrpcError};
use rand_core::{OsRng, RngCore};
use ring::hmac;

pub const CODE_PREFIX_TAG: &str = "OC";
pub const MAX_RAW_CODE_LEN: usize = 64;

const CROCKFORD_BASE32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE_GROUPS: usize = 3;
const CODE_GROUP_LEN: usize = 4;
const CANONICAL_BODY_LEN: usize = CODE_GROUPS * CODE_GROUP_LEN;
const CANONICAL_STRIPPED_LEN: usize = 2 + CANONICAL_BODY_LEN;

pub struct InviteToken;

impl InviteToken {
    /// Generates a single-use invite code formatted as `OC-XXXX-XXXX-XXXX`
    /// (60 bits of Crockford Base32 entropy) and its display prefix (`OC-XXXX`).
    pub fn generate() -> (String, String) {
        let entropy = OsRng.next_u64();
        let mut code = String::with_capacity(3 + CODE_GROUPS * (CODE_GROUP_LEN + 1));
        code.push_str(CODE_PREFIX_TAG);
        for group in 0..CODE_GROUPS {
            code.push('-');
            for offset in 0..CODE_GROUP_LEN {
                let idx = group * CODE_GROUP_LEN + offset;
                let symbol = CROCKFORD_BASE32[((entropy >> (idx * 5)) & 0x1f) as usize];
                code.push(char::from(symbol));
            }
        }
        let prefix = code[..7].to_owned();
        (code, prefix)
    }

    /// Normalizes a user-supplied invite code by trimming, bounding length,
    /// keeping ASCII alphanumerics in uppercase, and applying Crockford Base32
    /// confusable folding (`I`/`L` -> `1`, `O` -> `0`) on the code body.
    pub fn normalize(raw: &str) -> Result<String, XrpcError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > MAX_RAW_CODE_LEN {
            return Err(invalid_invite_code());
        }
        let stripped: String = trimmed
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect();
        if stripped.is_empty() || stripped.len() > MAX_RAW_CODE_LEN {
            return Err(invalid_invite_code());
        }

        let has_canonical_prefix = stripped.starts_with(CODE_PREFIX_TAG)
            || (stripped.len() == CANONICAL_STRIPPED_LEN && stripped.starts_with("0C"));
        if !has_canonical_prefix {
            return Ok(stripped);
        }

        let mut normalized = String::with_capacity(stripped.len());
        normalized.push_str(CODE_PREFIX_TAG);
        for ch in stripped[2..].chars() {
            normalized.push(match ch {
                'I' | 'L' => '1',
                'O' => '0',
                other => other,
            });
        }
        Ok(normalized)
    }

    /// Computes the HMAC-SHA256 digest of a normalized invite code, returning
    /// `None` if the input is empty or exceeds [`MAX_RAW_CODE_LEN`].
    pub fn hash(config: &Config, raw: &str) -> Option<String> {
        let normalized = Self::normalize(raw).ok()?;
        let key = hmac::Key::new(hmac::HMAC_SHA256, config.key_secret.as_bytes());
        let tag = hmac::sign(
            &key,
            format!("open-campus:invite:v1:{normalized}").as_bytes(),
        );
        Some(hex::encode(tag.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_code_has_expected_format_and_alphabet() {
        let (code, prefix) = InviteToken::generate();
        assert_eq!(code.len(), 17, "code={code}");
        assert!(code.starts_with("OC-"));
        assert_eq!(prefix, &code[..7]);
        let parts: Vec<&str> = code.split('-').collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "OC");
        for group in &parts[1..] {
            assert_eq!(group.len(), 4);
            assert!(
                group.bytes().all(|b| CROCKFORD_BASE32.contains(&b)),
                "unexpected character in {group}"
            );
        }

        let (other, _) = InviteToken::generate();
        assert_ne!(code, other);
    }

    #[test]
    fn normalize_handles_formatting_variants_and_crockford_confusables() {
        let mut cfg = Config::from_env();
        cfg.key_secret = "invite-test-secret".to_owned();
        let canonical = "OC-710M-1P4Q-8R3T";
        let expected = InviteToken::hash(&cfg, canonical).unwrap();
        assert_eq!(expected.len(), 64);

        for variant in [
            "oc-710m-1p4q-8r3t",
            "  oc 710m 1p4q 8r3t  ",
            "OC710M1P4Q8R3T",
            "oc_710m.1p4q/8r3t",
            // Confusable characters in body: I/L -> 1, O -> 0
            "OC-7IOM-LP4Q-8R3T",
            "oc-7lom-ip4q-8r3t",
            // Zero-C prefix typo when full 14-char canonical body is provided
            "0C-7IOM-LP4Q-8R3T",
        ] {
            assert_eq!(
                InviteToken::normalize(variant).unwrap(),
                "OC710M1P4Q8R3T",
                "variant={variant}"
            );
            assert_eq!(
                InviteToken::hash(&cfg, variant).as_deref(),
                Some(expected.as_str()),
                "variant={variant}"
            );
        }

        let mut other_cfg = cfg.clone();
        other_cfg.key_secret = "different-secret".to_owned();
        assert_ne!(InviteToken::hash(&other_cfg, canonical).unwrap(), expected);
    }

    #[test]
    fn normalize_rejects_empty_and_overlong_inputs() {
        assert!(InviteToken::normalize("").is_err());
        assert!(InviteToken::normalize("   ---  ").is_err());
        let too_long = "A".repeat(MAX_RAW_CODE_LEN + 1);
        assert!(InviteToken::normalize(&too_long).is_err());
        assert!(InviteToken::hash(&Config::from_env(), &too_long).is_none());
    }
}
