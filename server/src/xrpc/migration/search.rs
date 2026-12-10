use super::validate_platform;
use crate::state::AppState;
use crate::xrpc::XrpcResult;
use axum::{
    Json,
    extract::{Query, State},
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
pub struct SearchShadowQuery {
    pub q: Option<String>,
    pub platform: Option<String>,
    pub limit: Option<usize>,
}

pub async fn search_shadow(
    State(state): State<AppState>,
    Query(q): Query<SearchShadowQuery>,
) -> XrpcResult<Json<Value>> {
    let term = q.q.unwrap_or_default().trim().to_string();
    let platform_filter = match q
        .platform
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(p) => Some(validate_platform(p)?),
        None => None,
    };
    let limit = q.limit.unwrap_or(30).min(100) as i64;
    let cfg = state.config.clone();
    let escaped = term
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{escaped}%");
    let post_id_dlxy = format!("dlxy:post:{term}");
    let post_id_xym = format!("xym:post:{term}");

    let shadows = state
        .db
        .read(move |conn| {
            let rows = if term.is_empty() {
                let mut stmt = conn.prepare(&format!(
                    "{SHADOW_SELECT} AND (?1 IS NULL OR e.platform = ?1)
                     ORDER BY posts_count DESC, e.id DESC LIMIT ?2"
                ))?;
                stmt.query_map(params![platform_filter, limit], read_shadow_row)?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            } else {
                let mut stmt = conn.prepare(&format!(
                    "{SHADOW_SELECT} AND (?1 IS NULL OR e.platform = ?1)
                     AND (
                        e.external_uid = ?2
                        OR u.display_name LIKE ?3 ESCAPE '\\'
                        OR u.handle LIKE ?3 ESCAPE '\\'
                        OR EXISTS (
                            SELECT 1 FROM posts p
                            WHERE p.author_did = e.shadow_did
                              AND (p.external_id = ?4 OR p.external_id = ?5 OR p.text LIKE ?3 ESCAPE '\\')
                        )
                     )
                     ORDER BY posts_count DESC, e.id DESC LIMIT ?6"
                ))?;
                stmt.query_map(
                    params![
                        platform_filter,
                        term,
                        pattern,
                        post_id_dlxy,
                        post_id_xym,
                        limit
                    ],
                    read_shadow_row,
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?
            };
            Ok(rows
                .into_iter()
                .map(|row| shadow_row_view(conn, &cfg, row))
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await?;

    Ok(Json(json!({ "shadows": shadows })))
}

type ShadowRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    i64,
    i64,
);

const SHADOW_SELECT: &str = "SELECT e.platform, e.external_uid, e.shadow_did, u.handle,
        u.display_name, u.avatar_url,
        (SELECT COUNT(*) FROM posts p WHERE p.author_did = e.shadow_did) AS posts_count,
        (SELECT COUNT(*) FROM follows f WHERE f.followee_did = e.shadow_did) AS followers_count
     FROM external_identities e
     JOIN users u ON u.did = e.shadow_did
     WHERE e.claim_status = 'unclaimed'";

fn read_shadow_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ShadowRow> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
    ))
}

fn shadow_row_view(
    conn: &rusqlite::Connection,
    cfg: &crate::config::Config,
    row: ShadowRow,
) -> rusqlite::Result<Value> {
    let (platform, ext_uid, did, handle, display_name, avatar, posts_cnt, followers_cnt) = row;
    let sample_posts = collect_suggested_posts(conn, &did, &platform, 8)?;
    let sample_post_ids: Vec<String> = sample_posts.iter().map(|p| p.post_id.clone()).collect();
    let mut item = json!({
        "platform": platform,
        "externalUid": ext_uid,
        "shadowDid": did,
        "handle": handle,
        "displayName": display_name.unwrap_or_else(|| handle.clone()),
        "postsCount": posts_cnt,
        "followersCount": followers_cnt,
        "samplePostIds": sample_post_ids,
        "samplePosts": sample_posts,
    });
    if let Some(av) = avatar.as_deref().and_then(|raw| cfg.local_asset_url(raw)) {
        item["avatar"] = json!(av);
    }
    Ok(item)
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SuggestedPost {
    pub(super) post_id: String,
    preview: String,
    author_name: String,
    created_at: String,
    is_own_post: bool,
}

fn summarize_post_preview(text: &str, images_json: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        let trimmed = images_json.trim();
        let has_images = !trimmed.is_empty() && trimmed != "[]";
        return if has_images {
            "[图片帖]".to_string()
        } else {
            "公开帖文".to_string()
        };
    }
    const MAX_CHARS: usize = 28;
    let mut chars = collapsed.chars();
    let prefix: String = chars.by_ref().take(MAX_CHARS).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

type SuggestedRow = (String, String, String, String, String);

pub(super) fn collect_suggested_posts(
    conn: &rusqlite::Connection,
    shadow_did: &str,
    platform: &str,
    limit: usize,
) -> rusqlite::Result<Vec<SuggestedPost>> {
    let prefix = format!("{platform}:post:");
    let like = format!("{prefix}%");
    let mut results = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for (op, is_own) in [("=", true), ("!=", false)] {
        if results.len() >= limit {
            break;
        }
        let mut stmt = conn.prepare(&format!(
            "SELECT p.external_id, p.text, p.images_json, p.created_at,
                    COALESCE(NULLIF(u.display_name, ''), u.handle)
             FROM posts p
             JOIN users u ON u.did = p.author_did
             WHERE p.author_did {op} ?1
               AND p.reply_parent_uri IS NULL
               AND p.external_id LIKE ?2
             ORDER BY p.created_at DESC
             LIMIT ?3"
        ))?;
        let rows: Vec<SuggestedRow> = stmt
            .query_map(
                params![shadow_did, &like, (limit - results.len()) as i64],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?
            .collect::<rusqlite::Result<_>>()?;
        for (ext_id, text, images_json, created_at, author_name) in rows {
            let Some(post_id) = ext_id.strip_prefix(&prefix) else {
                continue;
            };
            if seen.insert(post_id.to_string()) {
                results.push(SuggestedPost {
                    post_id: post_id.to_string(),
                    preview: summarize_post_preview(&text, &images_json),
                    author_name,
                    created_at,
                    is_own_post: is_own,
                });
            }
        }
    }
    Ok(results)
}
