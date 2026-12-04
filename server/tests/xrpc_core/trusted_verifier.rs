use crate::support::{json_body, test_app_with_db};
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use open_campus_server::db::Db;
use rusqlite::params;
use serde_json::{Value, json};
use tower::ServiceExt;

const VERIFICATION_COLLECTION: &str = "app.bsky.graph.verification";

struct Account {
    did: String,
    handle: String,
    token: String,
}

#[derive(Debug, PartialEq, Eq)]
struct AuditRow {
    action: String,
    issuer_did: String,
    subject_did: Option<String>,
    uri: Option<String>,
    app_password_id: Option<String>,
}

async fn post_json(
    app: &Router,
    path: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut builder = Request::post(path).header("content-type", "application/json");
    if let Some(tok) = token {
        builder = builder.header("authorization", format!("Bearer {tok}"));
    }
    let res = app
        .clone()
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let json = json_body(res).await;
    (status, json)
}

async fn get_json(app: &Router, path: &str, token: Option<&str>) -> (StatusCode, Value) {
    let mut builder = Request::get(path);
    if let Some(tok) = token {
        builder = builder.header("authorization", format!("Bearer {tok}"));
    }
    let res = app
        .clone()
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let json = json_body(res).await;
    (status, json)
}

async fn create_account(app: &Router, prefix: &str) -> Account {
    let handle = format!("{prefix}.campus.local");
    let email = format!("{prefix}@campus.local");
    let (status, body) = post_json(
        app,
        "/xrpc/com.atproto.server.createAccount",
        None,
        json!({
            "handle": handle,
            "email": email,
            "password": "password123"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "createAccount failed: {body}");
    Account {
        did: body["did"].as_str().unwrap().to_owned(),
        handle: body["handle"].as_str().unwrap().to_owned(),
        token: body["accessJwt"].as_str().unwrap().to_owned(),
    }
}

fn add_trusted_verifier(db: &Db, did: &str) {
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO trusted_verifiers (did, note, created_at, created_by)
             VALUES (?1, 'integration-test', '2026-01-01T00:00:00Z', 'test')",
            params![did],
        )
        .unwrap();
    });
}

fn rkey_from_uri(uri: &str) -> &str {
    uri.rsplit('/').next().unwrap()
}

async fn create_verification_record(
    app: &Router,
    issuer: &Account,
    subject_did: &str,
    handle: &str,
    display_name: &str,
) -> (StatusCode, Value) {
    post_json(
        app,
        "/xrpc/com.atproto.repo.createRecord",
        Some(&issuer.token),
        json!({
            "repo": issuer.did,
            "collection": VERIFICATION_COLLECTION,
            "record": {
                "$type": VERIFICATION_COLLECTION,
                "subject": subject_did,
                "handle": handle,
                "displayName": display_name,
                "createdAt": "2026-01-02T00:00:00Z"
            }
        }),
    )
    .await
}

async fn delete_verification_record(
    app: &Router,
    issuer: &Account,
    rkey: &str,
) -> (StatusCode, Value) {
    post_json(
        app,
        "/xrpc/com.atproto.repo.deleteRecord",
        Some(&issuer.token),
        json!({
            "repo": issuer.did,
            "collection": VERIFICATION_COLLECTION,
            "rkey": rkey
        }),
    )
    .await
}

async fn get_profile(app: &Router, actor: &str, token: Option<&str>) -> Value {
    let encoded = urlencoding::encode(actor);
    let (status, body) = get_json(
        app,
        &format!("/xrpc/app.bsky.actor.getProfile?actor={encoded}"),
        token,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "getProfile failed: {body}");
    body
}

fn fetch_audit_rows(db: &Db, issuer_did: &str) -> Vec<AuditRow> {
    db.with_conn(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT action, issuer_did, subject_did, uri, app_password_id
                 FROM verification_audit_log
                 WHERE issuer_did = ?1
                 ORDER BY id ASC",
            )
            .unwrap();
        stmt.query_map(params![issuer_did], |r| {
            Ok(AuditRow {
                action: r.get(0)?,
                issuer_did: r.get(1)?,
                subject_did: r.get(2)?,
                uri: r.get(3)?,
                app_password_id: r.get(4)?,
            })
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
    })
}

