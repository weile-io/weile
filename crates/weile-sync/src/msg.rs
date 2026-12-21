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
    /// Bestätigt ein eingespieltes Paket. `vector` ist der eigene Versionsvektor direkt danach:
    /// Er zeigt der Gegenstelle auch, was hier noch nicht verschickt ist (Aufräumen, U7).
    Ack {
        covers: BTreeMap<String, i64>,
        #[serde(default)]
        vector: BTreeMap<String, i64>,
    },
    Want {
        objects: Vec<SyncObject>,
    },
    Objects(ChangePackage),
    /// Prüfung: eigene Prüfwerte (Wurzel und Fächer). `reply = false` ist eine Anfrage; die
    /// Gegenstelle antwortet mit ihren (`reply = true`). Mit `integrity` prüft die Gegenstelle
    /// vorher ihre Datenbank (`integrity_check`).
    DigestRoot {
        digest: SyncDigest,
        reply: bool,
        integrity: bool,
    },
    /// Prüfwerte der Objekte eines Fachs anfragen; Antwort `DigestObjects`.
    DigestReq {
        bucket: u8,
    },
    DigestObjects {
        bucket: u8,
        objects: BTreeMap<String, String>,
    },
    /// Reparatur: alle Datensätze zu diesen Objektschlüsseln anfragen. Antwort: `Repair`-Rahmen,
    /// beendet von einem `Repair` ohne Einträge.
    RepairReq {
        keys: Vec<String>,
    },
    /// Datensätze zur Reparatur (Teil einer Antwort oder unaufgefordert vor `RepairReq`).
    Repair(ChangePackage),
    /// Vollständiger Neuabgleich: Die Gegenstelle schickt alles erneut und meldet danach
    /// `ResyncDone`.
    Resync,
    ResyncDone,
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
    /// Lebenszeichen: geht raus, wenn die Schreibseite `session::PING_EVERY` lang nichts
    /// geschrieben hat. Keine Antwort; die Leseaufgabe verwirft es.
    Ping,
    Bye,
    Error {
        code: String,
        message: String,
    },
}

impl Msg {
    /// Art der Nachricht (Wert von `t`).
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Msg::Hello(_) => "hello",
            Msg::Package(_) => "package",
            Msg::Ack { .. } => "ack",
            Msg::Want { .. } => "want",
            Msg::Objects(_) => "objects",
            Msg::DigestRoot { .. } => "digest_root",
            Msg::DigestReq { .. } => "digest_req",
            Msg::DigestObjects { .. } => "digest_objects",
            Msg::RepairReq { .. } => "repair_req",
            Msg::Repair(_) => "repair",
            Msg::Resync => "resync",
            Msg::ResyncDone => "resync_done",
            Msg::AttReq { .. } => "att_req",
            Msg::AttChunk { .. } => "att_chunk",
            Msg::AttMissing { .. } => "att_missing",
            Msg::SnapshotReq => "snapshot_req",
            Msg::SnapshotChunk { .. } => "snapshot_chunk",
            Msg::Pair(_) => "pair",
            Msg::Ping => "ping",
            Msg::Bye => "bye",
            Msg::Error { .. } => "error",
        }
    }
}
