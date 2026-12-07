pub(crate) mod engagement;
pub(crate) mod visibility;

use crate::config::Config;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// ATProto lexicons (`app.bsky.embed.images` and its `#view`) allow at most 4 images.
/// Upstream sync sources can exceed this, so views and ingestion must clamp to it.
pub const MAX_EMBED_IMAGES: usize = 4;

/// `app.bsky.embed.gallery` is the >4-image embed used by the composer. The
/// lexicon allows up to 20 items even though authoring UIs currently cap at 10.
pub const MAX_GALLERY_IMAGES: usize = 20;
pub const EMBED_TYPE_IMAGES: &str = "app.bsky.embed.images";
pub const EMBED_TYPE_GALLERY: &str = "app.bsky.embed.gallery";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredImage {
    /// Legacy source URL. Ignored at render time; only `cid` is trusted.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default)]
    pub alt: String,
    #[serde(default)]
    pub cid: Option<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct UserRow {
    pub did: String,
    pub handle: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub avatar_url: Option<String>,
    pub banner_url: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PostRow {
    pub uri: String,
    pub rkey: String,
    pub cid: String,
    pub author_did: String,
    pub text: String,
    pub images_json: String,
    pub facets_json: Option<String>,
    /// Stored media embed discriminator. `app.bsky.embed.gallery` marks posts
    /// authored with the >4-image gallery embed; synced rows use the legacy
    /// `app.bsky.embed.images` shape and leave this `NULL`.
    pub embed_json: Option<String>,
    pub reply_root_uri: Option<String>,
    pub reply_root_cid: Option<String>,
    pub reply_parent_uri: Option<String>,
    pub reply_parent_cid: Option<String>,
    pub source: String,
    pub external_like_count: i64,
    pub created_at: String,
}

pub fn actor_is_external(conn: &Connection, did: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT is_external FROM users WHERE did = ?1",
        [did],
        |row| row.get(0),
    )
    .optional()
    .map(|value: Option<bool>| value.unwrap_or(false))
}

pub fn get_user_by_actor(conn: &Connection, actor: &str) -> rusqlite::Result<Option<UserRow>> {
    // 1. Direct lookup on `users` by DID or handle.
    if let Some((user, merged_into)) = conn
        .query_row(
            "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at, merged_into_did
             FROM users WHERE (did = ?1 OR lower(handle) = lower(?1)) AND lifecycle_state <> 'deactivated' ",
            params![actor],
            |row| Ok((row_to_user(row)?, row.get::<_, Option<String>>(8)?)),
        )
        .optional()?
    {
        if let Some(target_did) = merged_into
            && target_did != user.did
            && let Some(canonical) = conn
                .query_row(
                    "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at
                     FROM users WHERE did = ?1 AND lifecycle_state <> 'deactivated'",
                    params![target_did],
                    row_to_user,
                )
                .optional()?
        {
            return Ok(Some(canonical));
        }
        return Ok(Some(user));
    }

    // 2. Fallback: historical handle alias.
    if let Some(did) = conn
        .query_row(
            "SELECT did FROM handle_aliases WHERE lower(old_handle) = lower(?1)",
            params![actor],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return get_user_by_actor_direct(conn, &did);
    }

    // 3. Fallback: merged / migrated DID alias.
    if let Some(canonical_did) = conn
        .query_row(
            "SELECT canonical_did FROM did_aliases WHERE old_did = ?1",
            params![actor],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        return get_user_by_actor_direct(conn, &canonical_did);
    }

    Ok(None)
}

fn get_user_by_actor_direct(conn: &Connection, did: &str) -> rusqlite::Result<Option<UserRow>> {
    let Some((user, merged_into)) = conn
        .query_row(
            "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at, merged_into_did
             FROM users WHERE did = ?1 AND lifecycle_state <> 'deactivated'",
            params![did],
            |row| Ok((row_to_user(row)?, row.get::<_, Option<String>>(8)?)),
        )
        .optional()?
    else {
        return Ok(None);
    };
    if let Some(target_did) = merged_into
        && target_did != user.did
        && let Some(canonical) = conn
            .query_row(
                "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at
                 FROM users WHERE did = ?1 AND lifecycle_state <> 'deactivated'",
                params![target_did],
                row_to_user,
            )
            .optional()?
    {
        return Ok(Some(canonical));
    }
    Ok(Some(user))
}

pub fn row_to_user(row: &rusqlite::Row<'_>) -> rusqlite::Result<UserRow> {
    Ok(UserRow {
        did: row.get(0)?,
        handle: row.get(1)?,
        email: row.get(2)?,
        display_name: row.get(3)?,
        description: row.get(4)?,
        avatar_url: row.get(5)?,
        banner_url: row.get(6)?,
        created_at: row.get(7)?,
    })
}

pub fn row_to_post(row: &rusqlite::Row<'_>) -> rusqlite::Result<PostRow> {
    Ok(PostRow {
        uri: row.get(0)?,
        rkey: row.get(1)?,
        cid: row.get(2)?,
        author_did: row.get(3)?,
        text: row.get(4)?,
        images_json: row.get(5)?,
        facets_json: row.get(6)?,
        embed_json: row.get(14)?,
        reply_root_uri: row.get(7)?,
        reply_root_cid: row.get(8)?,
        reply_parent_uri: row.get(9)?,
        reply_parent_cid: row.get(10)?,
        source: row.get(11)?,
        external_like_count: row.get(12)?,
        created_at: row.get(13)?,
    })
}

pub const POST_SELECT_COLS: &str = "p.uri, p.rkey, p.cid, p.author_did, p.text, p.images_json, p.facets_json, p.reply_root_uri, p.reply_root_cid, p.reply_parent_uri, p.reply_parent_cid, p.source, p.external_like_count, p.created_at, p.embed_json";

/// Whether a stored media embed should be rendered with the gallery shape.
/// Rows without metadata (all campus-sync rows and pre-gallery local posts)
/// keep the legacy `app.bsky.embed.images` view capped at four images.
pub fn is_gallery_embed(embed_json: Option<&str>) -> bool {
    embed_json
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|v| v.get("$type").and_then(Value::as_str).map(str::to_owned))
        .is_some_and(|t| t == EMBED_TYPE_GALLERY)
}

