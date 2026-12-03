use crate::{
    cid::cid_from_bytes,
    views::{get_user_by_actor, try_resolve_at_uri},
    xrpc::{
        XrpcError, XrpcResult,
        pagination::{Page, next_cursor, sql_limit},
        record_uri,
        repo::{ListQuery, validate_rkey},
    },
};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Copy)]
pub(in crate::xrpc) enum Collection {
    List,
    Item,
    Block,
    StarterPack,
    OptOut,
}

impl Collection {
    pub(in crate::xrpc) fn from_nsid(nsid: &str) -> Option<Self> {
        Some(match nsid {
            "app.bsky.graph.list" => Self::List,
            "app.bsky.graph.listitem" => Self::Item,
            "app.bsky.graph.listblock" => Self::Block,
            "app.bsky.graph.starterpack" => Self::StarterPack,
            "app.bsky.graph.referencelistoptout" => Self::OptOut,
            _ => return None,
        })
    }

    fn nsid(self) -> &'static str {
        match self {
            Self::List => "app.bsky.graph.list",
            Self::Item => "app.bsky.graph.listitem",
            Self::Block => "app.bsky.graph.listblock",
            Self::StarterPack => "app.bsky.graph.starterpack",
            Self::OptOut => "app.bsky.graph.referencelistoptout",
        }
    }

    pub(super) fn table(self) -> &'static str {
        match self {
            Self::List => "actor_lists",
            Self::Item => "list_items",
            Self::Block => "list_blocks",
            Self::StarterPack => "starter_packs",
            Self::OptOut => "reference_list_opt_outs",
        }
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
pub(in crate::xrpc) enum ListPurpose {
    #[serde(rename = "app.bsky.graph.defs#curatelist")]
    Curation,
    #[serde(rename = "app.bsky.graph.defs#modlist")]
    Moderation,
    #[serde(rename = "app.bsky.graph.defs#referencelist")]
    Reference,
}

impl ListPurpose {
    pub(super) fn nsid(self) -> &'static str {
        match self {
            Self::Curation => "app.bsky.graph.defs#curatelist",
            Self::Moderation => "app.bsky.graph.defs#modlist",
            Self::Reference => "app.bsky.graph.defs#referencelist",
        }
    }
}

pub(in crate::xrpc) struct GraphRecord {
    pub(in crate::xrpc) uri: String,
    pub(super) owner_did: String,
    rkey: String,
    pub(super) cid: String,
    pub(super) value: Value,
    pub(super) indexed_at: String,
}

impl GraphRecord {
    pub(super) const COLUMNS: &'static str = "uri, owner_did, rkey, cid, record_json, indexed_at";

    pub(super) fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        let record_json: String = row.get(4)?;
        let value = serde_json::from_str(&record_json).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(4, Type::Text, Box::new(error))
        })?;
        Ok(Self {
            uri: row.get(0)?,
            owner_did: row.get(1)?,
            rkey: row.get(2)?,
            cid: row.get(3)?,
            value,
            indexed_at: row.get(5)?,
        })
    }

    fn view(&self) -> Value {
        json!({ "uri": self.uri, "cid": self.cid, "value": self.value })
    }

    pub(super) fn find(
        conn: &Connection,
        kind: Collection,
        uri: &str,
    ) -> rusqlite::Result<Option<Self>> {
        let sql = format!(
            "SELECT {} FROM {} WHERE uri = ?1",
            Self::COLUMNS,
            kind.table()
        );
        conn.prepare_cached(&sql)?
            .query_row([uri], Self::read)
            .optional()
    }
}

pub(in crate::xrpc) fn require_list(
    conn: &Connection,
    uri: &str,
    purpose: Option<ListPurpose>,
) -> XrpcResult<GraphRecord> {
    let uri = collection_uri(conn, uri, Collection::List)?;
    let Some(list) = GraphRecord::find(conn, Collection::List, &uri)? else {
        return Err(XrpcError::not_found("List not found"));
    };
    if purpose.is_some_and(|purpose| list.value["purpose"] != purpose.nsid()) {
        return Err(XrpcError::bad_request("List has a different purpose"));
    }
    Ok(list)
}

