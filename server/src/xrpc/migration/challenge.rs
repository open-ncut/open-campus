use super::apply::{ApplyCredentials, ChallengeRow, apply_verified_challenge};
use super::search::{SuggestedPost, collect_suggested_posts};
use super::{load_unclaimed_shadow_did, validate_action, validate_external_uid, validate_platform};
use crate::auth::{
    hash_password, normalize_handle, optional_viewer_did, require_primary_session_did,
    validate_handle,
};
use crate::invite::{AdmissionGate, CheckedAdmission};
use crate::security::{OptionalPeerIp, hashed_client_ip};
use crate::state::AppState;
use crate::xrpc::{
    XrpcError, XrpcResult,
    server::{normalize_email, validate_password},
};
use axum::{Json, extract::State, http::HeaderMap};
use chrono::{DateTime, Duration, Utc};
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

const CHALLENGE_ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CHALLENGE_TTL_MINS: i64 = 15;
const MAX_CHALLENGES_PER_HOUR_PER_CALLER: i64 = 10;
const MAX_CHALLENGES_PER_HOUR_PER_TARGET: i64 = 5;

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
    OptionalPeerIp(peer_ip): OptionalPeerIp,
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
        ip_hash: hashed_client_ip(
            &headers,
            peer_ip,
            &state.config.trusted_proxies,
            &state.config.jwt_secret,
        ),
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
    let shadow_did = load_unclaimed_shadow_did(
        conn,
        challenge.platform,
        &challenge.external_uid,
        "未找到该账号",
        "该账号已被关联或已下架",
    )?;
    enforce_challenge_limits(conn, challenge, one_hour_ago)?;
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
    Ok(collect_suggested_posts(
        conn,
        &shadow_did,
        challenge.platform,
        10,
    )?)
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

fn challenge_response(challenge: &NewChallenge, suggested_posts: Vec<SuggestedPost>) -> Value {
    let suggested_post_ids: Vec<String> =
        suggested_posts.iter().map(|p| p.post_id.clone()).collect();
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
        "suggestedPosts": suggested_posts,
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
    let id = challenge_id.to_owned();
    let verified = state
        .db
        .read(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT 1 FROM claim_verifications
                     WHERE challenge_id = ?1 AND verified = 1",
                    params![id],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false))
        })
        .await?;
    if verified {
        return Ok(());
    }
    Err(XrpcError::bad_request_with_code(
        "VerificationPending",
        "验证评论尚未被 campus-sync 同步确认，请稍后重试",
    ))
}

async fn load_and_validate_challenge(
    state: &AppState,
    headers: &HeaderMap,
    challenge_id: &str,
) -> XrpcResult<ChallengeRow> {
    let challenge_id = challenge_id.trim().to_owned();
    let challenge = state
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
        .await?
        .ok_or_else(|| XrpcError::not_found("验证口令不存在，请重新获取"))?;

    if challenge.status != "pending" {
        return Err(XrpcError::bad_request("该验证口令已失效，请重新获取"));
    }
    if challenge_is_expired(&challenge) {
        let id = challenge.id.clone();
        state
            .db
            .write(move |conn| {
                conn.execute(
                    "UPDATE claim_challenges SET status = 'expired' WHERE id = ?1",
                    params![id],
                )?;
                Ok(())
            })
            .await?;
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

pub(super) fn challenge_is_expired(challenge: &ChallengeRow) -> bool {
    DateTime::parse_from_rfc3339(&challenge.expires_at)
        .is_ok_and(|exp| Utc::now() > exp.with_timezone(&Utc))
}

async fn prepare_credentials(
    state: &AppState,
    action: &str,
    body: &VerifyAndApplyInput,
    admission: CheckedAdmission,
) -> XrpcResult<ApplyCredentials> {
    if action != "claim_upgrade" && action != "claim_separate" {
        return Ok(ApplyCredentials {
            handle: None,
            password_hash: None,
            email: None,
            display_name: None,
            admission,
        });
    }
    let raw_handle = body
        .handle
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| XrpcError::bad_request("请输入用户名"))?;
    let handle = normalize_handle(raw_handle, &state.config.domain);
    validate_handle(&handle, &state.config.domain).map_err(XrpcError::bad_request)?;
    let password = validate_password(body.password.as_deref())?.to_owned();
    let email = body
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(normalize_email)
        .transpose()?;
    let password_hash = state
        .password_task(move || hash_password(&password))
        .await?;
    Ok(ApplyCredentials {
        handle: Some(handle),
        password_hash: Some(password_hash),
        email,
        display_name: body
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
        admission,
    })
}
