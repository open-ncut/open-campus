use crate::auth::{
    hash_password, issue_tokens, normalize_handle, optional_viewer_did,
    require_primary_session_did, require_viewer_did, validate_handle,
};
use crate::db::rehome_user_data_tx;
use crate::labels::{
    emit_label, migrated_label_for_platform, mirror_label_for_platform, negate_label,
};
use crate::plc::{append_plc_handle_update, resolve_plc_did_doc};
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Duration, Utc};
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const CHALLENGE_ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CHALLENGE_TTL_MINS: i64 = 15;
const MAX_CHALLENGES_PER_HOUR_PER_CALLER: i64 = 10;
const MAX_CHALLENGES_PER_HOUR_PER_TARGET: i64 = 5;

fn validate_platform(raw: &str) -> Result<&'static str, XrpcError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dlxy" => Ok("dlxy"),
        "xym" => Ok("xym"),
        _ => Err(XrpcError::bad_request(
            "Unsupported platform (expected 'dlxy' or 'xym')",
        )),
    }
}

fn validate_external_uid(raw: &str) -> Result<String, XrpcError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Err(XrpcError::bad_request(
            "externalUid must be a positive numeric string",
        ));
    }
    let parsed: u64 = trimmed
        .parse()
        .map_err(|_| XrpcError::bad_request("Invalid externalUid"))?;
    if parsed == 0 {
        return Err(XrpcError::bad_request("externalUid must be positive"));
    }
    Ok(parsed.to_string())
}

fn validate_action(raw: &str) -> Result<&'static str, XrpcError> {
    match raw.trim() {
        "claim_upgrade" => Ok("claim_upgrade"),
        "claim_merge" => Ok("claim_merge"),
        "claim_separate" => Ok("claim_separate"),
        "opt_out" => Ok("opt_out"),
        _ => Err(XrpcError::bad_request(
            "Unsupported action (expected claim_upgrade, claim_merge, claim_separate, or opt_out)",
        )),
    }
}

fn generate_challenge_code() -> String {
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 6];
    let _ = rng.fill(&mut bytes);
    let mut code = String::from("OC-");
    for b in bytes {
        code.push(CHALLENGE_ALPHABET[usize::from(b) % CHALLENGE_ALPHABET.len()] as char);
    }
    code
}

fn hash_requester_ip(headers: &HeaderMap, salt: &str) -> String {
    let raw_ip = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or("local");
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b":");
    hasher.update(raw_ip.as_bytes());
    hex::encode(&hasher.finalize()[..16])
}

#[derive(Debug, Deserialize)]
pub struct SearchShadowQuery {
    pub q: Option<String>,
    pub platform: Option<String>,
    pub limit: Option<usize>,
}

