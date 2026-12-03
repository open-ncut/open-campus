use super::{
    ArchiveRecords, MAX_CAR_BYTES, MAX_RECORD_BYTES, MAX_RECORDS, archive_too_large,
    codec::{Commit, MemoryBlocks, SignedCommit, block_cid, build_tree, encode_record},
};
use crate::xrpc::{XrpcError, XrpcResult, repo::validate_rkey};
use atrium_api::types::string::{Did, Nsid, Tid};
use atrium_repo::{Cid, blockstore::DAG_CBOR};
use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
use ipld_core::ipld::Ipld;
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const CID_BYTES: usize = 36;
const MAX_BLOCKS: usize = MAX_RECORDS * 3;
const MAX_MST_DEPTH: usize = 128;
const MAX_NODE_ENTRIES: usize = 1_024;

#[derive(Deserialize)]
struct Header {
    version: u64,
    roots: Vec<Cid>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IncomingCommit {
    did: Did,
    version: u8,
    data: Cid,
    rev: Tid,
    prev: Option<Cid>,
    #[serde(with = "serde_bytes")]
    sig: Vec<u8>,
}

#[derive(Deserialize)]
struct Node {
    #[serde(rename = "l")]
    left: Option<Cid>,
    #[serde(rename = "e")]
    leaves: Vec<Leaf>,
}

#[derive(Deserialize)]
struct Leaf {
    #[serde(rename = "p")]
    prefix: usize,
    #[serde(rename = "k", with = "serde_bytes")]
    suffix: Vec<u8>,
    #[serde(rename = "v")]
    value: Cid,
    #[serde(rename = "t")]
    right: Option<Cid>,
}

pub(super) async fn verify(
    mut data: &[u8],
    did: &Did,
    key: &VerifyingKey,
) -> XrpcResult<ArchiveRecords> {
    let header: Header = from_cbor(take_section(&mut data, 4 * 1024)?)?;
    let root = header.roots.first().ok_or_else(invalid_car)?;
    if header.version != 1 {
        return Err(invalid_car());
    }
    let mut blocks = HashMap::new();
    for _ in 0..MAX_BLOCKS {
        if data.is_empty() {
            break;
        }
        let section = take_section(&mut data, MAX_RECORD_BYTES + CID_BYTES)?;
        let (cid, contents) = section
            .split_at_checked(CID_BYTES)
            .ok_or_else(invalid_car)?;
        let codec = match cid[1] {
            0x55 => 0x55,
            0x71 => DAG_CBOR,
            _ => return Err(invalid_car()),
        };
        let expected = block_cid(codec, contents);
        if cid != expected.to_bytes() {
            return Err(invalid_car());
        }
        // Repository links must refer to DAG-CBOR. Supplemental blob blocks are not
        // part of the repository and are never written into local blob storage.
        if codec == DAG_CBOR {
            blocks.insert(expected, contents);
        }
    }
    if !data.is_empty() {
        return Err(archive_too_large());
    }

    let root_block = blocks.get(root).ok_or_else(invalid_car)?;
    let commit: IncomingCommit = from_cbor(root_block)?;
    if &commit.did != did || commit.version != 3 || commit.prev.is_some() {
        return Err(invalid_car());
    }
    let unsigned = Commit {
        did,
        version: commit.version,
        data: commit.data,
        rev: commit.rev,
        prev: None,
    };
    let signature = Signature::from_slice(&commit.sig).map_err(|_| invalid_car())?;
    let unsigned_bytes = serde_ipld_dagcbor::to_vec(&unsigned).map_err(|_| invalid_car())?;
    if signature.normalize_s() != signature || key.verify(&unsigned_bytes, &signature).is_err() {
        return Err(invalid_car());
    }
    let canonical_commit = serde_ipld_dagcbor::to_vec(&SignedCommit {
        commit: unsigned,
        sig: &commit.sig,
    })
    .map_err(|_| invalid_car())?;
    if canonical_commit != *root_block {
        return Err(invalid_car());
    }

    let mut tree = TreeReader {
        blocks,
        visited_nodes: HashSet::new(),
        keys: Vec::new(),
        record_bytes: 0,
    };
    tree.visit(commit.data, 0)?;
    let mut canonical = MemoryBlocks::default();
    if build_tree(&mut canonical, tree.keys.iter().cloned()).await? != commit.data {
        return Err(invalid_car());
    }
    Ok(tree
        .keys
        .into_iter()
        .map(|(path, cid)| (path, tree.blocks[&cid].to_vec()))
        .collect())
}

struct TreeReader<'a> {
    blocks: HashMap<Cid, &'a [u8]>,
    visited_nodes: HashSet<Cid>,
    keys: Vec<(String, Cid)>,
    record_bytes: usize,
}

