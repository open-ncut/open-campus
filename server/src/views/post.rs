use super::{
    MAX_EMBED_IMAGES, MAX_GALLERY_IMAGES, PostRow, ProfileView, StoredImage, build_profile_basic,
    engagement, get_post_by_uri, get_user_by_actor, image_dimensions, is_gallery_embed, visibility,
};
use crate::config::Config;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostView {
    pub uri: String,
    pub cid: String,
    pub author: ProfileView,
    pub record: Value,
    pub reply_count: i64,
    pub repost_count: i64,
    pub like_count: i64,
    pub bookmark_count: i64,
    pub quote_count: i64,
    pub indexed_at: String,
    pub viewer: Value,
    pub labels: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embed: Option<Value>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

pub fn build_post_view(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    viewer_did: Option<&str>,
) -> Option<Value> {
    try_build_post_view(conn, cfg, post, viewer_did).ok()
}

pub(crate) fn try_build_post_view(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    viewer_did: Option<&str>,
) -> rusqlite::Result<Value> {
    let view = post_view(conn, cfg, post, viewer_did, true)?;
    Ok(serde_json::to_value(view).unwrap_or(Value::Null))
}

fn contains_han(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c,
            '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}'
        )
    })
}

/**
 * Synced rows do not carry the source record's optional `langs` field. Without
 * it, clients treat CJK text as space-delimited words, so muted words embedded
 * in Chinese sentences never match (Bluesky's mute-word matcher only falls
 * back to substring matching when the post declares a CJK language). Tag
 * Chinese synced posts as `zh` so client-side muting behaves consistently.
 */
fn inferred_synced_langs(post: &PostRow) -> Option<Vec<&'static str>> {
    if post.source == "local" || !contains_han(&post.text) {
        return None;
    }
    Some(vec!["zh"])
}

pub(crate) fn post_view(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    viewer_did: Option<&str>,
    include_quote: bool,
) -> rusqlite::Result<PostView> {
    use crate::xrpc::post_features;
    let author =
        get_user_by_actor(conn, &post.author_did)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let author_view = build_profile_basic(conn, cfg, &author, viewer_did);
    let counts = engagement::Engagement::load(conn, &post.uri, viewer_did)?;
    let images: Vec<StoredImage> = serde_json::from_str(&post.images_json).unwrap_or_default();
    let mut record = json!({
        "$type": "app.bsky.feed.post",
        "text": post.text,
        "createdAt": post.created_at,
    });
    if let Some(facets_str) = &post.facets_json
        && let Ok(facets_val) = serde_json::from_str::<Value>(facets_str)
    {
        record["facets"] = facets_val;
    }
    if let Some(langs) = inferred_synced_langs(post) {
        record["langs"] = json!(langs);
    }
    if let (Some(root_uri), Some(root_cid), Some(parent_uri), Some(parent_cid)) = (
        &post.reply_root_uri,
        &post.reply_root_cid,
        &post.reply_parent_uri,
        &post.reply_parent_cid,
    ) {
        record["reply"] = json!({
            "root": { "uri": root_uri, "cid": root_cid },
            "parent": { "uri": parent_uri, "cid": parent_cid }
        });
    }

    if let Some(stored) = post_features::stored_record(conn, &post.uri)? {
        record
            .as_object_mut()
            .expect("post record is an object")
            .extend(
                stored
                    .as_object()
                    .expect("stored post record is an object")
                    .clone(),
            );
    }
    let mut viewer = counts.viewer;
    viewer["replyDisabled"] = json!(post_features::reply_disabled(conn, post, viewer_did)?);
    viewer["embeddingDisabled"] = json!(post_features::embedding_disabled(conn, post)?);
    let mut post_labels = crate::labels::get_view_labels(conn, cfg, &post.uri);
    post_labels.extend(crate::labels::extract_self_labels(
        &record,
        &post.author_did,
        &post.uri,
        Some(&post.cid),
        &post.created_at,
    ));
    if post.source != "local"
        && !post_labels.iter().any(|label| {
            label.get("val").and_then(Value::as_str) == Some(crate::labels::LABEL_SYNCED)
        })
    {
        post_labels.push(json!({
            "ver": 1,
            "src": cfg.labeler_did(),
            "uri": post.uri,
            "val": crate::labels::LABEL_SYNCED,
            "cts": post.created_at,
        }));
    }
    let mut post_view = PostView {
        uri: post.uri.clone(),
        cid: post.cid.clone(),
        author: author_view,
        record,
        reply_count: counts.replies,
        repost_count: counts.reposts,
        like_count: post.external_like_count + counts.likes,
        bookmark_count: counts.bookmarks,
        quote_count: post_features::quote_count(conn, post)?,
        indexed_at: post.created_at.clone(),
        viewer,
        labels: post_labels,
        embed: None,
        extra: serde_json::Map::new(),
    };

    let mut media = json!({});
    add_image_embed(conn, cfg, post, &images, &mut media);
    if let Some(embed) = post_features::embed_view(
        conn,
        cfg,
        post,
        viewer_did,
        &post_view.record,
        media.get_mut("embed").map(Value::take),
        include_quote,
    )? {
        post_view.embed = Some(embed);
    }
    Ok(post_view)
}

