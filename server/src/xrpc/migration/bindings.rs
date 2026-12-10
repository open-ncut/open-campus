use super::{validate_external_uid, validate_platform};
use crate::auth::{require_primary_session_did, require_viewer_did};
use crate::labels::{emit_label, migrated_label_for_platform, negate_label};
use crate::state::AppState;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{Json, extract::State, http::HeaderMap};
use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub async fn list_bindings(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let viewer_did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    let cfg = state.config.clone();
    let bindings = state
        .db
        .read(move |conn| Ok(load_bindings(conn, &viewer_did, &cfg)?))
        .await?;
    Ok(Json(json!({ "bindings": bindings })))
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BindingView {
    platform: String,
    external_uid: String,
    shadow_did: String,
    claim_status: String,
    sync_mode: String,
    show_heritage_badge: bool,
    last_external_nickname: Option<String>,
    avatar: Option<String>,
    claimed_at: Option<String>,
}

fn load_bindings(
    conn: &rusqlite::Connection,
    viewer_did: &str,
    cfg: &crate::config::Config,
) -> rusqlite::Result<Vec<BindingView>> {
    let mut stmt = conn.prepare(
        "SELECT e.platform, e.external_uid, e.shadow_did, e.claim_status, e.sync_mode,
                e.show_heritage_badge,
                COALESCE(NULLIF(e.last_ext_nickname, ''), u.display_name) AS nickname,
                u.avatar_url AS avatar,
                e.claimed_at
         FROM external_identities e
         LEFT JOIN users u ON u.did = e.shadow_did
         WHERE e.owner_did = ?1
         ORDER BY e.claimed_at DESC",
    )?;
    stmt.query_map(params![viewer_did], |r| {
        let avatar: Option<String> = r.get(7)?;
        Ok(BindingView {
            platform: r.get(0)?,
            external_uid: r.get(1)?,
            shadow_did: r.get(2)?,
            claim_status: r.get(3)?,
            sync_mode: r.get(4)?,
            show_heritage_badge: r.get::<_, i64>(5)? != 0,
            last_external_nickname: r.get(6)?,
            avatar: avatar.as_deref().and_then(|raw| cfg.local_asset_url(raw)),
            claimed_at: r.get(8)?,
        })
    })?
    .collect()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSyncModeInput {
    pub platform: String,
    pub external_uid: String,
    pub sync_mode: Option<String>,
    pub show_heritage_badge: Option<bool>,
}

pub async fn update_sync_mode(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UpdateSyncModeInput>,
) -> XrpcResult<Json<Value>> {
    let viewer_did = require_primary_session_did(&headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    let platform = validate_platform(&body.platform)?;
    let external_uid = validate_external_uid(&body.external_uid)?;
    if let Some(ref mode) = body.sync_mode
        && !matches!(mode.as_str(), "mirror_to_owner" | "paused" | "opt_out")
    {
        return Err(XrpcError::bad_request(
            "syncMode must be mirror_to_owner, paused, or opt_out",
        ));
    }

    let now = Utc::now().to_rfc3339();
    let config = state.config.clone();
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let owns: bool = tx
                .query_row(
                    "SELECT 1 FROM external_identities
                     WHERE platform = ?1 AND external_uid = ?2 AND owner_did = ?3",
                    params![platform, external_uid, viewer_did],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);
            if !owns {
                return Err(XrpcError::not_found(
                    "External identity binding not found for current user",
                ));
            }
            if let Some(mode) = body.sync_mode.as_deref() {
                tx.execute(
                    "UPDATE external_identities SET sync_mode = ?1
                     WHERE platform = ?2 AND external_uid = ?3 AND owner_did = ?4",
                    params![mode, platform, external_uid, viewer_did],
                )?;
                let user_key = format!("{platform}:user:{external_uid}");
                if mode == "opt_out" {
                    tx.execute(
                        "INSERT OR REPLACE INTO suppressed_external_items (external_id, reason, actor_did, created_at)
                         VALUES (?1, 'user_opted_out', ?2, ?3)",
                        params![user_key, viewer_did, now],
                    )?;
                } else {
                    tx.execute(
                        "DELETE FROM suppressed_external_items WHERE external_id = ?1 AND actor_did = ?2",
                        params![user_key, viewer_did],
                    )?;
                }
            }
            if let Some(show_badge) = body.show_heritage_badge {
                tx.execute(
                    "UPDATE external_identities SET show_heritage_badge = ?1
                     WHERE platform = ?2 AND external_uid = ?3 AND owner_did = ?4",
                    params![i64::from(show_badge), platform, external_uid, viewer_did],
                )?;
                if let Some(lbl) = migrated_label_for_platform(platform) {
                    if show_badge {
                        emit_label(&tx, &config, &viewer_did, None, lbl)?;
                    } else {
                        negate_label(&tx, &config, &viewer_did, lbl)?;
                    }
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await?;

    Ok(Json(json!({ "ok": true })))
}
