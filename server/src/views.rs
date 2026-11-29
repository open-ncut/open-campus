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

pub fn get_user_by_actor(conn: &Connection, actor: &str) -> rusqlite::Result<Option<UserRow>> {
    // 1. Direct lookup on `users` by DID or handle.
    if let Some((user, merged_into)) = conn
        .query_row(
            "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at, merged_into_did
             FROM users WHERE did = ?1 OR lower(handle) = lower(?1)",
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
                     FROM users WHERE did = ?1",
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
             FROM users WHERE did = ?1",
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
                 FROM users WHERE did = ?1",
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

pub fn build_profile_basic(
    conn: &Connection,
    cfg: &Config,
    user: &UserRow,
    viewer_did: Option<&str>,
) -> Value {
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

    let mut viewer = json!({
        "muted": false,
        "blockedBy": false
    });
    if let Some(f) = following_uri {
        viewer["following"] = json!(f);
    }
    if let Some(fb) = followed_by_uri {
        viewer["followedBy"] = json!(fb);
    }

    let labels = crate::labels::get_active_labels(conn, &user.did);
    let mut obj = json!({
        "did": user.did,
        "handle": user.handle,
        "displayName": user.display_name.clone().unwrap_or_else(|| user.handle.clone()),
        "viewer": viewer,
        "labels": labels,
        "createdAt": user.created_at,
    });
    if let Some(avatar) = user
        .avatar_url
        .as_deref()
        .and_then(|raw| cfg.local_asset_url(raw))
    {
        obj["avatar"] = json!(avatar);
    }
    if let Some(verif) = build_verification_state(conn, &user.did) {
        obj["verification"] = verif;
    }
    obj
}

fn build_verification_state(conn: &Connection, did: &str) -> Option<Value> {
    let mut stmt = conn
        .prepare(
            "SELECT uri, issuer_did, created_at
             FROM verifications
             WHERE subject_did = ?1
             ORDER BY created_at ASC",
        )
        .ok()?;
    let rows: Vec<Value> = stmt
        .query_map(params![did], |r| {
            let uri: String = r.get(0)?;
            let issuer: String = r.get(1)?;
            let created_at: String = r.get(2)?;
            Ok(json!({
                "issuer": issuer,
                "uri": uri,
                "isValid": true,
                "createdAt": created_at,
            }))
        })
        .ok()?
        .filter_map(Result::ok)
        .collect();
    if rows.is_empty() {
        return None;
    }
    Some(json!({
        "verifications": rows,
        "verifiedStatus": "valid",
        "trustedVerifierStatus": "none"
    }))
}

pub fn build_profile_detailed(
    conn: &Connection,
    cfg: &Config,
    user: &UserRow,
    viewer_did: Option<&str>,
) -> Value {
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

    obj["followersCount"] = json!(followers_count);
    obj["followsCount"] = json!(follows_count);
    obj["postsCount"] = json!(posts_count);
    obj["indexedAt"] = json!(user.created_at);
    if let Some(desc) = &user.description {
        obj["description"] = json!(desc);
    }
    if let Some(banner) = user
        .banner_url
        .as_deref()
        .and_then(|raw| cfg.local_asset_url(raw))
    {
        obj["banner"] = json!(banner);
    }
    obj
}

pub fn build_post_view(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    viewer_did: Option<&str>,
) -> Option<Value> {
    let author = get_user_by_actor(conn, &post.author_did).ok()??;
    let author_view = build_profile_basic(conn, cfg, &author, viewer_did);

    let (local_likes, repost_count, reply_count, viewer_like, viewer_repost): (
        i64,
        i64,
        i64,
        Option<String>,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT
                (SELECT COUNT(*) FROM likes WHERE post_uri = ?1),
                (SELECT COUNT(*) FROM reposts WHERE post_uri = ?1),
                (SELECT COUNT(*) FROM posts WHERE reply_parent_uri = ?1),
                CASE WHEN ?2 IS NOT NULL THEN (SELECT uri FROM likes WHERE user_did = ?2 AND post_uri = ?1) END,
                CASE WHEN ?2 IS NOT NULL THEN (SELECT uri FROM reposts WHERE user_did = ?2 AND post_uri = ?1) END",
            params![post.uri, viewer_did],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap_or((0, 0, 0, None, None));
    let like_count = post.external_like_count + local_likes;

    let mut viewer = json!({
        "threadMuted": false,
        "embeddingDisabled": false
    });
    if let Some(l) = viewer_like {
        viewer["like"] = json!(l);
    }
    if let Some(r) = viewer_repost {
        viewer["repost"] = json!(r);
    }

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

    let post_labels = crate::labels::get_active_labels(conn, &post.uri);
    let mut post_view = json!({
        "uri": post.uri,
        "cid": post.cid,
        "author": author_view,
        "record": record,
        "replyCount": reply_count,
        "repostCount": repost_count,
        "likeCount": like_count,
        "quoteCount": 0,
        "indexedAt": post.created_at,
        "viewer": viewer,
        "labels": post_labels,
    });

    if !images.is_empty() {
        if is_gallery_embed(post.embed_json.as_deref()) {
            let items: Vec<Value> = images
                .iter()
                .take(MAX_GALLERY_IMAGES)
                .filter_map(|img| {
                    let resolved_url = img
                        .cid
                        .as_deref()
                        .and_then(|cid| cfg.local_asset_url(cid))?;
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
                        .and_then(|cid| cfg.local_asset_url(cid))?;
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
            post_view["embed"] = json!({
                "$type": "app.bsky.embed.images#view",
                "images": embed_images,
            });
        }
    }

    Some(post_view)
}

pub fn build_feed_view_post(
    conn: &Connection,
    cfg: &Config,
    post: &PostRow,
    viewer_did: Option<&str>,
) -> Option<Value> {
    let post_view = build_post_view(conn, cfg, post, viewer_did)?;
    let mut item = json!({ "post": post_view });

    if let (Some(root_uri), Some(parent_uri)) = (&post.reply_root_uri, &post.reply_parent_uri) {
        let root_post = get_post_by_uri(conn, root_uri)
            .ok()
            .flatten()
            .and_then(|p| build_post_view(conn, cfg, &p, viewer_did));
        let parent_post = get_post_by_uri(conn, parent_uri)
            .ok()
            .flatten()
            .and_then(|p| build_post_view(conn, cfg, &p, viewer_did));
        if let (Some(r), Some(p)) = (root_post, parent_post) {
            item["reply"] = json!({
                "root": r,
                "parent": p,
            });
        }
    }

    Some(item)
}

pub fn resolve_at_uri(conn: &Connection, uri: &str) -> String {
    if let Ok(Some(redirected)) = conn
        .query_row(
            "SELECT new_uri FROM uri_redirects WHERE old_uri = ?1",
            params![uri],
            |r| r.get::<_, String>(0),
        )
        .optional()
    {
        return redirected;
    }
    let Some(rest) = uri.strip_prefix("at://") else {
        return uri.to_string();
    };
    let Some((authority, tail)) = rest.split_once('/') else {
        return uri.to_string();
    };
    if let Ok(Some(user)) = get_user_by_actor(conn, authority) {
        let candidate = format!("at://{}/{}", user.did, tail);
        if let Ok(Some(redirected)) = conn
            .query_row(
                "SELECT new_uri FROM uri_redirects WHERE old_uri = ?1",
                params![candidate],
                |r| r.get::<_, String>(0),
            )
            .optional()
        {
            return redirected;
        }
        return candidate;
    }
    uri.to_string()
}

pub fn get_post_by_uri(conn: &Connection, uri: &str) -> rusqlite::Result<Option<PostRow>> {
    let sql = format!("SELECT {POST_SELECT_COLS} FROM posts p WHERE p.uri = ?1");
    if let Some(post) = conn.query_row(&sql, params![uri], row_to_post).optional()? {
        return Ok(Some(post));
    }
    let resolved = resolve_at_uri(conn, uri);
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
        rkey: "local",
        display_name: "站内原创",
        description: "Open Campus 本地注册用户的原创帖子",
    },
];

#[cfg(test)]
pub fn build_feed_generators(cfg: &Config) -> Vec<Value> {
    let now = "2026-01-01T00:00:00Z";
    let creator = json!({
        "did": cfg.service_did,
        "handle": format!("system.{}", cfg.domain),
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

pub fn build_feed_generators_for_db(conn: &Connection, cfg: &Config) -> Vec<Value> {
    let now = "2026-01-01T00:00:00Z";
    let creator = json!({
        "did": cfg.service_did,
        "handle": format!("system.{}", cfg.domain),
        "displayName": "Open Campus",
        "labels": []
    });

    type DynamicSourceRow = (String, String, String, Option<String>);
    let dynamic_rows: Vec<DynamicSourceRow> = conn
        .prepare(
            "SELECT feed_rkey, display_name, description, avatar_cid
             FROM sync_sources
             WHERE enabled = 1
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
) -> Value {
    let uri = cfg.feed_uri(rkey);
    let cid = crate::cid::cid_from_bytes(uri.as_bytes());
    let mut obj = json!({
        "uri": uri,
        "cid": cid,
        "did": cfg.service_did,
        "creator": creator,
        "displayName": display_name,
        "description": description,
        "likeCount": 0,
        "indexedAt": indexed_at,
        "labels": []
    });
    if let Some(avatar) = avatar_cid.and_then(|cid| cfg.local_asset_url(cid)) {
        obj["avatar"] = json!(avatar);
    }
    obj
}

pub fn default_preferences(cfg: &Config) -> Value {
    json!([
        {
            "$type": "app.bsky.actor.defs#savedFeedsPrefV2",
            "items": [
                {
                    "id": "feed-all",
                    "type": "feed",
                    "value": cfg.feed_uri("all"),
                    "pinned": true
                },
                {
                    "id": "feed-campus-wall",
                    "type": "feed",
                    "value": cfg.feed_uri("campus-wall"),
                    "pinned": true
                },
                {
                    "id": "feed-xym",
                    "type": "feed",
                    "value": cfg.feed_uri("xym"),
                    "pinned": true
                },
                {
                    "id": "feed-following",
                    "type": "timeline",
                    "value": "following",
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
            let cid = feed["cid"].as_str().unwrap();
            assert!(
                crate::cid::is_valid_cid_v1_raw(cid),
                "feed generator {} has invalid CID: {cid}",
                feed["uri"]
            );
            assert!(seen.insert(cid.to_string()), "duplicate feed CID: {cid}");
        }
    }
}
