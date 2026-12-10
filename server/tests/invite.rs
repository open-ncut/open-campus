use axum::{
    Router,
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use open_campus_server::{
    auth::{anonymous_allowed, hash_password, issue_tokens, issue_tokens_with_flags},
    config::{Config, RequireLogin},
    db::Db,
    invite::{
        AdminIssueOptions, AdminListFilter, AdminListStatus, AdminRevokeTarget, INVITE_TTL_DAYS,
        admin_issue, admin_list, admin_revoke,
    },
    plc::create_plc_identity,
    security::IpCidr,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::net::SocketAddr;
use tower::ServiceExt;

const ALICE: &str = "did:web:alice.test";
const BOB: &str = "did:web:bob.test";
const CREATED_AT: &str = "2026-12-01T00:00:00Z";

const DESCRIBE_SERVER: &str = "/xrpc/com.atproto.server.describeServer";
const CREATE_ACCOUNT: &str = "/xrpc/com.atproto.server.createAccount";
const CREATE_SESSION: &str = "/xrpc/com.atproto.server.createSession";
const DELETE_ACCOUNT: &str = "/xrpc/com.atproto.server.deleteAccount";
const INVITE_STATUS: &str = "/xrpc/app.openncut.invite.getStatus";
const INVITE_CREATE: &str = "/xrpc/app.openncut.invite.create";
const INVITE_REVOKE: &str = "/xrpc/app.openncut.invite.revoke";
const INVITE_VALIDATE: &str = "/xrpc/app.openncut.invite.validate";
const REMOVED_ADMIN_ISSUE: &str = "/admin/invites/issue";
const MIGRATION_VERIFY_AND_APPLY: &str = "/xrpc/org.openncut.migration.verifyAndApply";

struct Harness {
    app: Router,
    db: Db,
    cfg: Config,
    alice: String,
    bob: String,
}

impl Harness {
    fn new(invite_required: bool, require_login: RequireLogin) -> Self {
        Self::with_rate_limit(invite_required, require_login, 0)
    }

    fn with_rate_limit(
        invite_required: bool,
        require_login: RequireLogin,
        rate_limit_per_min: u32,
    ) -> Self {
        let mut cfg = Config::from_env();
        cfg.invite_required = invite_required;
        cfg.require_login = require_login;
        cfg.rate_limit_per_min = rate_limit_per_min;
        cfg.auth_session_per_min = if rate_limit_per_min == 0 {
            0
        } else {
            rate_limit_per_min
        };
        cfg.invite_probe_per_min = if rate_limit_per_min == 0 {
            0
        } else {
            rate_limit_per_min
        };
        cfg.key_secret = "invite-integration-test-key-secret".to_owned();
        Self::from_config(cfg)
    }

    fn from_config(cfg: Config) -> Self {
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            for (did, handle) in [(ALICE, "alice.campus.local"), (BOB, "bob.campus.local")] {
                conn.execute(
                    "INSERT INTO users (did, handle, is_external, account_type, lifecycle_state, created_at)
                     VALUES (?1, ?2, 0, 'active', 'active', ?3)",
                    params![did, handle, CREATED_AT],
                )
                .unwrap();
            }
        });
        let alice = issue_tokens(ALICE, &cfg.jwt_secret).unwrap().0;
        let bob = issue_tokens(BOB, &cfg.jwt_secret).unwrap().0;
        let app = build_router(AppState::new(cfg.clone(), db.clone()));
        Self {
            app,
            db,
            cfg,
            alice,
            bob,
        }
    }

    async fn get(&self, path: &str, token: Option<&str>) -> (StatusCode, Value) {
        let mut builder = Request::get(path);
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let response = self
            .app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1_000_000).await.unwrap();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        (status, body)
    }

    async fn post(
        &self,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::post(path);
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let req_body = match body {
            Some(val) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(val.to_string())
            }
            None => Body::empty(),
        };
        let response = self
            .app
            .clone()
            .oneshot(builder.body(req_body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), 1_000_000).await.unwrap();
        let parsed = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        (status, parsed)
    }

    async fn create_invite(&self, token: &str) -> (StatusCode, Value) {
        self.post(INVITE_CREATE, Some(token), None).await
    }

    fn plc_op_count(&self) -> i64 {
        self.db.with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM plc_operations", [], |r| r.get(0))
                .unwrap()
        })
    }
}

#[tokio::test]
async fn describe_server_reflects_invite_required_config() {
    let required = Harness::new(true, RequireLogin::On);
    let (status, body) = required.get(DESCRIBE_SERVER, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["inviteCodeRequired"], json!(true));

    let optional = Harness::new(false, RequireLogin::Off);
    let (status, body) = optional.get(DESCRIBE_SERVER, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["inviteCodeRequired"], json!(false));
}

#[tokio::test]
async fn create_account_enforces_invite_code_and_redeems_atomically() {
    let h = Harness::new(true, RequireLogin::On);

    // Missing invite code fails with InvalidInviteCode and creates no PLC state.
    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "noinvite",
                "email": "noinvite@example.test",
                "password": "password123"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "InvalidInviteCode");
    assert_eq!(h.plc_op_count(), 0);

    // Alice creates an invite code.
    let (status, created) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let code = created["code"].as_str().unwrap().to_string();
    let code_id = created["id"].as_str().unwrap().to_string();

    // Add a share card to verify share attribution is preserved alongside invite redemption.
    h.db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO share_cards (id, post_uri, author_did, created_at)
             VALUES ('sc_inv01', 'at://did:web:alice.test/app.bsky.feed.post/p1', ?1, ?2)",
            params![ALICE, CREATED_AT],
        )
        .unwrap();
    });

    // Valid code redeems successfully.
    let (status, signup) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "newuser",
                "email": "newuser@example.test",
                "password": "password123",
                "inviteCode": code,
                "shareCardId": "sc_inv01"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{signup}");
    let new_did = signup["did"].as_str().unwrap().to_string();
    assert!(h.plc_op_count() > 0);

    // Verify users.invited_by_did, invite_codes.used_at/used_by_did, and share_conversions.
    let invited_by: Option<String> = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT invited_by_did FROM users WHERE did = ?1",
            params![new_did],
            |r| r.get(0),
        )
        .unwrap()
    });
    assert_eq!(invited_by.as_deref(), Some(ALICE));

    let (used_at, used_by): (Option<String>, Option<String>) = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT used_at, used_by_did FROM invite_codes WHERE id = ?1",
            params![code_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    });
    assert!(used_at.is_some());
    assert_eq!(used_by.as_deref(), Some(new_did.as_str()));

    let share_conv: i64 = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM share_conversions WHERE card_id = 'sc_inv01' AND user_did = ?1",
            params![new_did],
            |r| r.get(0),
        )
        .unwrap()
    });
    assert_eq!(share_conv, 1);

    // Replaying the same code fails and does not add PLC operations.
    let ops_before_replay = h.plc_op_count();
    let (status, replay) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "replayuser",
                "email": "replay@example.test",
                "password": "password123",
                "inviteCode": code
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{replay}");
    assert_eq!(replay["error"], "InvalidInviteCode");
    assert_eq!(h.plc_op_count(), ops_before_replay);
}

