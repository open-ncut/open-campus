use rusqlite::{Connection, params};

pub const LABEL_MIRROR_DLXY: &str = "mirror-dlxy";
pub const LABEL_MIRROR_XYM: &str = "mirror-xym";
pub const LABEL_ANON_MIRROR: &str = "anon-mirror";
pub const LABEL_MIGRATED_DLXY: &str = "migrated-dlxy";
pub const LABEL_MIGRATED_XYM: &str = "migrated-xym";
pub const LABEL_SYNCED: &str = "synced";
pub const LABEL_SYNCED_DLXY: &str = "synced-dlxy";
pub const LABEL_SYNCED_XYM: &str = "synced-xym";

pub const AUTO_MIRROR_BIO_DLXY: &str =
    "来自哆啦校圈的自动同步镜像账号 · 原账号本人可认领迁移或一键下架";
pub const AUTO_MIRROR_BIO_XYM: &str =
    "来自校园喵「校园社区」的自动同步镜像账号 · 原账号本人可认领迁移或一键下架";
pub const AUTO_MIRROR_BIO_LEGACY: &str = "来自旧平台的自动同步镜像账号";

pub const ANON_MIRROR_BIO_DLXY: &str = "来自哆啦校圈的匿名内容镜像";
pub const ANON_MIRROR_BIO_XYM: &str = "来自校园喵「校园社区」的匿名内容镜像";
pub const ANON_MIRROR_BIO_LEGACY: &str = "旧平台匿名内容镜像";

#[must_use]
pub fn mirror_label_for_platform(platform: &str) -> &'static str {
    match platform {
        "dlxy" => LABEL_MIRROR_DLXY,
        "xym" => LABEL_MIRROR_XYM,
        _ => LABEL_ANON_MIRROR,
    }
}

#[must_use]
pub fn migrated_label_for_platform(platform: &str) -> Option<&'static str> {
    match platform {
        "dlxy" => Some(LABEL_MIGRATED_DLXY),
        "xym" => Some(LABEL_MIGRATED_XYM),
        _ => None,
    }
}

#[must_use]
pub fn synced_post_label_for_platform(platform: &str) -> Option<&'static str> {
    match platform {
        "dlxy" => Some(LABEL_SYNCED_DLXY),
        "xym" => Some(LABEL_SYNCED_XYM),
        _ => None,
    }
}

#[must_use]
pub fn auto_mirror_bio_for_platform(platform: &str) -> &'static str {
    match platform {
        "dlxy" => AUTO_MIRROR_BIO_DLXY,
        "xym" => AUTO_MIRROR_BIO_XYM,
        _ => AUTO_MIRROR_BIO_LEGACY,
    }
}

#[must_use]
pub fn anon_mirror_bio_for_platform(platform: &str) -> &'static str {
    match platform {
        "dlxy" => ANON_MIRROR_BIO_DLXY,
        "xym" => ANON_MIRROR_BIO_XYM,
        _ => ANON_MIRROR_BIO_LEGACY,
    }
}

/// Recognizes auto-generated mirror/anonymous boilerplate bios created during sync ingestion.
#[must_use]
pub fn is_auto_mirror_description(desc: &str) -> bool {
    let trimmed = desc.trim();
    trimmed == ANON_MIRROR_BIO_LEGACY
        || (trimmed.starts_with("来自")
            && (trimmed.contains("自动同步镜像账号")
                || trimmed.contains("原账号本人可认领迁移")
                || trimmed.contains("匿名内容镜像")))
}

/// Append a label transition only when it changes the latest state for `(src_did, uri, val)`.
pub fn set_label(
    conn: &Connection,
    labeler_did: &str,
    uri: &str,
    cid: Option<&str>,
    val: &str,
    negate: bool,
    now: &str,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "INSERT INTO labels (src_did, uri, cid, val, neg, created_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6 WHERE ?5 <> COALESCE((
            SELECT neg FROM labels WHERE src_did = ?1 AND uri = ?2 AND val = ?4
            ORDER BY seq DESC LIMIT 1), 1)",
        params![labeler_did, uri, cid, val, i64::from(negate), now],
    )?;
    Ok(changed > 0)
}

/// Idempotently emit an active (`neg = 0`) label on `uri`. Returns `true` if a new row was inserted.
pub fn emit_label(
    conn: &Connection,
    labeler_did: &str,
    uri: &str,
    cid: Option<&str>,
    val: &str,
    now: &str,
) -> rusqlite::Result<bool> {
    set_label(conn, labeler_did, uri, cid, val, false, now)
}

/// Idempotently negate (`neg = 1`) a previously active label on `uri`. Returns `true` if a new row was inserted.
pub fn negate_label(
    conn: &Connection,
    labeler_did: &str,
    uri: &str,
    val: &str,
    now: &str,
) -> rusqlite::Result<bool> {
    set_label(conn, labeler_did, uri, None, val, true, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_all_mirror_bio_templates() {
        for platform in ["dlxy", "xym", "legacy"] {
            assert!(is_auto_mirror_description(auto_mirror_bio_for_platform(
                platform
            )));
            assert!(is_auto_mirror_description(anon_mirror_bio_for_platform(
                platform
            )));
        }
        assert!(!is_auto_mirror_description("北方工业大学大三学生"));
        assert!(!is_auto_mirror_description("来自北京的同学"));
    }
}
