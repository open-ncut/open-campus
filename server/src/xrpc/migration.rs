//! Claim, merge, and opt-out migration flow.
//!
//! The file is organized as: shadow search, challenge creation, challenge
//! verification, claim actions, and binding settings. The public handlers stay
//! thin; SQL/state transitions live in small helper functions below them.

use crate::auth::{
    hash_password, issue_tokens, normalize_handle, optional_viewer_did,
    require_primary_session_did, require_viewer_did, validate_handle,
};
use crate::db::rehome_user_data_tx;
use crate::invite::{AdmissionGate, CheckedAdmission};
use crate::labels::{
    emit_label, migrated_label_for_platform, mirror_label_for_platform, negate_label,
};
use crate::plc::{append_plc_handle_update, resolve_plc_did_doc};
use crate::security::hashed_client_ip;
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use chrono::{DateTime, Duration, Utc};
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde::Deserialize;
use serde_json::{Value, json};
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

    let query = ShadowSearch {
        term,
        platform_filter,
        pattern,
        post_id_dlxy,
        post_id_xym,
        limit,
    };
    let shadows = state
        .db
        .read(move |conn| Ok(search_shadow_views(conn, &cfg, &query)?))
        .await?;

    Ok(Json(json!({ "shadows": shadows })))
}

struct ShadowSearch {
    term: String,
    platform_filter: Option<&'static str>,
    pattern: String,
    post_id_dlxy: String,
    post_id_xym: String,
    limit: i64,
}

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

fn search_shadow_views(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    query: &ShadowSearch,
) -> rusqlite::Result<Vec<Value>> {
    load_shadow_rows(conn, query)?
        .into_iter()
        .map(|row| shadow_row_view(conn, cfg, row))
        .collect()
}

const SHADOW_SELECT: &str = "SELECT e.platform, e.external_uid, e.shadow_did, u.handle,
        u.display_name, u.avatar_url,
        (SELECT COUNT(*) FROM posts p WHERE p.author_did = e.shadow_did) AS posts_count,
        (SELECT COUNT(*) FROM follows f WHERE f.followee_did = e.shadow_did) AS followers_count
     FROM external_identities e
     JOIN users u ON u.did = e.shadow_did
     WHERE e.claim_status = 'unclaimed'";

fn read_shadow_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ShadowRow> {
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
}

fn load_shadow_rows(
    conn: &rusqlite::Connection,
    query: &ShadowSearch,
) -> rusqlite::Result<Vec<ShadowRow>> {
    if query.term.is_empty() {
        load_shadow_rows_without_term(conn, query)
    } else {
        load_shadow_rows_with_term(conn, query)
    }
}

fn load_shadow_rows_without_term(
    conn: &rusqlite::Connection,
    query: &ShadowSearch,
) -> rusqlite::Result<Vec<ShadowRow>> {
    let mut stmt = conn.prepare(&format!(
        "{SHADOW_SELECT} AND (?1 IS NULL OR e.platform = ?1)
         ORDER BY posts_count DESC, e.id DESC LIMIT ?2"
    ))?;
    stmt.query_map(params![query.platform_filter, query.limit], read_shadow_row)?
        .collect()
}

fn load_shadow_rows_with_term(
    conn: &rusqlite::Connection,
    query: &ShadowSearch,
) -> rusqlite::Result<Vec<ShadowRow>> {
    let mut stmt = conn.prepare(&format!(
        "{SHADOW_SELECT} AND (?1 IS NULL OR e.platform = ?1)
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
         ORDER BY posts_count DESC, e.id DESC LIMIT ?6"
    ))?;
    stmt.query_map(
        params![
            query.platform_filter,
            query.term,
            query.pattern,
            query.post_id_dlxy,
            query.post_id_xym,
            query.limit
        ],
        read_shadow_row,
    )?
    .collect()
}

