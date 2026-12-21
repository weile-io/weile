//! Nachrichten des Sync-Protokolls (JSON, Feld `t` nennt die Art).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use weile_core::{ChangePackage, SyncDigest, SyncObject};

use crate::hello::Hello;
use crate::pairing::PairMsg;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum Msg {
    Hello(Hello),
    Package(ChangePackage),
    Ack {
        covers: BTreeMap<String, i64>,
    },
    Want {
        objects: Vec<SyncObject>,
    },
    Objects(ChangePackage),
    DigestReq {
        bucket: Option<u8>,
    },
    DigestRoot(SyncDigest),
    DigestObjects {
        bucket: u8,
        objects: BTreeMap<String, String>,
    },
    AttReq {
        hash: String,
        offset: u64,
    },
    /// `data` ist base64.
    AttChunk {
        hash: String,
        offset: u64,
        total: u64,
        data: String,
    },
    AttMissing {
        hash: String,
    },
    SnapshotReq,
    SnapshotChunk {
        offset: u64,
        total: u64,
        data: String,
    },
    Pair(PairMsg),
    Bye,
    Error {
        code: String,
        message: String,
    },
}
