use super::auxiliary;
use crate::auth::{optional_viewer_did, require_viewer_did};
use crate::config::Config;
use crate::state::AppState;
use crate::views::{
    actor_is_external, build_profile_basic, build_profile_detailed, default_preferences,
    get_user_by_actor, row_to_user,
};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, RawQuery, State},
    http::HeaderMap,
};
use chrono::Utc;
use rusqlite::Connection;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
pub struct ActorQuery {
    pub actor: String,
}

pub async fn get_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ActorQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let config = state.config.clone();
    let profile = state
        .db
        .read(move |conn| {
            let Some(user) = get_user_by_actor(conn, &q.actor).ok().flatten() else {
                return Ok(None);
            };
            if viewer.is_none() && actor_is_external(conn, &user.did).unwrap_or(false) {
                return Ok(None);
            }
            Ok(Some(build_profile_detailed(
                conn,
                &config,
                &user,
                viewer.as_deref(),
            )))
        })
        .await?;
    match profile {
        Some(p) => Ok(Json(json!(p))),
        None => Err(XrpcError::not_found("Profile not found")),
    }
}

pub async fn get_profiles(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let actors = parse_multi_param(raw.as_deref(), "actors");
    let config = state.config.clone();

    let profiles: Vec<crate::views::ProfileView> = state
        .db
        .read(move |conn| {
            let profiles = actors
                .iter()
                .filter_map(|a| {
                    let user = get_user_by_actor(conn, a).ok()??;
                    if viewer.is_none() && actor_is_external(conn, &user.did).unwrap_or(false) {
                        return None;
                    }
                    Some(build_profile_detailed(
                        conn,
                        &config,
                        &user,
                        viewer.as_deref(),
                    ))
                })
                .collect();
            Ok(profiles)
        })
        .await?;

    Ok(Json(json!({ "profiles": profiles })))
}

pub async fn get_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    if let Some(did) = viewer {
        let stored: Option<String> = state
            .db
            .read(move |conn| {
                let stored = conn
                    .query_row(
                        "SELECT preferences_json FROM user_preferences WHERE user_did = ?1",
                        params![did],
                        |r| r.get(0),
                    )
                    .optional()
                    .ok()
                    .flatten();
                Ok(stored)
            })
            .await?;
        if let Some(s) = stored
            && let Ok(mut val) = serde_json::from_str::<Value>(&s)
        {
            migrate_default_feeds(&state.config, &mut val);
            return Ok(Json(json!({ "preferences": val })));
        }
    }

    Ok(Json(json!({
        "preferences": default_preferences(&state.config)
    })))
}

fn migrate_default_feeds(cfg: &crate::config::Config, preferences: &mut Value) {
    let Some(preferences) = preferences.as_array_mut() else {
        return;
    };
    let all = cfg.feed_uri("all");
    let discover = cfg.feed_uri("discover");
    let campus_wall = cfg.feed_uri("campus-wall");
    let xym = cfg.feed_uri("xym");
    for pref in preferences {
        if pref["$type"] != "app.bsky.actor.defs#savedFeedsPrefV2" {
            continue;
        }
        let Some(items) = pref.get_mut("items").and_then(Value::as_array_mut) else {
            continue;
        };
        if !items
            .iter()
            .any(|item| item["type"] == "feed" && item["value"] == discover)
            && let Some(item) = items.iter_mut().find(|item| {
                item["id"] == "feed-all" && item["type"] == "feed" && item["value"] == all
            })
        {
            item["value"] = json!(discover);
        }
        migrate_legacy_feed_order(items, &discover, &campus_wall, &xym);
    }
}

/**
 * Older builds pinned the mirrored campus feeds and parked users on Discover.
 * When the saved set is still an untouched legacy default, move Following to
 * the front and drop the mirrored feeds from the default tabs. Customised feed
 * lists are left alone.
 */