fn shadow_row_view(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    row: ShadowRow,
) -> rusqlite::Result<Value> {
    let (platform, ext_uid, did, handle, display_name, avatar, posts_cnt, followers_cnt) = row;
    let sample_posts = collect_suggested_posts(conn, &did, &platform, 8)?;
    let sample_post_ids: Vec<String> = sample_posts.iter().map(|p| p.post_id.clone()).collect();
    let sample_posts_json: Vec<Value> = sample_posts.iter().map(SuggestedPost::to_json).collect();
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
    if let Some(av) = avatar.as_deref().and_then(|raw| cfg.local_asset_url(raw)) {
        item["avatar"] = json!(av);
    }
    Ok(item)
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

const OWN_SUGGESTED_POSTS_SQL: &str = "SELECT p.external_id, p.text, p.images_json, p.created_at,
            COALESCE(NULLIF(u.display_name, ''), u.handle)
     FROM posts p
     JOIN users u ON u.did = p.author_did
     WHERE p.author_did = ?1
       AND p.reply_parent_uri IS NULL
       AND p.external_id LIKE ?2
     ORDER BY p.created_at DESC
     LIMIT ?3";

const OTHER_SUGGESTED_POSTS_SQL: &str = "SELECT p.external_id, p.text, p.images_json, p.created_at,
            COALESCE(NULLIF(u.display_name, ''), u.handle)
     FROM posts p
     JOIN users u ON u.did = p.author_did
     WHERE p.author_did != ?1
       AND p.reply_parent_uri IS NULL
       AND p.external_id LIKE ?2
     ORDER BY p.created_at DESC
     LIMIT ?3";

type SuggestedRow = (String, String, String, String, String);

fn collect_suggested_posts(
    conn: &rusqlite::Connection,
    shadow_did: &str,
    platform: &str,
    limit: usize,
) -> rusqlite::Result<Vec<SuggestedPost>> {
    let prefix = format!("{platform}:post:");
    let like = format!("{prefix}%");
    let mut results = Vec::new();
    let mut seen = std::collections::HashSet::new();

    let own = load_suggested_rows(conn, OWN_SUGGESTED_POSTS_SQL, shadow_did, &like, limit)?;
    append_suggested(&mut results, &mut seen, &prefix, own, true);

    if results.len() < limit {
        let remaining = limit - results.len();
        let other = load_suggested_rows(
            conn,
            OTHER_SUGGESTED_POSTS_SQL,
            shadow_did,
            &like,
            remaining,
        )?;
        append_suggested(&mut results, &mut seen, &prefix, other, false);
    }
    Ok(results)
}

fn load_suggested_rows(
    conn: &rusqlite::Connection,
    sql: &str,
    shadow_did: &str,
    like: &str,
    limit: usize,
) -> rusqlite::Result<Vec<SuggestedRow>> {
    let mut stmt = conn.prepare(sql)?;
    stmt.query_map(params![shadow_did, like, limit as i64], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })?
    .collect()
}

fn append_suggested(
    results: &mut Vec<SuggestedPost>,
    seen: &mut std::collections::HashSet<String>,
    prefix: &str,
    rows: Vec<SuggestedRow>,
    is_own_post: bool,
) {
    for (ext_id, text, images_json, created_at, author_name) in rows {
        let Some(post_id) = ext_id.strip_prefix(prefix) else {
            continue;
        };
        if !seen.insert(post_id.to_string()) {
            continue;
        }
        results.push(SuggestedPost {
            post_id: post_id.to_string(),
            preview: summarize_post_preview(&text, &images_json),
            author_name,
            created_at,
            is_own_post,
        });
    }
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

    let now = Utc::now();
    let challenge = NewChallenge {
        id: Uuid::new_v4().to_string(),
        requester_did,
        ip_hash: hashed_client_ip(&headers, None, &state.config.jwt_secret),
        platform,
        external_uid,
        action,
        code: generate_challenge_code(),
        target_post_id: body
            .target_post_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        expires_at: (now + Duration::minutes(CHALLENGE_TTL_MINS)).to_rfc3339(),
        created_at: now.to_rfc3339(),
    };
    let one_hour_ago = (now - Duration::hours(1)).to_rfc3339();

    let db_challenge = challenge.clone();
    let suggested_posts = state
        .db
        .write(move |conn| create_challenge_in_tx(conn, &db_challenge, &one_hour_ago))
        .await?;

    Ok(Json(challenge_response(&challenge, suggested_posts)))
}