#[tokio::test]
async fn trusted_verifier_issue_and_display() {
    let (app, db) = test_app_with_db();
    let verifier = create_account(&app, "verifier1").await;
    let subject = create_account(&app, "subject1").await;

    add_trusted_verifier(&db, &verifier.did);
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE users SET display_name = 'Subject Name' WHERE did = ?1",
            params![subject.did],
        )
        .unwrap();
    });

    // Intentionally pass fake handle and displayName in the record payload.
    let (status, created) = create_verification_record(
        &app,
        &verifier,
        &subject.did,
        "fake.handle.invalid",
        "Fake Display Name",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "createRecord failed: {created}");
    let uri = created["uri"].as_str().unwrap().to_owned();
    let cid = created["cid"].as_str().unwrap().to_owned();
    assert!(!uri.is_empty());
    assert!(!cid.is_empty());
    let rkey = rkey_from_uri(&uri);

    // Snapshots in verifications table must come from users, not the fake record fields.
    let (handle_snapshot, display_name_snapshot): (String, String) = db.with_conn(|conn| {
        conn.query_row(
            "SELECT handle_snapshot, display_name_snapshot FROM verifications WHERE uri = ?1",
            params![uri],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    });
    assert_eq!(handle_snapshot, subject.handle);
    assert_eq!(display_name_snapshot, "Subject Name");

    // getProfile(subject) shows valid verification issued by verifier.
    let subject_profile = get_profile(&app, &subject.did, Some(&subject.token)).await;
    let subject_verif = &subject_profile["verification"];
    assert_eq!(subject_verif["verifiedStatus"], "valid");
    assert_eq!(subject_verif["trustedVerifierStatus"], "none");
    let verifications = subject_verif["verifications"].as_array().unwrap();
    assert_eq!(verifications.len(), 1);
    assert_eq!(verifications[0]["issuer"], verifier.did);
    assert_eq!(verifications[0]["uri"], uri);
    assert_eq!(verifications[0]["isValid"], true);

    // getProfile(verifier) shows trustedVerifierStatus="valid", verifiedStatus="none", verifications=[].
    let verifier_profile = get_profile(&app, &verifier.did, Some(&verifier.token)).await;
    let verifier_state = &verifier_profile["verification"];
    assert_eq!(verifier_state["trustedVerifierStatus"], "valid");
    assert_eq!(verifier_state["verifiedStatus"], "none");
    assert_eq!(verifier_state["verifications"], json!([]));

    // listNotifications(subject) contains verified notification from verifier.
    let (notif_status, notif_body) = get_json(
        &app,
        "/xrpc/app.bsky.notification.listNotifications",
        Some(&subject.token),
    )
    .await;
    assert_eq!(notif_status, StatusCode::OK);
    let notifications = notif_body["notifications"].as_array().unwrap();
    assert!(
        notifications
            .iter()
            .any(|n| n["reason"] == "verified" && n["author"]["did"] == verifier.did),
        "expected verified notification from verifier, got: {notif_body}"
    );

    // getGroupedNotifications(subject) contains verifiedNotification for verifier.
    let (grouped_status, grouped_body) = get_json(
        &app,
        "/xrpc/app.bsky.notification.getGroupedNotifications",
        Some(&subject.token),
    )
    .await;
    assert_eq!(grouped_status, StatusCode::OK);
    let groups = grouped_body["groups"].as_array().unwrap();
    assert!(
        groups.iter().any(|g| {
            let kind_type = g["kind"]["$type"].as_str().unwrap_or_default();
            let actor = g["kind"]["actor"].as_str().unwrap_or_default();
            kind_type.ends_with("verifiedNotification") && actor == verifier.did
        }),
        "expected verifiedNotification group for verifier, got: {grouped_body}"
    );
    let related_views = grouped_body["relatedViews"].as_array().unwrap();
    assert!(
        related_views
            .iter()
            .any(|v| v["did"] == verifier.did
                && v["$type"] == "app.bsky.actor.defs#profileViewBasic"),
        "expected verifier profile in relatedViews, got: {grouped_body}"
    );

    // getRecord reads the verification record.
    let encoded_repo = urlencoding::encode(&verifier.did);
    let encoded_col = urlencoding::encode(VERIFICATION_COLLECTION);
    let encoded_rkey = urlencoding::encode(rkey);
    let (get_status, get_body) = get_json(
        &app,
        &format!(
            "/xrpc/com.atproto.repo.getRecord?repo={encoded_repo}&collection={encoded_col}&rkey={encoded_rkey}"
        ),
        None,
    )
    .await;
    assert_eq!(get_status, StatusCode::OK, "getRecord failed: {get_body}");
    assert_eq!(get_body["uri"], uri);
    assert_eq!(get_body["cid"], cid);
    assert_eq!(get_body["value"]["subject"], subject.did);

    // listRecords includes the verification record.
    let (list_status, list_body) = get_json(
        &app,
        &format!("/xrpc/com.atproto.repo.listRecords?repo={encoded_repo}&collection={encoded_col}"),
        None,
    )
    .await;
    assert_eq!(
        list_status,
        StatusCode::OK,
        "listRecords failed: {list_body}"
    );
    let records = list_body["records"].as_array().unwrap();
    assert!(
        records
            .iter()
            .any(|r| r["uri"] == uri && r["cid"] == cid && r["value"]["subject"] == subject.did),
        "expected verification in listRecords, got: {list_body}"
    );

    // Audit log records create with app_password_id IS NULL (main password session).
    let audit = fetch_audit_rows(&db, &verifier.did);
    assert_eq!(
        audit,
        vec![AuditRow {
            action: "create".into(),
            issuer_did: verifier.did,
            subject_did: Some(subject.did),
            uri: Some(uri),
            app_password_id: None,
        }]
    );
}

