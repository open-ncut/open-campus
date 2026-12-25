use super::{ACTIONS, ALICE, BOB, Campus, SECRET};
use serde_json::{Value, json};
use urlencoding::encode;

#[tokio::test]
async fn bot_self_label_follows_profile_edits_on_profiles_and_existing_posts() {
    let c = Campus::new(Some(SECRET), 0);
    let post = c.post(BOB, "existing", None);
    let posts = format!("/xrpc/app.bsky.feed.getPosts?uris={}", encode(&post));
    let profile = format!("/xrpc/app.bsky.actor.getProfile?actor={BOB}");
    let put_profile = |record: Value| {
        c.write(
            "/xrpc/com.atproto.repo.putRecord",
            &c.bob,
            json!({
                "repo": BOB, "collection": "app.bsky.actor.profile",
                "rkey": "self", "record": record
            }),
        )
    };

    c.write(
        ACTIONS,
        SECRET,
        json!({"action": "emitLabel", "target": BOB, "label": "spam"}),
    )
    .await;
    let original = c.get(&profile, &c.bob).await["labels"].clone();
    assert_eq!(original[0]["val"], "spam");

    put_profile(json!({
        "displayName": "Campus updates",
        "pronouns": "they/them",
        "labels": {
            "$type": "com.atproto.label.defs#selfLabels",
            "values": [{"val": "mirror-xym"}, {"val": "bot", "src": ALICE}, {"val": "bot"}]
        }
    }))
    .await;
    let owner = c.get(&profile, &c.bob).await;
    assert_eq!(owner["pronouns"], "they/them");
    let labels = owner["labels"].as_array().unwrap();
    assert_eq!(labels.len(), 2);
    assert!(labels.contains(&original[0]));
    let bot = labels.iter().find(|l| l["val"] == "bot").unwrap();
    assert_eq!(bot["src"], BOB);
    assert_eq!(bot["uri"], BOB);
    assert!(chrono::DateTime::parse_from_rfc3339(bot["cts"].as_str().unwrap()).is_ok());

    let viewed = c.get(&posts, &c.alice).await;
    assert_eq!(viewed["posts"][0]["author"]["labels"], owner["labels"]);
    assert_eq!(viewed["posts"][0]["labels"], json!([]));

    put_profile(json!({
        "labels": {"$type": "com.atproto.label.defs#selfLabels", "values": [{"val": "mirror-xym"}]}
    }))
    .await;
    assert_eq!(c.get(&profile, &c.bob).await["labels"], original);

    put_profile(json!({"displayName": "Campus updates"})).await;
    assert_eq!(c.get(&profile, &c.bob).await["labels"], original);
    assert_eq!(
        c.get(&posts, &c.alice).await["posts"][0]["author"]["labels"],
        original
    );
}