impl TreeReader<'_> {
    fn visit(&mut self, cid: Cid, depth: usize) -> XrpcResult<()> {
        if depth > MAX_MST_DEPTH || !self.visited_nodes.insert(cid) {
            return Err(invalid_car());
        }
        let node: Node = from_cbor(self.blocks.get(&cid).ok_or_else(invalid_car)?)?;
        if node.leaves.len() > MAX_NODE_ENTRIES {
            return Err(archive_too_large());
        }
        if let Some(left) = node.left {
            self.visit(left, depth + 1)?;
        }
        let mut previous = String::new();
        for leaf in node.leaves {
            let prefix = previous.get(..leaf.prefix).ok_or_else(invalid_car)?;
            let suffix = std::str::from_utf8(&leaf.suffix).map_err(|_| invalid_car())?;
            let key = format!("{prefix}{suffix}");
            let (collection, rkey) = key.split_once('/').ok_or_else(invalid_car)?;
            collection.parse::<Nsid>().map_err(|_| invalid_car())?;
            validate_rkey(rkey).map_err(|_| invalid_car())?;
            if self.keys.last().is_some_and(|(last, _)| last >= &key) {
                return Err(invalid_car());
            }
            let value = self.blocks.get(&leaf.value).ok_or_else(invalid_car)?;
            self.record_bytes += key.len() + value.len();
            if self.record_bytes > MAX_CAR_BYTES || self.keys.len() == MAX_RECORDS {
                return Err(archive_too_large());
            }
            self.keys.push((key.clone(), leaf.value));
            previous = key;
            if let Some(right) = leaf.right {
                self.visit(right, depth + 1)?;
            }
        }
        Ok(())
    }
}

pub(super) fn decode_record(encoded: &[u8], collection: &str) -> XrpcResult<Value> {
    let value = from_ipld(from_cbor(encoded)?)?;
    if value.get("$type").and_then(Value::as_str) != Some(collection)
        || encode_record(&value).map_err(|_| invalid_car())? != encoded
    {
        return Err(invalid_car());
    }
    Ok(value)
}

fn from_ipld(value: Ipld) -> XrpcResult<Value> {
    Ok(match value {
        Ipld::Null => Value::Null,
        Ipld::Bool(value) => Value::Bool(value),
        Ipld::Integer(value) => Value::from(i64::try_from(value).map_err(|_| invalid_car())?),
        Ipld::Float(_) => return Err(invalid_car()),
        Ipld::String(value) => Value::String(value),
        Ipld::List(values) => Value::Array(
            values
                .into_iter()
                .map(from_ipld)
                .collect::<XrpcResult<_>>()?,
        ),
        Ipld::Map(values) => Value::Object(
            values
                .into_iter()
                .map(|(key, value)| Ok((key, from_ipld(value)?)))
                .collect::<XrpcResult<_>>()?,
        ),
        Ipld::Bytes(value) => json!({"$bytes": STANDARD_NO_PAD.encode(value)}),
        Ipld::Link(value) => json!({"$link": value.to_string()}),
    })
}

fn from_cbor<T: DeserializeOwned>(bytes: &[u8]) -> XrpcResult<T> {
    serde_ipld_dagcbor::from_slice(bytes).map_err(|_| invalid_car())
}

fn take_section<'a>(rest: &mut &'a [u8], limit: usize) -> XrpcResult<&'a [u8]> {
    let (size, tail) = unsigned_varint::decode::usize(rest).map_err(|_| invalid_car())?;
    if size == 0 || size > limit {
        return Err(invalid_car());
    }
    let (section, tail) = tail.split_at_checked(size).ok_or_else(invalid_car)?;
    *rest = tail;
    Ok(section)
}

fn invalid_car() -> XrpcError {
    XrpcError::bad_request_with_code(
        "InvalidRepo",
        "Invalid or incorrectly signed repository archive",
    )
}
