use super::{XrpcError, XrpcResult, cid_from_bytes, validate_rkey};
use crate::{
    views::get_user_by_actor,
    xrpc::{
        pagination::{Page, next_cursor, sql_limit},
        record_uri::valid_did,
    },
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) const COLLECTION: &str = "app.bsky.graph.block";

struct Block {
    uri: String,
    rkey: String,
    subject: String,
    created_at: String,
}

impl Block {
    fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            uri: row.get(0)?,
            rkey: row.get(1)?,
            subject: row.get(2)?,
            created_at: row.get(3)?,
        })
    }

    fn value(&self) -> Value {
        json!({"$type": COLLECTION, "subject": self.subject, "createdAt": self.created_at})
    }

    fn view(&self) -> Value {
        let value = self.value();
        json!({"uri": self.uri, "cid": cid_from_bytes(value.to_string().as_bytes()), "value": value})
    }
}

pub(super) fn create(
    conn: &Connection,
    owner: &str,
    uri: String,
    rkey: String,
    record: &Value,
    created_at: String,
) -> XrpcResult<(String, String)> {
    let did = record["subject"]
        .as_str()
        .filter(|s| valid_did(s))
        .ok_or_else(|| XrpcError::bad_request("Block subject must be a DID"))?;
    let subject = get_user_by_actor(conn, did)?
        .ok_or_else(|| XrpcError::bad_request("Unknown block subject"))?
        .did;
    if subject == owner {
        return Err(XrpcError::bad_request("Cannot block yourself"));
    }
    let block = Block {
        uri,
        rkey,
        subject,
        created_at,
    };
    let inserted = conn.execute(
        "INSERT INTO blocks(uri, rkey, blocker_did, blocked_did, created_at)
        VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO NOTHING",
        params![
            block.uri,
            block.rkey,
            owner,
            block.subject,
            block.created_at
        ],
    )?;
    if inserted == 0 {
        return Err(XrpcError::bad_request(
            "Block subject or record key already exists",
        ));
    }
    let cid = cid_from_bytes(block.value().to_string().as_bytes());
    Ok((block.uri, cid))
}

pub(super) fn get(conn: &Connection, repo: &str, rkey: &str) -> XrpcResult<Value> {
    let owner =
        get_user_by_actor(conn, repo)?.ok_or_else(|| XrpcError::not_found("Repo not found"))?;
    let uri = format!("at://{}/{COLLECTION}/{rkey}", owner.did);
    conn.query_row(
        "SELECT uri, rkey, blocked_did, created_at FROM blocks WHERE uri = ?1",
        [uri],
        Block::read,
    )
    .optional()?
    .map(|b| b.view())
    .ok_or_else(|| XrpcError::not_found("Block not found"))
}

#[derive(Deserialize)]
pub(in crate::xrpc) struct ListQuery {
    pub(in crate::xrpc) repo: String,
    pub(in crate::xrpc) collection: String,
    #[serde(default)]
    pub(in crate::xrpc) reverse: bool,
    pub(in crate::xrpc) limit: Option<usize>,
    pub(in crate::xrpc) cursor: Option<String>,
}

pub(super) fn list(conn: &Connection, query: ListQuery) -> XrpcResult<Value> {
    let limit = Page::checked_limit(query.limit)?;
    if let Some(key) = &query.cursor {
        validate_rkey(key).map_err(XrpcError::bad_request)?;
    }
    let owner = get_user_by_actor(conn, &query.repo)?
        .ok_or_else(|| XrpcError::not_found("Repo not found"))?;
    let (order, op) = if query.reverse {
        ("ASC", ">")
    } else {
        ("DESC", "<")
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT uri, rkey, blocked_did, created_at FROM blocks
        WHERE blocker_did = ?1 AND (?2 IS NULL OR rkey {op} ?2) ORDER BY rkey {order} LIMIT ?3"
    ))?;
    let mut rows = stmt
        .query_map(
            params![owner.did, query.cursor, sql_limit(limit + 1)],
            Block::read,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cursor = next_cursor(&mut rows, limit, |row| row.rkey.clone());
    let mut result = json!({"records": rows.iter().map(Block::view).collect::<Vec<_>>()});
    if let Some(cursor) = cursor {
        result["cursor"] = json!(cursor);
    }
    Ok(result)
}
