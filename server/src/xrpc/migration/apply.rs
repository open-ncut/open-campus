use super::load_unclaimed_shadow_did;
use crate::auth::issue_tokens;
use crate::db::rehome_user_data_tx;
use crate::invite::CheckedAdmission;
use crate::labels::{
    emit_label, migrated_label_for_platform, mirror_label_for_platform, negate_label,
};
use crate::plc::{append_plc_handle_update, resolve_plc_did_doc};
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult};
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct ChallengeRow {
    pub id: String,
    pub requester_did: Option<String>,
    pub platform: String,
    pub external_uid: String,
    pub action: String,
    pub status: String,
    pub expires_at: String,
}

#[derive(Debug, Clone)]
pub struct ApplyCredentials {
    pub handle: Option<String>,
    pub password_hash: Option<String>,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub admission: CheckedAdmission,
}

/// Executes the state transition for a verified migration challenge inside one SQLite transaction.
/// The caller must authenticate the requester and verify the challenge proof first.
pub async fn apply_verified_challenge(
    state: &AppState,
    challenge: &ChallengeRow,
    creds: ApplyCredentials,
) -> XrpcResult<Value> {
    let now_dt = Utc::now();
    let now = now_dt.to_rfc3339();
    let cfg = state.config.clone();
    let challenge = challenge.clone();

    state
        .db
        .write(move |conn| {
            let cfg = &cfg;
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let (shadow_did, old_shadow_handle) = load_claim_target(&tx, &challenge)?;

            tx.execute(
                "UPDATE claim_challenges SET status = 'verified' WHERE id = ?1",
                params![challenge.id],
            )?;

            match challenge.action.as_str() {
                "claim_upgrade" | "claim_separate" => apply_claim_upgrade(
                    tx,
                    cfg,
                    &challenge,
                    creds,
                    &shadow_did,
                    &old_shadow_handle,
                    now_dt,
                    &now,
                ),
                "claim_merge" => {
                    apply_claim_merge(tx, cfg, &challenge, &shadow_did, &old_shadow_handle, &now)
                }
                "opt_out" => apply_opt_out(tx, cfg, &challenge, &shadow_did, &now),
                _ => Err(XrpcError::bad_request("Unsupported migration action")),
            }
        })
        .await
}

fn load_claim_target(
    tx: &rusqlite::Transaction<'_>,
    challenge: &ChallengeRow,
) -> XrpcResult<(String, String)> {
    let shadow_did = load_unclaimed_shadow_did(
        tx,
        &challenge.platform,
        &challenge.external_uid,
        "Target shadow identity disappeared",
        "Target shadow identity has already been processed",
    )?;
    let old_shadow_handle: String = tx.query_row(
        "SELECT handle FROM users WHERE did = ?1",
        params![shadow_did],
        |r| r.get(0),
    )?;
    Ok((shadow_did, old_shadow_handle))
}