pub fn gallery_embed_metadata() -> String {
    json!({ "$type": EMBED_TYPE_GALLERY }).to_string()
}

/**
 * Returns the dimensions stored with an image embed, falling back to the
 * media cache for older synced rows that were ingested before dimensions were
 * persisted. The client uses these to size the image frame and its border; if
 * they are missing it has to assume a square frame, which visibly letterboxes
 * non-square images.
 */
pub fn image_dimensions(conn: &Connection, img: &StoredImage) -> Option<(u32, u32)> {
    if let (Some(w), Some(h)) = (img.width, img.height)
        && w > 0
        && h > 0
    {
        return Some((w, h));
    }

    conn.query_row(
        "SELECT width, height FROM media_cache WHERE url = ?1",
        params![img.url.trim()],
        |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?)),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|(w, h)| match (w, h) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some((w as u32, h as u32)),
        _ => None,
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    pub did: String,
    pub handle: String,
    pub display_name: String,
    pub viewer: Value,
    pub labels: Vec<Value>,
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub associated: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verification: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub followers_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub posts_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indexed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub banner: Option<String>,
    /// Profile-record extras such as website, pronouns, pinnedPost, links, and
    /// status. Keeping them flattened avoids reopening the typed struct for
    /// every new optional profile field.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

