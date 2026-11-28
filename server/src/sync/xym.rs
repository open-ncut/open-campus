use crate::cid::cid_from_bytes;
use crate::config::Config;
use crate::db::Db;
use crate::views::{MAX_EMBED_IMAGES, StoredImage};
use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::Duration;
use xym_reader::{Post as XymPost, SyncConfig as XymSyncConfig, XymClient};

#[derive(Debug, Clone, Serialize)]
pub struct SyncReport {
    pub posts_fetched: usize,
    pub posts_upserted: usize,
    pub comments_upserted: usize,
    pub warnings: Vec<String>,
}

pub async fn run_xym_sync_once(db: Db, cfg: Config, pages: usize) -> Result<SyncReport, String> {
    let last_post_id: Option<String> = db.with_conn(|conn| {
        match conn
            .query_row(
                "SELECT last_post_id FROM sync_state WHERE source = 'xym'",
                [],
                |r| r.get(0),
            )
            .optional()
        {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("Failed to read xym sync_state.last_post_id: {e}");
                None
            }
        }
    });

    let school_id = cfg.xym_school_id;

    let fetch_res = tokio::task::spawn_blocking(move || {
        let sync_cfg = XymSyncConfig {
            school_id,
            pages: std::num::NonZeroUsize::new(pages.max(1)).expect("non-zero"),
            with_comments: true,
            all_comment_pages: true,
            skip_invalid: true,
            delay: Duration::from_millis(400),
            ..XymSyncConfig::default()
        };

        let client = XymClient::new(sync_cfg)?;
        // `since_id` is intentionally `None` so edits and new comments on recent posts are
        // refreshed; `last_post_id` is still tracked in `sync_state` for monitoring.
        client.fetch_timeline(None, None)
    })
    .await
    .map_err(|e| format!("xym sync task panicked: {e}"))?;

    match fetch_res {
        Ok(page) => {
            let report = ingest_xym_posts(&db, &cfg, &page.posts, page.warnings);
            let newest_id = compute_next_last_post_id(&page.posts, last_post_id.as_deref());
            let now = Utc::now().to_rfc3339();
            db.with_conn(|conn| {
                let total_xym_posts: i64 = match conn.query_row(
                    "SELECT COUNT(*) FROM posts WHERE source = 'xym' AND reply_parent_uri IS NULL",
                    [],
                    |r| r.get(0),
                ) {
                    Ok(n) => n,
                    Err(e) => {
                        tracing::warn!("Failed to count xym posts for sync_state: {e}");
                        0
                    }
                };
                if let Err(e) = conn.execute(
                    "INSERT INTO sync_state (source, last_post_id, posts_synced, last_synced_at, last_error)
                     VALUES ('xym', ?1, ?2, ?3, NULL)
                     ON CONFLICT(source) DO UPDATE SET
                       last_post_id = COALESCE(excluded.last_post_id, sync_state.last_post_id),
                       posts_synced = excluded.posts_synced,
                       last_synced_at = excluded.last_synced_at,
                       last_error = NULL",
                    params![newest_id, total_xym_posts, now],
                ) {
                    tracing::warn!("Failed to update xym sync_state: {e}");
                }
            });
            Ok(report)
        }
        Err(err) => {
            let err_msg = err.to_string();
            let now = Utc::now().to_rfc3339();
            db.with_conn(|conn| {
                if let Err(e) = conn.execute(
                    "INSERT INTO sync_state (source, last_post_id, posts_synced, last_synced_at, last_error)
                     VALUES ('xym', NULL, 0, ?1, ?2)
                     ON CONFLICT(source) DO UPDATE SET
                       last_synced_at = excluded.last_synced_at,
                       last_error = excluded.last_error",
                    params![now, err_msg],
                ) {
                    tracing::warn!("Failed to record xym sync_state error: {e}");
                }
            });
            Err(err_msg)
        }
    }
}