#[tokio::test]
async fn create_account_rejects_expired_and_revoked_codes_without_orphaning_plc() {
    let h = Harness::new(true, RequireLogin::On);

    // Create two codes for Alice: one we expire, one we revoke.
    let (_, first) = h.create_invite(&h.alice).await;
    let expired_code = first["code"].as_str().unwrap().to_string();
    let expired_id = first["id"].as_str().unwrap().to_string();
    h.db.with_conn(|conn| {
        conn.execute(
            "UPDATE invite_codes SET expires_at = '2020-01-01T00:00:00Z' WHERE id = ?1",
            params![expired_id],
        )
        .unwrap();
    });

    let (_, second) = h.create_invite(&h.alice).await;
    let revoked_code = second["code"].as_str().unwrap().to_string();
    let revoked_id = second["id"].as_str().unwrap().to_string();
    let (status, rev_body) = h
        .post(
            INVITE_REVOKE,
            Some(&h.alice),
            Some(json!({ "id": revoked_id })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{rev_body}");

    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "expireduser",
                "email": "expired@example.test",
                "password": "password123",
                "inviteCode": expired_code
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "InvalidInviteCode");
    assert_eq!(h.plc_op_count(), 0);

    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "revokeduser",
                "email": "revoked@example.test",
                "password": "password123",
                "inviteCode": revoked_code
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "InvalidInviteCode");
    assert_eq!(h.plc_op_count(), 0);
}

#[tokio::test]
async fn create_account_when_invite_optional_redeems_valid_and_rejects_invalid() {
    let h = Harness::new(false, RequireLogin::Off);

    // No code succeeds when invite_required=false.
    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "openuser",
                "email": "open@example.test",
                "password": "password123"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Explicitly providing an invalid code still fails (never silently ignored).
    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "badcodeuser",
                "email": "badcode@example.test",
                "password": "password123",
                "inviteCode": "OC-0000-0000-0000"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "InvalidInviteCode");

    // Providing a valid code redeems it and records invited_by_did.
    let (_, created) = h.create_invite(&h.alice).await;
    let code = created["code"].as_str().unwrap().to_string();
    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "optinvited",
                "email": "optinvited@example.test",
                "password": "password123",
                "inviteCode": code
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let did = body["did"].as_str().unwrap().to_string();
    let inviter: Option<String> = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT invited_by_did FROM users WHERE did = ?1",
            params![did],
            |r| r.get(0),
        )
        .unwrap()
    });
    assert_eq!(inviter.as_deref(), Some(ALICE));
}

#[tokio::test]
async fn failed_account_creation_does_not_consume_invite_code() {
    let h = Harness::new(true, RequireLogin::On);
    let (_, created) = h.create_invite(&h.alice).await;
    let code = created["code"].as_str().unwrap().to_string();

    // Attempt signup with already-taken handle (`alice.campus.local`).
    let (status, _) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "alice",
                "email": "someone@example.test",
                "password": "password123",
                "inviteCode": code
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Code must still be valid and usable for a fresh handle.
    let (status, val) = h
        .post(INVITE_VALIDATE, None, Some(json!({ "code": code })))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(val, json!({ "valid": true }));

    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "freshhandle",
                "email": "someone@example.test",
                "password": "password123",
                "inviteCode": code
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn monthly_quota_revoke_no_refund_and_next_period_reset() {
    let h = Harness::new(true, RequireLogin::On);

    // Initial status: limit 2, remaining 2, no codes.
    let (status, st) = h.get(INVITE_STATUS, Some(&h.alice)).await;
    assert_eq!(status, StatusCode::OK, "{st}");
    assert_eq!(st["limit"], 2);
    assert_eq!(st["remaining"], 2);
    assert_eq!(st["codes"].as_array().unwrap().len(), 0);
    assert!(st["period"].as_str().unwrap().len() == 7);

    // First code succeeds, remaining = 1.
    let (status, first) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["remaining"], 1);
    let first_code = first["code"].as_str().unwrap().to_string();
    let first_id = first["id"].as_str().unwrap().to_string();

    // Second code succeeds, remaining = 0.
    let (status, second) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["remaining"], 0);
    let second_code = second["code"].as_str().unwrap().to_string();

    // Third code in same period fails with InviteQuotaExceeded.
    let (status, third) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{third}");
    assert_eq!(third["error"], "InviteQuotaExceeded");

    // Revoking the first code does NOT refund the quota.
    let (status, rev) = h
        .post(
            INVITE_REVOKE,
            Some(&h.alice),
            Some(json!({ "id": first_id })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{rev}");
    assert_eq!(rev, json!({ "ok": true }));

    let (status, after_revoke) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{after_revoke}");
    assert_eq!(after_revoke["error"], "InviteQuotaExceeded");

    // getStatus returns remaining=0, lists Alice's codes without plaintext or code_hash.
    let (status, st) = h.get(INVITE_STATUS, Some(&h.alice)).await;
    assert_eq!(status, StatusCode::OK, "{st}");
    assert_eq!(st["remaining"], 0);
    let serialized = st.to_string();
    assert!(!serialized.contains(&first_code));
    assert!(!serialized.contains(&second_code));
    assert!(!serialized.contains("codeHash"));
    assert!(!serialized.contains("code_hash"));
    let codes = st["codes"].as_array().unwrap();
    assert_eq!(codes.len(), 2);
    let revoked_entry = codes.iter().find(|c| c["id"] == first_id).unwrap();
    assert!(revoked_entry["revokedAt"].as_str().is_some());
    assert!(revoked_entry.get("usedAt").is_none());

    // Bob's status does not see Alice's codes and has full remaining quota.
    let (status, bob_st) = h.get(INVITE_STATUS, Some(&h.bob)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bob_st["remaining"], 2);
    assert!(bob_st["codes"].as_array().unwrap().is_empty());

    // Simulate moving into the next month by moving Alice's existing codes to a past period.
    h.db.with_conn(|conn| {
        conn.execute(
            "UPDATE invite_codes SET period = '2020-01' WHERE inviter_did = ?1",
            params![ALICE],
        )
        .unwrap();
    });

    let (status, next_period) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::OK, "{next_period}");
    assert_eq!(next_period["remaining"], 1);
}