#[derive(Debug, Clone)]
struct NewChallenge {
    id: String,
    requester_did: Option<String>,
    ip_hash: String,
    platform: &'static str,
    external_uid: String,
    action: &'static str,
    code: String,
    target_post_id: Option<String>,
    expires_at: String,
    created_at: String,
}

fn create_challenge_in_tx(
    conn: &rusqlite::Connection,
    challenge: &NewChallenge,
    one_hour_ago: &str,
) -> XrpcResult<Vec<SuggestedPost>> {
    let shadow_did = load_challenge_target(conn, challenge)?;
    enforce_challenge_limits(conn, challenge, one_hour_ago)?;
    insert_challenge(conn, challenge)?;
    Ok(collect_suggested_posts(
        conn,
        &shadow_did,
        challenge.platform,
        10,
    )?)
}

fn load_challenge_target(
    conn: &rusqlite::Connection,
    challenge: &NewChallenge,
) -> XrpcResult<String> {
    let shadow_row: Option<(String, String)> = conn
        .query_row(
            "SELECT shadow_did, claim_status FROM external_identities
             WHERE platform = ?1 AND external_uid = ?2",
            params![challenge.platform, challenge.external_uid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((shadow_did, claim_status)) = shadow_row else {
        return Err(XrpcError::not_found("未找到该账号"));
    };
    if claim_status != "unclaimed" {
        return Err(XrpcError::bad_request("该账号已被关联或已下架"));
    }
    Ok(shadow_did)
}

fn enforce_challenge_limits(
    conn: &rusqlite::Connection,
    challenge: &NewChallenge,
    one_hour_ago: &str,
) -> XrpcResult<()> {
    let caller_recent: i64 = conn.query_row(
        "SELECT COUNT(*) FROM claim_challenges
         WHERE requester_ip_hash = ?1 AND created_at >= ?2",
        params![challenge.ip_hash, one_hour_ago],
        |r| r.get(0),
    )?;
    if caller_recent >= MAX_CHALLENGES_PER_HOUR_PER_CALLER {
        return Err(XrpcError::bad_request("操作过于频繁，请稍后再试"));
    }

    let target_recent: i64 = conn.query_row(
        "SELECT COUNT(*) FROM claim_challenges
         WHERE platform = ?1 AND external_uid = ?2 AND created_at >= ?3",
        params![challenge.platform, challenge.external_uid, one_hour_ago],
        |r| r.get(0),
    )?;
    if target_recent >= MAX_CHALLENGES_PER_HOUR_PER_TARGET {
        return Err(XrpcError::bad_request("该账号近期验证次数过多，请稍后再试"));
    }
    Ok(())
}

fn insert_challenge(conn: &rusqlite::Connection, challenge: &NewChallenge) -> XrpcResult<()> {
    conn.execute(
        "INSERT INTO claim_challenges (
            id, requester_did, requester_ip_hash, platform, external_uid,
            action, challenge_code, target_post_id, status, expires_at, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', ?9, ?10)",
        params![
            challenge.id,
            challenge.requester_did,
            challenge.ip_hash,
            challenge.platform,
            challenge.external_uid,
            challenge.action,
            challenge.code,
            challenge.target_post_id,
            challenge.expires_at,
            challenge.created_at,
        ],
    )?;
    Ok(())
}

fn challenge_response(challenge: &NewChallenge, suggested_posts: Vec<SuggestedPost>) -> Value {
    let suggested_post_ids: Vec<String> =
        suggested_posts.iter().map(|p| p.post_id.clone()).collect();
    let suggested_posts_json: Vec<Value> =
        suggested_posts.iter().map(SuggestedPost::to_json).collect();
    let platform_label = match challenge.platform {
        "dlxy" => "哆啦校圈",
        _ => "校园喵",
    };
    let instructions = format!(
        "在「{platform_label}」打开所选帖文，用本人账号评论 {}（勿匿名），完成后点击验证。",
        challenge.code
    );
    json!({
        "challengeId": challenge.id,
        "challengeCode": challenge.code,
        "platform": challenge.platform,
        "externalUid": challenge.external_uid,
        "action": challenge.action,
        "suggestedPostIds": suggested_post_ids,
        "suggestedPosts": suggested_posts_json,
        "expiresAt": challenge.expires_at,
        "instructions": instructions
    })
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
    #[serde(default)]
    pub invite_code: Option<String>,
}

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

pub async fn verify_and_apply(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<VerifyAndApplyInput>,
) -> XrpcResult<Json<Value>> {
    let challenge = load_and_validate_challenge(&state, &headers, &body.challenge_id).await?;
    let admission = if challenge.action == "claim_upgrade" || challenge.action == "claim_separate" {
        AdmissionGate::preflight(&state.db, &state.config, body.invite_code.as_deref()).await?
    } else {
        CheckedAdmission::open()
    };
    ensure_verification_post(&state, &challenge, &body.post_id).await?;
    ensure_challenge_verified(&state, &challenge.id).await?;

    // Pre-validate credentials before applying the migration.
    let creds = prepare_credentials(&state, &challenge.action, &body, admission).await?;
    let result = apply_verified_challenge(&state, &challenge, creds).await?;
    Ok(Json(result))
}

async fn ensure_verification_post(
    state: &AppState,
    challenge: &ChallengeRow,
    post_id: &str,
) -> XrpcResult<()> {
    let post_id_num: u64 = post_id
        .trim()
        .parse()
        .map_err(|_| XrpcError::bad_request("请选择一篇用于验证的帖文"))?;
    let expected_ext_id = format!("{}:post:{post_id_num}", challenge.platform);
    let exists = state
        .db
        .read(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT 1 FROM posts WHERE external_id = ?1 AND reply_parent_uri IS NULL",
                    params![expected_ext_id],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false))
        })
        .await?;
    if !exists {
        return Err(XrpcError::bad_request("所选帖文无效，请从列表中重新选择"));
    }
    Ok(())
}