#[tokio::test]
async fn trusted_verifier_revoke_and_idempotent_delete() {
    let (app, db) = test_app_with_db();
    let verifier = create_account(&app, "verifier2").await;
    let subject = create_account(&app, "subject2").await;
    add_trusted_verifier(&db, &verifier.did);

    let (create_status, created) =
        create_verification_record(&app, &verifier, &subject.did, &subject.handle, "").await;
    assert_eq!(create_status, StatusCode::OK);
    let uri = created["uri"].as_str().unwrap().to_owned();
    let rkey = rkey_from_uri(&uri).to_owned();

    // Revoke via deleteRecord.
    let (del_status, del_body) = delete_verification_record(&app, &verifier, &rkey).await;
    assert_eq!(
        del_status,
        StatusCode::OK,
        "deleteRecord failed: {del_body}"
    );

    // getProfile(subject) no longer returns verification.
    let subject_profile = get_profile(&app, &subject.did, Some(&subject.token)).await;
    assert!(
        subject_profile.get("verification").is_none(),
        "expected verification to be absent after revoke, got: {subject_profile}"
    );

    // listNotifications(subject) contains unverified notification.
    let (notif_status, notif_body) = get_json(
        &app,
        "/xrpc/app.bsky.notification.listNotifications",
        Some(&subject.token),
    )
    .await;
    assert_eq!(notif_status, StatusCode::OK);
    let notifications = notif_body["notifications"].as_array().unwrap();
    assert!(
        notifications
            .iter()
            .any(|n| n["reason"] == "unverified" && n["author"]["did"] == verifier.did),
        "expected unverified notification, got: {notif_body}"
    );

    // getGroupedNotifications(subject) contains unverifiedNotification.
    let (grouped_status, grouped_body) = get_json(
        &app,
        "/xrpc/app.bsky.notification.getGroupedNotifications",
        Some(&subject.token),
    )
    .await;
    assert_eq!(grouped_status, StatusCode::OK);
    let groups = grouped_body["groups"].as_array().unwrap();
    assert!(
        groups.iter().any(|g| {
            let kind_type = g["kind"]["$type"].as_str().unwrap_or_default();
            let actor = g["kind"]["actor"].as_str().unwrap_or_default();
            kind_type.ends_with("unverifiedNotification") && actor == verifier.did
        }),
        "expected unverifiedNotification group, got: {grouped_body}"
    );

    // Audit log has delete row with subject_did.
    let audit = fetch_audit_rows(&db, &verifier.did);
    assert_eq!(audit.len(), 2);
    assert_eq!(
        audit[1],
        AuditRow {
            action: "delete".into(),
            issuer_did: verifier.did.clone(),
            subject_did: Some(subject.did.clone()),
            uri: Some(uri.clone()),
            app_password_id: None,
        }
    );

    // Second deleteRecord is idempotent (returns 200, not 500, and does not duplicate audit rows).
    let (second_del_status, second_del_body) =
        delete_verification_record(&app, &verifier, &rkey).await;
    assert_eq!(
        second_del_status,
        StatusCode::OK,
        "idempotent deleteRecord failed: {second_del_body}"
    );
    let audit_after = fetch_audit_rows(&db, &verifier.did);
    assert_eq!(audit_after.len(), 2);
}

