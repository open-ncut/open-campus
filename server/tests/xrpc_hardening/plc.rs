use crate::support::{json_body, test_app};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn self_hosted_plc_handle_update_and_app_passwords_e2e() {
    let app = test_app();

    // 1. /.well-known/did.json
    let res = app
        .clone()
        .oneshot(
            Request::get("/.well-known/did.json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let svc_doc = json_body(res).await;
    assert_eq!(svc_doc["id"], "did:web:campus.local");

    // 2. Reserved handles are rejected on createAccount
    for reserved in [
        "system.campus.local",
        "u42.dlxy.campus.local",
        "xym-u1.campus.local",
    ] {
        let res = app
            .clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createAccount")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "handle": reserved,
                            "password": "password123"
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "reserved handle {reserved} should be rejected"
        );
    }

    // 3. Normal createAccount mints valid base32 did:plc and populates self-hosted /plc/{did}
    let res = app
        .clone()
        .oneshot(
            Request::post("/xrpc/com.atproto.server.createAccount")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "handle": "alice.campus.local",
                        "email": "alice@campus.local",
                        "password": "password123"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let acct = json_body(res).await;
    let did = acct["did"].as_str().unwrap().to_string();
    let token = acct["accessJwt"].as_str().unwrap().to_string();
    assert!(did.starts_with("did:plc:"));
    assert_eq!(did.strip_prefix("did:plc:").unwrap().len(), 24);
    assert_eq!(acct["didDoc"]["id"], did);

    let res = app
        .clone()
        .oneshot(
            Request::get(format!("/plc/{did}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let doc = json_body(res).await;
    assert_eq!(doc["alsoKnownAs"][0], "at://alice.campus.local");

    // 4. updateHandle updates PLC doc, reserves old alias, and blocks squatting
    let res = app
        .clone()
        .oneshot(
            Request::post("/xrpc/com.atproto.identity.updateHandle")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "handle": "alice2.campus.local" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let doc2 = json_body(
        app.clone()
            .oneshot(
                Request::get(format!("/plc/{did}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(doc2["alsoKnownAs"][0], "at://alice2.campus.local");

    // Old handle still resolves to same DID via handle_aliases
    let rh = json_body(
        app.clone()
            .oneshot(
                Request::get("/xrpc/com.atproto.identity.resolveHandle?handle=alice.campus.local")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(rh["did"], did);

    // Another user cannot squat alice.campus.local
    let squat = app
        .clone()
        .oneshot(
            Request::post("/xrpc/com.atproto.server.createAccount")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "handle": "alice.campus.local",
                        "password": "password123"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(squat.status(), StatusCode::BAD_REQUEST);

    // 5. App Password creation, login, privilege restriction, and revocation
    let ap_res = app
        .clone()
        .oneshot(
            Request::post("/xrpc/com.atproto.server.createAppPassword")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(json!({ "name": "campus-bot" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ap_res.status(), StatusCode::OK);
    let ap_body = json_body(ap_res).await;
    let ap_secret = ap_body["password"].as_str().unwrap().to_string();

    let ap_sess = json_body(
        app.clone()
            .oneshot(
                Request::post("/xrpc/com.atproto.server.createSession")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({
                            "identifier": "alice2.campus.local",
                            "password": ap_secret
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    let ap_tok = ap_sess["accessJwt"].as_str().unwrap().to_string();

    // Non-privileged app password cannot updateHandle
    let forbidden = app
        .clone()
        .oneshot(
            Request::post("/xrpc/com.atproto.identity.updateHandle")
                .header("authorization", format!("Bearer {ap_tok}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "handle": "hijacked.campus.local" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(forbidden.status(), StatusCode::UNAUTHORIZED);

    // Revoke app password and ensure login fails
    let rev = app
        .clone()
        .oneshot(
            Request::post("/xrpc/com.atproto.server.revokeAppPassword")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(json!({ "name": "campus-bot" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rev.status(), StatusCode::OK);

    let replacement = app
        .clone()
        .oneshot(
            Request::post("/xrpc/com.atproto.server.createAppPassword")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(Body::from(json!({ "name": "campus-bot" }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(replacement.status(), StatusCode::OK);
    assert_ne!(json_body(replacement).await["password"], ap_secret);

    for (method, route, credential, expected) in [
        (
            "GET",
            "getSession",
            ap_tok.as_str(),
            StatusCode::UNAUTHORIZED,
        ),
        (
            "POST",
            "refreshSession",
            ap_sess["refreshJwt"].as_str().unwrap(),
            StatusCode::UNAUTHORIZED,
        ),
        ("GET", "getSession", token.as_str(), StatusCode::OK),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(format!("/xrpc/com.atproto.server.{route}"))
                    .header("authorization", format!("Bearer {credential}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected, "{route}");
    }

    let denied = app
        .clone()
        .oneshot(
            Request::post("/xrpc/com.atproto.server.createSession")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "identifier": "alice2.campus.local",
                        "password": ap_secret
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);
}