#[tokio::test]
async fn revoke_only_allows_owner_and_unused_codes() {
    let h = Harness::new(true, RequireLogin::On);

    let (_, first) = h.create_invite(&h.alice).await;
    let first_id = first["id"].as_str().unwrap().to_string();
    let first_code = first["code"].as_str().unwrap().to_string();

    // Bob cannot revoke Alice's code.
    let (status, body) = h
        .post(INVITE_REVOKE, Some(&h.bob), Some(json!({ "id": first_id })))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "InviteCannotRevoke");

    // Nonexistent code returns conflict.
    let (status, body) = h
        .post(
            INVITE_REVOKE,
            Some(&h.alice),
            Some(json!({ "id": "does-not-exist" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "InviteCannotRevoke");

    // Redeem Alice's first code; revoking a used code must fail.
    let (status, _) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "usedinvite",
                "email": "used@example.test",
                "password": "password123",
                "inviteCode": first_code
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = h
        .post(
            INVITE_REVOKE,
            Some(&h.alice),
            Some(json!({ "id": first_id })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "InviteAlreadyUsed");

    // Revoking an unused code succeeds once, and fails on second attempt.
    let (_, second) = h.create_invite(&h.alice).await;
    let second_id = second["id"].as_str().unwrap().to_string();
    let (status, body) = h
        .post(
            INVITE_REVOKE,
            Some(&h.alice),
            Some(json!({ "id": second_id })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "ok": true }));

    let (status, body) = h
        .post(
            INVITE_REVOKE,
            Some(&h.alice),
            Some(json!({ "id": second_id })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "InviteAlreadyRevoked");
}

#[tokio::test]
async fn validate_is_anonymous_accurate_and_leaks_no_inviter_data() {
    let h = Harness::new(true, RequireLogin::On);

    // Unknown code -> invalid.
    let (status, body) = h
        .post(
            INVITE_VALIDATE,
            None,
            Some(json!({ "code": "OC-ZZZZ-ZZZZ-ZZZZ" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "valid": false, "reason": "invalid" }));

    // Fresh code -> valid (exact keys: only {"valid": true}).
    let (_, first) = h.create_invite(&h.alice).await;
    let code1 = first["code"].as_str().unwrap().to_string();
    let (status, body) = h
        .post(INVITE_VALIDATE, None, Some(json!({ "code": code1 })))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "valid": true }));
    let text = body.to_string();
    assert!(!text.contains(ALICE));
    assert!(!text.contains("alice"));

    // Used code -> reason "used".
    let (status, _) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "valuser",
                "email": "val@example.test",
                "password": "password123",
                "inviteCode": code1
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = h
        .post(INVITE_VALIDATE, None, Some(json!({ "code": code1 })))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "valid": false, "reason": "used" }));

    // Revoked code -> reason "revoked".
    let (_, second) = h.create_invite(&h.alice).await;
    let code2 = second["code"].as_str().unwrap().to_string();
    let id2 = second["id"].as_str().unwrap().to_string();
    let (status, _) = h
        .post(INVITE_REVOKE, Some(&h.alice), Some(json!({ "id": id2 })))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = h
        .post(INVITE_VALIDATE, None, Some(json!({ "code": code2 })))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "valid": false, "reason": "revoked" }));

    // Expired code -> reason "expired".
    let (_, third) = h.create_invite(&h.bob).await;
    let code3 = third["code"].as_str().unwrap().to_string();
    let id3 = third["id"].as_str().unwrap().to_string();
    h.db.with_conn(|conn| {
        conn.execute(
            "UPDATE invite_codes SET expires_at = '2020-01-01T00:00:00Z' WHERE id = ?1",
            params![id3],
        )
        .unwrap();
    });
    let (status, body) = h
        .post(INVITE_VALIDATE, None, Some(json!({ "code": code3 })))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "valid": false, "reason": "expired" }));
}