#[tokio::test]
async fn trusted_verifier_validation_and_removal() {
    let (app, db) = test_app_with_db();
    let untrusted = create_account(&app, "untrusted3").await;
    let verifier = create_account(&app, "verifier3").await;
    let subject = create_account(&app, "subject3").await;
    let external_subject = create_account(&app, "external3").await;
    let deactivated_subject = create_account(&app, "deactivated3").await;
    let second_subject = create_account(&app, "subject3b").await;

    // 1. Non-trusted account createRecord -> 403 NotTrustedVerifier.
    let (status, body) =
        create_verification_record(&app, &untrusted, &subject.did, &subject.handle, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "unexpected body: {body}");
    assert_eq!(body["error"], "NotTrustedVerifier");

    add_trusted_verifier(&db, &verifier.did);

    // 2. Self-verification -> 400.
    let (status, body) =
        create_verification_record(&app, &verifier, &verifier.did, &verifier.handle, "").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "unexpected body: {body}");

    // 3. External account (is_external = 1) as subject -> 400.
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE users SET is_external = 1 WHERE did = ?1",
            params![external_subject.did],
        )
        .unwrap();
    });
    let (status, body) = create_verification_record(
        &app,
        &verifier,
        &external_subject.did,
        &external_subject.handle,
        "",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "unexpected body: {body}");

    // 4. Deactivated account (lifecycle_state = 'deactivated') as subject -> 400.
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE users SET lifecycle_state = 'deactivated' WHERE did = ?1",
            params![deactivated_subject.did],
        )
        .unwrap();
    });
    let (status, body) = create_verification_record(
        &app,
        &verifier,
        &deactivated_subject.did,
        &deactivated_subject.handle,
        "",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "unexpected body: {body}");

    // 5. Duplicate verification for same verifier/subject -> 400.
    let (first_status, first_body) =
        create_verification_record(&app, &verifier, &subject.did, &subject.handle, "").await;
    assert_eq!(
        first_status,
        StatusCode::OK,
        "first verification failed: {first_body}"
    );
    let (dup_status, dup_body) =
        create_verification_record(&app, &verifier, &subject.did, &subject.handle, "").await;
    assert_eq!(
        dup_status,
        StatusCode::BAD_REQUEST,
        "expected duplicate verification to fail: {dup_body}"
    );

    // 6. After removing from trusted_verifiers: existing verification remains visible (D13),
    //    but new issuance returns 403 NotTrustedVerifier.
    db.with_conn(|conn| {
        conn.execute(
            "DELETE FROM trusted_verifiers WHERE did = ?1",
            params![verifier.did],
        )
        .unwrap();
    });

    let subject_profile = get_profile(&app, &subject.did, Some(&subject.token)).await;
    assert_eq!(subject_profile["verification"]["verifiedStatus"], "valid");
    assert_eq!(
        subject_profile["verification"]["verifications"][0]["issuer"],
        verifier.did
    );

    let (after_remove_status, after_remove_body) = create_verification_record(
        &app,
        &verifier,
        &second_subject.did,
        &second_subject.handle,
        "",
    )
    .await;
    assert_eq!(
        after_remove_status,
        StatusCode::FORBIDDEN,
        "unexpected body: {after_remove_body}"
    );
    assert_eq!(after_remove_body["error"], "NotTrustedVerifier");
}

