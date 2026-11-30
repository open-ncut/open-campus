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
        fs::write(&program, "#!/bin/sh\ncat > \"$0.message\"\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        config.mail = Some(MailConfig {
            sendmail: program,
            from: "team@example.test".into(),
        });
        Self(path)
    }

    fn code(&self, address: &str, subject: &str) -> String {
        let message = fs::read_to_string(self.0.join("sendmail.message")).unwrap();
        assert!(message.contains(&format!("To: {address}\r\n")), "{message}");
        assert!(
            message.contains(&format!("Subject: Open Campus {subject}\r\n")),
            "{message}"
        );
        message
            .split_once("Your verification code is ")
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
        let count: usize = conn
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