pub async fn search_shadow(
    State(state): State<AppState>,
    Query(q): Query<SearchShadowQuery>,
) -> XrpcResult<Json<Value>> {
    let term = q.q.unwrap_or_default().trim().to_string();
    let platform_filter = match q
        .platform
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(p) => Some(validate_platform(p)?),
        None => None,
    };
    let limit = q.limit.unwrap_or(30).min(100) as i64;
    let cfg = state.config.clone();
    let escaped = term
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{escaped}%");
    let post_id_dlxy = format!("dlxy:post:{term}");
    let post_id_xym = format!("xym:post:{term}");

    let shadows: Vec<Value> = state.db.with_conn(|conn| {
        type ShadowRow = (
            String,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            i64,
            i64,
        );

        let rows: Vec<ShadowRow> = if term.is_empty() {
            let mut stmt = match conn.prepare(
                "SELECT e.platform, e.external_uid, e.shadow_did, u.handle, u.display_name, u.avatar_url,
                        (SELECT COUNT(*) FROM posts p WHERE p.author_did = e.shadow_did) AS posts_count,
                        (SELECT COUNT(*) FROM follows f WHERE f.followee_did = e.shadow_did) AS followers_count
                 FROM external_identities e
                 JOIN users u ON u.did = e.shadow_did
                 WHERE e.claim_status = 'unclaimed'
                   AND (?1 IS NULL OR e.platform = ?1)
                 ORDER BY posts_count DESC, e.id DESC
                 LIMIT ?2",
            ) {
                Ok(s) => s,
                Err(_) => return vec![],
            };
            stmt.query_map(params![platform_filter, limit], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })
            .ok()
            .map(|it| it.filter_map(Result::ok).collect())
            .unwrap_or_default()
        } else {
            let mut stmt = match conn.prepare(
                "SELECT e.platform, e.external_uid, e.shadow_did, u.handle, u.display_name, u.avatar_url,
                        (SELECT COUNT(*) FROM posts p WHERE p.author_did = e.shadow_did) AS posts_count,
                        (SELECT COUNT(*) FROM follows f WHERE f.followee_did = e.shadow_did) AS followers_count
                 FROM external_identities e
                 JOIN users u ON u.did = e.shadow_did
                 WHERE e.claim_status = 'unclaimed'
                   AND (?1 IS NULL OR e.platform = ?1)
                   AND (
                        e.external_uid = ?2
                        OR u.display_name LIKE ?3 ESCAPE '\\'
                        OR u.handle LIKE ?3 ESCAPE '\\'
                        OR EXISTS (
                            SELECT 1 FROM posts p
                            WHERE p.author_did = e.shadow_did
                              AND (p.external_id = ?4 OR p.external_id = ?5 OR p.text LIKE ?3 ESCAPE '\\')
                        )
                   )
                 ORDER BY posts_count DESC, e.id DESC
                 LIMIT ?6",
            ) {
                Ok(s) => s,
                Err(_) => return vec![],
            };
            stmt.query_map(
                params![
                    platform_filter,
                    term,
                    pattern,
                    post_id_dlxy,
                    post_id_xym,
                    limit
                ],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                    ))
                },
            )
            .ok()
            .map(|it| it.filter_map(Result::ok).collect())
            .unwrap_or_default()
        };

        rows.into_iter()
            .map(
                |(platform, ext_uid, did, handle, display_name, avatar, posts_cnt, followers_cnt)| {
                    let sample_posts = collect_suggested_posts(conn, &did, &platform, 8);
                    let sample_post_ids: Vec<String> =
                        sample_posts.iter().map(|p| p.post_id.clone()).collect();
                    let sample_posts_json: Vec<Value> =
                        sample_posts.iter().map(SuggestedPost::to_json).collect();
                    let mut item = json!({
                        "platform": platform,
                        "externalUid": ext_uid,
                        "shadowDid": did,
                        "handle": handle,
                        "displayName": display_name.unwrap_or_else(|| handle.clone()),
                        "postsCount": posts_cnt,
                        "followersCount": followers_cnt,
                        "samplePostIds": sample_post_ids,
                        "samplePosts": sample_posts_json,
                    });
                    if let Some(av) = avatar
                        .as_deref()
                        .and_then(|raw| cfg.local_asset_url(raw))
                    {
                        item["avatar"] = json!(av);
                    }
                    item
                },
            )
            .collect()
    });

    Ok(Json(json!({ "shadows": shadows })))
}

#[derive(Debug, Clone)]
struct SuggestedPost {
    post_id: String,
    preview: String,
    author_name: String,
    created_at: String,
    is_own_post: bool,
}

impl SuggestedPost {
    fn to_json(&self) -> Value {
        json!({
            "postId": self.post_id,
            "preview": self.preview,
            "authorName": self.author_name,
            "createdAt": self.created_at,
            "isOwnPost": self.is_own_post,
        })
    }
}

fn summarize_post_preview(text: &str, images_json: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        let trimmed = images_json.trim();
        let has_images = !trimmed.is_empty() && trimmed != "[]";
        return if has_images {
            "[图片帖]".to_string()
        } else {
            "公开帖文".to_string()
        };
    }
    const MAX_CHARS: usize = 28;
    let mut chars = collapsed.chars();
    let prefix: String = chars.by_ref().take(MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn collect_suggested_posts(
    conn: &rusqlite::Connection,
    shadow_did: &str,
    platform: &str,
    limit: usize,
) -> Vec<SuggestedPost> {
    let prefix = format!("{platform}:post:");
    let like = format!("{prefix}%");
    let mut results: Vec<SuggestedPost> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    if let Ok(mut stmt) = conn.prepare(
        "SELECT p.external_id, p.text, p.images_json, p.created_at,
                COALESCE(NULLIF(u.display_name, ''), u.handle)
         FROM posts p
         JOIN users u ON u.did = p.author_did
         WHERE p.author_did = ?1
           AND p.reply_parent_uri IS NULL
           AND p.external_id LIKE ?2
         ORDER BY p.created_at DESC
         LIMIT ?3",
    ) && let Ok(iter) = stmt.query_map(params![shadow_did, like, limit as i64], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    }) {
        for (ext_id, text, images_json, created_at, author_name) in iter.filter_map(Result::ok) {
            if let Some(pid) = ext_id.strip_prefix(&prefix)
                && seen.insert(pid.to_string())
            {
                results.push(SuggestedPost {
                    post_id: pid.to_string(),
                    preview: summarize_post_preview(&text, &images_json),
                    author_name,
                    created_at,
                    is_own_post: true,
                });
            }
        }
    }

    if results.len() < limit {
        let remaining = (limit - results.len()) as i64;
        if let Ok(mut stmt) = conn.prepare(
            "SELECT p.external_id, p.text, p.images_json, p.created_at,
                    COALESCE(NULLIF(u.display_name, ''), u.handle)
             FROM posts p
             JOIN users u ON u.did = p.author_did
             WHERE p.author_did != ?1
               AND p.reply_parent_uri IS NULL
               AND p.external_id LIKE ?2
             ORDER BY p.created_at DESC
             LIMIT ?3",
        ) && let Ok(iter) = stmt.query_map(params![shadow_did, like, remaining], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        }) {
            for (ext_id, text, images_json, created_at, author_name) in iter.filter_map(Result::ok)
            {
                if let Some(pid) = ext_id.strip_prefix(&prefix)
                    && seen.insert(pid.to_string())
                {
                    results.push(SuggestedPost {
                        post_id: pid.to_string(),
                        preview: summarize_post_preview(&text, &images_json),
                        author_name,
                        created_at,
                        is_own_post: false,
                    });
                }
            }
        }
    }

    results
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateChallengeInput {
    pub platform: String,
    pub external_uid: String,
    pub action: String,
    pub target_post_id: Option<String>,
}

