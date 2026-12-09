use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use open_campus_server::{
    auth::{anonymous_allowed, issue_tokens},
    config::{Config, RequireLogin},
    db::Db,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::{Value, json};
use tower::ServiceExt;

const ALICE: &str = "did:web:alice.test";
const BOB: &str = "did:web:bob.test";
const CREATED_AT: &str = "2026-12-01T00:00:00Z";
const ADMIN_TOKEN: &str = "test-admin-invite-token";

const DESCRIBE_SERVER: &str = "/xrpc/com.atproto.server.describeServer";
const CREATE_ACCOUNT: &str = "/xrpc/com.atproto.server.createAccount";
const INVITE_STATUS: &str = "/xrpc/app.openncut.invite.getStatus";
const INVITE_CREATE: &str = "/xrpc/app.openncut.invite.create";
const INVITE_REVOKE: &str = "/xrpc/app.openncut.invite.revoke";
const INVITE_VALIDATE: &str = "/xrpc/app.openncut.invite.validate";
const ADMIN_ISSUE: &str = "/admin/invites/issue";

struct Harness {
    app: Router,
    db: Db,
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
        cfg.admin_token = Some(ADMIN_TOKEN.to_owned());
        cfg.key_secret = "invite-integration-test-key-secret".to_owned();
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
        let app = build_router(AppState::new(cfg, db.clone()));
        Self {
            app,
            db,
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
async fn admin_issue_is_unlimited_supports_optional_did_and_preserves_user_quota() {
    let h = Harness::new(true, RequireLogin::On);

    // Unauthorized without admin token.
    let (status, _) = h.post(ADMIN_ISSUE, None, Some(json!({}))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Invalid counts rejected.
    for invalid_count in [0, 101] {
        let (status, _) = h
            .post(
                ADMIN_ISSUE,
                Some(ADMIN_TOKEN),
                Some(json!({ "count": invalid_count })),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    // Unknown target DID rejected.
    let (status, _) = h
        .post(
            ADMIN_ISSUE,
            Some(ADMIN_TOKEN),
            Some(json!({ "did": "did:plc:missing" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Issue 5 codes for Alice (exceeds normal 2/month limit).
    let (status, body) = h
        .post(
            ADMIN_ISSUE,
            Some(ADMIN_TOKEN),
            Some(json!({ "did": ALICE, "count": 5 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let alice_admin_codes = body["codes"].as_array().unwrap();
    assert_eq!(alice_admin_codes.len(), 5);

    // Admin-issued codes must NOT consume Alice's monthly quota.
    let (status, st) = h.get(INVITE_STATUS, Some(&h.alice)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st["remaining"], 2);
    let (status, _) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = h.create_invite(&h.alice).await;
    assert_eq!(status, StatusCode::OK);

    // Redeem an admin code attributed to Alice -> sets invited_by_did = ALICE.
    let code_with_did = alice_admin_codes[0]["code"].as_str().unwrap();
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
    let (status, body) = h
        .post(ADMIN_ISSUE, Some(ADMIN_TOKEN), Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let anon_code = body["codes"][0]["code"].as_str().unwrap();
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
}

#[tokio::test]
async fn code_normalization_accepts_lowercase_spaces_and_missing_hyphens() {
    let h = Harness::new(true, RequireLogin::On);
    let (_, created) = h.create_invite(&h.alice).await;
    let canonical = created["code"].as_str().unwrap().to_string();

    let lowered_spaced = format!("  {}  ", canonical.to_ascii_lowercase().replace('-', " "));
    let stripped = canonical.to_ascii_lowercase().replace('-', "");

    for variant in [&lowered_spaced, &stripped] {
        let (status, body) = h
            .post(INVITE_VALIDATE, None, Some(json!({ "code": variant })))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({ "valid": true }), "variant={variant}");
    }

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
