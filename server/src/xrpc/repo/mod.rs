mod blocks;
mod car;
mod media;
mod records;
mod writes;

pub(super) use car::routes;
pub use media::upload_blob;
use media::{blob_ref_from_url, post_embed};
use records::Interaction;
pub(super) use records::{ListQuery, describe_repo, list_records_page, require_repo};
pub use writes::{
    ApplyWriteOp, ApplyWritesInput, CreateRecordInput, DeleteRecordInput, PutRecordInput,
    apply_writes, create_record, delete_record, put_record,
};
pub(in crate::xrpc::repo) use writes::{perform_create_record, perform_put_record};

use super::{auxiliary, graph::GraphCollection, post_features, verification};
use crate::auth::{Claims, require_viewer_claims};
use crate::cid::cid_from_bytes;
use crate::state::AppState;
use crate::views::get_post_by_uri;
use crate::xrpc::{XrpcError, XrpcResult};
use axum::{
    Json,
    extract::{Query, State},
    http::HeaderMap,
};
use serde::Deserialize;
use serde_json::{Value, json};

async fn verify_repo_owner(state: &AppState, repo: &str, viewer_did: &str) -> XrpcResult<()> {
    if repo == viewer_did {
        return Ok(());
    }
    let repo = repo.to_owned();
    let resolved = state
        .db
        .read(move |conn| Ok(crate::views::get_user_by_actor(conn, &repo)?))
        .await?
        .is_some_and(|u| u.did == viewer_did);
    if resolved {
        return Ok(());
    }
    Err(XrpcError::bad_request(
        "Repo does not match authenticated user",
    ))
}