pub async fn create_challenge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateChallengeInput>,
) -> XrpcResult<Json<Value>> {
    let platform = validate_platform(&body.platform)?;
    let external_uid = validate_external_uid(&body.external_uid)?;
    let action = validate_action(&body.action)?;

    let requester_did = if action == "claim_merge" {
        Some(
            require_primary_session_did(&headers, &state.config.jwt_secret)
                .map_err(XrpcError::unauthorized)?,
        )
    } else {
        optional_viewer_did(&headers, &state.config.jwt_secret)
    };

    let ip_hash = hash_requester_ip(&headers, &state.config.jwt_secret);
    let now = Utc::now();
    let one_hour_ago = (now - Duration::hours(1)).to_rfc3339();
    let expires_at = (now + Duration::minutes(CHALLENGE_TTL_MINS)).to_rfc3339();
    let created_at = now.to_rfc3339();
    let challenge_id = Uuid::new_v4().to_string();
    let challenge_code = generate_challenge_code();
    let target_post_id = body
        .target_post_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let suggested_posts = state
        .db
        .with_conn(|conn| -> XrpcResult<Vec<SuggestedPost>> {
            // Verify target shadow exists and is unclaimed.
            let shadow_row: Option<(String, String)> = conn
                .query_row(
                    "SELECT shadow_did, claim_status FROM external_identities
                 WHERE platform = ?1 AND external_uid = ?2",
                    params![platform, external_uid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .map_err(|e| XrpcError::internal(e.to_string()))?;

            let Some((shadow_did, claim_status)) = shadow_row else {
                return Err(XrpcError::not_found("未找到该账号"));
            };
            if claim_status != "unclaimed" {
                return Err(XrpcError::bad_request("该账号已被关联或已下架"));
            }

            // Rate limit by caller IP hash and by target external identity.
            let caller_recent: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM claim_challenges
                 WHERE requester_ip_hash = ?1 AND created_at >= ?2",
                    params![ip_hash, one_hour_ago],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if caller_recent >= MAX_CHALLENGES_PER_HOUR_PER_CALLER {
                return Err(XrpcError::bad_request("操作过于频繁，请稍后再试"));
            }

            let target_recent: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM claim_challenges
                 WHERE platform = ?1 AND external_uid = ?2 AND created_at >= ?3",
                    params![platform, external_uid, one_hour_ago],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if target_recent >= MAX_CHALLENGES_PER_HOUR_PER_TARGET {
                return Err(XrpcError::bad_request("该账号近期验证次数过多，请稍后再试"));
            }

            conn.execute(
                "INSERT INTO claim_challenges (
                id, requester_did, requester_ip_hash, platform, external_uid,
                action, challenge_code, target_post_id, status, expires_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', ?9, ?10)",
                params![
                    challenge_id,
                    requester_did,
                    ip_hash,
                    platform,
                    external_uid,
                    action,
                    challenge_code,
                    target_post_id,
                    expires_at,
                    created_at,
                ],
            )
            .map_err(|e| XrpcError::internal(format!("Failed to create challenge: {e}")))?;

            Ok(collect_suggested_posts(conn, &shadow_did, platform, 10))
        })?;

    let suggested_post_ids: Vec<String> =
        suggested_posts.iter().map(|p| p.post_id.clone()).collect();
    let suggested_posts_json: Vec<Value> =
        suggested_posts.iter().map(SuggestedPost::to_json).collect();

    let platform_label = if platform == "dlxy" {
        "哆啦校圈"
    } else {
        "校园喵"
    };
    let instructions = format!(
        "在「{platform_label}」打开所选帖文，用本人账号评论 {challenge_code}（勿匿名），完成后点击验证。"
    );

    Ok(Json(json!({
        "challengeId": challenge_id,
        "challengeCode": challenge_code,
        "platform": platform,
        "externalUid": external_uid,
        "action": action,
        "suggestedPostIds": suggested_post_ids,
        "suggestedPosts": suggested_posts_json,
        "expiresAt": expires_at,
        "instructions": instructions
    })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyAndApplyInput {
    pub challenge_id: String,
    pub post_id: String,
    pub handle: Option<String>,
    pub password: Option<String>,
    pub email: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ChallengeRow {
    pub id: String,
    pub requester_did: Option<String>,
    pub platform: String,
    pub external_uid: String,
    pub action: String,
    pub status: String,
    pub expires_at: String,
}

#[derive(Debug, Clone)]
pub(crate) struct ApplyCredentials {
    pub handle: Option<String>,
    pub password_hash: Option<String>,
    pub email: Option<String>,
    pub display_name: Option<String>,
}

pub async fn verify_and_apply(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<VerifyAndApplyInput>,
) -> XrpcResult<Json<Value>> {
    let challenge = load_and_validate_challenge(&state, &headers, &body.challenge_id)?;
    let post_id_num: u64 = body
        .post_id
        .trim()
        .parse()
        .map_err(|_| XrpcError::bad_request("请选择一篇用于验证的帖文"))?;
    let expected_ext_id = format!("{}:post:{post_id_num}", challenge.platform);
    let post_exists: bool = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT 1 FROM posts WHERE external_id = ?1 AND reply_parent_uri IS NULL",
            params![expected_ext_id],
            |_| Ok(true),
        )
        .optional()
        .unwrap_or(None)
        .unwrap_or(false)
    });
    if !post_exists {
        return Err(XrpcError::bad_request("所选帖文无效，请从列表中重新选择"));
    }
    // The server is closed: it never calls dlxy/xym. campus-sync records proof
    // in `claim_verifications` when it ingests the challenge comment.
    let verified: bool = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT 1 FROM claim_verifications
             WHERE challenge_id = ?1 AND verified = 1",
            params![challenge.id],
            |_| Ok(true),
        )
        .optional()
        .unwrap_or(None)
        .unwrap_or(false)
    });
    if !verified {
        return Err(XrpcError::bad_request(
            "验证评论尚未被 campus-sync 同步确认，请稍后重试",
        ));
    }

    // Pre-validate credentials before applying the migration.
    let creds = prepare_credentials(&state, &challenge.action, &body).await?;
    let result = apply_verified_challenge(&state, &challenge, creds)?;
    Ok(Json(result))
}

