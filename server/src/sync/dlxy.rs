use crate::cid::cid_from_bytes;
use crate::config::Config;
use crate::db::Db;
use crate::views::StoredImage;
use chrono::Utc;
use dlxy_reader::{Post as DlxyPost, SyncConfig, XiaoquanClient};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
pub struct SyncReport {
    pub posts_fetched: usize,
    pub posts_upserted: usize,
    pub comments_upserted: usize,
    pub warnings: Vec<String>,
}

pub async fn run_dlxy_sync_once(db: Db, cfg: Config, pages: usize) -> Result<SyncReport, String> {
    let last_post_id: Option<String> = db.with_conn(|conn| {
        conn.query_row(
            "SELECT last_post_id FROM sync_state WHERE source = 'dlxy'",
            [],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    });

    let school_id = cfg.dlxy_school_id;
    let since_id = last_post_id.clone();

    let fetch_res = tokio::task::spawn_blocking(move || {
        let sync_cfg = SyncConfig {
            school_id,
            pages: std::num::NonZeroUsize::new(pages.max(1)).expect("non-zero"),
            with_comments: true,
            all_comment_pages: false,
            skip_invalid: true,
            delay: Duration::from_millis(400),
            ..SyncConfig::default()
        };

        let since_id_u64 = since_id.as_deref().and_then(|s| s.parse::<u64>().ok());
        let client = XiaoquanClient::new(sync_cfg)?;
        client.fetch_timeline(None, since_id_u64)
    })
    .await
    .map_err(|e| format!("dlxy sync task panicked: {e}"))?;

    match fetch_res {
        Ok(page) => {
            let report = ingest_dlxy_posts(&db, &cfg, &page.posts, page.warnings);
            let newest_id = page.posts.first().map(|p| p.id.clone()).or(last_post_id);
            let now = Utc::now().to_rfc3339();
            db.with_conn(|conn| {
                let _ = conn.execute(
                    "INSERT INTO sync_state (source, last_post_id, posts_synced, last_synced_at, last_error)
                     VALUES ('dlxy', ?1, ?2, ?3, NULL)
                     ON CONFLICT(source) DO UPDATE SET
                       last_post_id = COALESCE(excluded.last_post_id, sync_state.last_post_id),
                       posts_synced = sync_state.posts_synced + excluded.posts_synced,
                       last_synced_at = excluded.last_synced_at,
                       last_error = NULL",
                    params![newest_id, report.posts_upserted as i64, now],
                );
            });
            Ok(report)
        }
        Err(err) => {
            let err_msg = err.to_string();
            let now = Utc::now().to_rfc3339();
            db.with_conn(|conn| {
                let _ = conn.execute(
                    "INSERT INTO sync_state (source, last_post_id, posts_synced, last_synced_at, last_error)
                     VALUES ('dlxy', NULL, 0, ?1, ?2)
                     ON CONFLICT(source) DO UPDATE SET
                       last_synced_at = excluded.last_synced_at,
                       last_error = excluded.last_error",
                    params![now, err_msg],
                );
            });
            Err(err_msg)
        }
    }
}

pub fn ingest_dlxy_posts(
    db: &Db,
    cfg: &Config,
    posts: &[DlxyPost],
    warnings: Vec<String>,
) -> SyncReport {
    let mut posts_upserted = 0usize;
    let mut comments_upserted = 0usize;

    db.with_conn_mut(|conn| {
        for post in posts {
            let (author_did, _handle) = ensure_external_user(
                conn,
                cfg,
                post.author_id,
                &post.author,
                post.author_avatar.as_deref(),
            );

            let rkey = format!("dlxy{}", post.id);
            let post_uri = format!("at://{author_did}/app.bsky.feed.post/{rkey}");
            let text = format_dlxy_post_text(post);
            let post_cid = cid_from_bytes(format!("{post_uri}:{text}").as_bytes());
            let images: Vec<StoredImage> = post
                .images
                .iter()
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
            let ext_id = format!("dlxy:post:{}", post.id);

            let changed = conn
                .execute(
                    "INSERT INTO posts (
                        uri, rkey, cid, author_did, text, images_json,
                        source, external_id, topic_id, external_like_count, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'dlxy', ?7, ?8, ?9, ?10)
                     ON CONFLICT(external_id) DO UPDATE SET
                        text = excluded.text,
                        images_json = excluded.images_json,
                        external_like_count = excluded.external_like_count",
                    params![
                        post_uri,
                        rkey,
                        post_cid,
                        author_did,
                        text,
                        images_json,
                        ext_id,
                        post.topic_id.map(|v| v as i64),
                        post.like_count as i64,
                        created_at,
                    ],
                )
                .unwrap_or(0);
            if changed > 0 {
                posts_upserted += 1;
            }

            // Ingest comments as ATProto replies pointing to the root post
            for comment in &post.comments {
                let (c_author_did, _) =
                    ensure_external_user(conn, cfg, None, &comment.author, None);
                let c_rkey = format!("dlxyc{}", comment.id);
                let c_uri = format!("at://{c_author_did}/app.bsky.feed.post/{c_rkey}");
                let c_text = if let Some(reply_to) = &comment.reply_to {
                    format!("回复 @{reply_to}: {}", comment.content)
                } else {
                    comment.content.clone()
                };
                let c_cid = cid_from_bytes(format!("{c_uri}:{c_text}").as_bytes());
                let c_images: Vec<StoredImage> = comment
                    .images
                    .iter()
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
                let c_ext_id = format!("dlxy:comment:{}", comment.id);

                let c_changed = conn
                    .execute(
                        "INSERT INTO posts (
                            uri, rkey, cid, author_did, text, images_json,
                            reply_root_uri, reply_root_cid, reply_parent_uri, reply_parent_cid,
                            source, external_id, external_like_count, created_at
                         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'dlxy', ?11, ?12, ?13)
                         ON CONFLICT(external_id) DO UPDATE SET
                            text = excluded.text,
                            external_like_count = excluded.external_like_count",
                        params![
                            c_uri,
                            c_rkey,
                            c_cid,
                            c_author_did,
                            c_text,
                            c_images_json,
                            post_uri,
                            post_cid,
                            post_uri,
                            post_cid,
                            c_ext_id,
                            comment.like_count as i64,
                            c_created_at,
                        ],
                    )
                    .unwrap_or(0);
                if c_changed > 0 {
                    comments_upserted += 1;
                }
            }
        }
    });

    SyncReport {
        posts_fetched: posts.len(),
        posts_upserted,
        comments_upserted,
        warnings,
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
            let hash = hex::encode(&cid_from_bytes(display_name.as_bytes()).as_bytes()[..8]);
            format!("n{hash}")
        }
    };
    let did = format!("did:web:{}:dlxy:{}", cfg.domain, key);
    let handle = format!("dlxy-{key}.{}", cfg.domain);
    let proxied_avatar = avatar_url.map(|u| cfg.proxy_image_url(u));
    let now = Utc::now().to_rfc3339();

    let _ = conn.execute(
        "INSERT INTO users (did, handle, display_name, avatar_url, description, is_external, created_at)
         VALUES (?1, ?2, ?3, ?4, '来自哆啦校园「校圈」', 1, ?5)
         ON CONFLICT(did) DO UPDATE SET
           display_name = excluded.display_name,
           avatar_url = COALESCE(excluded.avatar_url, users.avatar_url)",
        params![did, handle, display_name, proxied_avatar, now],
    );

    (did, handle)
}