async fn ensure_challenge_verified(state: &AppState, challenge_id: &str) -> XrpcResult<()> {
    // The server is closed: it never calls dlxy/xym. campus-sync records proof
    // in `claim_verifications` when it ingests the challenge comment. Clients
    // poll this endpoint while the proof is still in flight.
    if challenge_verification_exists(state, challenge_id).await? {
        return Ok(());
    }
    Err(XrpcError::bad_request_with_code(
        "VerificationPending",
        "验证评论尚未被 campus-sync 同步确认，请稍后重试",
    ))
}

async fn challenge_verification_exists(state: &AppState, challenge_id: &str) -> XrpcResult<bool> {
    let challenge_id = challenge_id.to_owned();
    state
        .db
        .read(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT 1 FROM claim_verifications
                     WHERE challenge_id = ?1 AND verified = 1",
                    params![challenge_id],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false))
        })
        .await
}

async fn load_and_validate_challenge(
    state: &AppState,
    headers: &HeaderMap,
    challenge_id: &str,
) -> XrpcResult<ChallengeRow> {
    let challenge = load_challenge(state, challenge_id).await?;
    ensure_challenge_pending(&challenge)?;
    if challenge_is_expired(&challenge) {
        expire_challenge(state, &challenge.id).await?;
        return Err(XrpcError::bad_request("验证口令已过期，请重新获取"));
    }
    authorize_merge_requester(state, headers, &challenge)?;
    Ok(challenge)
}