fn add_image_embed(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    images: &[StoredImage],
    post_view: &mut Value,
) {
    if images.is_empty() {
        return;
    }
    let gallery = is_gallery_embed(post.embed_json.as_deref());
    let max = if gallery {
        MAX_GALLERY_IMAGES
    } else {
        MAX_EMBED_IMAGES
    };
    let items: Vec<Value> = images
        .iter()
        .take(max)
        .filter_map(|img| {
            let resolved_url = img
                .cid
                .as_deref()
                .and_then(|cid| cfg.local_asset_url(cid))?;
            let thumb_key = if gallery { "thumbnail" } else { "thumb" };
            let mut item = json!({
                (thumb_key): resolved_url,
                "fullsize": resolved_url,
                "alt": img.alt,
            });
            if gallery {
                item["$type"] = json!("app.bsky.embed.gallery#viewImage");
            }
            if let Some((w, h)) = image_dimensions(conn, img).or(gallery.then_some((1, 1))) {
                item["aspectRatio"] = json!({ "width": w, "height": h });
            }
            Some(item)
        })
        .collect();
    if !items.is_empty() {
        let (embed_type, key) = if gallery {
            ("app.bsky.embed.gallery#view", "items")
        } else {
            ("app.bsky.embed.images#view", "images")
        };
        post_view["embed"] = json!({ "$type": embed_type, (key): items });
    }
}

pub fn build_feed_view_post(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    viewer_did: Option<&str>,
) -> Option<Value> {
    try_build_feed_view_post(conn, cfg, post, viewer_did).ok()
}

pub(crate) fn try_build_feed_view_post(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    viewer: Option<&str>,
) -> rusqlite::Result<Value> {
    let post_view = try_build_post_view(conn, cfg, post, viewer)?;
    let mut item = json!({ "post": post_view });

    if let (Some(root_uri), Some(parent_uri)) = (&post.reply_root_uri, &post.reply_parent_uri) {
        let related = |uri: &str| -> rusqlite::Result<Value> {
            let Some(post) = get_post_by_uri(conn, uri)? else {
                return Ok(
                    json!({"$type": "app.bsky.feed.defs#notFoundPost", "uri": uri, "notFound": true}),
                );
            };
            if !visibility::visible_to_viewer(viewer, &post) {
                return Ok(
                    json!({"$type": "app.bsky.feed.defs#notFoundPost", "uri": uri, "notFound": true}),
                );
            }
            if let Some(blocked) = visibility::blocked_post(conn, cfg, viewer, &post)? {
                return Ok(json!(blocked));
            }
            let mut view = try_build_post_view(conn, cfg, &post, viewer)?;
            view["$type"] = json!("app.bsky.feed.defs#postView");
            Ok(view)
        };
        item["reply"] = json!({ "root": related(root_uri)?, "parent": related(parent_uri)? });
    }
    Ok(item)
}
