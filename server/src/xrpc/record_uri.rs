use super::{XrpcError, XrpcResult, repo::validate_rkey};
use crate::auth::validate_handle_syntax;

pub(super) fn valid_did(actor: &str) -> bool {
    let Some((method, id)) = actor.strip_prefix("did:").and_then(|s| s.split_once(':')) else {
        return false;
    };
    actor.len() <= 2048
        && !method.is_empty()
        && method.bytes().all(|b| b.is_ascii_lowercase())
        && !id.is_empty()
        && !id.ends_with([':', '%'])
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_%:".contains(&b))
}

fn valid_collection(nsid: &str) -> bool {
    let Some((domain, name)) = nsid.rsplit_once('.') else {
        return false;
    };
    let valid_label = |s: &str| {
        (1..=63).contains(&s.len())
            && !s.starts_with('-')
            && !s.ends_with('-')
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    nsid.len() <= 317
        && domain.contains('.')
        && domain.starts_with(|c: char| c.is_ascii_alphabetic())
        && domain.split('.').all(valid_label)
        && name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub(super) fn collection(uri: &str) -> XrpcResult<&str> {
    let malformed = || XrpcError::bad_request("Expected an AT-URI for a record");
    let mut parts = uri.strip_prefix("at://").ok_or_else(malformed)?.split('/');
    let actor = parts.next().ok_or_else(malformed)?;
    let nsid = parts
        .next()
        .filter(|s| valid_collection(s))
        .ok_or_else(malformed)?;
    let rkey = parts.next().ok_or_else(malformed)?;
    if parts.next().is_some()
        || uri.len() > 8192
        || !(valid_did(actor) || validate_handle_syntax(&actor.to_ascii_lowercase()).is_ok())
    {
        return Err(malformed());
    }
    validate_rkey(rkey).map_err(XrpcError::bad_request)?;
    Ok(nsid)
}