pub(super) fn collection_uri(conn: &Connection, uri: &str, kind: Collection) -> XrpcResult<String> {
    if record_uri::collection(uri)? != kind.nsid() {
        return Err(XrpcError::bad_request(format!(
            "Expected a {} record URI",
            kind.nsid()
        )));
    }
    Ok(try_resolve_at_uri(conn, uri)?)
}

#[derive(Clone, Copy)]
pub(in crate::xrpc) enum WriteMode {
    Create,
    Put,
}

impl Collection {
    pub(in crate::xrpc) fn write(
        self,
        conn: &Connection,
        owner: &str,
        rkey: &str,
        mut record: Value,
        created_at: String,
        mode: WriteMode,
    ) -> XrpcResult<(String, String)> {
        let object = record
            .as_object_mut()
            .ok_or_else(|| XrpcError::bad_request("Expected a record object"))?;
        let kind = object.entry("$type").or_insert_with(|| json!(self.nsid()));
        if *kind != self.nsid() {
            return Err(XrpcError::bad_request(
                "Record type does not match collection",
            ));
        }
        let timestamp = object.entry("createdAt").or_insert(Value::Null);
        if timestamp.is_null() {
            *timestamp = json!(created_at);
        }

        match self {
            Self::List => {
                name_and_description(&record, 64)?;
                serde_json::from_value::<ListPurpose>(record["purpose"].clone())
                    .map_err(|_| XrpcError::bad_request("Invalid list purpose"))?;
                if let Some(avatar) = record.get("avatar") {
                    let cid = avatar
                        .pointer("/ref/$link")
                        .and_then(Value::as_str)
                        .ok_or_else(|| XrpcError::bad_request("Invalid list avatar"))?;
                    let exists: bool = conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM blobs WHERE cid = ?1
                            AND mime_type IN ('image/jpeg', 'image/png') AND size <= 1000000)",
                        [cid],
                        |row| row.get(0),
                    )?;
                    if !exists {
                        return Err(XrpcError::bad_request(
                            "List avatar must be a local PNG or JPEG up to 1 MB",
                        ));
                    }
                }
            }
            Self::Item | Self::StarterPack => {
                let raw = required_string(&record, "list")?;
                let list = require_list(conn, raw, None)?;
                if list.owner_did != owner {
                    return Err(XrpcError::bad_request("List belongs to a different repo"));
                }
                record["list"] = json!(list.uri);
                if matches!(self, Self::Item) {
                    let raw = required_string(&record, "subject")?;
                    let subject = if record_uri::valid_did(raw) {
                        get_user_by_actor(conn, raw)?
                    } else {
                        None
                    };
                    let subject = subject
                        .ok_or_else(|| XrpcError::bad_request("Unknown list subject DID"))?;
                    record["subject"] = json!(subject.did);
                } else {
                    name_and_description(&record, 500)?;
                    if let Some(feeds) = record.get("feeds") {
                        let feeds = feeds
                            .as_array()
                            .filter(|feeds| feeds.len() <= 3)
                            .ok_or_else(|| {
                                XrpcError::bad_request(
                                    "A starter pack can contain up to three feeds",
                                )
                            })?;
                        for feed in feeds {
                            let uri = required_string(feed, "uri")?;
                            if record_uri::collection(uri)? != "app.bsky.feed.generator" {
                                return Err(XrpcError::bad_request(
                                    "Expected a feed generator URI",
                                ));
                            }
                        }
                    }
                }
            }
            Self::Block | Self::OptOut => {
                let purpose = match self {
                    Self::Block => ListPurpose::Moderation,
                    _ => ListPurpose::Reference,
                };
                let list = require_list(conn, required_string(&record, "subject")?, Some(purpose))?;
                record["subject"] = json!(list.uri);
            }
        }

        let uri = format!("at://{owner}/{}/{rkey}", self.nsid());
        let record_json = record.to_string();
        let cid = cid_from_bytes(record_json.as_bytes());
        let conflict = match mode {
            WriteMode::Create => "DO NOTHING",
            WriteMode::Put => {
                "DO UPDATE SET cid = excluded.cid, record_json = excluded.record_json"
            }
        };
        let rows = conn
            .prepare_cached(&format!(
                "INSERT INTO {}(uri, owner_did, rkey, cid, record_json, indexed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(uri) {conflict}",
                self.table()
            ))?
            .execute(params![
                uri,
                owner,
                rkey,
                cid,
                record_json,
                Utc::now().to_rfc3339()
            ])?;
        if rows == 0 {
            return Err(XrpcError::bad_request("Record key already exists"));
        }
        Ok((uri, cid))
    }

    pub(in crate::xrpc) fn delete(
        self,
        conn: &Connection,
        owner: &str,
        rkey: &str,
    ) -> XrpcResult<()> {
        conn.prepare_cached(&format!(
            "DELETE FROM {} WHERE owner_did = ?1 AND rkey = ?2",
            self.table()
        ))?
        .execute(params![owner, rkey])?;
        Ok(())
    }

    pub(in crate::xrpc) fn get(
        self,
        conn: &Connection,
        repo: &str,
        rkey: &str,
    ) -> XrpcResult<Value> {
        validate_rkey(rkey).map_err(XrpcError::bad_request)?;
        let owner =
            get_user_by_actor(conn, repo)?.ok_or_else(|| XrpcError::not_found("Repo not found"))?;
        let uri = format!("at://{}/{}/{rkey}", owner.did, self.nsid());
        GraphRecord::find(conn, self, &uri)?
            .map(|record| record.view())
            .ok_or_else(|| XrpcError::not_found("Record not found"))
    }

    pub(in crate::xrpc) fn list(self, conn: &Connection, query: ListQuery) -> XrpcResult<Value> {
        let limit = Page::checked_limit(query.limit)?;
        if let Some(cursor) = &query.cursor {
            validate_rkey(cursor).map_err(XrpcError::bad_request)?;
        }
        let owner = get_user_by_actor(conn, &query.repo)?
            .ok_or_else(|| XrpcError::not_found("Repo not found"))?;
        let (operator, order) = if query.reverse {
            (">", "ASC")
        } else {
            ("<", "DESC")
        };
        let sql = format!(
            "SELECT {} FROM {} WHERE owner_did = ?1 AND (?2 IS NULL OR rkey {operator} ?2)
             ORDER BY rkey {order} LIMIT ?3",
            GraphRecord::COLUMNS,
            self.table()
        );
        let mut rows = conn
            .prepare_cached(&sql)?
            .query_map(
                params![owner.did, query.cursor, sql_limit(limit + 1)],
                GraphRecord::read,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let cursor = next_cursor(&mut rows, limit, |row| row.rkey.clone());
        Ok(page_result(
            "records",
            rows.iter().map(GraphRecord::view).collect(),
            cursor,
        ))
    }
}

fn required_string<'a>(record: &'a Value, name: &str) -> XrpcResult<&'a str> {
    record[name]
        .as_str()
        .ok_or_else(|| XrpcError::bad_request(format!("Expected string field {name}")))
}

fn name_and_description(record: &Value, max_name: usize) -> XrpcResult<()> {
    let name = required_string(record, "name")?;
    if name.trim().is_empty() || name.len() > max_name {
        return Err(XrpcError::bad_request(format!(
            "Name must be between 1 and {max_name} bytes"
        )));
    }
    if let Some(description) = record.get("description")
        && !description.as_str().is_some_and(|text| text.len() <= 3000)
    {
        return Err(XrpcError::bad_request(
            "Description is too long or is not a string",
        ));
    }
    Ok(())
}

pub(super) fn page_result<T: Serialize>(key: &str, items: Vec<T>, cursor: Option<String>) -> Value {
    let mut response = json!({ key: items });
    if let Some(cursor) = cursor {
        response["cursor"] = json!(cursor);
    }
    response
}
