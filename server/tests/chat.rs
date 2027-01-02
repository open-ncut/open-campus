use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use open_campus_server::{auth::issue_tokens, config::Config, db::Db, state::AppState, xrpc};
use serde_json::{Value, json};
use tower::ServiceExt;

struct Client {
    app: Router,
    did: String,
    token: String,
}

impl Client {
    async fn request(&self, endpoint: &str, body: Option<Value>, status: StatusCode) -> Value {
        let mut builder = if body.is_some() {
            Request::post(endpoint)
        } else {
            Request::get(endpoint)
        };
        builder = builder.header("authorization", format!("Bearer {}", self.token));
        let request = builder
            .header("content-type", "application/json")
            .header("atproto-proxy", "did:web:campus.local#bsky_chat")
            .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let actual = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1_000_000)
            .await
            .unwrap();
        assert_eq!(
            actual,
            status,
            "{endpoint}: {}",
            String::from_utf8_lossy(&bytes)
        );
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn chat(&self, method: &str, body: Option<Value>) -> Value {
        self.request(
            &format!("/xrpc/chat.bsky.convo.{method}"),
            body,
            StatusCode::OK,
        )
        .await
    }

    async fn allow_incoming(&self, setting: &str) {
        self.request(
            "/xrpc/com.atproto.repo.putRecord",
            Some(json!({
                "repo": self.did,
                "collection": "chat.bsky.actor.declaration",
                "rkey": "self",
                "record": {"$type": "chat.bsky.actor.declaration", "allowIncoming": setting}
            })),
            StatusCode::OK,
        )
        .await;
    }
}

fn setup() -> (Client, Client, Client) {
    let cfg = Config::from_env();
    let db = Db::open_in_memory().unwrap();
    let app = xrpc::build_router(AppState::new(cfg.clone(), db.clone()));
    let create = |name| {
        let did = format!("did:test:{name}");
        db.with_conn(|conn| {
            conn.execute("INSERT INTO users(did, handle, created_at) VALUES (?1, ?2, '2026-01-01T00:00:00Z')",
                rusqlite::params![did, format!("{name}.campus.local")]).unwrap();
        });
        let (token, _) = issue_tokens(&did, &cfg.jwt_secret).unwrap();
        Client {
            app: app.clone(),
            did,
            token,
        }
    };
    (create("alice"), create("bob"), create("charlie"))
}