#[tokio::test]
async fn validate_is_rate_limited() {
    let h = Harness::with_rate_limit(true, RequireLogin::On, 2);
    for _ in 0..2 {
        let (status, _) = h
            .post(
                INVITE_VALIDATE,
                None,
                Some(json!({ "code": "OC-0000-0000-0000" })),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, body) = h
        .post(
            INVITE_VALIDATE,
            None,
            Some(json!({ "code": "OC-0000-0000-0000" })),
        )
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    assert_eq!(body["error"], "RateLimitExceeded");
}

#[tokio::test]
async fn migration_verify_and_apply_shares_invite_probe_limit() {
    let mut cfg = Config::from_env();
    cfg.invite_required = true;
    cfg.rate_limit_per_min = 0;
    cfg.auth_session_per_min = 0;
    cfg.invite_probe_per_min = 2;
    cfg.key_secret = "invite-integration-test-key-secret".to_owned();
    let h = Harness::from_config(cfg);
    let body = json!({
        "challengeId": "missing",
        "postId": "1",
        "inviteCode": "OC-0000-0000-0000"
    });

    let (status, _) = h
        .post(
            INVITE_VALIDATE,
            None,
            Some(json!({ "code": "OC-0000-0000-0000" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, resp) = h
        .post(MIGRATION_VERIFY_AND_APPLY, None, Some(body.clone()))
        .await;
    assert_ne!(status, StatusCode::TOO_MANY_REQUESTS, "{resp}");
    let (status, resp) = h.post(MIGRATION_VERIFY_AND_APPLY, None, Some(body)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{resp}");
    assert_eq!(resp["error"], "RateLimitExceeded");
}

#[tokio::test]
async fn login_gate_allows_only_validate_anonymously() {
    assert!(anonymous_allowed(&Method::POST, INVITE_VALIDATE));
    assert!(!anonymous_allowed(&Method::GET, INVITE_VALIDATE));
    assert!(!anonymous_allowed(&Method::GET, INVITE_STATUS));
    assert!(!anonymous_allowed(&Method::POST, INVITE_CREATE));
    assert!(!anonymous_allowed(&Method::POST, INVITE_REVOKE));

    let h = Harness::new(true, RequireLogin::On);

    // Anonymous validate passes the gate.
    let (status, body) = h
        .post(
            INVITE_VALIDATE,
            None,
            Some(json!({ "code": "OC-0000-0000-0000" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // Anonymous getStatus / create / revoke are blocked by the login gate with 401.
    let (status, body) = h.get(INVITE_STATUS, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["error"], "AuthenticationRequired");

    let (status, body) = h.post(INVITE_CREATE, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["error"], "AuthenticationRequired");

    let (status, body) = h
        .post(INVITE_REVOKE, None, Some(json!({ "id": "any" })))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["error"], "AuthenticationRequired");
}

#[tokio::test]
async fn admin_http_issue_removed_and_cli_service_preserves_user_quota() {
    let h = Harness::new(true, RequireLogin::On);

    // HTTP /admin/invites/issue is removed and must return 404 even with admin token.
    let (status, _) = h
        .post(
            REMOVED_ADMIN_ISSUE,
            Some("any-token"),
            Some(json!({ "count": 1 })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Invalid counts and unknown target DID are rejected.
    for invalid_count in [0, 101] {
        assert!(
            admin_issue(
                &h.db,
                &h.cfg,
                AdminIssueOptions {
                    did: None,
                    count: invalid_count,
                    ttl_days: INVITE_TTL_DAYS,
                    note: None,
                    actor: "test".into(),
                },
            )
            .is_err()
        );
    }
    assert!(
        admin_issue(
            &h.db,
            &h.cfg,
            AdminIssueOptions {
                did: Some("did:plc:missing".into()),
                count: 1,
                ttl_days: INVITE_TTL_DAYS,
                note: None,
                actor: "test".into(),
            },
        )
        .is_err()
    );

    // Issue 5 codes for Alice via admin service (exceeds normal 2/month limit).
    let issued = admin_issue(
        &h.db,
        &h.cfg,
        AdminIssueOptions {
            did: Some(ALICE.into()),
            count: 5,
            ttl_days: INVITE_TTL_DAYS,
            note: Some("fall-batch".into()),
            actor: "admin-op".into(),
        },
    )
    .unwrap();
    assert_eq!(issued.codes.len(), 5);

    // Admin-issued codes must NOT consume Alice's monthly quota, and cannot be revoked by user.
    let (status, st) = h.get(INVITE_STATUS, Some(&h.alice)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st["remaining"], 2);
    let listed_admin = st["codes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == issued.codes[0].id)
        .unwrap();
    assert_eq!(listed_admin["origin"], "admin");
    assert_eq!(listed_admin["status"], "active");
    assert_eq!(listed_admin["canRevoke"], false);

    let (revoke_status, revoke_body) = h
        .post(
            INVITE_REVOKE,
            Some(&h.alice),
            Some(json!({ "id": issued.codes[0].id })),
        )
        .await;
    assert_eq!(revoke_status, StatusCode::CONFLICT, "{revoke_body}");
    assert_eq!(revoke_body["error"], "InviteCannotRevoke");

    let (status, _) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::OK);

    // Redeem an admin code attributed to Alice -> sets invited_by_did = ALICE.
    let code_with_did = &issued.codes[0].code;
    let (status, signup) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "admininvited",
                "email": "admininvited@example.test",
                "password": "password123",
                "inviteCode": code_with_did
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{signup}");
    let invited_did = signup["did"].as_str().unwrap().to_string();
    let inviter: Option<String> = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT invited_by_did FROM users WHERE did = ?1",
            params![invited_did],
            |r| r.get(0),
        )
        .unwrap()
    });
    assert_eq!(inviter.as_deref(), Some(ALICE));

    // Issue an unattributed admin code (no `did`) -> redeems with invited_by_did = NULL.
    let anon_issued = admin_issue(
        &h.db,
        &h.cfg,
        AdminIssueOptions {
            did: None,
            count: 1,
            ttl_days: INVITE_TTL_DAYS,
            note: None,
            actor: "admin-op".into(),
        },
    )
    .unwrap();
    let anon_code = &anon_issued.codes[0].code;
    let (status, signup) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "systeminvited",
                "email": "systeminvited@example.test",
                "password": "password123",
                "inviteCode": anon_code
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{signup}");
    let sys_did = signup["did"].as_str().unwrap().to_string();
    let inviter: Option<String> = h.db.with_conn(|conn| {
        conn.query_row(
            "SELECT invited_by_did FROM users WHERE did = ?1",
            params![sys_did],
            |r| r.get(0),
        )
        .unwrap()
    });
    assert_eq!(inviter, None);

    // CLI admin_revoke and admin_list work and record audit logs.
    let revoked_count = admin_revoke(
        &h.db,
        AdminRevokeTarget::ById(issued.codes[1].id.clone()),
        Some("manual_test".into()),
        "admin-op",
    )
    .unwrap();
    assert_eq!(revoked_count, 1);

    let revoked_rows = admin_list(
        &h.db,
        AdminListFilter {
            status: AdminListStatus::Revoked,
            did: Some(ALICE.into()),
            limit: 10,
        },
    )
    .unwrap();
    assert!(revoked_rows.iter().any(|r| r.id == issued.codes[1].id));
}

#[tokio::test]
async fn code_normalization_accepts_crockford_confusables_and_rejects_overlong() {
    let h = Harness::new(true, RequireLogin::On);
    let (_, created) = h.create_invite(&h.alice).await;
    let canonical = created["code"].as_str().unwrap().to_string();

    let lowered_spaced = format!("  {}  ", canonical.to_ascii_lowercase().replace('-', " "));
    let stripped = canonical.to_ascii_lowercase().replace('-', "");
    let body_confusable = format!("0c-{}", canonical[3..].replace('1', "i").replace('0', "o"));

    for variant in [&lowered_spaced, &stripped, &body_confusable] {
        let (status, body) = h
            .post(INVITE_VALIDATE, None, Some(json!({ "code": variant })))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({ "valid": true }), "variant={variant}");
    }

    let too_long = "A".repeat(65);
    let (status, body) = h
        .post(INVITE_VALIDATE, None, Some(json!({ "code": too_long })))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({ "valid": false, "reason": "invalid" }));

    // Redeem using the lowercase/spaced variant.
    let (status, body) = h
        .post(
            CREATE_ACCOUNT,
            None,
            Some(json!({
                "handle": "normuser",
                "email": "norm@example.test",
                "password": "password123",
                "inviteCode": lowered_spaced
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn primary_session_required_expired_revoke_rejected_and_status_paginates() {
    let h = Harness::new(true, RequireLogin::On);
    let app_pw_token = issue_tokens_with_flags(ALICE, &h.cfg.jwt_secret, true, false)
        .unwrap()
        .0;

    let (status, _) = h.get(INVITE_STATUS, Some(&app_pw_token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = h.create_invite(&app_pw_token).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = h
        .post(
            INVITE_REVOKE,
            Some(&app_pw_token),
            Some(json!({ "id": "any" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (_, c1) = h.create_invite(&h.alice).await;
    let (_, c2) = h.create_invite(&h.alice).await;
    let id1 = c1["id"].as_str().unwrap().to_string();
    let id2 = c2["id"].as_str().unwrap().to_string();

    // Mark first invite expired and verify revoke returns 409 InviteExpired and status sets canRevoke=false.
    h.db.with_conn(|conn| {
        conn.execute(
            "UPDATE invite_codes SET created_at = '2026-10-01T00:00:00Z', expires_at = '2026-11-01T00:00:00Z' WHERE id = ?1",
            params![id1],
        )
        .unwrap();
    });

    let (revoke_status, revoke_body) = h
        .post(INVITE_REVOKE, Some(&h.alice), Some(json!({ "id": id1 })))
        .await;
    assert_eq!(revoke_status, StatusCode::CONFLICT, "{revoke_body}");
    assert_eq!(revoke_body["error"], "InviteExpired");

    // Keyset cursor pagination (?limit=1 -> cursor -> page 2).
    let (s1, p1) = h
        .get(&format!("{INVITE_STATUS}?limit=1"), Some(&h.alice))
        .await;
    assert_eq!(s1, StatusCode::OK, "{p1}");
    assert_eq!(p1["codes"].as_array().unwrap().len(), 1);
    assert_eq!(p1["codes"][0]["id"], id2);
    assert_eq!(p1["codes"][0]["status"], "active");
    assert_eq!(p1["codes"][0]["canRevoke"], true);
    assert_eq!(p1["codes"][0]["origin"], "user");
    let cursor = p1["cursor"].as_str().unwrap();

    let (s2, p2) = h
        .get(
            &format!("{INVITE_STATUS}?limit=1&cursor={cursor}"),
            Some(&h.alice),
        )
        .await;
    assert_eq!(s2, StatusCode::OK, "{p2}");
    assert_eq!(p2["codes"].as_array().unwrap().len(), 1);
    assert_eq!(p2["codes"][0]["id"], id1);
    assert_eq!(p2["codes"][0]["status"], "expired");
    assert_eq!(p2["codes"][0]["canRevoke"], false);
    assert!(p2["cursor"].is_null());
}

#[tokio::test]
async fn delete_account_revokes_active_codes_with_audit_log() {
    let h = Harness::new(true, RequireLogin::On);
    let del_code = "DEL1234567";
    let del_key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, h.cfg.key_secret.as_bytes());
    let del_digest = ring::hmac::sign(
        &del_key,
        format!("account-email:account_deletion:{del_code}").as_bytes(),
    );
    let now_ts = chrono::Utc::now().timestamp();
    h.db.with_conn(|conn| {
        let pw_hash = hash_password("alicepass123").unwrap();
        conn.execute(
            "UPDATE users SET password_hash = ?1, email = 'alice@example.test' WHERE did = ?2",
            params![pw_hash, ALICE],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO account_email_tokens(user_did, purpose, email, token_hash, created_at, expires_at)
             VALUES (?1, 'account_deletion', 'alice@example.test', ?2, ?3, ?4)",
            params![ALICE, del_digest.as_ref(), now_ts, now_ts + 900],
        )
        .unwrap();
    });

    let (_, created) = h.create_invite(&h.alice).await;
    let invite_id = created["id"].as_str().unwrap().to_string();
    let code = created["code"].as_str().unwrap().to_string();

    let (status, body) = h
        .post(
            DELETE_ACCOUNT,
            Some(&h.alice),
            Some(json!({ "did": ALICE, "password": "alicepass123", "token": del_code })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (v_status, v_body) = h
        .post(INVITE_VALIDATE, None, Some(json!({ "code": code })))
        .await;
    assert_eq!(v_status, StatusCode::OK);
    assert_eq!(v_body, json!({ "valid": false, "reason": "revoked" }));

    struct RevokeAuditRow {
        actor_type: String,
        actor_id: Option<String>,
        target_did: Option<String>,
        reason: Option<String>,
    }

    let (revoked_by, reason, audit_rows) = h.db.with_conn(|conn| {
        let (revoked_by, reason): (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT revoked_by, revoke_reason FROM invite_codes WHERE id = ?1",
                params![invite_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT actor_type, actor_id, target_did, reason
                 FROM invite_audit_log
                 WHERE invite_id = ?1 AND action = 'revoke'",
            )
            .unwrap();
        let audit_rows = stmt
            .query_map(params![invite_id], |r| {
                Ok(RevokeAuditRow {
                    actor_type: r.get(0)?,
                    actor_id: r.get(1)?,
                    target_did: r.get(2)?,
                    reason: r.get(3)?,
                })
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        (revoked_by, reason, audit_rows)
    });
    assert_eq!(revoked_by.as_deref(), Some("system"));
    assert_eq!(reason.as_deref(), Some("inviter_deleted"));
    assert_eq!(audit_rows.len(), 1);
    assert_eq!(audit_rows[0].actor_type, "system");
    assert_eq!(audit_rows[0].actor_id.as_deref(), Some("system"));
    assert_eq!(audit_rows[0].target_did.as_deref(), Some(ALICE));
    assert_eq!(audit_rows[0].reason.as_deref(), Some("inviter_deleted"));
}

#[tokio::test]
async fn strict_migration_requires_invite_on_claim_upgrade_and_separate_but_not_merge_or_opt_out() {
    let h = Harness::new(true, RequireLogin::On);

    // Seed three external shadow accounts + one post each + pre-verified challenges.
    let (dlxy_upgrade_did, xym_separate_did, dlxy_optout_did, xym_merge_did) = h.db.with_conn(|conn| {
        let up_did = create_plc_identity(conn, &h.cfg, "dlxy-u1.campus.local").unwrap().did;
        let sep_did = create_plc_identity(conn, &h.cfg, "xym-u2.campus.local").unwrap().did;
        let opt_did = create_plc_identity(conn, &h.cfg, "dlxy-u3.campus.local").unwrap().did;
        let mrg_did = create_plc_identity(conn, &h.cfg, "xym-u4.campus.local").unwrap().did;

        for (idx, (did, platform, ext_uid, post_num)) in [
            (&up_did, "dlxy", "1001", "5001"),
            (&sep_did, "xym", "1002", "5002"),
            (&opt_did, "dlxy", "1003", "5003"),
            (&mrg_did, "xym", "1004", "5004"),
        ]
        .iter()
        .enumerate()
        {
            conn.execute(
                "INSERT INTO users (did, handle, display_name, is_external, account_type, lifecycle_state, created_at)
                 VALUES (?1, ?2, 'Shadow User', 1, 'shadow', 'shadow', ?3)",
                params![did, format!("{platform}-u{idx}.campus.local"), CREATED_AT],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO external_identities (platform, external_uid, shadow_did, claim_status, sync_mode)
                 VALUES (?1, ?2, ?3, 'unclaimed', 'mirror_to_shadow')",
                params![platform, ext_uid, did],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO posts (uri, rkey, cid, author_did, text, created_at, external_id)
                 VALUES (?1, ?2, 'cid', ?3, 'legacy post', ?4, ?5)",
                params![
                    format!("at://{did}/app.bsky.feed.post/p{post_num}"),
                    format!("p{post_num}"),
                    did,
                    CREATED_AT,
                    format!("{platform}:post:{post_num}")
                ],
            )
            .unwrap();
        }
        (up_did, sep_did, opt_did, mrg_did)
    });

    let seed_verified_challenge = |action: &str,
                                   platform: &str,
                                   ext_uid: &str,
                                   post_num: &str,
                                   requester: Option<&str>| {
        let ch_id = format!("ch-{action}-{ext_uid}");
        h.db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO claim_challenges (id, requester_did, requester_ip_hash, platform, external_uid, action, challenge_code, status, expires_at, created_at)
                 VALUES (?1, ?2, 'test-ip-hash', ?3, ?4, ?5, 'NONCE123', 'pending', '2099-01-01T00:00:00Z', ?6)",
                params![ch_id, requester, platform, ext_uid, action, CREATED_AT],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO claim_verifications (challenge_id, platform, external_uid, post_id, verified, verified_at)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5)",
                params![ch_id, platform, ext_uid, post_num, CREATED_AT],
            )
            .unwrap();
        });
        ch_id
    };

    let ch_upgrade = seed_verified_challenge("claim_upgrade", "dlxy", "1001", "5001", None);
    let ch_separate = seed_verified_challenge("claim_separate", "xym", "1002", "5002", None);
    let ch_optout = seed_verified_challenge("opt_out", "dlxy", "1003", "5003", None);
    let ch_merge = seed_verified_challenge("claim_merge", "xym", "1004", "5004", Some(ALICE));

    // Missing invite on claim_upgrade & claim_separate fails with InvalidInviteCode.
    for (ch_id, post_id, handle) in [
        (&ch_upgrade, "5001", "upgraded-fail"),
        (&ch_separate, "5002", "separated-fail"),
    ] {
        let (status, body) = h
            .post(
                "/xrpc/org.openncut.migration.verifyAndApply",
                None,
                Some(json!({
                    "challengeId": ch_id,
                    "postId": post_id,
                    "handle": handle,
                    "password": "password123"
                })),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["error"], "InvalidInviteCode");
    }

    // Valid invites redeem cleanly on claim_upgrade and claim_separate and record invited_by_did.
    let (_, c_up) = h.create_invite(&h.alice).await;
    let (_, c_sep) = h.create_invite(&h.alice).await;

    let (status, up_res) = h
        .post(
            "/xrpc/org.openncut.migration.verifyAndApply",
            None,
            Some(json!({
                "challengeId": ch_upgrade,
                "postId": "5001",
                "handle": "upgraded-ok",
                "password": "password123",
                "email": "upgraded@example.test",
                "inviteCode": c_up["code"]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{up_res}");
    assert_eq!(up_res["did"], dlxy_upgrade_did);

    let (status, sep_res) = h
        .post(
            "/xrpc/org.openncut.migration.verifyAndApply",
            None,
            Some(json!({
                "challengeId": ch_separate,
                "postId": "5002",
                "handle": "separated-ok",
                "password": "password123",
                "inviteCode": c_sep["code"]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{sep_res}");
    assert_eq!(sep_res["did"], xym_separate_did);

    let (up_inviter, sep_inviter): (Option<String>, Option<String>) = h.db.with_conn(|conn| {
        let a = conn
            .query_row(
                "SELECT invited_by_did FROM users WHERE did = ?1",
                params![dlxy_upgrade_did],
                |r| r.get(0),
            )
            .unwrap();
        let b = conn
            .query_row(
                "SELECT invited_by_did FROM users WHERE did = ?1",
                params![xym_separate_did],
                |r| r.get(0),
            )
            .unwrap();
        (a, b)
    });
    assert_eq!(up_inviter.as_deref(), Some(ALICE));
    assert_eq!(sep_inviter.as_deref(), Some(ALICE));

    // opt_out and claim_merge remain exempt from invite code requirements.
    let (status, opt_res) = h
        .post(
            "/xrpc/org.openncut.migration.verifyAndApply",
            None,
            Some(json!({ "challengeId": ch_optout, "postId": "5003" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{opt_res}");
    assert_eq!(opt_res["ok"], true);
    let _ = dlxy_optout_did;

    let (status, merge_res) = h
        .post(
            "/xrpc/org.openncut.migration.verifyAndApply",
            Some(&h.alice),
            Some(json!({ "challengeId": ch_merge, "postId": "5004" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{merge_res}");
    assert_eq!(merge_res["ok"], true);
    let _ = xym_merge_did;
}

#[tokio::test]
async fn rate_limits_isolate_invite_probes_and_peel_trusted_proxies() {
    let mut cfg = Config::from_env();
    cfg.invite_required = true;
    cfg.require_login = RequireLogin::On;
    cfg.invite_probe_per_min = 2;
    cfg.auth_session_per_min = 5;
    cfg.trusted_proxies = vec![
        IpCidr::parse("127.0.0.1/32").unwrap(),
        IpCidr::parse("10.89.0.0/24").unwrap(),
    ];
    cfg.key_secret = "invite-integration-test-key-secret".to_owned();
    let h = Harness::from_config(cfg);

    let trusted_peer: SocketAddr = "10.89.0.50:4444".parse().unwrap();
    let untrusted_peer: SocketAddr = "198.51.100.20:4444".parse().unwrap();

    // Two invite probe attempts from client 203.0.113.10 (behind Caddy + edge 10.89.0.50) succeed; third gets 429 with Retry-After.
    for expected in [
        StatusCode::OK,
        StatusCode::OK,
        StatusCode::TOO_MANY_REQUESTS,
    ] {
        let req = Request::post(INVITE_VALIDATE)
            .extension(ConnectInfo(trusted_peer))
            .header("x-forwarded-for", "198.51.100.99, 203.0.113.10, 127.0.0.1")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "code": "OC-0000-0000-0000" }).to_string(),
            ))
            .unwrap();
        let resp = h.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), expected);
        if expected == StatusCode::TOO_MANY_REQUESTS {
            assert_eq!(
                resp.headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok()),
                Some("60")
            );
        }
    }

    // Spoofing another client IP on the LEFT is ignored because right-to-left peeling stops at 203.0.113.10,
    // while createSession for the SAME IP uses the auth_session_limiter and is NOT blocked (400 instead of 429).
    let session_req = Request::post(CREATE_SESSION)
        .extension(ConnectInfo(trusted_peer))
        .header("x-forwarded-for", "203.0.113.10, 127.0.0.1")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "identifier": "nobody", "password": "bad" }).to_string(),
        ))
        .unwrap();
    let session_resp = h.app.clone().oneshot(session_req).await.unwrap();
    assert_ne!(session_resp.status(), StatusCode::TOO_MANY_REQUESTS);

    // Distinct client IP behind the same trusted proxy gets its own fresh bucket.
    let other_client_req = Request::post(INVITE_VALIDATE)
        .extension(ConnectInfo(trusted_peer))
        .header("x-forwarded-for", "203.0.113.77, 127.0.0.1")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "code": "OC-0000-0000-0000" }).to_string(),
        ))
        .unwrap();
    assert_eq!(
        h.app
            .clone()
            .oneshot(other_client_req)
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // Untrusted peer spoofing X-Forwarded-For cannot rotate its rate-limit key.
    for (idx, spoof_xff) in ["192.0.2.1", "192.0.2.2", "192.0.2.3"].iter().enumerate() {
        let req = Request::post(INVITE_VALIDATE)
            .extension(ConnectInfo(untrusted_peer))
            .header("x-forwarded-for", *spoof_xff)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({ "code": "OC-0000-0000-0000" }).to_string(),
            ))
            .unwrap();
        let status = h.app.clone().oneshot(req).await.unwrap().status();
        let expected = if idx < 2 {
            StatusCode::OK
        } else {
            StatusCode::TOO_MANY_REQUESTS
        };
        assert_eq!(status, expected);
    }
}

#[test]
fn cli_invites_binary_issues_lists_revokes_and_writes_audit_log() {
    let dir = std::env::temp_dir().join(format!("invites-cli-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("test.db");

    {
        let db = Db::open(&db_path).unwrap();
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO users (did, handle, is_external, account_type, lifecycle_state, created_at)
                 VALUES (?1, 'alice.campus.local', 0, 'active', 'active', ?2)",
                params![ALICE, CREATED_AT],
            )
            .unwrap();
        });
    }

    let issue_out = std::process::Command::new(env!("CARGO_BIN_EXE_open-campus-server"))
        .args([
            "invites",
            "issue",
            "--did",
            ALICE,
            "--count",
            "2",
            "--note",
            "cli-batch",
            "--json",
        ])
        .env("OPEN_CAMPUS_DB_PATH", &db_path)
        .output()
        .unwrap();
    assert!(
        issue_out.status.success(),
        "{}",
        String::from_utf8_lossy(&issue_out.stderr)
    );
    let issued_json: Value = serde_json::from_slice(&issue_out.stdout).unwrap();
    let first_id = issued_json["codes"][0]["id"].as_str().unwrap().to_string();
    let second_prefix = issued_json["codes"][1]["prefix"]
        .as_str()
        .unwrap()
        .to_string();

    let list_out = std::process::Command::new(env!("CARGO_BIN_EXE_open-campus-server"))
        .args(["invites", "list", "--status", "active", "--json"])
        .env("OPEN_CAMPUS_DB_PATH", &db_path)
        .output()
        .unwrap();
    assert!(list_out.status.success());
    let listed: Vec<Value> = serde_json::from_slice(&list_out.stdout).unwrap();
    assert_eq!(listed.len(), 2);

    let revoke_out = std::process::Command::new(env!("CARGO_BIN_EXE_open-campus-server"))
        .args([
            "invites",
            "revoke",
            "--prefix",
            &second_prefix,
            "--reason",
            "cli-cleanup",
        ])
        .env("OPEN_CAMPUS_DB_PATH", &db_path)
        .output()
        .unwrap();
    assert!(
        revoke_out.status.success(),
        "{}",
        String::from_utf8_lossy(&revoke_out.stderr)
    );

    // Invalid DID fails non-zero.
    let bad_issue = std::process::Command::new(env!("CARGO_BIN_EXE_open-campus-server"))
        .args(["invites", "issue", "--did", "did:plc:doesnotexist"])
        .env("OPEN_CAMPUS_DB_PATH", &db_path)
        .output()
        .unwrap();
    assert!(!bad_issue.status.success());

    let db = Db::open(&db_path).unwrap();
    let audit_rows: i64 = db.with_conn(|conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM invite_audit_log WHERE actor_type = 'admin_cli'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    });
    assert_eq!(audit_rows, 3);
    let _ = first_id;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn admin_list_filters_by_status_precedence_and_limit() {
    let h = Harness::new(true, RequireLogin::On);
    let issued = admin_issue(
        &h.db,
        &h.cfg,
        AdminIssueOptions {
            did: Some(ALICE.into()),
            count: 6,
            ttl_days: INVITE_TTL_DAYS,
            note: None,
            actor: "admin-op".into(),
        },
    )
    .unwrap();

    // Assign deterministic created_at values so ORDER BY created_at DESC, id DESC is known.
    let active_z = &issued.codes[0].id;
    let active_tz = &issued.codes[1].id;
    let used_precedence = &issued.codes[2].id;
    let revoked_precedence = &issued.codes[3].id;
    let expired_past = &issued.codes[4].id;
    let expired_unparseable = &issued.codes[5].id;

    h.db.with_conn(|conn| {
        // 1. Active (future Z timestamp)
        conn.execute(
            "UPDATE invite_codes
             SET created_at = '2026-12-01T00:00:01Z', expires_at = '2099-01-01T00:00:00Z'
             WHERE id = ?1",
            params![active_z],
        )
        .unwrap();
        // 2. Active (future RFC3339 with +08:00 offset)
        conn.execute(
            "UPDATE invite_codes
             SET created_at = '2026-12-01T00:00:02Z', expires_at = '2099-01-01T08:00:00+08:00'
             WHERE id = ?1",
            params![active_tz],
        )
        .unwrap();
        // 3. Used takes precedence over revoked & expired
        conn.execute(
            "UPDATE invite_codes
             SET created_at = '2026-12-01T00:00:03Z',
                 expires_at = '2020-01-01T00:00:00Z',
                 used_at = '2026-12-02T00:00:00Z',
                 used_by_did = ?2,
                 revoked_at = '2026-12-03T00:00:00Z',
                 revoked_by = 'admin-op'
             WHERE id = ?1",
            params![used_precedence, BOB],
        )
        .unwrap();
        // 4. Revoked takes precedence over expired
        conn.execute(
            "UPDATE invite_codes
             SET created_at = '2026-12-01T00:00:04Z',
                 expires_at = '2020-01-01T00:00:00Z',
                 revoked_at = '2026-12-03T00:00:00Z',
                 revoked_by = 'admin-op'
             WHERE id = ?1",
            params![revoked_precedence],
        )
        .unwrap();
        // 5. Expired (past timestamp)
        conn.execute(
            "UPDATE invite_codes
             SET created_at = '2026-12-01T00:00:05Z', expires_at = '2020-01-01T00:00:00Z'
             WHERE id = ?1",
            params![expired_past],
        )
        .unwrap();
        // 6. Expired (unparseable timestamp -> julianday NULL treated as expired)
        conn.execute(
            "UPDATE invite_codes
             SET created_at = '2026-12-01T00:00:06Z', expires_at = 'not-a-timestamp'
             WHERE id = ?1",
            params![expired_unparseable],
        )
        .unwrap();
    });

    let list_ids = |status: AdminListStatus, limit: usize| -> Vec<String> {
        admin_list(
            &h.db,
            AdminListFilter {
                status,
                did: Some(ALICE.into()),
                limit,
            },
        )
        .unwrap()
        .into_iter()
        .map(|row| row.id)
        .collect()
    };

    assert_eq!(
        list_ids(AdminListStatus::Active, 10),
        vec![active_tz.clone(), active_z.clone()]
    );
    assert_eq!(
        list_ids(AdminListStatus::Used, 10),
        vec![used_precedence.clone()]
    );
    assert_eq!(
        list_ids(AdminListStatus::Revoked, 10),
        vec![revoked_precedence.clone()]
    );
    assert_eq!(
        list_ids(AdminListStatus::Expired, 10),
        vec![expired_unparseable.clone(), expired_past.clone()]
    );
    assert_eq!(
        list_ids(AdminListStatus::All, 10),
        vec![
            expired_unparseable.clone(),
            expired_past.clone(),
            revoked_precedence.clone(),
            used_precedence.clone(),
            active_tz.clone(),
            active_z.clone(),
        ]
    );

    // Verify SQL LIMIT applies in ORDER BY created_at DESC, id DESC order.
    assert_eq!(
        list_ids(AdminListStatus::All, 2),
        vec![expired_unparseable.clone(), expired_past.clone()]
    );
    assert_eq!(
        list_ids(AdminListStatus::Active, 1),
        vec![active_tz.clone()]
    );
    assert_eq!(
        list_ids(AdminListStatus::Expired, 1),
        vec![expired_unparseable.clone()]
    );
}