fn format_dlxy_post_text(post: &DlxyPost) -> String {
    let mut parts = Vec::new();
    if let Some(title) = &post.title {
        let t = title.trim();
        if !t.is_empty() && !post.content.starts_with(t) {
            parts.push(format!("【{t}】"));
        }
    }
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
    use crate::config::Config;
    use dlxy_reader::Comment as DlxyComment;

    #[test]
    fn ingests_dlxy_post_and_comments_idempotently() {
        let db = Db::open_in_memory().unwrap();
        let cfg = Config::from_env();
        let post = DlxyPost {
            id: "1001".into(),
            author: "测试同学".into(),
            author_id: Some(42),
            author_avatar: None,
            title: Some("二手自行车".into()),
            topic_id: Some(3),
            content: "九成新，校内自提".into(),
            tags: vec!["二手".into(), "校园".into()],
            images: vec!["https://example.com/bike.jpg".into()],
            created_at: Utc::now(),
            updated_at: None,
            is_pinned: false,
            like_count: 5,
            hot: 10,
            fresh_key: 1,
            comment_count: 1,
            comments: vec![DlxyComment {
                id: "2001".into(),
                post_id: "1001".into(),
                parent_id: None,
                reply_to: None,
                author: "路人甲".into(),
                content: "多少钱出？".into(),
                like_count: 1,
                images: vec![],
                created_at: Utc::now(),
            }],
        };

        let r1 = ingest_dlxy_posts(&db, &cfg, std::slice::from_ref(&post), vec![]);
        assert_eq!(r1.posts_upserted, 1);
        assert_eq!(r1.comments_upserted, 1);

        // Second ingest should update in place without duplicating rows
        let _r2 = ingest_dlxy_posts(&db, &cfg, &[post], vec![]);
        let count: i64 = db.with_conn(|conn| {
            conn.query_row("SELECT COUNT(*) FROM posts", [], |r| r.get(0))
                .unwrap()
        });
        assert_eq!(count, 2);
    }
}