#[tokio::test]
async fn direct_messages_deliver_requests_and_keep_each_viewers_history_private() {
    let (alice, bob, charlie) = setup();
    let for_bob = format!(
        "getConvoForMembers?members={}&members={}",
        alice.did, bob.did
    );
    let availability = alice
        .chat(&format!("getConvoAvailability?members={}", bob.did), None)
        .await;
    assert_eq!(availability, json!({ "canChat": true }));

    let profile = bob
        .request(
            &format!("/xrpc/app.bsky.actor.getProfile?actor={}", bob.did),
            None,
            StatusCode::OK,
        )
        .await;
    assert_eq!(
        profile["associated"]["chat"],
        json!({"allowIncoming": "all", "allowGroupInvites": "following"})
    );

    let opened = alice.chat(&for_bob, None).await;
    let id = opened["convo"]["id"].as_str().unwrap();
    assert_eq!(alice.chat(&for_bob, None).await["convo"]["id"], id);
    let bob_log = bob.chat("getLog", None).await;
    let cursor = bob_log["cursor"].as_str().unwrap();
    assert_eq!(bob.chat("listConvos", None).await["convos"], json!([]));

    let sent = alice
        .chat(
            "sendMessage",
            Some(json!({
                "convoId": id, "message": {"text": "你好"}
            })),
        )
        .await;
    let message_id = sent["id"].as_str().unwrap();
    let report = json!({
        "reasonType": "com.atproto.moderation.defs#reasonOther",
        "subject": {
            "$type": "chat.bsky.convo.defs#messageRef",
            "did": alice.did, "convoId": id, "messageId": message_id,
        },
    });
    let report_path = "/xrpc/com.atproto.moderation.createReport";
    let filed = bob
        .request(report_path, Some(report.clone()), StatusCode::OK)
        .await;
    assert_eq!(filed["subject"], report["subject"]);
    let denied = charlie
        .request(report_path, Some(report), StatusCode::BAD_REQUEST)
        .await;
    assert_eq!(denied["error"], "InvalidConvo");

    let history = format!("getMessages?convoId={id}");
    let denied = charlie
        .request(
            &format!("/xrpc/chat.bsky.convo.{history}"),
            None,
            StatusCode::BAD_REQUEST,
        )
        .await;
    assert_eq!(denied["error"], "InvalidConvo");
    assert_eq!(
        charlie.chat("getLog?cursor=0", None).await["logs"],
        json!([])
    );
    let bob_logs = bob.chat(&format!("getLog?cursor={cursor}"), None).await;
    assert_eq!(
        bob_logs["logs"][0]["$type"],
        "chat.bsky.convo.defs#logBeginConvo"
    );
    assert_eq!(bob_logs["logs"][1]["message"]["id"], message_id);
    assert_eq!(
        bob.chat("listConvoRequests", None).await["requests"][0]["id"],
        id
    );
    assert_eq!(
        bob.chat("getUnreadCounts", None).await["unreadRequestConvos"],
        1
    );

    bob.chat("acceptConvo", Some(json!({ "convoId": id })))
        .await;
    assert_eq!(
        bob.chat("getUnreadCounts", None).await["unreadAcceptedConvos"],
        1
    );
    let marked = bob
        .chat(
            "updateRead",
            Some(json!({ "convoId": id, "messageId": message_id })),
        )
        .await;
    assert_eq!(marked["convo"]["unreadCount"], 0);
    let reply = bob
        .chat(
            "sendMessage",
            Some(json!({
                "convoId": id, "message": {"text": "欢迎", "replyTo": {"messageId": message_id}}
            })),
        )
        .await;
    assert_eq!(reply["replyTo"]["text"], "你好");
    let page = alice.chat(&format!("{history}&limit=1"), None).await;
    let after = page["cursor"].as_str().unwrap();
    assert_eq!(page["messages"][0]["id"], reply["id"]);
    let second = alice
        .chat(&format!("{history}&limit=1&cursor={after}"), None)
        .await;
    assert_eq!(second["messages"][0]["id"], message_id);
    assert!(second.get("cursor").is_none());

    bob.chat(
        "addReaction",
        Some(json!({ "convoId": id, "messageId": message_id, "value": "👍" })),
    )
    .await;
    assert_eq!(
        alice.chat(&history, None).await["messages"][1]["reactions"][0]["sender"]["did"],
        bob.did
    );
    let removed = bob
        .chat(
            "deleteMessageForSelf",
            Some(json!({ "convoId": id, "messageId": message_id })),
        )
        .await;
    assert_eq!(removed["$type"], "chat.bsky.convo.defs#deletedMessageView");
    assert!(
        bob.chat(&history, None).await["messages"][0]["replyTo"]
            .get("text")
            .is_none()
    );
    assert_eq!(
        alice.chat(&history, None).await["messages"][1]["text"],
        "你好"
    );
}

#[tokio::test]
async fn followed_senders_go_straight_to_the_inbox_by_default() {
    let (alice, bob, _) = setup();
    bob.request(
        "/xrpc/com.atproto.repo.createRecord",
        Some(json!({
            "repo": bob.did,
            "collection": "app.bsky.graph.follow",
            "record": {"$type": "app.bsky.graph.follow", "subject": alice.did, "createdAt": "2026-01-01T00:00:00Z"}
        })),
        StatusCode::OK,
    )
    .await;
    let opened = alice
        .chat(&format!("getConvoForMembers?members={}", bob.did), None)
        .await;
    let id = &opened["convo"]["id"];
    alice
        .chat(
            "sendMessage",
            Some(json!({"convoId": id, "message": {"text": "Hello"}})),
        )
        .await;
    let inbox = bob.chat("listConvos?status=accepted", None).await;
    assert_eq!(&inbox["convos"][0]["id"], id);
    assert_eq!(
        bob.chat("listConvoRequests", None).await["requests"],
        json!([])
    );
}