fn ensure_handle_available(
    tx: &rusqlite::Transaction<'_>,
    new_handle: &str,
    shadow_did: &str,
) -> XrpcResult<()> {
    if crate::xrpc::server::handle_taken(tx, new_handle, Some(shadow_did))? {
        return Err(XrpcError::bad_request("该用户名已被占用，请更换一个"));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_claim_upgrade(
    tx: rusqlite::Transaction<'_>,
    cfg: &crate::config::Config,
    challenge: &ChallengeRow,
    creds: ApplyCredentials,
    shadow_did: &str,
    old_shadow_handle: &str,
    now_dt: DateTime<Utc>,
    now: &str,
) -> XrpcResult<Value> {
    let ApplyCredentials {
        handle,
        password_hash,
        email,
        display_name,
        admission,
    } = creds;
    let verified_admission = admission.verify_in_tx(&tx, cfg, now_dt)?;
    let new_handle = handle
        .as_deref()
        .ok_or_else(|| XrpcError::bad_request("Missing new handle"))?;
    let password_hash = password_hash
        .as_deref()
        .ok_or_else(|| XrpcError::bad_request("Missing password hash"))?;
    ensure_handle_available(&tx, new_handle, shadow_did)?;

    upgrade_shadow_profile(
        &tx,
        new_handle,
        email.as_deref(),
        password_hash,
        display_name.as_deref(),
        verified_admission.invited_by_did(),
        shadow_did,
        now,
    )?;
    verified_admission.finalize_redemption(&tx, shadow_did, now_dt)?;
    reserve_handle_alias(&tx, old_shadow_handle, shadow_did, now)?;
    append_plc_handle_update(&tx, cfg, shadow_did, new_handle)
        .map_err(|e| XrpcError::internal(e.to_string()))?;
    claim_external_binding(&tx, challenge, shadow_did, now)?;
    transition_claim_labels(&tx, cfg, &challenge.platform, shadow_did, shadow_did)?;

    let stats = collect_account_stats(&tx, shadow_did);
    let did_doc = resolve_plc_did_doc(&tx, cfg, shadow_did);
    tx.commit()
        .map_err(|e| XrpcError::internal(format!("commit upgrade failed: {e}")))?;

    upgrade_response(cfg, challenge, shadow_did, new_handle, stats, did_doc)
}

#[allow(clippy::too_many_arguments)]
fn upgrade_shadow_profile(
    tx: &rusqlite::Transaction<'_>,
    new_handle: &str,
    email: Option<&str>,
    password_hash: &str,
    display_name: Option<&str>,
    invited_by_did: Option<&str>,
    shadow_did: &str,
    now: &str,
) -> XrpcResult<()> {
    let updated = tx.execute(
        "UPDATE users SET
            handle = ?1,
            email = ?2,
            password_hash = ?3,
            display_name = COALESCE(?4, display_name),
            is_external = 0,
            account_type = 'active',
            lifecycle_state = 'active',
            claimed_at = ?5,
            invited_by_did = COALESCE(?6, invited_by_did)
         WHERE did = ?7",
        params![
            new_handle,
            email,
            password_hash,
            display_name,
            now,
            invited_by_did,
            shadow_did,
        ],
    );
    match updated {
        Ok(_) => Ok(()),
        Err(err) if crate::xrpc::server::is_constraint_violation(&err) => {
            Err(XrpcError::bad_request("用户名或邮箱已被占用"))
        }
        Err(err) => Err(XrpcError::internal(format!("upgrade shadow failed: {err}"))),
    }
}

fn reserve_handle_alias(
    tx: &rusqlite::Transaction<'_>,
    old_handle: &str,
    did: &str,
    now: &str,
) -> XrpcResult<()> {
    tx.execute(
        "INSERT OR REPLACE INTO handle_aliases (old_handle, did, reserved_until, created_at)
         VALUES (?1, ?2, NULL, ?3)",
        params![old_handle, did, now],
    )?;
    Ok(())
}

fn claim_external_binding(
    tx: &rusqlite::Transaction<'_>,
    challenge: &ChallengeRow,
    owner_did: &str,
    now: &str,
) -> XrpcResult<()> {
    tx.execute(
        "UPDATE external_identities SET
            owner_did = ?1,
            claim_status = 'claimed',
            sync_mode = 'mirror_to_owner',
            verified_via = 'comment_challenge',
            claimed_at = ?2
         WHERE platform = ?3 AND external_uid = ?4",
        params![owner_did, now, challenge.platform, challenge.external_uid],
    )?;
    Ok(())
}

fn transition_claim_labels(
    tx: &rusqlite::Transaction<'_>,
    cfg: &crate::config::Config,
    platform: &str,
    mirror_did: &str,
    owner_did: &str,
) -> XrpcResult<()> {
    negate_label(tx, cfg, mirror_did, mirror_label_for_platform(platform))?;
    if let Some(migrated_lbl) = migrated_label_for_platform(platform) {
        emit_label(tx, cfg, owner_did, None, migrated_lbl)?;
    }
    Ok(())
}

fn upgrade_response(
    cfg: &crate::config::Config,
    challenge: &ChallengeRow,
    shadow_did: &str,
    new_handle: &str,
    stats: (i64, i64, i64),
    did_doc: Option<Value>,
) -> XrpcResult<Value> {
    let (posts_count, followers_count, unread_notifications) = stats;
    let (access_jwt, refresh_jwt) =
        issue_tokens(shadow_did, &cfg.jwt_secret).map_err(XrpcError::internal)?;
    Ok(json!({
        "ok": true,
        "action": challenge.action,
        "did": shadow_did,
        "handle": new_handle,
        "didDoc": did_doc,
        "accessJwt": access_jwt,
        "refreshJwt": refresh_jwt,
        "inherited": {
            "postsCount": posts_count,
            "followersCount": followers_count,
            "unreadNotifications": unread_notifications
        }
    }))
}

fn apply_claim_merge(
    tx: rusqlite::Transaction<'_>,
    cfg: &crate::config::Config,
    challenge: &ChallengeRow,
    shadow_did: &str,
    old_shadow_handle: &str,
    now: &str,
) -> XrpcResult<Value> {
    let primary_did = challenge
        .requester_did
        .as_deref()
        .ok_or_else(|| XrpcError::unauthorized("claim_merge requires an active session"))?;
    ensure_primary_active(&tx, primary_did)?;

    // Atomically re-home posts/replies/likes/reposts/follows/notifications into `primary_did`.
    let posts_moved =
        rehome_user_data_tx(&tx, shadow_did, primary_did, now).map_err(XrpcError::internal)?;
    mark_merged(&tx, shadow_did, primary_did, now)?;
    reserve_handle_alias(&tx, old_shadow_handle, primary_did, now)?;
    claim_external_binding(&tx, challenge, primary_did, now)?;
    transition_claim_labels(&tx, cfg, &challenge.platform, shadow_did, primary_did)?;

    let stats = collect_account_stats(&tx, primary_did);
    tx.commit()
        .map_err(|e| XrpcError::internal(format!("commit merge failed: {e}")))?;

    Ok(merge_response(primary_did, shadow_did, posts_moved, stats))
}

fn ensure_primary_active(tx: &rusqlite::Transaction<'_>, primary_did: &str) -> XrpcResult<()> {
    let active: bool = tx
        .query_row(
            "SELECT lifecycle_state = 'active' FROM users WHERE did = ?1",
            params![primary_did],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    if !active {
        return Err(XrpcError::bad_request("Primary account must be active"));
    }
    Ok(())
}

fn mark_merged(
    tx: &rusqlite::Transaction<'_>,
    shadow_did: &str,
    primary_did: &str,
    now: &str,
) -> XrpcResult<()> {
    tx.execute(
        "UPDATE users SET
            lifecycle_state = 'merged',
            merged_into_did = ?1,
            claimed_at = ?2
         WHERE did = ?3",
        params![primary_did, now, shadow_did],
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO did_aliases (old_did, canonical_did, created_at)
         VALUES (?1, ?2, ?3)",
        params![shadow_did, primary_did, now],
    )?;
    Ok(())
}

fn merge_response(
    primary_did: &str,
    shadow_did: &str,
    posts_moved: usize,
    stats: (i64, i64, i64),
) -> Value {
    let (posts_count, followers_count, unread_notifications) = stats;
    json!({
        "ok": true,
        "action": "claim_merge",
        "primaryDid": primary_did,
        "mergedShadowDid": shadow_did,
        "postsMoved": posts_moved,
        "totals": {
            "postsCount": posts_count,
            "followersCount": followers_count,
            "unreadNotifications": unread_notifications
        }
    })
}

fn apply_opt_out(
    tx: rusqlite::Transaction<'_>,
    cfg: &crate::config::Config,
    challenge: &ChallengeRow,
    shadow_did: &str,
    now: &str,
) -> XrpcResult<Value> {
    let removed_posts = suppress_user_and_posts(&tx, challenge, shadow_did, now)?;
    mark_opted_out(&tx, challenge, shadow_did, now)?;
    negate_label(
        &tx,
        cfg,
        shadow_did,
        mirror_label_for_platform(&challenge.platform),
    )?;

    tx.commit()
        .map_err(|e| XrpcError::internal(format!("commit opt_out failed: {e}")))?;

    Ok(json!({
        "ok": true,
        "action": "opt_out",
        "shadowDid": shadow_did,
        "removedPosts": removed_posts
    }))
}

fn suppress_user_and_posts(
    tx: &rusqlite::Transaction<'_>,
    challenge: &ChallengeRow,
    shadow_did: &str,
    now: &str,
) -> XrpcResult<usize> {
    let user_key = format!("{}:user:{}", challenge.platform, challenge.external_uid);
    suppress_external_item(tx, &user_key, shadow_did, now)?;

    let ext_ids: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT external_id FROM posts WHERE author_did = ?1 AND external_id IS NOT NULL",
        )?;
        stmt.query_map(params![shadow_did], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    for ext_id in &ext_ids {
        suppress_external_item(tx, ext_id, shadow_did, now)?;
    }

    Ok(tx.execute(
        "DELETE FROM posts WHERE author_did = ?1",
        params![shadow_did],
    )?)
}

fn suppress_external_item(
    tx: &rusqlite::Transaction<'_>,
    external_id: &str,
    actor_did: &str,
    now: &str,
) -> XrpcResult<()> {
    tx.execute(
        "INSERT OR REPLACE INTO suppressed_external_items (external_id, reason, actor_did, created_at)
         VALUES (?1, 'user_opted_out', ?2, ?3)",
        params![external_id, actor_did, now],
    )?;
    Ok(())
}

fn mark_opted_out(
    tx: &rusqlite::Transaction<'_>,
    challenge: &ChallengeRow,
    shadow_did: &str,
    now: &str,
) -> XrpcResult<()> {
    tx.execute(
        "UPDATE users SET
            display_name = '已退出镜像',
            description = '原账号作者已申请下架并停止同步镜像',
            avatar_url = NULL,
            banner_url = NULL,
            lifecycle_state = 'opted_out'
         WHERE did = ?1",
        params![shadow_did],
    )?;
    tx.execute(
        "UPDATE external_identities SET
            claim_status = 'opted_out',
            sync_mode = 'opt_out',
            verified_via = 'comment_challenge',
            claimed_at = ?1
         WHERE platform = ?2 AND external_uid = ?3",
        params![now, challenge.platform, challenge.external_uid],
    )?;
    Ok(())
}

fn collect_account_stats(conn: &rusqlite::Connection, did: &str) -> (i64, i64, i64) {
    conn.query_row(
        "SELECT
            (SELECT COUNT(*) FROM posts WHERE author_did = ?1),
            (SELECT COUNT(*) FROM follows WHERE followee_did = ?1),
            (SELECT COUNT(*) FROM notifications WHERE recipient_did = ?1 AND is_read = 0)",
        params![did],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap_or((0, 0, 0))
}
