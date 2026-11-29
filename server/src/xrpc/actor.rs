use crate::auth::{optional_viewer_did, require_viewer_did};
use crate::state::AppState;
use crate::views::{
    build_profile_basic, build_profile_detailed, default_preferences, get_user_by_actor,
    row_to_user,
};
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, RawQuery, State},
    http::HeaderMap,
};
use chrono::Utc;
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
    let profile = state.db.with_conn(|conn| {
        let user = get_user_by_actor(conn, &q.actor).ok()??;
        Some(build_profile_detailed(
            conn,
            &state.config,
            &user,
            viewer.as_deref(),
        ))
    });
    match profile {
        Some(p) => Ok(Json(p)),
        None => Err(XrpcError::not_found("Profile not found")),
    }
}

pub async fn get_profiles(
    State(state): State<AppState>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let actors = parse_multi_param(raw.as_deref(), "actors");

    let profiles: Vec<Value> = state.db.with_conn(|conn| {
        actors
            .iter()
            .filter_map(|a| {
                let user = get_user_by_actor(conn, a).ok()??;
                Some(build_profile_detailed(
                    conn,
                    &state.config,
                    &user,
                    viewer.as_deref(),
                ))
            })
            .collect()
    });

    Json(json!({ "profiles": profiles }))
}

pub async fn get_preferences(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    if let Some(did) = viewer {
        let stored: Option<String> = state.db.with_conn(|conn| {
            conn.query_row(
                "SELECT preferences_json FROM user_preferences WHERE user_did = ?1",
                params![did],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
        });
        if let Some(s) = stored
            && let Ok(val) = serde_json::from_str::<Value>(&s)
        {
            return Json(json!({ "preferences": val }));
        }
    }

    Json(json!({ "preferences": default_preferences(&state.config) }))
}

#[derive(Debug, Deserialize)]
pub struct PutPreferencesInput {
    pub preferences: Value,
}

pub async fn put_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PutPreferencesInput>,
) -> XrpcResult<Json<Value>> {
    let viewer =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let json_str = serde_json::to_string(&body.preferences).unwrap_or_else(|_| "[]".into());
    let now = Utc::now().to_rfc3339();

    state.db.with_conn(|conn| {
        let _ = conn.execute(
            "INSERT INTO user_preferences (user_did, preferences_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(user_did) DO UPDATE SET
               preferences_json = excluded.preferences_json,
               updated_at = excluded.updated_at",
            params![viewer, json_str, now],
        );
    });

    Ok(Json(json!({})))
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
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let term = q.q.or(q.term).unwrap_or_default();
    let trimmed = term.trim();
    if trimmed.is_empty() {
        return Json(json!({ "actors": [] }));
    }
    let escaped = trimmed
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("%{escaped}%");
    let limit = q.limit.unwrap_or(20).min(50) as i64;

    let actors: Vec<Value> = state.db.with_conn(|conn| {
        let mut stmt = match conn.prepare(
            "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at
             FROM users
             WHERE account_type != 'anonymous_mirror'
               AND lifecycle_state IN ('active', 'shadow')
               AND (handle LIKE ?1 ESCAPE '\\' OR display_name LIKE ?1 ESCAPE '\\')
             ORDER BY (lifecycle_state = 'active') DESC, created_at DESC
             LIMIT ?2",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = stmt
            .query_map(params![pattern, limit], row_to_user)
            .ok()
            .map(|it| it.filter_map(Result::ok).collect::<Vec<_>>())
            .unwrap_or_default();
        rows.iter()
            .map(|u| build_profile_basic(conn, &state.config, u, viewer.as_deref()))
            .collect()
    });

    Json(json!({ "actors": actors }))
}

#[derive(Debug, Deserialize)]
pub struct LimitQuery {
    pub limit: Option<usize>,
}

pub async fn get_suggestions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<LimitQuery>,
) -> Json<Value> {
    let viewer = optional_viewer_did(&headers, &state.config.jwt_secret);
    let limit = q.limit.unwrap_or(10).min(30) as i64;

    let actors: Vec<Value> = state.db.with_conn(|conn| {
        let mut stmt = match conn.prepare(
            "SELECT did, handle, email, display_name, description, avatar_url, banner_url, created_at
             FROM users
             WHERE account_type != 'anonymous_mirror'
               AND lifecycle_state IN ('active', 'shadow')
               AND (?1 IS NULL OR did != ?1)
             ORDER BY (lifecycle_state = 'active') DESC, created_at DESC
             LIMIT ?2",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = stmt
            .query_map(params![viewer, limit], row_to_user)
            .ok()
            .map(|it| it.filter_map(Result::ok).collect::<Vec<_>>())
            .unwrap_or_default();
        rows.iter()
            .map(|u| build_profile_basic(conn, &state.config, u, viewer.as_deref()))
            .collect()
    });

    Json(json!({ "actors": actors }))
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