fn migrate_legacy_feed_order(items: &mut Vec<Value>, discover: &str, campus_wall: &str, xym: &str) {
    let is_legacy_default = |item: &Value| match item["type"].as_str() {
        Some("timeline") => item["value"].as_str() == Some("following"),
        Some("feed") => matches!(
            item["value"].as_str(),
            Some(value) if value == discover || value == campus_wall || value == xym
        ),
        _ => false,
    };
    let has_following = items
        .iter()
        .any(|item| item["type"] == "timeline" && item["value"] == "following");
    if items.is_empty() || !has_following || !items.iter().all(is_legacy_default) {
        return;
    }

    let mut following = None;
    let mut discover_item = None;
    for item in items.drain(..) {
        if item["type"] == "timeline" && item["value"] == "following" {
            following.get_or_insert(item);
        } else if item["type"] == "feed" && item["value"] == discover {
            discover_item.get_or_insert(item);
        }
    }
    if let Some(following) = following {
        items.push(following);
    }
    if let Some(discover_item) = discover_item {
        items.push(discover_item);
    }
}

#[derive(Debug, Deserialize)]
pub struct PutPreferencesInput {
    pub preferences: Vec<Value>,
}

pub async fn put_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PutPreferencesInput>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let json_str = json!(body.preferences).to_string();
    let now = Utc::now().to_rfc3339();

    state
        .db
        .write(move |conn| {
            conn.execute(
                "INSERT INTO user_preferences (user_did, preferences_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(user_did) DO UPDATE SET
               preferences_json = excluded.preferences_json,
               updated_at = excluded.updated_at",
                params![viewer, json_str, now],
            )?;
            Ok(Json(json!({})))
        })
        .await
}

#[derive(Debug, Deserialize)]
pub struct SearchActorsQuery {
    pub q: Option<String>,
    pub term: Option<String>,
    pub limit: Option<usize>,
}

pub async fn search_actors(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<SearchActorsQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let term = q.q.or(q.term).unwrap_or_default();
    let trimmed = term.trim();
    if trimmed.is_empty() {
        return Ok(Json(json!({ "actors": [] })));
    }
    let escaped = trimmed
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{escaped}%");
    let limit = q.limit.unwrap_or(20).min(50) as i64;
    let config = state.config.clone();

    let actors: Vec<crate::views::ProfileView> = state
        .db
        .read(move |conn| {
            let mut stmt = match conn.prepare(
                "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at
                 FROM users
                 WHERE account_type != 'anonymous_mirror'
                   AND lifecycle_state IN ('active', 'shadow')
                   AND (?3 IS NOT NULL OR is_external = 0)
                   AND (handle LIKE ?1 ESCAPE '\\' OR display_name LIKE ?1 ESCAPE '\\')
                 ORDER BY (lifecycle_state = 'active') DESC, created_at DESC
                 LIMIT ?2",
            ) {
                Ok(s) => s,
                Err(_) => return Ok(vec![]),
            };
            let rows = stmt
                .query_map(params![pattern, limit, viewer.as_deref()], row_to_user)
                .ok()
                .map(|it| it.filter_map(Result::ok).collect::<Vec<_>>())
                .unwrap_or_default();
            Ok(rows
                .iter()
                .map(|u| build_profile_basic(conn, &config, u, viewer.as_deref()))
                .collect())
        })
        .await?;

    Ok(Json(json!({ "actors": actors })))
}

#[derive(Debug, Deserialize)]
pub struct LimitQuery {
    pub limit: Option<usize>,
}