pub fn ingest_xym_posts(
    db: &Db,
    cfg: &Config,
    posts: &[XymPost],
    mut warnings: Vec<String>,
) -> SyncReport {
    let mut posts_upserted = 0usize;
    let mut comments_upserted = 0usize;

    db.with_conn_mut(|conn| {
        let tx = match conn.transaction() {
            Ok(tx) => tx,
            Err(e) => {
                tracing::warn!("Failed to begin xym ingest transaction: {e}");
                warnings.push(format!("failed to begin db transaction: {e}"));
                return;
            }
        };

        for post in posts {
            let (author_did, _handle) = ensure_external_user(
                &tx,
                cfg,
                post.author_id,
                &post.author,
                post.author_avatar.as_deref(),
            );

            let rkey = format!("xym{}", post.id);
            let candidate_post_uri = format!("at://{author_did}/app.bsky.feed.post/{rkey}");
            let text = format_xym_post_text(post);
            let candidate_post_cid =
                cid_from_bytes(format!("{candidate_post_uri}:{text}").as_bytes());
            let images: Vec<StoredImage> = post
                .images
                .iter()
                .take(MAX_EMBED_IMAGES)
                .map(|url| StoredImage {
                    url: url.clone(),
                    alt: String::new(),
                    cid: None,
                    width: None,
                    height: None,
                })
                .collect();
            let images_json = serde_json::to_string(&images).unwrap_or_else(|_| "[]".into());
            let created_at = post.created_at.to_rfc3339();
            let ext_id = format!("xym:post:{}", post.id);

            let (post_uri, post_cid) = match tx.query_row(
                "INSERT INTO posts (
                    uri, rkey, cid, author_did, text, images_json,
                    source, external_id, topic_id, external_like_count, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'xym', ?7, ?8, ?9, ?10)
                 ON CONFLICT(external_id) DO UPDATE SET
                    text = excluded.text,
                    images_json = excluded.images_json,
                    external_like_count = excluded.external_like_count
                 RETURNING uri, cid",
                params![
                    candidate_post_uri,
                    rkey,
                    candidate_post_cid,
                    author_did,
                    text,
                    images_json,
                    ext_id,
                    post.topic_id.map(|v| v as i64),
                    post.like_count as i64,
                    created_at,
                ],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            ) {
                Ok(canonical) => {
                    posts_upserted += 1;
                    canonical
                }
                Err(e) => {
                    tracing::warn!("Failed to upsert xym post {}: {e}", post.id);
                    continue;
                }
            };

            // Ingest comments as ATProto replies, preserving parent_id hierarchy
            let mut comment_refs: HashMap<String, (String, String)> = HashMap::new();
            for comment in &post.comments {
                let (c_author_did, _) = ensure_external_user(
                    &tx,
                    cfg,
                    comment.author_id,
                    &comment.author,
                    comment.author_avatar.as_deref(),
                );
                let c_rkey = format!("xymc{}", comment.id);
                let c_uri = format!("at://{c_author_did}/app.bsky.feed.post/{c_rkey}");
                let c_text = if let Some(reply_to) = &comment.reply_to {
                    if comment.content.trim().is_empty() {
                        format!("回复 @{reply_to}")
                    } else {
                        format!("回复 @{reply_to}: {}", comment.content)
                    }
                } else {
                    comment.content.clone()
                };
                let c_cid = cid_from_bytes(format!("{c_uri}:{c_text}").as_bytes());
                let c_images: Vec<StoredImage> = comment
                    .images
                    .iter()
                    .take(MAX_EMBED_IMAGES)
                    .map(|url| StoredImage {
                        url: url.clone(),
                        alt: String::new(),
                        cid: None,
                        width: None,
                        height: None,
                    })
                    .collect();
                let c_images_json =
                    serde_json::to_string(&c_images).unwrap_or_else(|_| "[]".into());
                let c_created_at = comment.created_at.to_rfc3339();
                let c_ext_id = format!("xym:comment:{}", comment.id);

                let (parent_uri, parent_cid) = if let Some(parent_id) = &comment.parent_id {
                    if let Some((u, c)) = comment_refs.get(parent_id) {
                        (u.clone(), c.clone())
                    } else {
                        let parent_ext_id = format!("xym:comment:{parent_id}");
                        match tx
                            .query_row(
                                "SELECT uri, cid FROM posts WHERE external_id = ?1",
                                params![parent_ext_id],
                                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                            )
                            .optional()
                        {
                            Ok(Some(found)) => found,
                            Ok(None) => (post_uri.clone(), post_cid.clone()),
                            Err(e) => {
                                tracing::warn!(
                                    "Failed to look up parent comment {parent_id} for xym comment {}: {e}",
                                    comment.id
                                );
                                (post_uri.clone(), post_cid.clone())
                            }
                        }
                    }
                } else {
                    (post_uri.clone(), post_cid.clone())
                };

                match tx.query_row(
                    "INSERT INTO posts (
                        uri, rkey, cid, author_did, text, images_json,
                        reply_root_uri, reply_root_cid, reply_parent_uri, reply_parent_cid,
                        source, external_id, external_like_count, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'xym', ?11, ?12, ?13)
                     ON CONFLICT(external_id) DO UPDATE SET
                        text = excluded.text,
                        images_json = excluded.images_json,
                        reply_parent_uri = excluded.reply_parent_uri,
                        reply_parent_cid = excluded.reply_parent_cid,
                        external_like_count = excluded.external_like_count
                     RETURNING uri, cid",
                    params![
                        c_uri,
                        c_rkey,
                        c_cid,
                        c_author_did,
                        c_text,
                        c_images_json,
                        post_uri,
                        post_cid,
                        parent_uri,
                        parent_cid,
                        c_ext_id,
                        comment.like_count as i64,
                        c_created_at,
                    ],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                ) {
                    Ok((canonical_uri, canonical_cid)) => {
                        comments_upserted += 1;
                        comment_refs.insert(comment.id.clone(), (canonical_uri, canonical_cid));
                    }
                    Err(e) => {
                        tracing::warn!(
                            "Failed to upsert xym comment {} on post {}: {e}",
                            comment.id,
                            post.id
                        );
                    }
                }
            }
        }

        if let Err(e) = tx.commit() {
            tracing::warn!("Failed to commit xym ingest transaction: {e}");
            warnings.push(format!("failed to commit db transaction: {e}"));
        }
    });

    SyncReport {
        posts_fetched: posts.len(),
        posts_upserted,
        comments_upserted,
        warnings,
    }
}