fn load_and_validate_challenge(
    state: &AppState,
    headers: &HeaderMap,
    challenge_id: &str,
) -> XrpcResult<ChallengeRow> {
    let row: Option<ChallengeRow> = state.db.with_conn(|conn| {
        conn.query_row(
            "SELECT id, requester_did, platform, external_uid, action, status, expires_at
             FROM claim_challenges WHERE id = ?1",
            params![challenge_id.trim()],
            |r| {
                Ok(ChallengeRow {
                    id: r.get(0)?,
                    requester_did: r.get(1)?,
                    platform: r.get(2)?,
                    external_uid: r.get(3)?,
                    action: r.get(4)?,
                    status: r.get(5)?,
                    expires_at: r.get(6)?,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    });

    let Some(challenge) = row else {
        return Err(XrpcError::not_found("验证口令不存在，请重新获取"));
    };
    if challenge.status != "pending" {
        return Err(XrpcError::bad_request("该验证口令已失效，请重新获取"));
    }
    if let Ok(exp) = DateTime::parse_from_rfc3339(&challenge.expires_at)
        && Utc::now() > exp.with_timezone(&Utc)
    {
        state.db.with_conn(|conn| {
            let _ = conn.execute(
                "UPDATE claim_challenges SET status = 'expired' WHERE id = ?1",
                params![challenge.id],
            );
        });
        return Err(XrpcError::bad_request("验证口令已过期，请重新获取"));
    }

    if challenge.action == "claim_merge" {
        let caller_did = require_primary_session_did(headers, &state.config.jwt_secret)
            .map_err(XrpcError::unauthorized)?;
        if challenge.requester_did.as_deref() != Some(caller_did.as_str()) {
            return Err(XrpcError::unauthorized(
                "当前登录账号与验证请求不一致，请重新获取口令",
            ));
        }
    }

    Ok(challenge)
}

async fn prepare_credentials(
    state: &AppState,
    action: &str,
    body: &VerifyAndApplyInput,
) -> XrpcResult<ApplyCredentials> {
    if action == "claim_upgrade" || action == "claim_separate" {
        let raw_handle = body
            .handle
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| XrpcError::bad_request("请输入用户名"))?;
        let handle = normalize_handle(raw_handle, &state.config.domain);
        validate_handle(&handle, &state.config.domain).map_err(XrpcError::bad_request)?;

        let password = body
            .password
            .as_deref()
            .filter(|p| p.len() >= 8)
            .ok_or_else(|| XrpcError::bad_request("密码至少需要 8 位"))?;
        let password_owned = password.to_string();
        let password_hash = {
            let _permit = state
                .password_semaphore
                .acquire()
                .await
                .map_err(|_| XrpcError::internal("Password hashing unavailable"))?;
            tokio::task::spawn_blocking(move || hash_password(&password_owned))
                .await
                .map_err(|e| XrpcError::internal(format!("hash task failed: {e}")))?
                .map_err(XrpcError::internal)?
        };
        let email = body
            .email
            .as_deref()
            .map(str::trim)
            .filter(|e| !e.is_empty())
            .map(str::to_lowercase);
        let display_name = body
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);

        Ok(ApplyCredentials {
            handle: Some(handle),
            password_hash: Some(password_hash),
            email,
            display_name,
        })
    } else {
        Ok(ApplyCredentials {
            handle: None,
            password_hash: None,
            email: None,
            display_name: None,
        })
    }
}

/// Executes the state transition for a verified migration challenge inside one SQLite transaction.
/// Separated from live HTTP fetching so all 4 migration paths are deterministically testable.
pub(crate) fn apply_verified_challenge(
    state: &AppState,
    challenge: &ChallengeRow,
    creds: ApplyCredentials,
) -> XrpcResult<Value> {
    let now = Utc::now().to_rfc3339();
    let cfg = &state.config;

    state.db.with_conn_mut(|conn| -> XrpcResult<Value> {
        let tx = conn
            .transaction()
            .map_err(|e| XrpcError::internal(format!("begin migration tx failed: {e}")))?;

        // Re-check status inside transaction for atomicity.
        let ext: Option<(String, String)> = tx
            .query_row(
                "SELECT shadow_did, claim_status FROM external_identities
                 WHERE platform = ?1 AND external_uid = ?2",
                params![challenge.platform, challenge.external_uid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| XrpcError::internal(e.to_string()))?;

        let Some((shadow_did, claim_status)) = ext else {
            return Err(XrpcError::not_found("Target shadow identity disappeared"));
        };
        if claim_status != "unclaimed" {
            return Err(XrpcError::bad_request(
                "Target shadow identity has already been processed",
            ));
        }

        let old_shadow_handle: String = tx
            .query_row(
                "SELECT handle FROM users WHERE did = ?1",
                params![shadow_did],
                |r| r.get(0),
            )
            .map_err(|e| XrpcError::internal(e.to_string()))?;

        tx.execute(
            "UPDATE claim_challenges SET status = 'verified' WHERE id = ?1",
            params![challenge.id],
        )
        .map_err(|e| XrpcError::internal(e.to_string()))?;

        match challenge.action.as_str() {
            "claim_upgrade" | "claim_separate" => {
                let new_handle = creds
                    .handle
                    .ok_or_else(|| XrpcError::bad_request("Missing new handle"))?;
                let password_hash = creds
                    .password_hash
                    .ok_or_else(|| XrpcError::bad_request("Missing password hash"))?;

                let handle_conflict: bool = tx
                    .query_row(
                        "SELECT 1 FROM users WHERE lower(handle) = lower(?1) AND did != ?2",
                        params![new_handle, shadow_did],
                        |_| Ok(true),
                    )
                    .optional()
                    .unwrap_or(None)
                    .unwrap_or(false)
                    || tx
                        .query_row(
                            "SELECT 1 FROM handle_aliases WHERE lower(old_handle) = lower(?1) AND did != ?2",
                            params![new_handle, shadow_did],
                            |_| Ok(true),
                        )
                        .optional()
                        .unwrap_or(None)
                        .unwrap_or(false);
                if handle_conflict {
                    return Err(XrpcError::bad_request("该用户名已被占用，请更换一个"));
                }

                let upd = tx.execute(
                    "UPDATE users SET
                        handle = ?1,
                        email = ?2,
                        password_hash = ?3,
                        display_name = COALESCE(?4, display_name),
                        is_external = 0,
                        account_type = 'active',
                        lifecycle_state = 'active',
                        claimed_at = ?5
                     WHERE did = ?6",
                    params![
                        new_handle,
                        creds.email,
                        password_hash,
                        creds.display_name,
                        now,
                        shadow_did,
                    ],
                );
                if let Err(err) = upd {
                    let is_constraint = matches!(
                        err,
                        rusqlite::Error::SqliteFailure(ref f, _)
                            if f.code == rusqlite::ErrorCode::ConstraintViolation
                    );
                    if is_constraint {
                        return Err(XrpcError::bad_request("用户名或邮箱已被占用"));
                    }
                    return Err(XrpcError::internal(format!("upgrade shadow failed: {err}")));
                }

                // Permanently reserve the old shadow handle as an alias.
                tx.execute(
                    "INSERT OR REPLACE INTO handle_aliases (old_handle, did, reserved_until, created_at)
                     VALUES (?1, ?2, NULL, ?3)",
                    params![old_shadow_handle, shadow_did, now],
                )
                .map_err(|e| XrpcError::internal(e.to_string()))?;

                append_plc_handle_update(&tx, cfg, &shadow_did, &new_handle)
                    .map_err(XrpcError::internal)?;

                tx.execute(
                    "UPDATE external_identities SET
                        owner_did = ?1,
                        claim_status = 'claimed',
                        sync_mode = 'mirror_to_owner',
                        verified_via = 'comment_challenge',
                        claimed_at = ?2
                     WHERE platform = ?3 AND external_uid = ?4",
                    params![shadow_did, now, challenge.platform, challenge.external_uid],
                )
                .map_err(|e| XrpcError::internal(e.to_string()))?;

                // Transition labels: revoke mirror badge, emit heritage badge.
                negate_label(
                    &tx,
                    cfg,
                    &shadow_did,
                    mirror_label_for_platform(&challenge.platform),
                );
                if let Some(migrated_lbl) = migrated_label_for_platform(&challenge.platform) {
                    emit_label(&tx, cfg, &shadow_did, None, migrated_lbl);
                }

                let (posts_count, followers_count, unread_notifications) =
                    collect_account_stats(&tx, &shadow_did);
                let did_doc = resolve_plc_did_doc(&tx, cfg, &shadow_did);

                tx.commit()
                    .map_err(|e| XrpcError::internal(format!("commit upgrade failed: {e}")))?;

                let (access_jwt, refresh_jwt) =
                    issue_tokens(&shadow_did, &cfg.jwt_secret).map_err(XrpcError::internal)?;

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
            "claim_merge" => {
                let primary_did = challenge
                    .requester_did
                    .as_deref()
                    .ok_or_else(|| XrpcError::unauthorized("claim_merge requires an active session"))?;

                let primary_active: bool = tx
                    .query_row(
                        "SELECT lifecycle_state = 'active' FROM users WHERE did = ?1",
                        params![primary_did],
                        |r| r.get(0),
                    )
                    .optional()
                    .unwrap_or(None)
                    .unwrap_or(false);
                if !primary_active {
                    return Err(XrpcError::bad_request("Primary account must be active"));
                }

                // Atomically re-home posts/replies/likes/reposts/follows/notifications into `primary_did`.
                let posts_moved = rehome_user_data_tx(&tx, &shadow_did, primary_did, &now)
                    .map_err(XrpcError::internal)?;

                tx.execute(
                    "UPDATE users SET
                        lifecycle_state = 'merged',
                        merged_into_did = ?1,
                        claimed_at = ?2
                     WHERE did = ?3",
                    params![primary_did, now, shadow_did],
                )
                .map_err(|e| XrpcError::internal(e.to_string()))?;

                tx.execute(
                    "INSERT OR REPLACE INTO did_aliases (old_did, canonical_did, created_at)
                     VALUES (?1, ?2, ?3)",
                    params![shadow_did, primary_did, now],
                )
                .map_err(|e| XrpcError::internal(e.to_string()))?;
                tx.execute(
                    "INSERT OR REPLACE INTO handle_aliases (old_handle, did, reserved_until, created_at)
                     VALUES (?1, ?2, NULL, ?3)",
                    params![old_shadow_handle, primary_did, now],
                )
                .map_err(|e| XrpcError::internal(e.to_string()))?;

                tx.execute(
                    "UPDATE external_identities SET
                        owner_did = ?1,
                        claim_status = 'claimed',
                        sync_mode = 'mirror_to_owner',
                        verified_via = 'comment_challenge',
                        claimed_at = ?2
                     WHERE platform = ?3 AND external_uid = ?4",
                    params![primary_did, now, challenge.platform, challenge.external_uid],
                )
                .map_err(|e| XrpcError::internal(e.to_string()))?;

                negate_label(
                    &tx,
                    cfg,
                    &shadow_did,
                    mirror_label_for_platform(&challenge.platform),
                );
                if let Some(migrated_lbl) = migrated_label_for_platform(&challenge.platform) {
                    emit_label(&tx, cfg, primary_did, None, migrated_lbl);
                }

                let (posts_count, followers_count, unread_notifications) =
                    collect_account_stats(&tx, primary_did);

                tx.commit()
                    .map_err(|e| XrpcError::internal(format!("commit merge failed: {e}")))?;

                Ok(json!({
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
                }))
            }
            "opt_out" => {
                // Record user-level and post-level suppression tombstones so sync permanently skips them.
                let user_key = format!("{}:user:{}", challenge.platform, challenge.external_uid);
                tx.execute(
                    "INSERT OR REPLACE INTO suppressed_external_items (external_id, reason, actor_did, created_at)
                     VALUES (?1, 'user_opted_out', ?2, ?3)",
                    params![user_key, shadow_did, now],
                )
                .map_err(|e| XrpcError::internal(e.to_string()))?;

                let ext_ids: Vec<String> = {
                    let mut stmt = tx
                        .prepare(
                            "SELECT external_id FROM posts WHERE author_did = ?1 AND external_id IS NOT NULL",
                        )
                        .map_err(|e| XrpcError::internal(e.to_string()))?;
                    stmt.query_map(params![shadow_did], |r| r.get(0))
                        .map_err(|e| XrpcError::internal(e.to_string()))?
                        .filter_map(Result::ok)
                        .collect()
                };
                for ext_id in &ext_ids {
                    let _ = tx.execute(
                        "INSERT OR REPLACE INTO suppressed_external_items (external_id, reason, actor_did, created_at)
                         VALUES (?1, 'user_opted_out', ?2, ?3)",
                        params![ext_id, shadow_did, now],
                    );
                }

                let removed_posts = tx
                    .execute("DELETE FROM posts WHERE author_did = ?1", params![shadow_did])
                    .map_err(|e| XrpcError::internal(e.to_string()))?;

                tx.execute(
                    "UPDATE users SET
                        display_name = '已退出镜像',
                        description = '原账号作者已申请下架并停止同步镜像',
                        avatar_url = NULL,
                        banner_url = NULL,
                        lifecycle_state = 'opted_out'
                     WHERE did = ?1",
                    params![shadow_did],
                )
                .map_err(|e| XrpcError::internal(e.to_string()))?;

                tx.execute(
                    "UPDATE external_identities SET
                        claim_status = 'opted_out',
                        sync_mode = 'opt_out',
                        verified_via = 'comment_challenge',
                        claimed_at = ?1
                     WHERE platform = ?2 AND external_uid = ?3",
                    params![now, challenge.platform, challenge.external_uid],
                )
                .map_err(|e| XrpcError::internal(e.to_string()))?;

                negate_label(
                    &tx,
                    cfg,
                    &shadow_did,
                    mirror_label_for_platform(&challenge.platform),
                );

                tx.commit()
                    .map_err(|e| XrpcError::internal(format!("commit opt_out failed: {e}")))?;

                Ok(json!({
                    "ok": true,
                    "action": "opt_out",
                    "shadowDid": shadow_did,
                    "removedPosts": removed_posts
                }))
            }
            _ => Err(XrpcError::bad_request("Unsupported migration action")),
        }
    })
}

fn collect_account_stats(conn: &rusqlite::Connection, did: &str) -> (i64, i64, i64) {
    let posts: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM posts WHERE author_did = ?1",
            params![did],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let followers: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM follows WHERE followee_did = ?1",
            params![did],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let unread: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM notifications WHERE recipient_did = ?1 AND is_read = 0",
            params![did],
            |r| r.get(0),
        )
        .unwrap_or(0);
    (posts, followers, unread)
}

pub async fn list_bindings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let cfg = state.config.clone();

    let bindings: Vec<Value> = state.db.with_conn(|conn| {
        let mut stmt = match conn.prepare(
            "SELECT e.platform, e.external_uid, e.shadow_did, e.claim_status, e.sync_mode,
                    e.show_heritage_badge,
                    COALESCE(NULLIF(e.last_ext_nickname, ''), u.display_name) AS nickname,
                    u.avatar_url AS avatar,
                    e.claimed_at
             FROM external_identities e
             LEFT JOIN users u ON u.did = e.shadow_did
             WHERE e.owner_did = ?1
             ORDER BY e.claimed_at DESC",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        stmt.query_map(params![viewer_did], |r| {
            let platform: String = r.get(0)?;
            let external_uid: String = r.get(1)?;
            let shadow_did: String = r.get(2)?;
            let claim_status: String = r.get(3)?;
            let sync_mode: String = r.get(4)?;
            let show_badge: i64 = r.get(5)?;
            let last_nick: Option<String> = r.get(6)?;
            let avatar: Option<String> = r.get(7)?;
            let avatar = avatar.as_deref().and_then(|raw| cfg.local_asset_url(raw));
            let claimed_at: Option<String> = r.get(8)?;
            Ok(json!({
                "platform": platform,
                "externalUid": external_uid,
                "shadowDid": shadow_did,
                "claimStatus": claim_status,
                "syncMode": sync_mode,
                "showHeritageBadge": show_badge != 0,
                "lastExternalNickname": last_nick,
                "avatar": avatar,
                "claimedAt": claimed_at
            }))
        })
        .ok()
        .map(|it| it.filter_map(Result::ok).collect())
        .unwrap_or_default()
    });

    Ok(Json(json!({ "bindings": bindings })))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSyncModeInput {
    pub platform: String,
    pub external_uid: String,
    pub sync_mode: Option<String>,
    pub show_heritage_badge: Option<bool>,
}

pub async fn update_sync_mode(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UpdateSyncModeInput>,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    let platform = validate_platform(&body.platform)?;
    let external_uid = validate_external_uid(&body.external_uid)?;

    if let Some(ref mode) = body.sync_mode
        && !matches!(mode.as_str(), "mirror_to_owner" | "paused" | "opt_out")
    {
        return Err(XrpcError::bad_request(
            "syncMode must be mirror_to_owner, paused, or opt_out",
        ));
    }

    let now = Utc::now().to_rfc3339();
    state.db.with_conn_mut(|conn| -> XrpcResult<()> {
        let tx = conn
            .transaction()
            .map_err(|e| XrpcError::internal(e.to_string()))?;

        let owns: bool = tx
            .query_row(
                "SELECT 1 FROM external_identities
                 WHERE platform = ?1 AND external_uid = ?2 AND owner_did = ?3",
                params![platform, external_uid, viewer_did],
                |_| Ok(true),
            )
            .optional()
            .unwrap_or(None)
            .unwrap_or(false);
        if !owns {
            return Err(XrpcError::not_found(
                "External identity binding not found for current user",
            ));
        }

        if let Some(ref mode) = body.sync_mode {
            tx.execute(
                "UPDATE external_identities SET sync_mode = ?1
                 WHERE platform = ?2 AND external_uid = ?3 AND owner_did = ?4",
                params![mode, platform, external_uid, viewer_did],
            )
            .map_err(|e| XrpcError::internal(e.to_string()))?;

            let user_key = format!("{platform}:user:{external_uid}");
            if mode == "opt_out" {
                let _ = tx.execute(
                    "INSERT OR REPLACE INTO suppressed_external_items (external_id, reason, actor_did, created_at)
                     VALUES (?1, 'user_opted_out', ?2, ?3)",
                    params![user_key, viewer_did, now],
                );
            } else {
                let _ = tx.execute(
                    "DELETE FROM suppressed_external_items WHERE external_id = ?1 AND actor_did = ?2",
                    params![user_key, viewer_did],
                );
            }
        }

        if let Some(show_badge) = body.show_heritage_badge {
            tx.execute(
                "UPDATE external_identities SET show_heritage_badge = ?1
                 WHERE platform = ?2 AND external_uid = ?3 AND owner_did = ?4",
                params![i64::from(show_badge), platform, external_uid, viewer_did],
            )
            .map_err(|e| XrpcError::internal(e.to_string()))?;

            if let Some(lbl) = migrated_label_for_platform(platform) {
                if show_badge {
                    emit_label(&tx, &state.config, &viewer_did, None, lbl);
                } else {
                    negate_label(&tx, &state.config, &viewer_did, lbl);
                }
            }
        }

        tx.commit().map_err(|e| XrpcError::internal(e.to_string()))?;
        Ok(())
    })?;

    Ok(Json(json!({ "ok": true })))
}