pub async fn get_suggestions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LimitQuery>,
) -> XrpcResult<Json<Value>> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(10).min(30) as i64;
    let config = state.config.clone();

    let actors: Vec<crate::views::ProfileView> = state
        .db
        .read(move |conn| {
            let mut stmt = match conn.prepare(
                "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at
                 FROM users
                 WHERE account_type != 'anonymous_mirror'
                   AND lifecycle_state IN ('active', 'shadow')
                   AND (?1 IS NOT NULL OR is_external = 0)
                   AND (?1 IS NULL OR did != ?1)
                 ORDER BY (lifecycle_state = 'active') DESC, created_at DESC
                 LIMIT ?2",
            ) {
                Ok(s) => s,
                Err(_) => return Ok(vec![]),
            };
            let rows = stmt
                .query_map(params![viewer, limit], row_to_user)
                .ok()
                .map(|it| it.filter_map(Result::ok).collect::<Vec<_>>())
                .unwrap_or_default();
            Ok(rows
                .iter()
                .map(|u| build_profile_basic(conn, &config, u, viewer.as_deref()))
                .collect())
        })
        .await?;

    Ok(Json(json!({ "actors": actors })))
}

pub fn parse_multi_param(raw: Option<&str>, key: &str) -> Vec<String> {
    let Some(qs) = raw else {
        return vec![];
    };
    qs.split('&')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            let dk = urlencoding::decode(k).ok()?;
            if dk == key || dk == format!("{key}[]") {
                urlencoding::decode(v).ok().map(|s| s.into_owned())
            } else {
                None
            }
        })
        .collect()
}

pub(crate) fn add_profile_details(
    conn: &Connection,
    cfg: &Config,
    did: &str,
    view: &mut crate::views::ProfileView,
) -> rusqlite::Result<()> {
    if let Some((_, profile)) = auxiliary::find(conn, did, "app.bsky.actor.profile", "self")? {
        for field in ["website", "pronouns", "pinnedPost"] {
            if let Some(value) = profile.get(field) {
                view.extra.insert(field.to_owned(), value.clone());
            }
        }
        let prefix = format!("at://{did}/app.bsky.actor.link/");
        let mut links = Vec::new();
        for link in super::post_features::object_array(&profile, "links").take(10) {
            let Some((uri, key)) = link["uri"]
                .as_str()
                .and_then(|uri| uri.strip_prefix(&prefix).map(|key| (uri, key)))
            else {
                continue;
            };
            let Some((cid, link_record)) = auxiliary::find(conn, did, "app.bsky.actor.link", key)?
            else {
                continue;
            };
            if link["cid"] != cid {
                continue;
            }
            let Some(url) = link_record["url"]
                .as_str()
                .filter(|url| url.starts_with("https://"))
            else {
                continue;
            };
            let mut link_view = json!({"uri": uri, "cid": cid, "url": url});
            if let Some(title) = link_record.get("title") {
                link_view["title"] = title.clone();
            }
            if let Some(icon) = super::post_features::local_image(
                conn,
                cfg,
                link_record.pointer("/icon/ref/$link"),
            )? {
                link_view["icon"] = json!(icon);
            }
            links.push(link_view);
        }
        if !links.is_empty() {
            view.extra.insert("links".to_owned(), json!(links));
        }
    }
    if let Some((cid, record)) = auxiliary::find(conn, did, "app.bsky.actor.status", "self")? {
        let mut status = json!({
            "uri": format!("at://{did}/app.bsky.actor.status/self"),
            "cid": cid, "status": record["status"], "record": record,
        });
        if let (Some(created_at), Some(duration)) = (
            record["createdAt"].as_str(),
            record["durationMinutes"].as_i64(),
        ) && let (Ok(created_at), Some(duration)) = (
            chrono::DateTime::parse_from_rfc3339(created_at),
            chrono::TimeDelta::try_minutes(duration),
        ) && let Some(expires_at) = created_at.checked_add_signed(duration)
        {
            status["isActive"] = json!(expires_at > chrono::Utc::now());
            status["expiresAt"] = json!(expires_at.to_rfc3339());
        }
        if let Some(embed) = super::post_features::external_view(conn, cfg, &record["embed"])? {
            status["embed"] = embed;
        }
        view.extra.insert("status".to_owned(), status);
    }
    Ok(())
}