fn compute_next_last_post_id(posts: &[XymPost], prev: Option<&str>) -> Option<String> {
    let prev_num = prev.and_then(|s| s.parse::<u64>().ok());
    let non_pinned_max = posts
        .iter()
        .filter(|p| !p.is_pinned)
        .filter_map(|p| p.id.parse::<u64>().ok())
        .max();
    let fetched_max =
        non_pinned_max.or_else(|| posts.iter().filter_map(|p| p.id.parse::<u64>().ok()).max());
    match (prev_num, fetched_max) {
        (Some(a), Some(b)) => Some(a.max(b).to_string()),
        (None, Some(b)) => Some(b.to_string()),
        (Some(a), None) => Some(a.to_string()),
        (None, None) => prev.map(ToOwned::to_owned),
    }
}

fn ensure_external_user(
    conn: &rusqlite::Connection,
    cfg: &Config,
    author_id: Option<u64>,
    display_name: &str,
    avatar_url: Option<&str>,
) -> (String, String) {
    let key = match author_id {
        Some(id) => format!("u{id}"),
        None => {
            let digest = Sha256::digest(display_name.as_bytes());
            let hash = hex::encode(&digest[..8]);
            format!("n{hash}")
        }
    };
    let did = format!("did:web:{}:xym:{}", cfg.domain, key);
    let handle = format!("xym-{key}.{}", cfg.domain);
    let proxied_avatar = avatar_url.map(|u| cfg.proxy_image_url(u));
    let now = Utc::now().to_rfc3339();

    if let Err(e) = conn.execute(
        "INSERT INTO users (did, handle, display_name, avatar_url, description, is_external, created_at)
         VALUES (?1, ?2, ?3, ?4, '来自校园喵「校园社区」', 1, ?5)
         ON CONFLICT(did) DO UPDATE SET
           display_name = excluded.display_name,
           avatar_url = COALESCE(excluded.avatar_url, users.avatar_url)",
        params![did, handle, display_name, proxied_avatar, now],
    ) {
        tracing::warn!("Failed to upsert external user {did}: {e}");
    }

    (did, handle)
}