#[tokio::test]
async fn default_dms_do_not_open_groups_or_override_saved_permissions() {
    let (alice, bob, _) = setup();
    let denied = alice
        .request(
            "/xrpc/chat.bsky.group.createGroup",
            Some(json!({"name": "Study group", "members": [bob.did]})),
            StatusCode::BAD_REQUEST,
        )
        .await;
    assert_eq!(denied["error"], "NotFollowedBySender");

    for (setting, error) in [
        ("following", "NotFollowedBySender"),
        ("none", "MessagesDisabled"),
    ] {
        bob.allow_incoming(setting).await;
        let denied = alice
            .request(
                &format!(
                    "/xrpc/chat.bsky.convo.getConvoForMembers?members={}",
                    bob.did
                ),
                None,
                StatusCode::BAD_REQUEST,
            )
            .await;
        assert_eq!(denied["error"], error);
    }
}

#[tokio::test]
async fn batch_send_is_atomic_and_blocks_apply_to_existing_conversations() {
    let (alice, bob, _) = setup();
    bob.allow_incoming("all").await;
    let opened = alice
        .chat(&format!("getConvoForMembers?members={}", bob.did), None)
        .await;
    let id = opened["convo"]["id"].as_str().unwrap();
    alice
        .request(
            "/xrpc/chat.bsky.convo.sendMessageBatch",
            Some(json!({
                "items": [
                    { "convoId": id, "message": { "text": "Must roll back" } },
                    { "convoId": "unavailable", "message": { "text": "Fails" } }
                ]
            })),
            StatusCode::BAD_REQUEST,
        )
        .await;
    assert_eq!(
        alice.chat(&format!("getMessages?convoId={id}"), None).await["messages"],
        json!([])
    );
    assert_eq!(bob.chat("listConvos", None).await["convos"], json!([]));
    bob.request("/xrpc/com.atproto.repo.createRecord", Some(json!({
        "repo": bob.did,
        "collection": "app.bsky.graph.block",
        "record": {"$type": "app.bsky.graph.block", "subject": alice.did, "createdAt": "2026-01-01T00:00:00Z"}
    })), StatusCode::OK).await;
    let blocked = alice
        .request(
            "/xrpc/chat.bsky.convo.sendMessage",
            Some(json!({
                "convoId": id, "message": {"text": "Should be blocked"}
            })),
            StatusCode::BAD_REQUEST,
        )
        .await;
    assert_eq!(blocked["error"], "BlockedActor");
}

