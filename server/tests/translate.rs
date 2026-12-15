use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use open_campus_server::{
    auth::issue_tokens,
    config::{Config, RequireLogin, TranslateConfig, TranslateProvider},
    db::Db,
    state::AppState,
    xrpc::build_router,
};
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};
use tower::ServiceExt;

const ALICE: &str = "did:web:alice.test";
const DAY: &str = "2026-12-11T00:00:00Z";
const TRANSLATE_PATH: &str = "/xrpc/app.openncut.translate.text";

struct TestCurl {
    dir: PathBuf,
    program: PathBuf,
}

impl TestCurl {
    fn new(exit_code: i32, stdout_json: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("oc-translate-curl-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let program = dir.join("curl");
        let stdout_file = dir.join("response.json");
        fs::write(&stdout_file, stdout_json).unwrap();
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.args\"\ncat > \"$0.headers\"\ntail=\"\"\nfor arg in \"$@\"; do tail=\"$arg\"; done\nbody=${{tail#@}}\ncat \"$body\" > \"$0.body\"\nprintf 'call\\n' >> \"$0.calls\"\ncat \"{}\"\nexit {}\n",
            stdout_file.display(),
            exit_code,
        );
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        Self { dir, program }
    }

    fn read(&self, suffix: &str) -> String {
        fs::read_to_string(self.dir.join(format!("curl.{suffix}"))).unwrap_or_default()
    }

    fn call_count(&self) -> usize {
        self.read("calls").lines().count()
    }
}

impl Drop for TestCurl {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn setup_app(require_login: RequireLogin, translate: Option<TranslateConfig>) -> (Router, String) {
    let mut cfg = Config::from_env();
    cfg.require_login = require_login;
    cfg.rate_limit_per_min = 0;
    cfg.translate = translate;
    let db = Db::open_in_memory().unwrap();
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO users(did, handle, is_external, account_type, lifecycle_state, created_at)
             VALUES (?1, ?2, 0, 'active', 'active', ?3)",
            params![ALICE, "alice.campus.local", DAY],
        )
        .unwrap();
    });
    let token = issue_tokens(ALICE, &cfg.jwt_secret).unwrap().0;
    let app = build_router(AppState::new(cfg, db));
    (app, token)
}

async fn post_json(app: &Router, token: Option<&str>, body: Value) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(TRANSLATE_PATH)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let parsed: Value = serde_json::from_slice(&bytes).unwrap();
    (status, parsed)
}

#[tokio::test]
async fn unauthenticated_translate_returns_401_in_both_login_modes() {
    for mode in [RequireLogin::Off, RequireLogin::On] {
        let (app, _) = setup_app(mode, None);
        let (status, body) = post_json(
            &app,
            None,
            json!({"text": "Hello world", "targetLanguage": "zh-CN"}),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "AuthenticationRequired");
    }
}

#[tokio::test]
async fn validates_text_and_language_tags() {
    let (app, token) = setup_app(RequireLogin::On, None);

    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "   ", "targetLanguage": "en"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidRequest");

    let long_text = "a".repeat(4001);
    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": long_text, "targetLanguage": "en"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "TextTooLong");

    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "Hello", "targetLanguage": "bad lang!"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidTargetLanguage");

    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "Hello", "targetLanguage": "zh-CN", "sourceLanguage": "../etc"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "InvalidSourceLanguage");
}

#[tokio::test]
async fn unconfigured_translate_returns_503() {
    let (app, token) = setup_app(RequireLogin::On, None);
    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "Hello", "targetLanguage": "zh-CN"}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"], "ServiceUnavailable");
}

