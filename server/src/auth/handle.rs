pub fn normalize_handle(raw: &str, domain: &str) -> String {
    let cleaned = raw.trim().trim_start_matches('@').to_lowercase();
    if cleaned.contains('.') {
        cleaned
    } else {
        format!("{cleaned}.{domain}")
    }
}

/// Reserved campus subdomains and system handles that regular users cannot self-claim.
pub fn is_reserved_handle(handle: &str, domain: &str) -> bool {
    let lower = handle.to_ascii_lowercase();
    let dom = domain.to_ascii_lowercase();
    let Some(prefix) = lower.strip_suffix(&format!(".{dom}")) else {
        return false;
    };
    if matches!(
        prefix,
        "system" | "admin" | "root" | "labeler" | "verify" | "plc" | "dlxy" | "xym" | "treehole"
    ) {
        return true;
    }
    if prefix.starts_with("dlxy-") || prefix.starts_with("xym-") || prefix.starts_with("anon-") {
        return true;
    }
    for reserved_ns in [".dlxy", ".xym", ".treehole", ".official", ".club"] {
        if prefix.ends_with(reserved_ns) {
            return true;
        }
    }
    false
}

pub fn validate_handle(handle: &str, domain: &str) -> Result<(), &'static str> {
    validate_handle_syntax(handle)?;
    let suffix = format!(".{}", domain.to_ascii_lowercase());
    let Some(prefix) = handle.strip_suffix(&suffix) else {
        return Err("Handle must end with the server domain");
    };
    if prefix.is_empty() || prefix.contains('.') {
        return Err("Handle must contain a single non-empty label before the domain");
    }
    if is_reserved_handle(handle, domain) {
        return Err("Handle is in a reserved namespace");
    }
    Ok(())
}

pub fn validate_handle_syntax(handle: &str) -> Result<(), &'static str> {
    if handle.len() < 3 || handle.len() > 253 {
        return Err("Handle length must be between 3 and 253 characters");
    }
    if !handle
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return Err("Handle may only contain lowercase ASCII letters, digits, '.', and '-'");
    }
    if handle.starts_with('.')
        || handle.ends_with('.')
        || handle.starts_with('-')
        || handle.ends_with('-')
        || handle.contains("..")
    {
        return Err("Invalid handle syntax");
    }
    let labels: Vec<&str> = handle.split('.').collect();
    if labels.len() < 2 {
        return Err("Handle must be a valid domain name");
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-') {
            return Err("Invalid handle label");
        }
    }
    if labels
        .last()
        .is_some_and(|tld| !tld.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()))
    {
        return Err("Handle TLD must start with an ASCII letter");
    }
    Ok(())
}
