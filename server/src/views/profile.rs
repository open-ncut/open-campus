use super::{UserRow, visibility};
use crate::config::Config;
use crate::xrpc::actor;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Value, json};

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
    let record = actor::profile_record(conn, &user.did);
    build_profile_base(conn, cfg, user, viewer_did, record.as_ref())
}

fn build_profile_base(
    conn: &Connection,
    cfg: &Config,
    user: &UserRow,
    viewer_did: Option<&str>,
    record: Option<&(String, Value)>,
) -> ProfileView {
    let (following_uri, followed_by_uri): (Option<String>, Option<String>) = viewer_did
        .and_then(|v| {
            conn.query_row(
                "SELECT
                    (SELECT uri FROM follows WHERE follower_did = ?1 AND followee_did = ?2),
                    (SELECT uri FROM follows WHERE follower_did = ?2 AND followee_did = ?1)",
                params![v, user.did],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok()
        })
        .unwrap_or((None, None));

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

    let mut labels = crate::labels::get_view_labels(conn, cfg, &user.did);
    if let Some((cid, profile_rec)) = record {
        let cts = profile_rec
            .get("createdAt")
            .and_then(Value::as_str)
            .unwrap_or(&user.created_at);
        let uri = format!("at://{}/app.bsky.actor.profile/self", user.did);
        labels.extend(crate::labels::extract_self_labels(
            profile_rec,
            &user.did,
            &uri,
            Some(cid),
            cts,
        ));
    }

    let mut associated_map = serde_json::Map::new();
    match crate::xrpc::chat::profile_declaration(conn, &user.did) {
        Ok(declaration) => {
            associated_map.insert("chat".into(), json!(declaration));
        }
        Err(error) => {
            tracing::error!(%error, did = user.did, "failed to load chat declaration");
        }
    }
    if crate::labels::is_active_labeler(conn, cfg, &user.did).unwrap_or(false) {
        associated_map.insert("labeler".into(), json!(true));
    }
    let associated = (!associated_map.is_empty()).then_some(Value::Object(associated_map));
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
    if campus_core::labels::is_auto_mirror_description(raw) {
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
    let record = actor::profile_record(conn, &user.did);
    let mut obj = build_profile_base(conn, cfg, user, viewer_did, record.as_ref());
    let (followers_count, follows_count, posts_count): (i64, i64, i64) = conn
        .query_row(
            "SELECT
                (SELECT COUNT(*) FROM follows WHERE followee_did = ?1),
                (SELECT COUNT(*) FROM follows WHERE follower_did = ?1),
                (SELECT COUNT(*) FROM posts WHERE author_did = ?1)",
            params![user.did],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap_or((0, 0, 0));

    obj.followers_count = Some(followers_count);
    obj.follows_count = Some(follows_count);
    obj.posts_count = Some(posts_count);
    obj.indexed_at = Some(user.created_at.clone());
    obj.description = sanitize_profile_description(user.description.as_deref());
    obj.banner = user
        .banner_url
        .as_deref()
        .and_then(|raw| cfg.local_asset_url(raw));
    if let Err(error) = actor::add_profile_details(
        conn,
        cfg,
        record.as_ref().map(|(_, value)| value),
        &mut obj,
    ) {
        tracing::error!(%error, "failed to load profile record details");
    }
    obj
}