#[tokio::test]
async fn configured_translate_uses_stdin_bearer_token_and_caches_identical_requests() {
    let curl = TestCurl::new(
        0,
        r#"{"translatedText":"你好，校园","targetLanguage":"zh-CN","sourceLanguage":"en"}"#,
    );
    let (app, token) = setup_app(
        RequireLogin::On,
        Some(TranslateConfig {
            provider: TranslateProvider::Relay,
            url: "http://127.0.0.1:8081/translate".into(),
            token: Some("tr_secret_token".into()),
            curl: curl.program.clone(),
        }),
    );

    let payload = json!({
        "text": "Hello campus",
        "targetLanguage": "zh-CN",
        "sourceLanguage": "en"
    });

    let (status, body) = post_json(&app, Some(&token), payload.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["translatedText"], "你好，校园");
    assert_eq!(body["targetLanguage"], "zh-CN");
    assert_eq!(body["sourceLanguage"], "en");
    assert_eq!(curl.call_count(), 1);

    let args = curl.read("args");
    assert!(!args.contains("tr_secret_token"), "{args}");
    let headers = curl.read("headers");
    assert!(
        headers.contains("Authorization: Bearer tr_secret_token\r\n"),
        "{headers}"
    );
    assert!(
        headers.contains("Content-Type: application/json\r\n"),
        "{headers}"
    );
    let sent_body: Value = serde_json::from_str(&curl.read("body")).unwrap();
    assert_eq!(sent_body["text"], "Hello campus");
    assert_eq!(sent_body["targetLanguage"], "zh-CN");
    assert_eq!(sent_body["sourceLanguage"], "en");

    // Second identical request should hit the in-memory cache without invoking curl.
    let (status2, body2) = post_json(&app, Some(&token), payload).await;
    assert_eq!(status2, StatusCode::OK);
    assert_eq!(body2, body);
    assert_eq!(curl.call_count(), 1);
}

#[tokio::test]
async fn upstream_failure_or_empty_result_returns_503() {
    let fail_curl = TestCurl::new(22, "upstream error");
    let (app, token) = setup_app(
        RequireLogin::On,
        Some(TranslateConfig {
            provider: TranslateProvider::Relay,
            url: "http://127.0.0.1:8081/translate".into(),
            token: None,
            curl: fail_curl.program.clone(),
        }),
    );
    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "Hello", "targetLanguage": "zh-CN"}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"], "ServiceUnavailable");

    let empty_curl = TestCurl::new(0, r#"{"translatedText":"   ","targetLanguage":"zh-CN"}"#);
    let (app, token) = setup_app(
        RequireLogin::On,
        Some(TranslateConfig {
            provider: TranslateProvider::Relay,
            url: "http://127.0.0.1:8081/translate".into(),
            token: None,
            curl: empty_curl.program.clone(),
        }),
    );
    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "Hello", "targetLanguage": "zh-CN"}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"], "ServiceUnavailable");
}

#[tokio::test]
async fn gemini_translate_sends_api_key_via_stdin_skips_thought_parts_and_caches() {
    let gemini_response = json!({
        "candidates": [{
            "content": {
                "role": "model",
                "parts": [
                    { "thought": true, "text": "translating campus slang..." },
                    { "text": r#"{"translatedText":"早八真难顶","sourceLanguage":"en"}"# }
                ]
            },
            "finishReason": "STOP"
        }]
    })
    .to_string();
    let curl = TestCurl::new(0, &gemini_response);
    let (app, token) = setup_app(
        RequireLogin::On,
        Some(TranslateConfig {
            provider: TranslateProvider::Gemini,
            url: "http://open-campus-edge:8081/gemini/v1beta/models/gemini-3.5-flash-lite:generateContent".into(),
            token: Some("gm_secret_key".into()),
            curl: curl.program.clone(),
        }),
    );

    let payload = json!({
        "text": "8am classes are brutal",
        "targetLanguage": "zh-CN"
    });
    let (status, body) = post_json(&app, Some(&token), payload.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["translatedText"], "早八真难顶");
    assert_eq!(body["targetLanguage"], "zh-CN");
    assert_eq!(body["sourceLanguage"], "en");
    assert_eq!(curl.call_count(), 1);

    let args = curl.read("args");
    assert!(!args.contains("gm_secret_key"), "{args}");
    let headers = curl.read("headers");
    assert!(
        headers.contains("x-goog-api-key: gm_secret_key\r\n"),
        "{headers}"
    );
    assert!(!headers.contains("Authorization: Bearer"), "{headers}");

    let sent_body: Value = serde_json::from_str(&curl.read("body")).unwrap();
    assert!(sent_body["systemInstruction"]["parts"][0]["text"].is_string());
    assert_eq!(
        sent_body["generationConfig"]["responseMimeType"],
        "application/json"
    );
    assert_eq!(sent_body["safetySettings"].as_array().unwrap().len(), 4);
    assert!(
        sent_body["generationConfig"]
            .get("thinkingConfig")
            .is_none()
    );

    let (status2, body2) = post_json(&app, Some(&token), payload).await;
    assert_eq!(status2, StatusCode::OK);
    assert_eq!(body2, body);
    assert_eq!(curl.call_count(), 1);
}

#[tokio::test]
async fn gemini_translate_missing_key_or_blocked_candidate_returns_503() {
    let curl = TestCurl::new(0, r#"{"candidates":[]}"#);
    let (app, token) = setup_app(
        RequireLogin::On,
        Some(TranslateConfig {
            provider: TranslateProvider::Gemini,
            url: "http://open-campus-edge:8081/gemini/v1beta/models/gemini-3.5-flash-lite:generateContent".into(),
            token: None,
            curl: curl.program.clone(),
        }),
    );
    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "Hello", "targetLanguage": "zh-CN"}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"], "ServiceUnavailable");
    assert_eq!(curl.call_count(), 0);

    let blocked_curl = TestCurl::new(
        0,
        r#"{"candidates":[{"content":{"parts":[]},"finishReason":"SAFETY"}]}"#,
    );
    let (app, token) = setup_app(
        RequireLogin::On,
        Some(TranslateConfig {
            provider: TranslateProvider::Gemini,
            url: "http://open-campus-edge:8081/gemini/v1beta/models/gemini-3.5-flash-lite:generateContent".into(),
            token: Some("gm_secret_key".into()),
            curl: blocked_curl.program.clone(),
        }),
    );
    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "Hello", "targetLanguage": "zh-CN"}),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"], "ServiceUnavailable");
}