pub fn build_profile_basic(
    conn: &Connection,
    cfg: &Config,
    user: &UserRow,
    viewer_did: Option<&str>,
) -> ProfileView {
    let following_uri: Option<String> = viewer_did.and_then(|v| {
        conn.query_row(
            "SELECT uri FROM follows WHERE follower_did = ?1 AND followee_did = ?2",
            params![v, user.did],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    });
    let followed_by_uri: Option<String> = viewer_did.and_then(|v| {
        conn.query_row(
            "SELECT uri FROM follows WHERE follower_did = ?1 AND followee_did = ?2",
            params![user.did, v],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    });

    let mut viewer = match visibility::Relationship::load(conn, viewer_did, &user.did)
        .and_then(|relationship| relationship.view(conn, cfg))
    {
        Ok(relationship) => relationship,
        Err(error) => {
            tracing::error!(%error, "failed to load viewer relationship");
            json!({})
        }
    };
    if let Some(f) = following_uri {
        viewer["following"] = json!(f);
    }
    if let Some(fb) = followed_by_uri {
        viewer["followedBy"] = json!(fb);
    }

    let labels = crate::labels::get_active_labels(conn, &user.did);
    let associated = match crate::xrpc::chat::profile_declaration(conn, &user.did) {
        Ok(declaration) => Some(json!({ "chat": declaration })),
        Err(error) => {
            tracing::error!(%error, did = user.did, "failed to load chat declaration");
            None
        }
    };
    let mut obj = ProfileView {
        did: user.did.clone(),
        handle: user.handle.clone(),
        display_name: user
            .display_name
            .clone()
            .unwrap_or_else(|| user.handle.clone()),
        viewer,
        labels,
        created_at: user.created_at.clone(),
        associated,
        avatar: user
            .avatar_url
            .as_deref()
            .and_then(|raw| cfg.local_asset_url(raw)),
        verification: build_verification_state(conn, &user.did),
        followers_count: None,
        follows_count: None,
        posts_count: None,
        indexed_at: None,
        description: None,
        banner: None,
        extra: serde_json::Map::new(),
    };
    if let Err(error) =
        crate::xrpc::notification::add_subscription_state(conn, &user.did, viewer_did, &mut obj)
    {
        tracing::error!(%error, "failed to load activity subscription");
    }
    obj
}

fn build_verification_state(conn: &Connection, did: &str) -> Option<Value> {
    let mut stmt = conn
        .prepare(
            "SELECT
                EXISTS(SELECT 1 FROM trusted_verifiers WHERE did = ?1),
                v.uri,
                v.issuer_did,
                v.created_at
             FROM (SELECT 1)
             LEFT JOIN verifications v ON v.subject_did = ?1
             ORDER BY v.created_at ASC",
        )
        .ok()?;
    let mut is_trusted = false;
    let mut rows = Vec::new();
    let mapped = stmt
        .query_map(params![did], |r| {
            Ok((
                r.get::<_, bool>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })
        .ok()?;
    for item in mapped.flatten() {
        let (trusted, uri, issuer, created_at) = item;
        is_trusted = trusted;
        if let (Some(uri), Some(issuer), Some(created_at)) = (uri, issuer, created_at) {
            rows.push(json!({
                "issuer": issuer,
                "uri": uri,
                "isValid": true,
                "createdAt": created_at,
            }));
        }
    }
    if rows.is_empty() && !is_trusted {
        return None;
    }
    Some(json!({
        "verifications": rows,
        "verifiedStatus": if rows.is_empty() { "none" } else { "valid" },
        "trustedVerifierStatus": if is_trusted { "valid" } else { "none" },
    }))
}

/// Suppress auto-generated mirror/claim boilerplate bios on synced shadow profiles
/// so normal browsing stays visually clean without mutating stored user data.
pub fn sanitize_profile_description(desc: Option<&str>) -> Option<String> {
    let raw = desc?;
    let trimmed = raw.trim();
    if trimmed.starts_with("来自")
        && (trimmed.contains("自动同步镜像账号") || trimmed.contains("原账号本人可认领迁移"))
    {
        return None;
    }
    Some(raw.to_owned())
}

pub fn build_profile_detailed(
    conn: &Connection,
    cfg: &Config,
    user: &UserRow,
    viewer_did: Option<&str>,
) -> ProfileView {
    let mut obj = build_profile_basic(conn, cfg, user, viewer_did);
    let followers_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM follows WHERE followee_did = ?1",
            params![user.did],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let follows_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM follows WHERE follower_did = ?1",
            params![user.did],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let posts_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM posts WHERE author_did = ?1",
            params![user.did],
            |r| r.get(0),
        )
        .unwrap_or(0);

    obj.followers_count = Some(followers_count);
    obj.follows_count = Some(follows_count);
    obj.posts_count = Some(posts_count);
    obj.indexed_at = Some(user.created_at.clone());
    obj.description = sanitize_profile_description(user.description.as_deref());
    obj.banner = user
        .banner_url
        .as_deref()
        .and_then(|raw| cfg.local_asset_url(raw));
    if let Err(error) = crate::xrpc::actor::add_profile_details(conn, cfg, &user.did, &mut obj) {
        tracing::error!(%error, "failed to load profile record details");
    }
    obj
}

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
    let mut post_labels = crate::labels::get_active_labels(conn, &post.uri);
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
    if is_gallery_embed(post.embed_json.as_deref()) {
        let items: Vec<Value> = images
            .iter()
            .take(MAX_GALLERY_IMAGES)
            .filter_map(|img| {
                let resolved_url = img
                    .cid
                    .as_deref()
                    .and_then(|cid| cfg.local_asset_url(cid))
                    .or_else(|| cfg.local_asset_url(&img.url))?;
                let (w, h) = image_dimensions(conn, img).unwrap_or((1, 1));
                Some(json!({
                    "$type": "app.bsky.embed.gallery#viewImage",
                    "alt": img.alt,
                    "thumbnail": resolved_url,
                    "fullsize": resolved_url,
                    "aspectRatio": { "width": w, "height": h },
                }))
            })
            .collect();
        if !items.is_empty() {
            post_view["embed"] = json!({
                "$type": "app.bsky.embed.gallery#view",
                "items": items,
            });
        }
    } else {
        let embed_images: Vec<Value> = images
            .iter()
            .take(MAX_EMBED_IMAGES)
            .filter_map(|img| {
                let resolved_url = img
                    .cid
                    .as_deref()
                    .and_then(|cid| cfg.local_asset_url(cid))
                    .or_else(|| cfg.local_asset_url(&img.url))?;
                let mut item = json!({
                    "thumb": resolved_url,
                    "fullsize": resolved_url,
                    "alt": img.alt,
                });
                if let Some((w, h)) = image_dimensions(conn, img) {
                    item["aspectRatio"] = json!({ "width": w, "height": h });
                }
                Some(item)
            })
            .collect();
        if !embed_images.is_empty() {
            post_view["embed"] = json!({
                "$type": "app.bsky.embed.images#view",
                "images": embed_images,
            });
        }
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

pub fn resolve_at_uri(conn: &Connection, uri: &str) -> String {
    try_resolve_at_uri(conn, uri).unwrap_or_else(|_| uri.to_owned())
}

pub(crate) fn try_resolve_at_uri(conn: &Connection, uri: &str) -> rusqlite::Result<String> {
    let redirect = |candidate: &str| {
        conn.query_row(
            "SELECT new_uri FROM uri_redirects WHERE old_uri = ?1",
            [candidate],
            |row| row.get::<_, String>(0),
        )
        .optional()
    };
    if let Some(target) = redirect(uri)? {
        return Ok(target);
    }
    if let Some((actor, tail)) = uri.strip_prefix("at://").and_then(|s| s.split_once('/'))
        && let Some(user) = get_user_by_actor(conn, actor)?
        && user.did != actor
    {
        let candidate = format!("at://{}/{tail}", user.did);
        return Ok(redirect(&candidate)?.unwrap_or(candidate));
    }
    Ok(uri.to_owned())
}

pub fn get_post_by_uri(conn: &Connection, uri: &str) -> rusqlite::Result<Option<PostRow>> {
    let sql = format!("SELECT {POST_SELECT_COLS} FROM posts p WHERE p.uri = ?1
          AND NOT EXISTS (SELECT 1 FROM users u WHERE u.did = p.author_did AND u.lifecycle_state = 'deactivated')");
    if let Some(post) = conn.query_row(&sql, params![uri], row_to_post).optional()? {
        return Ok(Some(post));
    }
    let resolved = try_resolve_at_uri(conn, uri)?;
    if resolved != uri {
        return conn
            .query_row(&sql, params![resolved], row_to_post)
            .optional();
    }
    Ok(None)
}

struct FeedGeneratorSpec {
    rkey: &'static str,
    display_name: &'static str,
    description: &'static str,
}

const FEED_GENERATOR_SPECS: &[FeedGeneratorSpec] = &[
    FeedGeneratorSpec {
        rkey: "discover",
        display_name: "发现",
        description: "发现本校的新鲜动态和站内原创",
    },
    FeedGeneratorSpec {
        rkey: "all",
        display_name: "全部动态",
        description: "站内原创、哆啦校圈与校园喵的全部最新动态",
    },
    FeedGeneratorSpec {
        rkey: "campus-wall",
        display_name: "哆啦校圈 (dlxy)",
        description: "来自哆啦校圈的实时同步内容",
    },
    FeedGeneratorSpec {
        rkey: "xym",
        display_name: "校园喵 (xym)",
        description: "来自校园喵「校园社区」的实时同步内容",
    },
    FeedGeneratorSpec {
        rkey: "hot-24h",
        display_name: "今日校园热门",
        description: "近 24 小时校园高互动动态",
    },
    FeedGeneratorSpec {
        rkey: "local",
        display_name: "站内原创",
        description: "Open Campus 本地注册用户的原创帖子",
    },
];

pub(crate) fn is_builtin_feed(key: &str) -> bool {
    FEED_GENERATOR_SPECS.iter().any(|spec| spec.rkey == key)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedGeneratorView {
    pub uri: String,
    pub cid: String,
    pub did: String,
    pub creator: Value,
    pub display_name: String,
    pub description: String,
    pub like_count: i64,
    pub indexed_at: String,
    pub labels: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(rename = "$type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub viewer: Option<Value>,
}

#[cfg(test)]
pub fn build_feed_generators(cfg: &Config) -> Vec<FeedGeneratorView> {
    let now = "2026-01-01T00:00:00Z";
    let creator = json!({
        "did": cfg.service_did,
        "handle": cfg.service_handle(),
        "displayName": "Open Campus",
        "labels": []
    });
    FEED_GENERATOR_SPECS
        .iter()
        .map(|spec| {
            build_generator_view(
                cfg,
                &creator,
                now,
                spec.rkey,
                spec.display_name,
                spec.description,
                None,
            )
        })
        .collect()
}

pub fn build_feed_generators_for_db(conn: &Connection, cfg: &Config) -> Vec<FeedGeneratorView> {
    let now = "2026-01-01T00:00:00Z";
    let creator = json!({
        "did": cfg.service_did,
        "handle": cfg.service_handle(),
        "displayName": "Open Campus",
        "labels": []
    });

    type DynamicSourceRow = (String, String, String, Option<String>);
    let dynamic_rows: Vec<DynamicSourceRow> = conn
        .prepare(
            "SELECT feed_rkey, display_name, description, avatar_cid
             FROM sync_sources
             WHERE enabled = 1 AND feed_rkey NOT IN ('discover', 'hot-24h')
             ORDER BY pinned DESC, driver ASC, school_id ASC",
        )
        .ok()
        .and_then(|mut stmt| {
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .ok()
                .map(|it| it.filter_map(Result::ok).collect())
        })
        .unwrap_or_default();

    let mut out = Vec::new();
    let mut emitted_rkeys = std::collections::HashSet::new();

    for spec in FEED_GENERATOR_SPECS {
        emitted_rkeys.insert(spec.rkey.to_string());
        if let Some((_, display_name, description, avatar_cid)) = dynamic_rows
            .iter()
            .find(|(rkey, _, _, _)| rkey == spec.rkey)
        {
            out.push(build_generator_view(
                cfg,
                &creator,
                now,
                spec.rkey,
                display_name,
                description,
                avatar_cid.as_deref(),
            ));
        } else {
            out.push(build_generator_view(
                cfg,
                &creator,
                now,
                spec.rkey,
                spec.display_name,
                spec.description,
                None,
            ));
        }
    }

    for rule in cfg.feed_rules.values() {
        emitted_rkeys.insert(rule.key.clone());
        out.push(build_generator_view(
            cfg,
            &creator,
            now,
            &rule.key,
            &rule.display_name,
            &rule.description,
            None,
        ));
    }

    for (rkey, display_name, description, avatar_cid) in dynamic_rows {
        if emitted_rkeys.insert(rkey.clone()) {
            out.push(build_generator_view(
                cfg,
                &creator,
                now,
                &rkey,
                &display_name,
                &description,
                avatar_cid.as_deref(),
            ));
        }
    }

    out
}

fn build_generator_view(
    cfg: &Config,
    creator: &Value,
    indexed_at: &str,
    rkey: &str,
    display_name: &str,
    description: &str,
    avatar_cid: Option<&str>,
) -> FeedGeneratorView {
    let uri = cfg.feed_uri(rkey);
    let cid = crate::cid::cid_from_bytes(uri.as_bytes());
    FeedGeneratorView {
        uri,
        cid,
        did: cfg.service_did.clone(),
        creator: creator.clone(),
        display_name: display_name.to_owned(),
        description: description.to_owned(),
        like_count: 0,
        indexed_at: indexed_at.to_owned(),
        labels: Vec::new(),
        avatar: avatar_cid.and_then(|cid| cfg.local_asset_url(cid)),
        kind: None,
        viewer: None,
    }
}

pub fn default_preferences(cfg: &Config) -> Value {
    json!([
        {
            "$type": "app.bsky.actor.defs#savedFeedsPrefV2",
            "items": [
                {
                    "id": "feed-following",
                    "type": "timeline",
                    "value": "following",
                    "pinned": true
                },
                {
                    "id": "feed-discover",
                    "type": "feed",
                    "value": cfg.feed_uri("discover"),
                    "pinned": true
                }
            ]
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    fn post_with_images(count: usize) -> (Db, Config, PostRow) {
        post_with_images_and_embed(count, None)
    }

    fn post_with_images_and_embed(
        count: usize,
        embed_json: Option<String>,
    ) -> (Db, Config, PostRow) {
        let db = Db::open_in_memory().unwrap();
        let cfg = Config::from_env();
        let uri = "at://did:web:campus.local/app.bsky.feed.post/test6".to_string();
        let images: Vec<StoredImage> = (0..count)
            .map(|i| StoredImage {
                url: String::new(),
                alt: format!("图 {i}"),
                cid: Some(crate::cid::cid_from_bytes(
                    format!("example-image-{i}").as_bytes(),
                )),
                width: Some(10),
                height: Some(10),
            })
            .collect();
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO users (did, handle, created_at) VALUES (?1, ?2, ?3)",
                params!["did:web:campus.local", "system.campus.local", "2026-01-01T00:00:00Z"],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO posts (uri, rkey, cid, author_did, text, images_json, source, created_at, embed_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'dlxy', ?7, ?8)",
                params![
                    uri,
                    "test6",
                    "bafkreitest",
                    "did:web:campus.local",
                    "六张图",
                    serde_json::to_string(&images).unwrap(),
                    "2026-01-01T00:00:00Z",
                    embed_json,
                ],
            )
            .unwrap();
        });
        let post = db.with_conn(|conn| get_post_by_uri(conn, &uri).unwrap().unwrap());
        (db, cfg, post)
    }

    fn embed_images(view: &Value) -> &Vec<Value> {
        assert_eq!(view["embed"]["$type"], "app.bsky.embed.images#view");
        view["embed"]["images"].as_array().unwrap()
    }

    #[test]
    fn post_view_truncates_more_than_four_images() {
        let (db, cfg, post) = post_with_images(6);
        let view = db
            .with_conn(|conn| build_post_view(conn, &cfg, &post, None))
            .unwrap();
        let images = embed_images(&view);
        assert_eq!(images.len(), MAX_EMBED_IMAGES);
        assert_eq!(images[3]["alt"], "图 3");
    }

    #[test]
    fn post_view_keeps_four_or_fewer_images() {
        let (db, cfg, post) = post_with_images(3);
        let view = db
            .with_conn(|conn| build_post_view(conn, &cfg, &post, None))
            .unwrap();
        let images = embed_images(&view);
        assert_eq!(images.len(), 3);
        assert_eq!(images[2]["alt"], "图 2");
    }

    #[test]
    fn synced_post_view_infers_chinese_language() {
        let (db, cfg, post) = post_with_images(0);
        assert_eq!(post.source, "dlxy");
        let view = db
            .with_conn(|conn| build_post_view(conn, &cfg, &post, None))
            .unwrap();
        assert_eq!(view["record"]["langs"], json!(["zh"]));
    }

    #[test]
    fn post_view_uses_gallery_shape_for_gallery_posts() {
        let (db, cfg, post) = post_with_images_and_embed(6, Some(gallery_embed_metadata()));
        let view = db
            .with_conn(|conn| build_post_view(conn, &cfg, &post, None))
            .unwrap();
        assert_eq!(view["embed"]["$type"], "app.bsky.embed.gallery#view");
        let items = view["embed"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 6);
        assert_eq!(items[0]["$type"], "app.bsky.embed.gallery#viewImage");
        assert_eq!(items[5]["alt"], "图 5");
        assert_eq!(
            items[0]["thumbnail"],
            cfg.blob_url(post_image_cid(0).as_str())
        );
        assert_eq!(items[0]["aspectRatio"]["width"], 10);
        assert_eq!(items[0]["aspectRatio"]["height"], 10);
    }

    fn post_image_cid(index: usize) -> String {
        crate::cid::cid_from_bytes(format!("example-image-{index}").as_bytes())
    }

    #[test]
    fn legacy_post_view_still_caps_images_embed_at_four() {
        let (db, cfg, post) = post_with_images(6);
        let view = db
            .with_conn(|conn| build_post_view(conn, &cfg, &post, None))
            .unwrap();
        assert_eq!(view["embed"]["$type"], "app.bsky.embed.images#view");
        assert_eq!(view["embed"]["images"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn image_dimensions_fall_back_to_media_cache() {
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO blobs (cid, mime_type, size, file_path, uploader_did, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    "bafkreitest",
                    "image/jpeg",
                    1234,
                    "/tmp/bafkreitest",
                    "did:web:campus.local",
                    "2026-01-01T00:00:00Z"
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO media_cache (url, cid, mime_type, size, width, height, downloaded_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    "https://example.com/photo.jpg",
                    "bafkreitest",
                    "image/jpeg",
                    1234,
                    640,
                    480,
                    "2026-01-01T00:00:00Z"
                ],
            )
            .unwrap();

            let cached = StoredImage {
                url: "https://example.com/photo.jpg".to_string(),
                alt: String::new(),
                cid: None,
                width: None,
                height: None,
            };
            assert_eq!(image_dimensions(conn, &cached), Some((640, 480)));

            let recorded = StoredImage {
                width: Some(10),
                height: Some(20),
                ..cached
            };
            assert_eq!(image_dimensions(conn, &recorded), Some((10, 20)));
        });
    }

    #[test]
    fn feed_generators_have_unique_canonical_cids() {
        let cfg = Config::from_env();
        let gens = build_feed_generators(&cfg);
        assert!(gens.len() >= 4);
        let mut seen = std::collections::HashSet::new();
        for feed in &gens {
            let cid = feed.cid.as_str();
            assert!(
                crate::cid::is_valid_cid_v1_raw(cid),
                "feed generator {} has invalid CID: {cid}",
                feed.uri
            );
            assert!(seen.insert(cid.to_string()), "duplicate feed CID: {cid}");
        }
    }

    #[test]
    fn sanitize_profile_description_strips_mirror_claim_boilerplate() {
        assert_eq!(
            sanitize_profile_description(Some(
                "来自哆啦校圈的自动同步镜像账号 · 原账号本人可认领迁移或一键下架"
            )),
            None
        );
        assert_eq!(
            sanitize_profile_description(Some(
                "来自校园喵「校园社区」的自动同步镜像账号 · 原账号本人可认领迁移或一键下架"
            )),
            None
        );
        assert_eq!(
            sanitize_profile_description(Some("来自旧平台的自动同步镜像账号")),
            None
        );
        assert_eq!(
            sanitize_profile_description(Some("北方工业大学大三学生")),
            Some("北方工业大学大三学生".to_string())
        );
        assert_eq!(sanitize_profile_description(None), None);
    }
}
