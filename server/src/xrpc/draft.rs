use super::{
    XrpcError, XrpcResult,
    pagination::{Page, next_cursor, sql_limit, time_key},
};
use crate::{auth::require_viewer_did, cid::next_tid, state::AppState};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    middleware,
    routing::{get, post},
};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

const MAX_DRAFTS: usize = 100;

pub(super) fn routes(state: &AppState) -> Router<AppState> {
    let writes = Router::new()
        .route("/xrpc/app.bsky.draft.createDraft", post(create_draft))
        .route("/xrpc/app.bsky.draft.updateDraft", post(update_draft))
        .route("/xrpc/app.bsky.draft.deleteDraft", post(delete_draft))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            crate::security::limit_write,
        ));
    writes.route("/xrpc/app.bsky.draft.getDrafts", get(get_drafts))
}

#[derive(Deserialize)]
struct DraftInput<T> {
    draft: T,
}

#[derive(Deserialize)]
struct DraftId {
    id: String,
}

#[derive(Deserialize)]
struct DraftWithId {
    id: String,
    draft: Value,
}

#[derive(Serialize)]
struct CreatedDraft {
    id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DraftView {
    id: String,
    draft: Value,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize)]
struct DraftPage {
    drafts: Vec<DraftView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<String>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 13
        && id.as_bytes()[0] <= b'b'
        && id
            .bytes()
            .all(|byte| b"234567abcdefghijklmnopqrstuvwxyz".contains(&byte))
}

fn validate_id(id: &str) -> XrpcResult<()> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(XrpcError::bad_request("Invalid draft ID"))
    }
}

fn serialize_draft(draft: &Value) -> XrpcResult<String> {
    let posts = draft
        .get("posts")
        .and_then(Value::as_array)
        .filter(|posts| (1..=100).contains(&posts.len()))
        .ok_or_else(|| XrpcError::bad_request("A draft must contain between 1 and 100 posts"))?;
    for post in posts {
        post.get("text")
            .and_then(Value::as_str)
            .filter(|text| text.len() <= 10_000 && text.graphemes(true).take(1001).count() <= 1000)
            .ok_or_else(|| {
                XrpcError::bad_request(
                    "Draft posts require text of at most 1000 graphemes and 10000 bytes",
                )
            })?;
    }
    // Preserve the client's embed, threadgate and local media fields on round-trip.
    Ok(draft.to_string())
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Nanos, true)
}

async fn create_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<DraftInput<Value>>,
) -> XrpcResult<Json<CreatedDraft>> {
    let user =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let draft = serialize_draft(&input.draft)?;
    let id = next_tid();
    let timestamp = now();
    state
        .db
        .write(move |conn| {
            let inserted = conn.execute(
                "INSERT INTO drafts(user_did, id, draft_json, created_at, updated_at)
                 SELECT ?1, ?2, ?3, ?4, ?4
                 WHERE (SELECT COUNT(*) FROM drafts WHERE user_did = ?1) < ?5",
                params![user, id, draft, timestamp, sql_limit(MAX_DRAFTS)],
            )?;
            if inserted == 0 {
                return Err(XrpcError::bad_request_with_code(
                    "DraftLimitReached",
                    "Delete a draft before creating another",
                ));
            }
            Ok(Json(CreatedDraft { id }))
        })
        .await
}

async fn get_drafts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(page): Query<Page>,
) -> XrpcResult<Json<DraftPage>> {
    let user =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let limit = Page::checked_limit(page.limit)?;
    state
        .db
        .read(move |conn| {
            let after = page
                .cursor
                .as_deref()
                .map(|cursor| {
                    cursor
                        .split_once('|')
                        .filter(|(time, id)| {
                            DateTime::parse_from_rfc3339(time).is_ok() && valid_id(id)
                        })
                        .ok_or_else(|| XrpcError::bad_request("Invalid draft cursor"))
                })
                .transpose()?;
            let mut stmt = conn.prepare(
                "SELECT id, draft_json, created_at, updated_at FROM drafts
                 WHERE user_did = ?1 AND (?3 IS NULL OR (updated_at, id) < (?3, ?4))
                 ORDER BY updated_at DESC, id DESC LIMIT ?2",
            )?;
            let rows = stmt
                .query_map(
                    params![
                        user,
                        sql_limit(limit + 1),
                        after.map(|a| a.0),
                        after.map(|a| a.1)
                    ],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    },
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let mut drafts = rows
                .into_iter()
                .map(|(id, draft, created_at, updated_at)| {
                    let draft = serde_json::from_str(&draft)
                        .map_err(|_| XrpcError::internal("Stored draft is invalid"))?;
                    Ok(DraftView {
                        id,
                        draft,
                        created_at,
                        updated_at,
                    })
                })
                .collect::<XrpcResult<Vec<_>>>()?;
            let cursor = next_cursor(&mut drafts, limit, |draft| {
                time_key(&draft.updated_at, &draft.id)
            });
            Ok(Json(DraftPage { drafts, cursor }))
        })
        .await
}

async fn update_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(DraftInput {
        draft: DraftWithId { id, draft },
    }): Json<DraftInput<DraftWithId>>,
) -> XrpcResult<StatusCode> {
    let user =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    validate_id(&id)?;
    let draft = serialize_draft(&draft)?;
    state
        .db
        .write(move |conn| {
            conn.execute(
                "UPDATE drafts SET draft_json = ?3, updated_at = ?4 WHERE user_did = ?1 AND id = ?2",
                params![user, id, draft, now()],
            )?;
            Ok(StatusCode::OK)
        })
        .await
}

async fn delete_draft(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<DraftId>,
) -> XrpcResult<StatusCode> {
    let user =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    validate_id(&input.id)?;
    state
        .db
        .write(move |conn| {
            conn.execute(
                "DELETE FROM drafts WHERE user_did = ?1 AND id = ?2",
                params![user, input.id],
            )?;
            Ok(StatusCode::OK)
        })
        .await
}