#[tokio::test]
async fn retries_transient_upstream_503_then_succeeds() {
    let dir = std::env::temp_dir().join(format!("oc-translate-flaky-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir).unwrap();
    let program = dir.join("curl");
    let response_file = dir.join("response.json");
    fs::write(
        &response_file,
        r#"{"candidates":[{"content":{"parts":[{"text":"{\"translatedText\":\"重试成功\",\"sourceLanguage\":\"en\"}"}]},"finishReason":"STOP"}]}"#,
    )
    .unwrap();
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\nprintf 'call\\n' >> \"$0.calls\"\nif [ \"$(wc -l < \"$0.calls\")\" -eq 1 ]; then\n  printf 'curl: (22) The requested URL returned error: 503\\n' >&2\n  printf '{{\"error\":{{\"code\":503,\"status\":\"UNAVAILABLE\"}}}}'\n  exit 22\nfi\ncat \"{}\"\nexit 0\n",
        response_file.display()
    );
    fs::write(&program, &script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();

    let (app, token) = setup_app(
        RequireLogin::On,
        Some(TranslateConfig {
            provider: TranslateProvider::Gemini,
            url: "http://open-campus-edge:8081/gemini/v1beta/models/gemini-3.5-flash-lite:generateContent".into(),
            token: Some("gm_secret_key".into()),
            curl: program.clone(),
        }),
    );
    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "Hello", "targetLanguage": "zh-CN"}),
    )
    .await;
    let calls = fs::read_to_string(dir.join("curl.calls")).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["translatedText"], "重试成功");
    assert_eq!(body["sourceLanguage"], "en");
    assert_eq!(calls.lines().count(), 2);
}

#[tokio::test]
async fn does_not_retry_non_retryable_upstream_errors() {
    let dir = std::env::temp_dir().join(format!("oc-translate-denied-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir).unwrap();
    let program = dir.join("curl");
    let script = "#!/bin/sh\ncat > /dev/null\nprintf 'call\\n' >> \"$0.calls\"\nprintf 'curl: (22) The requested URL returned error: 403\\n' >&2\nprintf '{\"error\":{\"code\":403,\"status\":\"PERMISSION_DENIED\"}}'\nexit 22\n";
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();

    let (app, token) = setup_app(
        RequireLogin::On,
        Some(TranslateConfig {
            provider: TranslateProvider::Gemini,
            url: "http://open-campus-edge:8081/gemini/v1beta/models/gemini-3.5-flash-lite:generateContent".into(),
            token: Some("gm_secret_key".into()),
            curl: program.clone(),
        }),
    );
    let (status, body) = post_json(
        &app,
        Some(&token),
        json!({"text": "Hello", "targetLanguage": "zh-CN"}),
    )
    .await;
    let calls = fs::read_to_string(dir.join("curl.calls")).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"], "ServiceUnavailable");
    assert_eq!(calls.lines().count(), 1);
}