fn format_xym_post_text(post: &XymPost) -> String {
    let mut parts = Vec::new();
    if !post.content.trim().is_empty() {
        parts.push(post.content.trim().to_string());
    }
    if !post.tags.is_empty() {
        let tags = post
            .tags
            .iter()
            .map(|t| format!("#{}", t.trim().trim_start_matches('#')))
            .collect::<Vec<_>>()
            .join(" ");
        parts.push(tags);
    }
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use xym_reader::Comment as XymComment;

    fn sample_post() -> XymPost {
        XymPost {
            id: "9001".into(),
            school_id: 1,
            author: "测试同学".into(),
            author_id: Some(42),
            author_avatar: Some("https://img.xiaoyuancat.com/avatar.jpg".into()),
            title: None,
            topic_id: Some(3),
            content: "图书馆三楼捡到校园卡".into(),
            tags: vec!["失物招领".into()],
            images: vec!["https://img.xiaoyuancat.com/card.jpg".into()],
            created_at: Utc::now(),
            updated_at: None,
            is_pinned: false,
            like_count: 3,
            hot: 10,
            view_count: 100,
            share_image: None,
            cover_size: None,
            review_status: 0,
            fresh_key: 0,
            comment_count: 1,
            comments: vec![XymComment {
                id: "9101".into(),
                post_id: "9001".into(),
                parent_id: None,
                reply_to: None,
                author: "路人甲".into(),
                author_id: Some(43),
                author_avatar: None,
                content: "帮顶".into(),
                like_count: 1,
                images: vec![],
                created_at: Utc::now(),
            }],
        }
    }

    #[test]
    fn ingests_xym_post_and_comments_idempotently() {
        let db = Db::open_in_memory().unwrap();
        let cfg = Config::from_env();
        let post = sample_post();

        let r1 = ingest_xym_posts(&db, &cfg, std::slice::from_ref(&post), vec![]);
        assert_eq!(r1.posts_upserted, 1);
        assert_eq!(r1.comments_upserted, 1);

        let _r2 = ingest_xym_posts(&db, &cfg, &[post], vec![]);
        let count: i64 = db.with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM posts", [], |r| r.get(0))
                .unwrap()
        });
        assert_eq!(count, 2);
    }

    #[test]
    fn xym_users_are_namespaced_and_distinct() {
        let db = Db::open_in_memory().unwrap();
        let cfg = Config::from_env();

        let post = sample_post();
        ingest_xym_posts(&db, &cfg, &[post], vec![]);
        let dids: Vec<String> = db.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT did FROM users ORDER BY did").unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .filter_map(Result::ok)
                .collect()
        });
        assert_eq!(dids.len(), 2);
        assert!(dids.iter().all(|did| did.contains(":xym:")));
        assert!(dids.iter().any(|did| did.ends_with(":u42")));
        assert!(dids.iter().any(|did| did.ends_with(":u43")));
    }

    #[test]
    fn compute_next_last_post_id_ignores_pinned_and_never_regresses() {
        let make = |id: &str, is_pinned: bool| {
            let mut post = sample_post();
            post.id = id.into();
            post.is_pinned = is_pinned;
            post
        };

        let posts = vec![
            make("5785805", true),
            make("5843884", false),
            make("5843800", false),
        ];
        assert_eq!(
            compute_next_last_post_id(&posts, None).as_deref(),
            Some("5843884")
        );
        assert_eq!(
            compute_next_last_post_id(&posts, Some("5900000")).as_deref(),
            Some("5900000")
        );
    }
}