#[tokio::test]
async fn trusted_verifier_app_password_audit_and_apply_writes() {
    let (app, db) = test_app_with_db();
    let verifier = create_account(&app, "verifier4").await;
    let subject = create_account(&app, "subject4").await;
    add_trusted_verifier(&db, &verifier.did);

    // Create App Password "audit-test" with verifier's main password session.
    let (ap_status, ap_body) = post_json(
        &app,
        "/xrpc/com.atproto.server.createAppPassword",
        Some(&verifier.token),
        json!({ "name": "audit-test" }),
    )
    .await;
    assert_eq!(
        ap_status,
        StatusCode::OK,
        "createAppPassword failed: {ap_body}"
    );
    let ap_secret = ap_body["password"].as_str().unwrap().to_owned();

    let expected_ap_id: String = db.with_conn(|conn| {
        conn.query_row(
            "SELECT id FROM app_passwords WHERE user_did = ?1 AND name = 'audit-test'",
            params![verifier.did],
            |r| r.get(0),
        )
        .unwrap()
    });
    assert!(!expected_ap_id.is_empty());

    // Login using the App Password to obtain accessJwt.
    let (sess_status, sess_body) = post_json(
        &app,
        "/xrpc/com.atproto.server.createSession",
        None,
        json!({
            "identifier": verifier.handle,
            "password": ap_secret
        }),
    )
    .await;
    assert_eq!(
        sess_status,
        StatusCode::OK,
        "createSession failed: {sess_body}"
    );
    let ap_token = sess_body["accessJwt"].as_str().unwrap().to_owned();

    // Create verification via applyWrites using App Password session.
    let (create_status, create_body) = post_json(
        &app,
        "/xrpc/com.atproto.repo.applyWrites",
        Some(&ap_token),
        json!({
            "repo": verifier.did,
            "writes": [
                {
                    "$type": "com.atproto.repo.applyWrites#create",
                    "collection": VERIFICATION_COLLECTION,
                    "value": {
                        "$type": VERIFICATION_COLLECTION,
                        "subject": subject.did,
                        "handle": subject.handle,
                        "displayName": "",
                        "createdAt": "2026-01-02T00:00:00Z"
                    }
                }
            ]
        }),
    )
    .await;
    assert_eq!(
        create_status,
        StatusCode::OK,
        "applyWrites create failed: {create_body}"
    );
    let create_results = create_body["results"].as_array().unwrap();
    assert_eq!(create_results.len(), 1);
    assert_eq!(
        create_results[0]["$type"],
        "com.atproto.repo.applyWrites#createResult"
    );
    let uri = create_results[0]["uri"].as_str().unwrap().to_owned();
    let cid = create_results[0]["cid"].as_str().unwrap().to_owned();
    assert!(!uri.is_empty());
    assert!(!cid.is_empty());
    let rkey = rkey_from_uri(&uri).to_owned();

    // Delete verification via applyWrites using App Password session.
    let (del_status, del_body) = post_json(
        &app,
        "/xrpc/com.atproto.repo.applyWrites",
        Some(&ap_token),
        json!({
            "repo": verifier.did,
            "writes": [
                {
                    "$type": "com.atproto.repo.applyWrites#delete",
                    "collection": VERIFICATION_COLLECTION,
                    "rkey": rkey
                }
            ]
        }),
    )
    .await;
    assert_eq!(
        del_status,
        StatusCode::OK,
        "applyWrites delete failed: {del_body}"
    );
    let del_results = del_body["results"].as_array().unwrap();
    assert_eq!(del_results.len(), 1);
    assert_eq!(
        del_results[0]["$type"],
        "com.atproto.repo.applyWrites#deleteResult"
    );

    // Assert both create and delete audit rows carry app_passwords.id (non-NULL).
    let audit = fetch_audit_rows(&db, &verifier.did);
    assert_eq!(
        audit,
        vec![
            AuditRow {
                action: "create".into(),
                issuer_did: verifier.did.clone(),
                subject_did: Some(subject.did.clone()),
                uri: Some(uri.clone()),
                app_password_id: Some(expected_ap_id.clone()),
            },
            AuditRow {
                action: "delete".into(),
                issuer_did: verifier.did,
                subject_did: Some(subject.did),
                uri: Some(uri),
                app_password_id: Some(expected_ap_id),
            },
        ]
    );
}
