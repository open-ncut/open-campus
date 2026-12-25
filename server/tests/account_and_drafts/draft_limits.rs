use super::{Config, Db, StatusCode, build_router, call, create_account};
use open_campus_server::state::AppState;
use serde_json::json;

#[tokio::test]
async fn drafts_accept_up_to_2000_graphemes_and_reject_longer() {
    let app = build_router(AppState::new(
        Config::from_env(),
        Db::open_in_memory().unwrap(),
    ));
    let writer = create_account(&app, "longdraft", "longdraft@example.test").await;
    let token = writer["accessJwt"].as_str();

    let ok_text = "字".repeat(2000);
    let (status, body) = call(
        &app,
        "POST",
        "app.bsky.draft.createDraft",
        token,
        json!({ "draft": { "posts": [{ "text": ok_text }] } }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let too_long = "字".repeat(2001);
    let (status, body) = call(
        &app,
        "POST",
        "app.bsky.draft.createDraft",
        token,
        json!({ "draft": { "posts": [{ "text": too_long }] } }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}