async fn load_challenge(state: &AppState, challenge_id: &str) -> XrpcResult<ChallengeRow> {
    let challenge_id = challenge_id.trim().to_owned();
    let row = state
        .db
        .read(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT id, requester_did, platform, external_uid, action, status, expires_at
                     FROM claim_challenges WHERE id = ?1",
                    params![challenge_id],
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
                .optional()?)
        })
        .await?;
    row.ok_or_else(|| XrpcError::not_found("验证口令不存在，请重新获取"))
}

fn ensure_challenge_pending(challenge: &ChallengeRow) -> XrpcResult<()> {
    if challenge.status != "pending" {
        return Err(XrpcError::bad_request("该验证口令已失效，请重新获取"));
    }
    Ok(())
}

fn challenge_is_expired(challenge: &ChallengeRow) -> bool {
    DateTime::parse_from_rfc3339(&challenge.expires_at)
        .is_ok_and(|exp| Utc::now() > exp.with_timezone(&Utc))
}

async fn expire_challenge(state: &AppState, challenge_id: &str) -> XrpcResult<()> {
    let challenge_id = challenge_id.to_owned();
    state
        .db
        .write(move |conn| {
            conn.execute(
                "UPDATE claim_challenges SET status = 'expired' WHERE id = ?1",
                params![challenge_id],
            )?;
            Ok(())
        })
        .await
}

fn authorize_merge_requester(
    state: &AppState,
    headers: &HeaderMap,
    challenge: &ChallengeRow,
) -> XrpcResult<()> {
    if challenge.action != "claim_merge" {
        return Ok(());
    }
    let caller_did = require_primary_session_did(headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    if challenge.requester_did.as_deref() != Some(caller_did.as_str()) {
        return Err(XrpcError::unauthorized(
            "当前登录账号与验证请求不一致，请重新获取口令",
        ));
    }
    Ok(())
}

async fn prepare_credentials(
    state: &AppState,
    action: &str,
    body: &VerifyAndApplyInput,
    admission: CheckedAdmission,
) -> XrpcResult<ApplyCredentials> {
    if action == "claim_upgrade" || action == "claim_separate" {
        return new_account_credentials(state, body, admission).await;
    }
    Ok(ApplyCredentials {
        handle: None,
        password_hash: None,
        email: None,
        display_name: None,
        admission,
    })
}

async fn new_account_credentials(
    state: &AppState,
    body: &VerifyAndApplyInput,
    admission: CheckedAdmission,
) -> XrpcResult<ApplyCredentials> {
    let handle = new_account_handle(state, body)?;
    let password_hash = new_account_password_hash(state, body).await?;
    Ok(ApplyCredentials {
        handle: Some(handle),
        password_hash: Some(password_hash),
        email: normalized_email(body),
        display_name: normalized_display_name(body),
        admission,
    })
}

fn new_account_handle(state: &AppState, body: &VerifyAndApplyInput) -> XrpcResult<String> {
    let raw_handle = body
        .handle
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| XrpcError::bad_request("请输入用户名"))?;
    let handle = normalize_handle(raw_handle, &state.config.domain);
    validate_handle(&handle, &state.config.domain).map_err(XrpcError::bad_request)?;
    Ok(handle)
}

async fn new_account_password_hash(
    state: &AppState,
    body: &VerifyAndApplyInput,
) -> XrpcResult<String> {
    let password = body
        .password
        .as_deref()
        .filter(|p| p.len() >= 8)
        .ok_or_else(|| XrpcError::bad_request("密码至少需要 8 位"))?;
    hash_password_with_limit(state, password.to_owned()).await
}

