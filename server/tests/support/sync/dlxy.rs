use super::SyncReport;
use super::identity::{
    ExternalActorOutcome, is_challenge_comment, is_external_item_suppressed, resolve_external_actor,
};
use dlxy_reader::Post as DlxyPost;
use open_campus_server::cid::cid_from_bytes;
use open_campus_server::config::Config;
use open_campus_server::db::Db;
use open_campus_server::labels::{emit_label, synced_post_label_for_platform};
use open_campus_server::views::StoredImage;
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;

pub(crate) fn ingest_dlxy_posts(
    db: &Db,
    cfg: &Config,
    posts: &[DlxyPost],
    mut warnings: Vec<String>,
) -> SyncReport {
    let mut posts_upserted = 0usize;
    let mut comments_upserted = 0usize;

    db.with_conn_mut(|conn| {
        let tx = match conn.transaction() {
            Ok(tx) => tx,
            Err(e) => {
                tracing::warn!("Failed to begin dlxy ingest transaction: {e}");
                warnings.push(format!("failed to begin db transaction: {e}"));
                return;
            }
        };

        for post in posts {
            let ext_id = format!("dlxy:post:{}", post.id);
            if is_external_item_suppressed(&tx, &ext_id) {
                continue;
            }
            let created_at = post.created_at.to_rfc3339();
            let (author_did, author_is_claimed) = match resolve_external_actor(
                &tx,
                cfg,
                "dlxy",
                post.author_id,
                post.is_anonymous,
                &post.id,
                &post.author,
                post.author_avatar.as_deref(),
                &created_at,
            ) {
                ExternalActorOutcome::Skip => continue,
                ExternalActorOutcome::Actor {
                    did,
                    is_claimed_owner,
                } => (did, is_claimed_owner),
            };

            let rkey = format!("dlxy{}", post.id);
            let candidate_post_uri = format!("at://{author_did}/app.bsky.feed.post/{rkey}");
            let text = format_dlxy_post_text(post);
            let candidate_post_cid =
                cid_from_bytes(format!("{candidate_post_uri}:{text}").as_bytes());
            // Test-only legacy path: no media localizer is available here, so
            // external assets are never persisted.
            let images: Vec<StoredImage> = Vec::new();
            let images_json = serde_json::to_string(&images).unwrap_or_else(|_| "[]".into());

            let (post_uri, post_cid) = match tx.query_row(
                "INSERT INTO posts (
                    uri, rkey, cid, author_did, text, images_json,
                    source, school_id, source_key, external_id, topic_id, external_like_count, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'dlxy', ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(external_id) DO UPDATE SET
                    text = excluded.text,
                    images_json = excluded.images_json,
                    school_id = COALESCE(excluded.school_id, posts.school_id),
                    source_key = COALESCE(excluded.source_key, posts.source_key),
                    external_like_count = excluded.external_like_count
                 RETURNING uri, cid",
                params![
                    candidate_post_uri,
                    rkey,
                    candidate_post_cid,
                    author_did,
                    text,
                    images_json,
                    cfg.dlxy_school_id as i64,
                    if cfg.dlxy_school_id == open_campus_server::config::DEFAULT_DLXY_SCHOOL_ID {
                        "ncut-dlxy".to_string()
                    } else {
                        format!("dlxy-{}", cfg.dlxy_school_id)
                    },
                    ext_id,
                    post.topic_id.map(|v| v as i64),
                    post.like_count as i64,
                    created_at,
                ],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            ) {
                Ok(canonical) => {
                    posts_upserted += 1;
                    if author_is_claimed
                        && let Some(lbl) = synced_post_label_for_platform("dlxy")
                        && let Err(error) = emit_label(&tx, cfg, &canonical.0, Some(&canonical.1), lbl)
                    {
                        tracing::warn!(%error, "could not label synced content");
                    }
                    canonical
                }
                Err(e) => {
                    tracing::warn!("Failed to upsert dlxy post {}: {e}", post.id);
                    continue;
                }
            };

            // Ingest comments as ATProto replies, preserving parent_id hierarchy
            let mut comment_refs: HashMap<String, (String, String)> = HashMap::new();
            for comment in &post.comments {
                if is_challenge_comment(&comment.content) {
                    continue;
                }
                let c_ext_id = format!("dlxy:comment:{}", comment.id);
                if is_external_item_suppressed(&tx, &c_ext_id) {
                    continue;
                }
                let c_created_at = comment.created_at.to_rfc3339();
                let (c_author_did, c_author_is_claimed) = match resolve_external_actor(
                    &tx,
                    cfg,
                    "dlxy",
                    comment.author_id,
                    comment.is_anonymous,
                    &post.id,
                    &comment.author,
                    comment.author_avatar.as_deref(),
                    &c_created_at,
                ) {
                    ExternalActorOutcome::Skip => continue,
                    ExternalActorOutcome::Actor {
                        did,
                        is_claimed_owner,
                    } => (did, is_claimed_owner),
                };
                let c_rkey = format!("dlxyc{}", comment.id);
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
                let c_images: Vec<StoredImage> = Vec::new();
                let c_images_json =
                    serde_json::to_string(&c_images).unwrap_or_else(|_| "[]".into());

                let (parent_uri, parent_cid) = if let Some(parent_id) = &comment.parent_id {
                    if let Some((u, c)) = comment_refs.get(parent_id) {
                        (u.clone(), c.clone())
                    } else {
                        let parent_ext_id = format!("dlxy:comment:{parent_id}");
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
                                    "Failed to look up parent comment {parent_id} for dlxy comment {}: {e}",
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
                        source, school_id, source_key, external_id, external_like_count, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'dlxy', ?11, ?12, ?13, ?14, ?15)
                     ON CONFLICT(external_id) DO UPDATE SET
                        text = excluded.text,
                        images_json = excluded.images_json,
                        school_id = COALESCE(excluded.school_id, posts.school_id),
                        source_key = COALESCE(excluded.source_key, posts.source_key),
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
                        cfg.dlxy_school_id as i64,
                        if cfg.dlxy_school_id == open_campus_server::config::DEFAULT_DLXY_SCHOOL_ID {
                            "ncut-dlxy".to_string()
                        } else {
                            format!("dlxy-{}", cfg.dlxy_school_id)
                        },
                        c_ext_id,
                        comment.like_count as i64,
                        c_created_at,
                    ],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                ) {
                    Ok((canonical_uri, canonical_cid)) => {
                        comments_upserted += 1;
                        if c_author_is_claimed
                            && let Some(lbl) = synced_post_label_for_platform("dlxy")
                            && let Err(error) = emit_label(&tx, cfg, &canonical_uri, Some(&canonical_cid), lbl)
                        {
                            tracing::warn!(%error, "could not label synced content");
                        }
                        comment_refs.insert(comment.id.clone(), (canonical_uri, canonical_cid));
                    }
                    Err(e) => {
                        tracing::warn!(
                            "Failed to upsert dlxy comment {} on post {}: {e}",
                            comment.id,
                            post.id
                        );
                    }
                }
            }
        }

        if let Err(e) = tx.commit() {
            tracing::warn!("Failed to commit dlxy ingest transaction: {e}");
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

fn compute_next_last_post_id(posts: &[DlxyPost], prev: Option<&str>) -> Option<String> {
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
    use chrono::Utc;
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
            is_anonymous: false,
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
                author_id: Some(43),
                author_avatar: None,
                is_anonymous: false,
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

    #[test]
    fn dlxy_post_and_comment_by_same_user_id_share_one_did_plc() {
        let db = Db::open_in_memory().unwrap();
        let cfg = Config::from_env();
        let post = DlxyPost {
            id: "1002".into(),
            author: "ルルミミオ".into(),
            author_id: Some(427_105),
            author_avatar: Some("https://file.dolacc.com/av.jpg".into()),
            is_anonymous: false,
            title: None,
            topic_id: None,
            content: "主帖".into(),
            tags: vec![],
            images: vec![],
            created_at: Utc::now(),
            updated_at: None,
            is_pinned: false,
            like_count: 0,
            hot: 0,
            fresh_key: 0,
            comment_count: 1,
            comments: vec![DlxyComment {
                id: "2002".into(),
                post_id: "1002".into(),
                parent_id: None,
                reply_to: None,
                author: "ルルミミオ".into(),
                author_id: Some(427_105),
                author_avatar: Some("https://file.dolacc.com/av.jpg".into()),
                is_anonymous: false,
                content: "自己补充一下".into(),
                like_count: 0,
                images: vec![],
                created_at: Utc::now(),
            }],
        };

        ingest_dlxy_posts(&db, &cfg, &[post], vec![]);
        let author_dids: Vec<String> = db.with_conn(|conn| {
            let mut stmt = conn
                .prepare("SELECT DISTINCT author_did FROM posts")
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .filter_map(Result::ok)
                .collect()
        });
        assert_eq!(author_dids.len(), 1);
        assert!(author_dids[0].starts_with("did:plc:"));
    }

    #[test]
    fn anonymous_users_have_distinct_dids_and_isolate_across_threads() {
        let db = Db::open_in_memory().unwrap();
        let cfg = Config::from_env();
        let now = Utc::now().to_rfc3339();
        let mut dids = std::collections::HashSet::new();
        db.with_conn(|conn| {
            for (post_id, name) in [
                ("1", "匿名同学"),
                ("2", "匿名同学"),
                ("1", "同学e4470e"),
                ("1", "同学d40342"),
            ] {
                if let ExternalActorOutcome::Actor { did, .. } = resolve_external_actor(
                    conn, &cfg, "dlxy", None, true, post_id, name, None, &now,
                ) {
                    assert!(did.starts_with("did:plc:"));
                    assert!(
                        dids.insert(did),
                        "unexpected DID collision for {post_id}:{name}"
                    );
                } else {
                    panic!("expected actor outcome");
                }
            }
        });
        assert_eq!(dids.len(), 4);
    }

    #[test]
    fn compute_next_last_post_id_ignores_pinned_and_never_regresses() {
        let make = |id: &str, is_pinned: bool| DlxyPost {
            id: id.into(),
            author: "a".into(),
            author_id: None,
            author_avatar: None,
            is_anonymous: true,
            title: None,
            topic_id: None,
            content: "c".into(),
            tags: vec![],
            images: vec![],
            created_at: Utc::now(),
            updated_at: None,
            is_pinned,
            like_count: 0,
            hot: 0,
            fresh_key: 0,
            comment_count: 0,
            comments: vec![],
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
        // Never regresses if prev is already higher
        assert_eq!(
            compute_next_last_post_id(&posts, Some("5900000")).as_deref(),
            Some("5900000")
        );
    }
}