async fn repo_write_tx<T, F>(
    state: &AppState,
    headers: &HeaderMap,
    repo: &str,
    work: F,
) -> XrpcResult<T>
where
    T: Send + 'static,
    F: FnOnce(&rusqlite::Transaction<'_>, &crate::config::Config, &Claims) -> XrpcResult<T>
        + Send
        + 'static,
{
    let claims = require_viewer_claims(headers, &state.config.jwt_secret)
        .map_err(XrpcError::unauthorized)?;
    verify_repo_owner(state, repo, &claims.sub).await?;
    let cfg = state.config.clone();
    state
        .db
        .write(move |conn| {
            let tx = conn.transaction()?;
            let result = work(&tx, &cfg, &claims)?;
            tx.commit()?;
            Ok(result)
        })
        .await
}

pub(super) fn validate_rkey(rkey: &str) -> Result<(), &'static str> {
    if rkey.is_empty() || rkey.len() > 512 {
        return Err("Invalid rkey length");
    }
    if rkey == "." || rkey == ".." {
        return Err("Invalid rkey");
    }
    if !rkey
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'~' | b'-'))
    {
        return Err("Invalid rkey characters");
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
pub struct GetRecordQuery {
    pub repo: String,
    pub collection: String,
    pub rkey: String,
    pub cid: Option<String>,
}

pub async fn get_record(
    State(state): State<AppState>,
    Query(q): Query<GetRecordQuery>,
) -> XrpcResult<Json<Value>> {
    let public_url = state.config.public_url.clone();
    state
        .db
        .read(move |conn| {
            let result = read_record(conn, &public_url, &q).map_err(|mut error| {
                if error.status == axum::http::StatusCode::NOT_FOUND {
                    error.error = "RecordNotFound".into();
                }
                error
            })?;
            if let Some(cid) = &q.cid
                && result["cid"].as_str() != Some(cid)
            {
                return Err(XrpcError::new(
                    axum::http::StatusCode::NOT_FOUND,
                    "RecordNotFound",
                    "Record version not found",
                ));
            }
            Ok(Json(result))
        })
        .await
}

fn read_record(
    conn: &rusqlite::Connection,
    public_url: &str,
    q: &GetRecordQuery,
) -> XrpcResult<Value> {
    validate_rkey(&q.rkey).map_err(XrpcError::bad_request)?;
    if let Some(collection) = GraphCollection::from_nsid(&q.collection) {
        return collection.get(conn, &q.repo, &q.rkey);
    }
    if q.collection == blocks::COLLECTION {
        return blocks::get(conn, &q.repo, &q.rkey);
    }
    if q.collection == verification::COLLECTION
        || q.collection == crate::labels::LABELER_SERVICE_COLLECTION
        || auxiliary::supports(&q.collection)
    {
        return auxiliary::get(conn, &q.repo, &q.collection, &q.rkey);
    }
    match q.collection.as_str() {
        "app.bsky.actor.profile" => return read_profile_record(conn, public_url, q),
        "app.bsky.feed.post" => return read_post_record(conn, q),
        _ => {}
    }
    if let Some(relation) = Interaction::for_collection(&q.collection) {
        return relation.record(conn, &q.repo, &q.collection, &q.rkey);
    }

    Err(XrpcError::not_found("Record not found"))
}

fn read_profile_record(
    conn: &rusqlite::Connection,
    public_url: &str,
    q: &GetRecordQuery,
) -> XrpcResult<Value> {
    let user = crate::views::get_user_by_actor(conn, &q.repo)
        .map_err(|e| XrpcError::internal(e.to_string()))?
        .ok_or_else(|| XrpcError::not_found("Profile not found"))?;

    if q.rkey != "self" {
        return Err(XrpcError::not_found("Profile not found"));
    }
    if let Some((cid, value)) = auxiliary::find(conn, &user.did, &q.collection, &q.rkey)? {
        return Ok(
            json!({"uri": format!("at://{}/{}/{}", user.did, q.collection, q.rkey),
                "cid": cid, "value": value}),
        );
    }

    let mut value = json!({
        "$type": "app.bsky.actor.profile",
    });
    if let Some(dn) = &user.display_name {
        value["displayName"] = json!(dn);
    }
    if let Some(desc) = crate::views::sanitize_profile_description(user.description.as_deref()) {
        value["description"] = json!(desc);
    }
    if let Some(avatar_url) = &user.avatar_url
        && let Some(blob_ref) = blob_ref_from_url(conn, public_url, avatar_url)
    {
        value["avatar"] = blob_ref;
    }
    if let Some(banner_url) = &user.banner_url
        && let Some(blob_ref) = blob_ref_from_url(conn, public_url, banner_url)
    {
        value["banner"] = blob_ref;
    }

    let uri = format!("at://{}/app.bsky.actor.profile/{}", user.did, q.rkey);
    let cid = cid_from_bytes(&serde_json::to_vec(&value).unwrap_or_default());
    Ok(json!({"uri": uri, "cid": cid, "value": value}))
}

fn read_post_record(conn: &rusqlite::Connection, q: &GetRecordQuery) -> XrpcResult<Value> {
    let uri = format!("at://{}/app.bsky.feed.post/{}", q.repo, q.rkey);
    let post = get_post_by_uri(conn, &uri)
        .map_err(|e| XrpcError::internal(e.to_string()))?
        .ok_or_else(|| XrpcError::not_found("Post not found"))?;

    if let Some(value) = post_features::stored_record(conn, &post.uri)? {
        return Ok(json!({"uri": post.uri, "cid": post.cid, "value": value}));
    }
    let mut value = json!({
        "$type": "app.bsky.feed.post",
        "text": post.text,
        "createdAt": post.created_at
    });
    if let Some(facets_str) = &post.facets_json
        && let Ok(facets_val) = serde_json::from_str::<Value>(facets_str)
    {
        value["facets"] = facets_val;
    }
    if let (Some(root_uri), Some(root_cid), Some(parent_uri), Some(parent_cid)) = (
        &post.reply_root_uri,
        &post.reply_root_cid,
        &post.reply_parent_uri,
        &post.reply_parent_cid,
    ) {
        value["reply"] = json!({
            "root": { "uri": root_uri, "cid": root_cid },
            "parent": { "uri": parent_uri, "cid": parent_cid }
        });
    }

    if let Some(embed) = post_embed(conn, &post.images_json, post.embed_json.as_deref()) {
        value["embed"] = embed;
    }

    Ok(json!({"uri": post.uri, "cid": post.cid, "value": value}))
}

pub(super) async fn list_records(
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> XrpcResult<Json<Value>> {
    let public_url = state.config.public_url.clone();
    state
        .db
        .read(move |conn| list_records_in(conn, &public_url, q).map(Json))
        .await
}

fn list_records_in(
    conn: &rusqlite::Connection,
    public_url: &str,
    q: ListQuery,
) -> XrpcResult<Value> {
    if let Some(collection) = GraphCollection::from_nsid(&q.collection) {
        return collection.list(conn, q);
    }
    if q.collection == blocks::COLLECTION {
        return blocks::list(conn, q);
    }
    if q.collection == verification::COLLECTION
        || q.collection == crate::labels::LABELER_SERVICE_COLLECTION
        || auxiliary::supports(&q.collection)
    {
        return auxiliary::list(conn, q);
    }
    records::list(conn, public_url, q)
}