async fn hash_password_with_limit(state: &AppState, password: String) -> XrpcResult<String> {
    let _permit = state
        .password_semaphore
        .acquire()
        .await
        .map_err(|_| XrpcError::internal("Password hashing unavailable"))?;
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|e| XrpcError::internal(format!("hash task failed: {e}")))?
        .map_err(XrpcError::internal)
}

fn normalized_email(body: &VerifyAndApplyInput) -> Option<String> {
    body.email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_lowercase)
}

fn normalized_display_name(body: &VerifyAndApplyInput) -> Option<String> {
    body.display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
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
    let ext: Option<(String, String)> = tx
        .query_row(
            "SELECT shadow_did, claim_status FROM external_identities
             WHERE platform = ?1 AND external_uid = ?2",
            params![challenge.platform, challenge.external_uid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((shadow_did, claim_status)) = ext else {
        return Err(XrpcError::not_found("Target shadow identity disappeared"));
    };
    if claim_status != "unclaimed" {
        return Err(XrpcError::bad_request(
            "Target shadow identity has already been processed",
        ));
    }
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
    let taken: bool = tx
        .query_row(
            "SELECT 1 FROM users WHERE lower(handle) = lower(?1) AND did != ?2",
            params![new_handle, shadow_did],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false)
        || tx
            .query_row(
                "SELECT 1 FROM handle_aliases WHERE lower(old_handle) = lower(?1) AND did != ?2",
                params![new_handle, shadow_did],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
    if taken {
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
        Err(err) if is_constraint_violation(&err) => {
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

fn is_constraint_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation
    )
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
    let bindings = state
        .db
        .read(move |conn| Ok(load_bindings(conn, &viewer_did, &cfg)?))
        .await?;
    Ok(Json(json!({ "bindings": bindings })))
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BindingView {
    platform: String,
    external_uid: String,
    shadow_did: String,
    claim_status: String,
    sync_mode: String,
    show_heritage_badge: bool,
    last_external_nickname: Option<String>,
    avatar: Option<String>,
    claimed_at: Option<String>,
}

fn load_bindings(
    conn: &rusqlite::Connection,
    viewer_did: &str,
    cfg: &crate::config::Config,
) -> rusqlite::Result<Vec<BindingView>> {
    let mut stmt = conn.prepare(
        "SELECT e.platform, e.external_uid, e.shadow_did, e.claim_status, e.sync_mode,
                e.show_heritage_badge,
                COALESCE(NULLIF(e.last_ext_nickname, ''), u.display_name) AS nickname,
                u.avatar_url AS avatar,
                e.claimed_at
         FROM external_identities e
         LEFT JOIN users u ON u.did = e.shadow_did
         WHERE e.owner_did = ?1
         ORDER BY e.claimed_at DESC",
    )?;
    stmt.query_map(params![viewer_did], |r| {
        let avatar: Option<String> = r.get(7)?;
        Ok(BindingView {
            platform: r.get(0)?,
            external_uid: r.get(1)?,
            shadow_did: r.get(2)?,
            claim_status: r.get(3)?,
            sync_mode: r.get(4)?,
            show_heritage_badge: r.get::<_, i64>(5)? != 0,
            last_external_nickname: r.get(6)?,
            avatar: avatar.as_deref().and_then(|raw| cfg.local_asset_url(raw)),
            claimed_at: r.get(8)?,
        })
    })?
    .collect()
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
    let config = state.config.clone();
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let target = BindingTarget {
                platform,
                external_uid: &external_uid,
                viewer_did: &viewer_did,
            };
            ensure_owned_binding(&tx, &target)?;
            apply_sync_mode(&tx, &target, body.sync_mode.as_deref(), &now)?;
            apply_heritage_badge(&tx, &config, &target, body.show_heritage_badge)?;
            tx.commit()?;
            Ok(())
        })
        .await?;

    Ok(Json(json!({ "ok": true })))
}

struct BindingTarget<'a> {
    platform: &'static str,
    external_uid: &'a str,
    viewer_did: &'a str,
}

fn ensure_owned_binding(
    tx: &rusqlite::Transaction<'_>,
    target: &BindingTarget<'_>,
) -> XrpcResult<()> {
    let owns: bool = tx
        .query_row(
            "SELECT 1 FROM external_identities
             WHERE platform = ?1 AND external_uid = ?2 AND owner_did = ?3",
            params![target.platform, target.external_uid, target.viewer_did],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false);
    if !owns {
        return Err(XrpcError::not_found(
            "External identity binding not found for current user",
        ));
    }
    Ok(())
}

fn apply_sync_mode(
    tx: &rusqlite::Transaction<'_>,
    target: &BindingTarget<'_>,
    mode: Option<&str>,
    now: &str,
) -> XrpcResult<()> {
    let Some(mode) = mode else {
        return Ok(());
    };
    tx.execute(
        "UPDATE external_identities SET sync_mode = ?1
         WHERE platform = ?2 AND external_uid = ?3 AND owner_did = ?4",
        params![
            mode,
            target.platform,
            target.external_uid,
            target.viewer_did
        ],
    )?;

    let user_key = format!("{}:user:{}", target.platform, target.external_uid);
    if mode == "opt_out" {
        tx.execute(
            "INSERT OR REPLACE INTO suppressed_external_items (external_id, reason, actor_did, created_at)
             VALUES (?1, 'user_opted_out', ?2, ?3)",
            params![user_key, target.viewer_did, now],
        )?;
    } else {
        tx.execute(
            "DELETE FROM suppressed_external_items WHERE external_id = ?1 AND actor_did = ?2",
            params![user_key, target.viewer_did],
        )?;
    }
    Ok(())
}

fn apply_heritage_badge(
    tx: &rusqlite::Transaction<'_>,
    cfg: &crate::config::Config,
    target: &BindingTarget<'_>,
    show_badge: Option<bool>,
) -> XrpcResult<()> {
    let Some(show_badge) = show_badge else {
        return Ok(());
    };
    tx.execute(
        "UPDATE external_identities SET show_heritage_badge = ?1
         WHERE platform = ?2 AND external_uid = ?3 AND owner_did = ?4",
        params![
            i64::from(show_badge),
            target.platform,
            target.external_uid,
            target.viewer_did
        ],
    )?;
    if let Some(lbl) = migrated_label_for_platform(target.platform) {
        if show_badge {
            emit_label(tx, cfg, target.viewer_did, None, lbl)?;
        } else {
            negate_label(tx, cfg, target.viewer_did, lbl)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn challenge(expires_at: String) -> ChallengeRow {
        ChallengeRow {
            id: "challenge".to_owned(),
            requester_did: None,
            platform: "dlxy".to_owned(),
            external_uid: "42".to_owned(),
            action: "opt_out".to_owned(),
            status: "pending".to_owned(),
            expires_at,
        }
    }

    #[test]
    fn platform_filter_is_normalized_and_closed() {
        assert_eq!(validate_platform(" DLXY ").unwrap(), "dlxy");
        assert_eq!(validate_platform("xym").unwrap(), "xym");
        assert!(validate_platform("threads").is_err());
    }

    #[test]
    fn external_uid_must_be_a_positive_integer() {
        assert_eq!(validate_external_uid(" 42 ").unwrap(), "42");
        assert!(validate_external_uid("").is_err());
        assert!(validate_external_uid("0").is_err());
        assert!(validate_external_uid("4x").is_err());
    }

    #[test]
    fn challenge_expiry_uses_the_stored_timestamp() {
        let past = (Utc::now() - Duration::minutes(1)).to_rfc3339();
        let future = (Utc::now() + Duration::minutes(1)).to_rfc3339();
        assert!(challenge_is_expired(&challenge(past)));
        assert!(!challenge_is_expired(&challenge(future)));
    }
}