#[tokio::test]
async fn groups_gate_history_and_join_requests_to_the_correct_members() {
    let (alice, bob, charlie) = setup();
    bob.allow_incoming("all").await;
    let created = alice
        .request(
            "/xrpc/chat.bsky.group.createGroup",
            Some(json!({
                "name": "Study group", "members": [bob.did]
            })),
            StatusCode::OK,
        )
        .await;
    let id = created["convo"]["id"].as_str().unwrap();
    assert_eq!(created["convo"]["kind"]["memberCount"], 2);
    assert_eq!(
        bob.chat("listConvoRequests", None).await["requests"][0]["id"],
        id
    );
    bob.chat("acceptConvo", Some(json!({ "convoId": id })))
        .await;
    let old = alice
        .chat(
            "sendMessage",
            Some(json!({
                "convoId": id, "message": {"text": "Before Charlie joined"}
            })),
        )
        .await;

    let link = alice
        .request(
            "/xrpc/chat.bsky.group.createJoinLink",
            Some(json!({
                "convoId": id, "joinRule": "anyone", "requireApproval": true
            })),
            StatusCode::OK,
        )
        .await;
    let code = link["joinLink"]["code"].as_str().unwrap();
    assert_eq!(code.len(), 10);
    let pending = charlie
        .request(
            "/xrpc/chat.bsky.group.requestJoin",
            Some(json!({ "code": code })),
            StatusCode::OK,
        )
        .await;
    assert_eq!(pending["status"], "pending");
    let pending = charlie.chat("listConvoRequests", None).await;
    assert_eq!(
        pending["requests"][0]["$type"],
        "chat.bsky.group.defs#joinRequestConvoView"
    );
    assert_eq!(pending["requests"][0]["convoId"], id);
    let path = format!("/xrpc/chat.bsky.convo.getMessages?convoId={id}");
    assert_eq!(
        charlie.request(&path, None, StatusCode::BAD_REQUEST).await["error"],
        "InvalidConvo"
    );
    let approve = json!({ "convoId": id, "member": charlie.did });
    assert_eq!(
        bob.request(
            "/xrpc/chat.bsky.group.approveJoinRequest",
            Some(approve.clone()),
            StatusCode::BAD_REQUEST
        )
        .await["error"],
        "InsufficientRole"
    );
    alice
        .request(
            "/xrpc/chat.bsky.group.approveJoinRequest",
            Some(approve),
            StatusCode::OK,
        )
        .await;
    assert_eq!(
        charlie.chat("listConvoRequests", None).await["requests"],
        json!([])
    );
    assert_eq!(
        charlie.request(&path, None, StatusCode::OK).await["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    alice
        .chat(
            "sendMessage",
            Some(json!({
                "convoId": id, "message": {"text": "A reply", "replyTo": {"messageId": old["id"]}}
            })),
        )
        .await;
    let joined = charlie.request(&path, None, StatusCode::OK).await;
    assert_eq!(
        joined["messages"][0]["replyTo"],
        json!({
            "$type": "chat.bsky.convo.defs#messageBeforeUserJoinedGroupView"
        })
    );
    assert!(!joined.to_string().contains("Before Charlie joined"));

    alice.chat("lockConvo", Some(json!({"convoId": id}))).await;
    let locked = bob
        .request(
            "/xrpc/chat.bsky.convo.sendMessage",
            Some(json!({
                "convoId": id, "message": {"text": "Blocked by lock"}
            })),
            StatusCode::BAD_REQUEST,
        )
        .await;
    assert_eq!(locked["error"], "ConvoLocked");
    alice
        .chat("unlockConvo", Some(json!({"convoId": id})))
        .await;
    alice
        .request(
            "/xrpc/chat.bsky.group.removeMembers",
            Some(json!({
                "convoId": id, "members": [charlie.did]
            })),
            StatusCode::OK,
        )
        .await;
    assert_eq!(
        charlie.request(&path, None, StatusCode::BAD_REQUEST).await["error"],
        "InvalidConvo"
    );
    let leave = "/xrpc/chat.bsky.convo.leaveConvo";
    let group = || Some(json!({ "convoId": id }));
    assert_eq!(
        alice.request(leave, group(), StatusCode::BAD_REQUEST).await["error"],
        "OwnerCannotLeave",
    );
    alice.chat("lockConvo", group()).await;
    alice.request(leave, group(), StatusCode::OK).await;
    assert_eq!(
        alice.request(leave, group(), StatusCode::BAD_REQUEST).await["error"],
        "AlreadyLeftConvo",
    );
    let ended = bob.chat(&format!("getConvo?convoId={id}"), None).await;
    assert_eq!(ended["convo"]["kind"]["lockStatus"], "locked-permanently");
    assert_eq!(
        ended["convo"]["kind"]["lockStatusModerationOverride"],
        false
    );
}

#[tokio::test]
async fn ordinary_app_passwords_cannot_access_chat() {
    let (alice, _, _) = setup();
    let cfg = Config::from_env();
    let (token, _) =
        open_campus_server::auth::issue_tokens_with_flags(&alice.did, &cfg.jwt_secret, true, false)
            .unwrap();
    let ordinary_app = Client { token, ..alice };
    ordinary_app
        .request(
            "/xrpc/chat.bsky.convo.listConvos",
            None,
            StatusCode::UNAUTHORIZED,
        )
        .await;
}
