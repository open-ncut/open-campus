use super::{
    XrpcError, XrpcResult,
    pagination::{Page, next_cursor, sql_limit},
};
use crate::{
    cid::cid_from_bytes,
    views::{get_post_by_uri, get_user_by_actor},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub(super) const THREADGATE: &str = "app.bsky.feed.threadgate";
pub(super) const POSTGATE: &str = "app.bsky.feed.postgate";
pub(super) const NOTIFICATION_DECLARATION: &str = "app.bsky.notification.declaration";

pub(super) fn supports(collection: &str) -> bool {
    matches!(
        collection,
        THREADGATE
            | POSTGATE
            | NOTIFICATION_DECLARATION
            | "chat.bsky.actor.declaration"
            | "app.bsky.actor.status"
            | "app.bsky.actor.link"
            | "app.bsky.actor.contentVisibilityDeclaration"
    )
}

pub(super) fn save(
    conn: &Connection,
    did: &str,
    collection: &str,
    rkey: &str,
    record: &Value,
    replace: bool,
) -> XrpcResult<(String, String)> {
    let uri = format!("at://{did}/{collection}/{rkey}");
    let mut value = record.clone();
    if !value.is_object() {
        return Err(XrpcError::bad_request("Expected a record object"));
    }
    value["$type"] = json!(collection);
    match collection {
        THREADGATE | POSTGATE => {
            let post_uri = format!("at://{did}/app.bsky.feed.post/{rkey}");
            // Old clients could omit the reference when the record key already identified the post.
            let target = record["post"].as_str().unwrap_or(&post_uri);
            if crate::views::try_resolve_at_uri(conn, target)? != post_uri
                || get_post_by_uri(conn, &post_uri)?.is_none()
            {
                return Err(XrpcError::bad_request(
                    "Gate must refer to a post in this repository with the same record key",
                ));
            }
            value["post"] = json!(post_uri);
            if value["createdAt"].is_null() {
                value["createdAt"] = json!(chrono::Utc::now().to_rfc3339());
            }
            if collection == THREADGATE {
                validate_array(&value, "allow", 5)?;
                validate_array(&value, "hiddenReplies", 300)?;
            } else {
                validate_array(&value, "embeddingRules", 5)?;
                validate_array(&value, "detachedEmbeddingUris", 50)?;
            }
        }
        "chat.bsky.actor.declaration" => super::chat::validate_declaration(rkey, record)?,
        NOTIFICATION_DECLARATION
            if rkey != "self"
                || !matches!(
                    record["allowSubscriptions"].as_str(),
                    Some("followers" | "mutuals" | "none")
                ) =>
        {
            return Err(XrpcError::bad_request("Invalid notification declaration"));
        }
        "app.bsky.actor.status"
            if rkey != "self"
                || record["status"].as_str().is_none()
                || record["createdAt"].as_str().is_none()
                || record
                    .get("durationMinutes")
                    .is_some_and(|v| !v.as_u64().is_some_and(|duration| duration > 0)) =>
        {
            return Err(XrpcError::bad_request("Invalid actor status"));
        }
        "app.bsky.actor.link"
            if !record["url"]
                .as_str()
                .is_some_and(|url| url.starts_with("https://")) =>
        {
            return Err(XrpcError::bad_request("Profile links require an HTTPS URL"));
        }
        _ => {}
    }
    let stored = value.to_string();
    let cid = cid_from_bytes(stored.as_bytes());
    let changed = conn.execute(
        "INSERT INTO aux_records(author_did, collection, rkey, cid, record_json)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(author_did, collection, rkey) DO UPDATE SET
             cid = excluded.cid, record_json = excluded.record_json WHERE ?6",
        params![did, collection, rkey, cid, stored, replace],
    )?;
    if changed == 0 {
        return Err(XrpcError::bad_request("Record already exists"));
    }
    Ok((uri, cid))
}

fn validate_array(record: &Value, key: &str, limit: usize) -> XrpcResult<()> {
    if let Some(value) = record.get(key)
        && !value.as_array().is_some_and(|array| array.len() <= limit)
    {
        return Err(XrpcError::bad_request(format!("Invalid {key}")));
    }
    Ok(())
}

pub(super) fn remove(
    conn: &Connection,
    did: &str,
    collection: &str,
    rkey: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM aux_records WHERE author_did = ?1 AND collection = ?2 AND rkey = ?3",
        params![did, collection, rkey],
    )?;
    Ok(())
}

pub(super) fn find(
    conn: &Connection,
    did: &str,
    collection: &str,
    rkey: &str,
) -> rusqlite::Result<Option<(String, Value)>> {
    conn.query_row(
        "SELECT cid, record_json FROM aux_records WHERE author_did = ?1 AND collection = ?2 AND rkey = ?3",
        params![did, collection, rkey],
        |r| Ok((r.get(0)?, parse_record(r.get_ref(1)?.as_str()?)?)),
    ).optional()
}

pub(super) fn parse_record(record: &str) -> rusqlite::Result<Value> {
    serde_json::from_str(record).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(err))
    })
}

pub(super) fn get(
    conn: &Connection,
    actor: &str,
    collection: &str,
    rkey: &str,
) -> XrpcResult<Value> {
    let owner =
        get_user_by_actor(conn, actor)?.ok_or_else(|| XrpcError::not_found("Repo not found"))?;
    let (cid, value) = find(conn, &owner.did, collection, rkey)?
        .ok_or_else(|| XrpcError::not_found("Record not found"))?;
    Ok(
        json!({"uri": format!("at://{}/{collection}/{rkey}", owner.did), "cid": cid, "value": value}),
    )
}

pub(super) fn list(conn: &Connection, query: super::repo::ListQuery) -> XrpcResult<Value> {
    let limit = Page::checked_limit(query.limit)?;
    let owner = get_user_by_actor(conn, &query.repo)?
        .ok_or_else(|| XrpcError::not_found("Repo not found"))?;
    let (op, order) = if query.reverse {
        (">", "ASC")
    } else {
        ("<", "DESC")
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT rkey, cid, record_json FROM aux_records WHERE author_did = ?1 AND collection = ?2
          AND (?3 IS NULL OR rkey {op} ?3) ORDER BY rkey {order} LIMIT ?4"
    ))?;
    let mut rows = stmt
        .query_map(
            params![
                owner.did,
                query.collection,
                query.cursor,
                sql_limit(limit + 1)
            ],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    parse_record(r.get_ref(2)?.as_str()?)?,
                ))
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cursor = next_cursor(&mut rows, limit, |row| row.0.clone());
    let records: Vec<_> = rows
        .into_iter()
        .map(|(key, cid, value)| {
            json!({
                "uri": format!("at://{}/{}/{key}", owner.did, query.collection),
                "cid": cid, "value": value,
            })
        })
        .collect();
    let mut response = json!({"records": records});
    if let Some(cursor) = cursor {
        response["cursor"] = json!(cursor);
    }
    Ok(response)
}
