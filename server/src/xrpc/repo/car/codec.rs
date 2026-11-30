use super::{ArchiveRecords, MAX_CAR_BYTES, archive_too_large, invalid_record};
use crate::xrpc::{XrpcError, XrpcResult};
use atrium_api::types::string::{Did, Tid};
use atrium_repo::{
    Cid, Multihash, Repository,
    blockstore::{self, AsyncBlockStoreRead, AsyncBlockStoreWrite, CarStore, DAG_CBOR, SHA2_256},
    mst::Tree,
};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use ipld_core::ipld::Ipld;
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, hash_map::Entry},
    io::Cursor,
};

const MAX_WORKING_BYTES: usize = MAX_CAR_BYTES * 2;

#[derive(Serialize)]
pub(super) struct Commit<'a> {
    pub(super) did: &'a Did,
    pub(super) version: u8,
    pub(super) data: Cid,
    pub(super) rev: Tid,
    pub(super) prev: Option<Cid>,
}

#[derive(Serialize)]
pub(super) struct SignedCommit<'a> {
    #[serde(flatten)]
    pub(super) commit: Commit<'a>,
    #[serde(with = "serde_bytes")]
    pub(super) sig: &'a [u8],
}

pub(super) async fn export(
    did: Did,
    key: SigningKey,
    rev: Tid,
    records: ArchiveRecords,
) -> XrpcResult<Vec<u8>> {
    let mut blocks = MemoryBlocks::default();
    let mut entries = Vec::with_capacity(records.len());
    for (path, bytes) in records {
        let cid = blocks
            .insert(DAG_CBOR, bytes)
            .map_err(|_| archive_too_large())?;
        entries.push((path, cid));
    }
    let commit = Commit {
        did: &did,
        version: 3,
        data: build_tree(&mut blocks, entries).await?,
        rev,
        prev: None,
    };
    let unsigned = serde_ipld_dagcbor::to_vec(&commit).map_err(encode_error)?;
    let sig: Signature = key.try_sign(&unsigned).map_err(encode_error)?;
    let sig = sig.normalize_s().unwrap_or(sig).to_bytes();
    let bytes =
        serde_ipld_dagcbor::to_vec(&SignedCommit { commit, sig: &sig }).map_err(encode_error)?;
    let root = blocks
        .insert(DAG_CBOR, bytes)
        .map_err(|_| archive_too_large())?;
    let entries = {
        let mut repo = Repository::open(&mut blocks, root)
            .await
            .map_err(encode_error)?;
        repo.export()
            .await
            .map_err(encode_error)?
            .collect::<Vec<_>>()
    };

    let mut archive = Cursor::new(Vec::new());
    let mut store = CarStore::create_with_roots(&mut archive, [root])
        .await
        .map_err(encode_error)?;
    for cid in entries {
        let block = blocks.blocks.get(&cid).ok_or_else(invalid_record)?;
        let written = store
            .write_block(DAG_CBOR, SHA2_256, block)
            .await
            .map_err(encode_error)?;
        if written != cid {
            return Err(invalid_record());
        }
    }
    let archive = archive.into_inner();
    if archive.len() > MAX_CAR_BYTES {
        return Err(archive_too_large());
    }
    Ok(archive)
}

pub(super) fn encode_record(value: &Value) -> XrpcResult<Vec<u8>> {
    serde_ipld_dagcbor::to_vec(&to_ipld(value)?).map_err(encode_error)
}

pub(super) async fn build_tree(
    blocks: &mut MemoryBlocks,
    entries: impl IntoIterator<Item = (String, Cid)>,
) -> XrpcResult<Cid> {
    let mut tree = Tree::create(blocks).await.map_err(encode_error)?;
    for (path, cid) in entries {
        tree.add(&path, cid).await.map_err(encode_error)?;
    }
    Ok(tree.root())
}

fn to_ipld(value: &Value) -> XrpcResult<Ipld> {
    Ok(match value {
        Value::Null => Ipld::Null,
        Value::Bool(value) => Ipld::Bool(*value),
        Value::Number(value) => Ipld::Integer(value.as_i64().ok_or_else(invalid_record)?.into()),
        Value::String(value) => Ipld::String(value.clone()),
        Value::Array(values) => Ipld::List(values.iter().map(to_ipld).collect::<Result<_, _>>()?),
        Value::Object(values) if values.len() == 1 && values.contains_key("$link") => {
            let link = values["$link"].as_str().ok_or_else(invalid_record)?;
            let cid: Cid = link.parse().map_err(|_| invalid_record())?;
            Ipld::Link(cid)
        }
        Value::Object(values) if values.len() == 1 && values.contains_key("$bytes") => {
            let bytes = values["$bytes"].as_str().ok_or_else(invalid_record)?;
            Ipld::Bytes(
                STANDARD_NO_PAD
                    .decode(bytes)
                    .or_else(|_| STANDARD.decode(bytes))
                    .map_err(|_| invalid_record())?,
            )
        }
        Value::Object(values) => Ipld::Map(
            values
                .iter()
                .map(|(key, value)| Ok((key.clone(), to_ipld(value)?)))
                .collect::<XrpcResult<_>>()?,
        ),
    })
}

#[derive(Default)]
pub(super) struct MemoryBlocks {
    blocks: HashMap<Cid, Vec<u8>>,
    bytes: usize,
}

impl MemoryBlocks {
    fn insert(&mut self, codec: u64, contents: Vec<u8>) -> Result<Cid, blockstore::Error> {
        let cid = block_cid(codec, &contents);
        if let Entry::Vacant(slot) = self.blocks.entry(cid) {
            let next = self.bytes + contents.len() + 128;
            if next > MAX_WORKING_BYTES {
                return Err(std::io::Error::other(
                    "Repository archive working set exceeds its byte limit",
                )
                .into());
            }
            self.bytes = next;
            slot.insert(contents);
        }
        Ok(cid)
    }
}

impl AsyncBlockStoreRead for MemoryBlocks {
    async fn read_block_into(
        &mut self,
        cid: Cid,
        contents: &mut Vec<u8>,
    ) -> Result<(), blockstore::Error> {
        let block = self
            .blocks
            .get(&cid)
            .ok_or(blockstore::Error::CidNotFound)?;
        contents.clear();
        contents.extend_from_slice(block);
        Ok(())
    }
}

impl AsyncBlockStoreWrite for MemoryBlocks {
    async fn write_block(
        &mut self,
        codec: u64,
        hash: u64,
        contents: &[u8],
    ) -> Result<Cid, blockstore::Error> {
        if hash != SHA2_256 {
            return Err(blockstore::Error::UnsupportedHash(hash));
        }
        self.insert(codec, contents.to_vec())
    }
}

pub(super) fn block_cid(codec: u64, contents: &[u8]) -> Cid {
    let digest = Sha256::digest(contents);
    Cid::new_v1(
        codec,
        Multihash::wrap(SHA2_256, &digest).expect("SHA-256 digest is 32 bytes"),
    )
}

fn encode_error(error: impl std::fmt::Display) -> XrpcError {
    tracing::error!(%error, "repository archive encoding failed");
    XrpcError::internal("Could not encode the repository archive")
}
