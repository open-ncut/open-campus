#![cfg(unix)]

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use open_campus_server::{
    config::{Config, MailConfig},
    db::Db,
    state::AppState,
    xrpc::build_router,
};
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};
use tower::ServiceExt;

async fn call(
    app: &Router,
    method: &str,
    route: &str,
    auth: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/xrpc/{route}"));
    if let Some(token) = auth {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    if !body.is_null() {
        request = request.header("content-type", "application/json");
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 3_000_000).await.unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value)
}

async fn server(app: &Router, route: &str, auth: Option<&str>, body: Value) -> (StatusCode, Value) {
    call(
        app,
        "POST",
        &format!("com.atproto.server.{route}"),
        auth,
        body,
    )
    .await
}

async fn create_account(app: &Router, handle: &str, email: &str) -> Value {
    let (status, result) = server(
        app,
        "createAccount",
        None,
        json!({ "handle": handle, "email": email, "password": "first password" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{result}");
    result
}

struct TestMailer(PathBuf);

impl TestMailer {
    fn install(config: &mut Config) -> Self {
        let path = std::env::temp_dir().join(format!("oc-mail-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        let program = path.join("sendmail");
        fs::write(
            &program,
            "#!/bin/sh\ncat > \"$0.message\"\necho call >> \"$0.calls\"\n",
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        config.mail = Some(MailConfig {
            from: "team@example.test".into(),
            sendmail: Some(program),
            resend_api_key: None,
            resend_url: "https://api.resend.com/emails".into(),
            curl: PathBuf::from("curl"),
        });
        Self(path)
    }

    fn calls(&self) -> usize {
        fs::read_to_string(self.0.join("sendmail.calls"))
            .map(|calls| calls.lines().count())
            .unwrap_or(0)
    }

    fn code(&self, address: &str, subject: &str) -> String {
        let message = fs::read_to_string(self.0.join("sendmail.message")).unwrap();
        assert!(message.contains(&format!("To: {address}\r\n")), "{message}");
        assert!(
            message.contains(&format!("Subject: Open Campus {subject}\r\n")),
            "{message}"
        );
        assert!(message.contains("\r\nMIME-Version: 1.0\r\n"), "{message}");
        assert!(
            message.contains("\r\nContent-Type: text/plain; charset=utf-8\r\n"),
            "{message}"
        );
        assert!(
            !message.lines().any(|line| line.starts_with('+')),
            "{message}"
        );
        let body = message
            .split_once("\r\n\r\n")
            .map_or(message.as_str(), |(_, body)| body);
        body.split_once("code is ")
            .unwrap()
            .1
            .split_once('.')
            .unwrap()
            .0
            .to_owned()
    }
}

impl Drop for TestMailer {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[tokio::test]
async fn account_mail_codes_gate_security_changes_and_reset_sessions() {
    let mut config = Config::from_env();
    let mail = TestMailer::install(&mut config);
    let db = Db::open_in_memory().unwrap();
    let app = build_router(AppState::new(config, db.clone()));
    let address = "first@example.test";
    let account = create_account(&app, "mailowner", address).await;
    let access = account["accessJwt"].as_str().unwrap();
    let refresh = account["refreshJwt"].as_str().unwrap();
    assert_eq!(account["emailConfirmed"], false);

    assert_eq!(
        server(&app, "requestEmailConfirmation", Some(access), Value::Null)
            .await
            .0,
        StatusCode::OK
    );
    let code = mail.code(address, "email verification");
    assert_eq!(
        server(
            &app,
            "confirmEmail",
            Some(access),
            json!({ "email": address, "token": code })
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        server(
            &app,
            "updateEmail",
            Some(access),
            json!({ "email": address, "emailAuthFactor": true })
        )
        .await
        .0,
        StatusCode::OK
    );

    let login = json!({ "identifier": address, "password": "first password" });
    assert_eq!(
        server(&app, "createSession", None, login.clone()).await.1["error"],
        "AuthFactorTokenRequired"
    );
    let code = mail.code(address, "sign-in");
    let mut login_with_code = login;
    login_with_code["authFactorToken"] = json!(code);
    let (status, second_session) =
        server(&app, "createSession", None, login_with_code.clone()).await;
    assert_eq!(status, StatusCode::OK, "{second_session}");
    assert_eq!(second_session["emailConfirmed"], true);
    assert_eq!(
        server(&app, "createSession", None, login_with_code).await.1["error"],
        "InvalidToken"
    );

    let next_address = "next@example.test";
    let mut change = json!({ "email": next_address });
    assert_eq!(
        server(&app, "updateEmail", Some(access), change.clone())
            .await
            .1["error"],
        "TokenRequired"
    );
    assert_eq!(
        server(&app, "requestEmailUpdate", Some(access), Value::Null)
            .await
            .1["tokenRequired"],
        true
    );
    change["token"] = json!(mail.code(address, "email settings change"));
    assert_eq!(
        server(&app, "updateEmail", Some(access), change).await.0,
        StatusCode::OK
    );

    let (status, refreshed) = server(&app, "refreshSession", Some(refresh), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_eq!(refreshed["email"], next_address);
    assert_eq!(refreshed["emailConfirmed"], false);
    assert_eq!(refreshed["emailAuthFactor"], false);
    let refresh = refreshed["refreshJwt"].as_str().unwrap();

    assert_eq!(
        server(
            &app,
            "requestPasswordReset",
            None,
            json!({ "email": next_address })
        )
        .await
        .0,
        StatusCode::OK
    );
    let token = mail.code(next_address, "password reset");
    let reset = json!({ "token": token, "password": "second password" });
    assert_eq!(
        server(&app, "resetPassword", None, reset.clone()).await.0,
        StatusCode::OK
    );
    assert_eq!(
        server(&app, "resetPassword", None, reset).await.1["error"],
        "InvalidToken"
    );
    assert_eq!(
        server(&app, "refreshSession", Some(refresh), Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &app,
            "GET",
            "com.atproto.server.getSession",
            Some(access),
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );

    let login = json!({ "identifier": next_address, "password": "second password" });
    let (status, logged_in) = server(&app, "createSession", None, login).await;
    assert_eq!(status, StatusCode::OK, "{logged_in}");
    let access = logged_in["accessJwt"].as_str().unwrap();
    assert_eq!(
        server(&app, "requestAccountDelete", Some(access), Value::Null)
            .await
            .0,
        StatusCode::OK
    );
    let code = mail.code(next_address, "account deletion");
    let mut delete = json!({ "did": account["did"], "password": "first password", "token": code });
    assert_eq!(
        server(&app, "deleteAccount", Some(access), delete.clone())
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    delete["password"] = json!("second password");
    assert_eq!(
        server(&app, "deleteAccount", Some(access), delete).await.0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &app,
            "GET",
            "app.bsky.draft.getDrafts",
            Some(access),
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    db.with_conn(|conn| {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM users WHERE email = ?1",
                [next_address],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    });
}

#[tokio::test]
async fn drafts_round_trip_page_and_stay_private() {
    let app = build_router(AppState::new(
        Config::from_env(),
        Db::open_in_memory().unwrap(),
    ));
    let writer = create_account(&app, "draftwriter", "writer@example.test").await;
    let visitor = create_account(&app, "draftvisitor", "visitor@example.test").await;
    let writer = writer["accessJwt"].as_str();
    let visitor = visitor["accessJwt"].as_str();
    let draft = json!({
        "posts": [{"text": "first", "embedImages": [{"localRef": {"path": "path-on-device"}}]}],
        "deviceId": "device",
        "langs": ["zh"]
    });
    let (status, first) = call(
        &app,
        "POST",
        "app.bsky.draft.createDraft",
        writer,
        json!({ "draft": draft }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{first}");
    let (_, second) = call(
        &app,
        "POST",
        "app.bsky.draft.createDraft",
        writer,
        json!({ "draft": { "posts": [{ "text": "newer draft" }] } }),
    )
    .await;
    let delete = json!({ "id": first["id"] });
    assert_eq!(
        call(
            &app,
            "POST",
            "app.bsky.draft.deleteDraft",
            visitor,
            delete.clone()
        )
        .await
        .0,
        StatusCode::OK
    );
    let get = |suffix: &str| format!("app.bsky.draft.getDrafts{suffix}");
    let (_, visitor_page) = call(&app, "GET", &get(""), visitor, Value::Null).await;
    assert_eq!(visitor_page["drafts"], json!([]));
    let (_, page) = call(&app, "GET", &get("?limit=1"), writer, Value::Null).await;
    assert_eq!(page["drafts"][0]["id"], second["id"]);
    let cursor = urlencoding::encode(page["cursor"].as_str().unwrap());
    let (_, page) = call(
        &app,
        "GET",
        &get(&format!("?limit=1&cursor={cursor}")),
        writer,
        Value::Null,
    )
    .await;
    assert_eq!(page["drafts"][0]["id"], first["id"]);
    assert_eq!(page["drafts"][0]["draft"], draft);
    assert!(page.get("cursor").is_none());

    let mut edited = draft;
    edited["posts"][0]["text"] = json!("updated");
    assert_eq!(
        call(
            &app,
            "POST",
            "app.bsky.draft.updateDraft",
            writer,
            json!({ "draft": { "id": first["id"], "draft": edited } })
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, page) = call(&app, "GET", &get(""), writer, Value::Null).await;
    assert_eq!(page["drafts"][0]["draft"], edited);
    assert_eq!(
        call(&app, "POST", "app.bsky.draft.deleteDraft", writer, delete)
            .await
            .0,
        StatusCode::OK
    );
    let (_, page) = call(&app, "GET", &get(""), writer, Value::Null).await;
    assert_eq!(page["drafts"].as_array().unwrap().len(), 1);
}

#[path = "account_and_drafts/draft_limits.rs"]
mod draft_limits;

#[tokio::test]
async fn identity_tracks_handle_changes_and_deactivated_sessions_cannot_write() {
    let config = Config::from_env();
    let domain = config.domain.clone();
    let app = build_router(AppState::new(config, Db::open_in_memory().unwrap()));
    let account = create_account(&app, "localuser", "identity@example.test").await;
    let access = account["accessJwt"].as_str();
    let rename = call(
        &app,
        "POST",
        "com.atproto.identity.updateHandle",
        access,
        json!({"handle": "renamed"}),
    )
    .await;
    assert_eq!(rename.0, StatusCode::OK, "{}", rename.1);
    let (_, resolved) = call(
        &app,
        "GET",
        "com.atproto.identity.resolveIdentity?identifier=localuser",
        None,
        Value::Null,
    )
    .await;
    assert_eq!(resolved["handle"], format!("renamed.{domain}"));
    assert_eq!(resolved["didDoc"]["id"], account["did"]);
    let (_, availability) = call(
        &app,
        "GET",
        &format!("com.atproto.temp.checkHandleAvailability?handle=localuser.{domain}"),
        None,
        Value::Null,
    )
    .await;
    assert_eq!(
        availability["result"]["$type"],
        "com.atproto.temp.checkHandleAvailability#resultUnavailable"
    );
    assert_eq!(
        availability["result"]["suggestions"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    assert_eq!(
        server(&app, "deactivateAccount", access, json!({})).await.0,
        StatusCode::OK
    );
    let login = json!({ "identifier": "renamed", "password": "first password" });
    let (status, deactivated) = server(&app, "createSession", None, login).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deactivated["active"], false);
    let deactivated_access = deactivated["accessJwt"].as_str();
    let draft = json!({ "draft": { "posts": [{ "text": "resumed" }] } });
    assert_eq!(
        call(
            &app,
            "POST",
            "app.bsky.draft.createDraft",
            deactivated_access,
            draft.clone()
        )
        .await
        .1["error"],
        "AccountDeactivated"
    );
    assert_eq!(
        server(&app, "activateAccount", deactivated_access, Value::Null)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &app,
            "POST",
            "app.bsky.draft.createDraft",
            deactivated_access,
            draft
        )
        .await
        .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn create_account_requires_email() {
    let app = build_router(AppState::new(
        Config::from_env(),
        Db::open_in_memory().unwrap(),
    ));
    let (status, body) = server(
        &app,
        "createAccount",
        None,
        json!({ "handle": "no-email", "password": "first password" }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"], "InvalidEmail");
}

#[tokio::test]
async fn password_reset_is_rate_limited_without_enumerating_accounts() {
    let mut config = Config::from_env();
    let mail = TestMailer::install(&mut config);
    config.password_reset_per_min = 100;
    config.password_reset_per_email_daily = 1;
    let app = build_router(AppState::new(config, Db::open_in_memory().unwrap()));
    let address = "rate-limited@example.test";
    create_account(&app, "ratelimited", address).await;
    assert_eq!(mail.calls(), 0);

    assert_eq!(
        server(
            &app,
            "requestPasswordReset",
            None,
            json!({ "email": "missing@example.test" })
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(mail.calls(), 0);
    assert_eq!(
        server(
            &app,
            "requestPasswordReset",
            None,
            json!({ "email": address })
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(mail.calls(), 1);
    assert_eq!(
        server(
            &app,
            "requestPasswordReset",
            None,
            json!({ "email": address })
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(mail.calls(), 1);
}

struct TestCurl(PathBuf);

impl TestCurl {
    fn install(config: &mut Config) -> Self {
        let path = std::env::temp_dir().join(format!("oc-curl-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        let program = path.join("curl");
        fs::write(
            &program,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\ncat > \"$0.headers\"\ntail=\"\"\nfor arg in \"$@\"; do tail=\"$arg\"; done\nbody=${tail#@}\ncat \"$body\" > \"$0.body\"\n",
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        config.mail = Some(MailConfig {
            from: "team@example.test".into(),
            sendmail: None,
            resend_api_key: Some("re_test_key".into()),
            resend_url: "https://api.resend.com/emails".into(),
            curl: program,
        });
        Self(path)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(format!("curl.{name}"))).unwrap()
    }
}

impl Drop for TestCurl {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[tokio::test]
async fn password_reset_uses_resend_api() {
    let mut config = Config::from_env();
    let curl = TestCurl::install(&mut config);
    let app = build_router(AppState::new(config, Db::open_in_memory().unwrap()));
    let address = "resend@example.test";
    create_account(&app, "resenduser", address).await;

    assert_eq!(
        server(
            &app,
            "requestPasswordReset",
            None,
            json!({ "email": address })
        )
        .await
        .0,
        StatusCode::OK
    );

    let args = curl.read("args");
    assert!(!args.contains("re_test_key"), "{args}");
    let headers = curl.read("headers");
    assert!(
        headers.contains("Authorization: Bearer re_test_key\r\n"),
        "{headers}"
    );
    assert!(
        headers.contains("Content-Type: application/json\r\n"),
        "{headers}"
    );
    let body: Value = serde_json::from_str(&curl.read("body")).unwrap();
    assert_eq!(body["from"], "team@example.test");
    assert_eq!(body["to"][0], address);
    assert_eq!(body["subject"], "Open Campus password reset");
    let text = body["text"].as_str().unwrap();
    assert!(text.contains("Your password reset code is "), "{text}");
    assert!(text.contains("It expires in 15 minutes."), "{text}");
}

#[tokio::test]
async fn password_reset_is_rate_limited_per_caller() {
    let mut config = Config::from_env();
    let _mail = TestMailer::install(&mut config);
    config.password_reset_per_min = 1;
    config.password_reset_per_email_daily = 100;
    let app = build_router(AppState::new(config, Db::open_in_memory().unwrap()));

    assert_eq!(
        server(
            &app,
            "requestPasswordReset",
            None,
            json!({ "email": "first@example.test" })
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        server(
            &app,
            "requestPasswordReset",
            None,
            json!({ "email": "second@example.test" })
        )
        .await
        .0,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn password_reset_keeps_app_passwords_valid() {
    let mut config = Config::from_env();
    let mail = TestMailer::install(&mut config);
    let app = build_router(AppState::new(config, Db::open_in_memory().unwrap()));
    let address = "app-password@example.test";
    let account = create_account(&app, "apppassword", address).await;
    let access = account["accessJwt"].as_str().unwrap();
    let (status, created) = server(
        &app,
        "createAppPassword",
        Some(access),
        json!({ "name": "device" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let app_password = created["password"].as_str().unwrap();

    assert_eq!(
        server(
            &app,
            "requestPasswordReset",
            None,
            json!({ "email": address })
        )
        .await
        .0,
        StatusCode::OK
    );
    let token = mail.code(address, "password reset");
    assert_eq!(
        server(
            &app,
            "resetPassword",
            None,
            json!({ "token": token, "password": "new-password-456" })
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, session) = server(
        &app,
        "createSession",
        None,
        json!({ "identifier": address, "password": app_password }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{session}");
}

#[tokio::test]
async fn refresh_session_records_last_refresh_time_for_user() {
    let db = Db::open_in_memory().unwrap();
    let app = build_router(AppState::new(Config::from_env(), db.clone()));
    let signup_before = chrono::Utc::now().timestamp();
    let account = create_account(&app, "refreshclock", "refreshclock@example.test").await;
    let signup_after = chrono::Utc::now().timestamp();
    let did = account["did"].as_str().unwrap().to_owned();
    let refresh = account["refreshJwt"].as_str().unwrap().to_owned();

    let (refreshed_at, last_login_at): (Option<i64>, Option<i64>) = db
        .with_conn(|conn| {
            conn.query_row(
                "SELECT refreshed_at, last_login_at
                 FROM user_token_refreshes WHERE user_did = ?1",
                [&did],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .unwrap();
    assert_eq!(refreshed_at, None);
    let signup_login = last_login_at.expect("createAccount must record last_login_at");
    assert!(
        (signup_before..=signup_after).contains(&signup_login),
        "stored login time {signup_login} should be within [{signup_before}, {signup_after}]"
    );

    let before = chrono::Utc::now().timestamp();
    let (status, refreshed) = server(&app, "refreshSession", Some(&refresh), Value::Null).await;
    let after = chrono::Utc::now().timestamp();
    assert_eq!(status, StatusCode::OK, "{refreshed}");

    let (stored, stored_login): (i64, Option<i64>) = db
        .with_conn(|conn| {
            conn.query_row(
                "SELECT refreshed_at, last_login_at
                 FROM user_token_refreshes WHERE user_did = ?1",
                [&did],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .unwrap();
    assert!(
        (before..=after).contains(&stored),
        "stored refresh time {stored} should be within [{before}, {after}]"
    );
    assert_eq!(stored_login, Some(signup_login));

    // A later refresh updates the existing mapping instead of adding another row.
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE user_token_refreshes SET refreshed_at = 0 WHERE user_did = ?1",
            [&did],
        )
        .unwrap();
    });
    let next_refresh = refreshed["refreshJwt"].as_str().unwrap();
    let (status, refreshed_again) =
        server(&app, "refreshSession", Some(next_refresh), Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{refreshed_again}");

    let (stored, stored_login, rows): (i64, Option<i64>, i64) = db
        .with_conn(|conn| {
            conn.query_row(
                "SELECT refreshed_at,
                        last_login_at,
                        (SELECT COUNT(*) FROM user_token_refreshes WHERE user_did = ?1)
                 FROM user_token_refreshes WHERE user_did = ?1",
                [&did],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
        })
        .unwrap();
    assert!(stored > 0, "second refresh must update the timestamp");
    assert_eq!(stored_login, Some(signup_login));
    assert_eq!(rows, 1, "refresh activity must keep one row per user");
}

#[tokio::test]
async fn create_session_records_last_login_time_for_user() {
    let db = Db::open_in_memory().unwrap();
    let app = build_router(AppState::new(Config::from_env(), db.clone()));
    let account = create_account(&app, "sessionclock", "sessionclock@example.test").await;
    let did = account["did"].as_str().unwrap().to_owned();

    db.with_conn(|conn| {
        conn.execute(
            "UPDATE user_token_refreshes SET last_login_at = 0 WHERE user_did = ?1",
            [&did],
        )
        .unwrap();
    });

    let before = chrono::Utc::now().timestamp();
    let (status, session) = server(
        &app,
        "createSession",
        None,
        json!({
            "identifier": "sessionclock",
            "password": "first password"
        }),
    )
    .await;
    let after = chrono::Utc::now().timestamp();
    assert_eq!(status, StatusCode::OK, "{session}");

    let (stored_login, refreshed_at): (Option<i64>, Option<i64>) = db
        .with_conn(|conn| {
            conn.query_row(
                "SELECT last_login_at, refreshed_at
                 FROM user_token_refreshes WHERE user_did = ?1",
                [&did],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .unwrap();
    let stored_login = stored_login.expect("createSession must record last_login_at");
    assert!(
        (before..=after).contains(&stored_login),
        "stored login time {stored_login} should be within [{before}, {after}]"
    );
    assert_eq!(refreshed_at, None);
}
