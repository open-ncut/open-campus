use crate::config::Config;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// ATProto lexicons (`app.bsky.embed.images` and its `#view`) allow at most 4 images.
/// Upstream sync sources can exceed this, so views and ingestion must clamp to it.
pub const MAX_EMBED_IMAGES: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredImage {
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
    pub reply_root_uri: Option<String>,
    pub reply_root_cid: Option<String>,
    pub reply_parent_uri: Option<String>,
    pub reply_parent_cid: Option<String>,
    pub source: String,
    pub external_like_count: i64,
    pub created_at: String,
}

pub fn get_user_by_actor(conn: &Connection, actor: &str) -> rusqlite::Result<Option<UserRow>> {
    conn.query_row(
        "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at
         FROM users WHERE did = ?1 OR lower(handle) = lower(?1)",
        params![actor],
        row_to_user,
    )
    .optional()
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
        reply_root_uri: row.get(7)?,
        reply_root_cid: row.get(8)?,
        reply_parent_uri: row.get(9)?,
        reply_parent_cid: row.get(10)?,
        source: row.get(11)?,
        external_like_count: row.get(12)?,
        created_at: row.get(13)?,
    })
}

pub const POST_SELECT_COLS: &str = "p.uri, p.rkey, p.cid, p.author_did, p.text, p.images_json, p.facets_json, p.reply_root_uri, p.reply_root_cid, p.reply_parent_uri, p.reply_parent_cid, p.source, p.external_like_count, p.created_at";

pub fn build_profile_basic(conn: &Connection, user: &UserRow, viewer_did: Option<&str>) -> Value {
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

    let mut obj = json!({
        "did": user.did,
        "handle": user.handle,
        "displayName": user.display_name.clone().unwrap_or_else(|| user.handle.clone()),
        "viewer": viewer,
        "labels": [],
        "createdAt": user.created_at,
    });
    if let Some(avatar) = &user.avatar_url {
        obj["avatar"] = json!(avatar);
    }
    obj
}

pub fn build_profile_detailed(
    conn: &Connection,
    user: &UserRow,
    viewer_did: Option<&str>,
) -> Value {
    let mut obj = build_profile_basic(conn, user, viewer_did);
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
    if let Some(banner) = &user.banner_url {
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
    let author_view = build_profile_basic(conn, &author, viewer_did);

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
        "labels": [],
    });

    if !images.is_empty() {
        let embed_images: Vec<Value> = images
            .iter()
            .take(MAX_EMBED_IMAGES)
            .map(|img| {
                let resolved_url = if let Some(cid) = &img.cid {
                    cfg.blob_url(cid)
                } else if img.url.starts_with("http://") || img.url.starts_with("https://") {
                    if img.url == cfg.public_url
                        || img.url.starts_with(&format!("{}/", cfg.public_url))
                    {
                        img.url.clone()
                    } else {
                        cfg.proxy_image_url(&img.url)
                    }
                } else {
                    img.url.clone()
                };
                let mut item = json!({
                    "thumb": resolved_url,
                    "fullsize": resolved_url,
                    "alt": img.alt,
                });
                if let (Some(w), Some(h)) = (img.width, img.height) {
                    item["aspectRatio"] = json!({ "width": w, "height": h });
                }
                item
            })
            .collect();
        post_view["embed"] = json!({
            "$type": "app.bsky.embed.images#view",
            "images": embed_images,
        });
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
    let Some(rest) = uri.strip_prefix("at://") else {
        return uri.to_string();
    };
    let Some((authority, tail)) = rest.split_once('/') else {
        return uri.to_string();
    };
    if authority.starts_with("did:") {
        return uri.to_string();
    }
    if let Ok(Some(user)) = get_user_by_actor(conn, authority) {
        return format!("at://{}/{}", user.did, tail);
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

pub fn build_feed_generators(cfg: &Config) -> Vec<Value> {
    let now = "2026-01-01T00:00:00Z";
    let creator = json!({
        "did": cfg.service_did,
        "handle": format!("system.{}", cfg.domain),
        "displayName": "Open Campus",
        "labels": []
    });
    vec![
        json!({
            "uri": cfg.feed_uri("all"),
            "cid": "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku",
            "did": cfg.service_did,
            "creator": creator,
            "displayName": "全部动态",
            "description": "站内原创、校圈墙与校园喵的全部最新动态",
            "likeCount": 0,
            "indexedAt": now,
            "labels": []
        }),
        json!({
            "uri": cfg.feed_uri("campus-wall"),
            "cid": "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvykv",
            "did": cfg.service_did,
            "creator": creator,
            "displayName": "校圈墙 (dlxy)",
            "description": "来自哆啦校园「校圈」的实时同步内容",
            "likeCount": 0,
            "indexedAt": now,
            "labels": []
        }),
        json!({
            "uri": cfg.feed_uri("xym"),
            "cid": "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvykx",
            "did": cfg.service_did,
            "creator": creator,
            "displayName": "校园喵 (xym)",
            "description": "来自校园喵「校园社区」的实时同步内容",
            "likeCount": 0,
            "indexedAt": now,
            "labels": []
        }),
        json!({
            "uri": cfg.feed_uri("local"),
            "cid": "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvykw",
            "did": cfg.service_did,
            "creator": creator,
            "displayName": "站内原创",
            "description": "Open Campus 本地注册用户的原创帖子",
            "likeCount": 0,
            "indexedAt": now,
            "labels": []
        }),
    ]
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
        let db = Db::open_in_memory().unwrap();
        let cfg = Config::from_env();
        let uri = "at://did:web:campus.local/app.bsky.feed.post/test6".to_string();
        let images: Vec<StoredImage> = (0..count)
            .map(|i| StoredImage {
                url: format!("https://example.com/{i}.jpg"),
                alt: format!("图 {i}"),
                cid: None,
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
                "INSERT INTO posts (uri, rkey, cid, author_did, text, images_json, source, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'dlxy', ?7)",
                params![
                    uri,
                    "test6",
                    "bafkreitest",
                    "did:web:campus.local",
                    "六张图",
                    serde_json::to_string(&images).unwrap(),
                    "2026-01-01T00:00:00Z"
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
}
