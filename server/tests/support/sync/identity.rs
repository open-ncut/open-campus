use chrono::Utc;
use open_campus_server::config::Config;
use open_campus_server::labels::{LABEL_ANON_MIRROR, emit_label, mirror_label_for_platform};
use open_campus_server::plc::create_plc_identity;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub(super) enum ExternalActorOutcome {
    Skip,
    Actor { did: String, is_claimed_owner: bool },
}

/// Returns true if the text contains an Open Campus migration verification token (`OC-XXXXX`).
pub(super) fn is_challenge_comment(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 8 {
        return false;
    }
    for i in 0..=bytes.len().saturating_sub(8) {
        if bytes[i] == b'O' && bytes[i + 1] == b'C' && bytes[i + 2] == b'-' {
            let boundary_before = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if !boundary_before {
                continue;
            }
            let code_len = bytes[i + 3..]
                .iter()
                .take_while(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                .count();
            if (5..=12).contains(&code_len) {
                let after = i + 3 + code_len;
                let boundary_after = after == bytes.len() || !bytes[after].is_ascii_alphanumeric();
                if boundary_after {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) fn is_external_item_suppressed(conn: &Connection, external_id: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM suppressed_external_items WHERE external_id = ?1",
        params![external_id],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_external_actor(
    conn: &Connection,
    cfg: &Config,
    platform: &str,
    author_id: Option<u64>,
    is_anonymous: bool,
    root_post_id: &str,
    display_name: &str,
    avatar_url: Option<&str>,
    event_created_at: &str,
) -> ExternalActorOutcome {
    // Test-only legacy sync path: only already-local media references are retained.
    let proxied_avatar = avatar_url
        .filter(|u| u.starts_with("/blobs/") || u.starts_with("cid:"))
        .map(ToOwned::to_owned);
    let now = Utc::now().to_rfc3339();

    // 1. Anonymous posts/comments (`majia == 1`, `is_anonymous == 1`, or missing/non-positive uid):
    //    Strictly isolate by `(platform, root_post_id, display_name)` so anonymous posters are
    //    never de-anonymized and different threads' "匿名同学" never collide.
    if is_anonymous || author_id.is_none() {
        let scope_key = format!("{platform}:{root_post_id}:{display_name}");
        if let Ok(Some(did)) = conn
            .query_row(
                "SELECT did FROM anonymous_mirror_actors WHERE scope_key = ?1",
                params![scope_key],
                |r| r.get::<_, String>(0),
            )
            .optional()
        {
            return ExternalActorOutcome::Actor {
                did,
                is_claimed_owner: false,
            };
        }

        let digest = Sha256::digest(scope_key.as_bytes());
        let short = hex::encode(&digest[..6]);
        let handle = format!("anon-{short}.{platform}.{}", cfg.domain);
        let Ok(plc) = create_plc_identity(conn, cfg, &handle) else {
            tracing::warn!("Failed to create PLC identity for anonymous mirror {scope_key}");
            return ExternalActorOutcome::Skip;
        };

        let bio = match platform {
            "dlxy" => "来自哆啦校圈的匿名内容镜像",
            "xym" => "来自校园喵「校园社区」的匿名内容镜像",
            _ => "旧平台匿名内容镜像",
        };
        if let Err(e) = conn.execute(
            "INSERT INTO users (
                did, handle, display_name, avatar_url, description,
                is_external, account_type, lifecycle_state,
                signing_key_enc, rotation_key_enc, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 'anonymous_mirror', 'shadow', ?6, ?7, ?8)",
            params![
                plc.did,
                handle,
                display_name,
                proxied_avatar,
                bio,
                plc.signing_key_enc,
                plc.rotation_key_enc,
                now,
            ],
        ) {
            tracing::warn!("Failed to insert anonymous mirror user {}: {e}", plc.did);
            return ExternalActorOutcome::Skip;
        }
        let _ = conn.execute(
            "INSERT OR IGNORE INTO anonymous_mirror_actors (scope_key, did, created_at)
             VALUES (?1, ?2, ?3)",
            params![scope_key, plc.did, now],
        );
        if let Err(error) = emit_label(conn, cfg, &plc.did, None, LABEL_ANON_MIRROR) {
            tracing::warn!(%error, "could not label synced content");
        }
        return ExternalActorOutcome::Actor {
            did: plc.did,
            is_claimed_owner: false,
        };
    }

    // 2. Identifiable external user with stable numeric `author_id`.
    let uid = author_id.expect("checked Some above").to_string();
    let user_suppress_key = format!("{platform}:user:{uid}");
    if is_external_item_suppressed(conn, &user_suppress_key) {
        return ExternalActorOutcome::Skip;
    }

    type ExtRow = (String, Option<String>, String, String, Option<String>);
    let existing: Option<ExtRow> = conn
        .query_row(
            "SELECT shadow_did, owner_did, claim_status, sync_mode, last_ext_profile_at
             FROM external_identities
             WHERE platform = ?1 AND external_uid = ?2",
            params![platform, uid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .ok()
        .flatten();

    if let Some((shadow_did, owner_did, claim_status, sync_mode, last_profile_at)) = existing {
        if sync_mode == "paused" || sync_mode == "opt_out" || claim_status == "opted_out" {
            return ExternalActorOutcome::Skip;
        }

        if claim_status == "claimed" {
            // Claimed owner: NEVER overwrite their chosen Open Campus profile!
            let target_did = owner_did.unwrap_or(shadow_did);
            let is_newer = last_profile_at
                .as_deref()
                .is_none_or(|prev| event_created_at >= prev);
            if is_newer {
                let _ = conn.execute(
                    "UPDATE external_identities
                     SET last_ext_nickname = ?1,
                         last_ext_avatar = COALESCE(?2, last_ext_avatar),
                         last_ext_profile_at = ?3
                     WHERE platform = ?4 AND external_uid = ?5",
                    params![
                        display_name,
                        proxied_avatar,
                        event_created_at,
                        platform,
                        uid
                    ],
                );
            }
            return ExternalActorOutcome::Actor {
                did: target_did,
                is_claimed_owner: true,
            };
        }

        // Unclaimed shadow: update profile only when incoming record is >= last_ext_profile_at
        // so old historical comments never roll back a newer nickname/avatar.
        let is_newer = last_profile_at
            .as_deref()
            .is_none_or(|prev| event_created_at >= prev);
        if is_newer {
            let _ = conn.execute(
                "UPDATE users
                 SET display_name = ?1,
                     avatar_url = COALESCE(?2, avatar_url)
                 WHERE did = ?3 AND lifecycle_state = 'shadow'",
                params![display_name, proxied_avatar, shadow_did],
            );
            let _ = conn.execute(
                "UPDATE external_identities
                 SET last_ext_nickname = ?1,
                     last_ext_avatar = COALESCE(?2, last_ext_avatar),
                     last_ext_profile_at = ?3
                 WHERE platform = ?4 AND external_uid = ?5",
                params![
                    display_name,
                    proxied_avatar,
                    event_created_at,
                    platform,
                    uid
                ],
            );
        } else if proxied_avatar.is_some() {
            // Backfill avatar if shadow currently has none.
            let _ = conn.execute(
                "UPDATE users
                 SET avatar_url = COALESCE(avatar_url, ?1)
                 WHERE did = ?2 AND lifecycle_state = 'shadow'",
                params![proxied_avatar, shadow_did],
            );
        }

        return ExternalActorOutcome::Actor {
            did: shadow_did,
            is_claimed_owner: false,
        };
    }

    // 3. Brand-new external user -> mint compliant `did:plc` shadow account.
    let handle = format!("u{uid}.{platform}.{}", cfg.domain);
    let Ok(plc) = create_plc_identity(conn, cfg, &handle) else {
        tracing::warn!("Failed to create PLC identity for {platform}:u{uid}");
        return ExternalActorOutcome::Skip;
    };

    let bio = match platform {
        "dlxy" => "来自哆啦校圈的自动同步镜像账号 · 原账号本人可认领迁移或一键下架",
        "xym" => "来自校园喵「校园社区」的自动同步镜像账号 · 原账号本人可认领迁移或一键下架",
        _ => "来自旧平台的自动同步镜像账号",
    };

    if let Err(e) = conn.execute(
        "INSERT INTO users (
            did, handle, display_name, avatar_url, description,
            is_external, account_type, lifecycle_state,
            signing_key_enc, rotation_key_enc, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 'shadow', 'shadow', ?6, ?7, ?8)",
        params![
            plc.did,
            handle,
            display_name,
            proxied_avatar,
            bio,
            plc.signing_key_enc,
            plc.rotation_key_enc,
            now,
        ],
    ) {
        tracing::warn!("Failed to insert shadow user {}: {e}", plc.did);
        return ExternalActorOutcome::Skip;
    }

    if let Err(e) = conn.execute(
        "INSERT INTO external_identities (
            platform, external_uid, shadow_did, claim_status, sync_mode,
            last_ext_nickname, last_ext_avatar, last_ext_profile_at
         ) VALUES (?1, ?2, ?3, 'unclaimed', 'mirror_to_shadow', ?4, ?5, ?6)",
        params![
            platform,
            uid,
            plc.did,
            display_name,
            proxied_avatar,
            event_created_at,
        ],
    ) {
        tracing::warn!("Failed to insert external_identities for {platform}:u{uid}: {e}");
        return ExternalActorOutcome::Skip;
    }

    if let Err(error) = emit_label(
        conn,
        cfg,
        &plc.did,
        None,
        mirror_label_for_platform(platform),
    ) {
        tracing::warn!(%error, "could not label synced content");
    }
    ExternalActorOutcome::Actor {
        did: plc.did,
        is_claimed_owner: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_challenge_comments_without_false_positives() {
        assert!(is_challenge_comment("OC-7K3M9"));
        assert!(is_challenge_comment("迁移验证 OC-AB12CD 谢谢"));
        assert!(is_challenge_comment("北工大迁移码#OC-998877"));
        assert!(!is_challenge_comment("普通评论 OC-12"));
        assert!(!is_challenge_comment("DOC-7K3M9"));
        assert!(!is_challenge_comment("OC-7K3M9X1234567890"));
        assert!(!is_challenge_comment("今天食堂很好吃"));
    }
}
