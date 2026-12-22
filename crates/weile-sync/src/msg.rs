//! Nachrichten des Sync-Protokolls (JSON, Feld `t` nennt die Art).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use weile_core::{tr, ChangePackage, SyncDigest, SyncObject};

use crate::hello::Hello;
use crate::pairing::PairMsg;
use crate::SyncError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum Msg {
    Hello(Hello),
    Package(ChangePackage),
    /// Bestätigt ein eingespieltes Paket. `vector` ist der eigene Versionsvektor direkt danach:
    /// Er zeigt der Gegenstelle auch, was hier noch nicht verschickt ist (Aufräumen, U7).
    Ack {
        covers: BTreeMap<String, i64>,
        vector: BTreeMap<String, i64>,
    },
    Want {
        objects: Vec<SyncObject>,
    },
    Objects(ChangePackage),
    /// Prüfung: eigene Prüfwerte (Wurzel und Fächer). `reply = false` ist eine Anfrage; die
    /// Gegenstelle antwortet mit ihren (`reply = true`). Mit `integrity` prüft die Gegenstelle
    /// vorher ihre Datenbank (`integrity_check`). `vector` ist der Versionsvektor, für den die
    /// Prüfwerte stehen: Nur bei gleichen Vektoren sind sie vergleichbar. `thorough`: Zählt der
    /// Vergleich, gilt auch die Gegenstelle als gründlich geprüft; ihre Datenbank hat sie dann mit
    /// dieser oder einer früheren Anfrage desselben Auftrags geprüft.
    DigestRoot {
        digest: SyncDigest,
        vector: BTreeMap<String, i64>,
        reply: bool,
        integrity: bool,
        thorough: bool,
    },
    /// Hier sind Anhangdateien angekommen; der Vektor ändert sich dadurch nicht. `hashes` sind
    /// die, zu denen diese Verbindung schon `AttMissing` bekam: Die Gegenstelle kann sie jetzt
    /// holen. Kommt auch ohne solche, wenn beim letzten beantworteten `DigestRoot` eine Datei
    /// fehlte: Ein Unterschied kann erledigt sein.
    FilesArrived {
        hashes: Vec<String>,
    },
    /// Prüfwerte der Objekte eines Fachs anfragen, aus denselben wie der letzte beantwortete
    /// `DigestRoot`; Antwort `DigestObjects`.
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
    /// Vor den ersten Datensätzen einer Reparatur: `open` Objekte weichen ab. Kommt danach kein
    /// `CheckDone`, ist sie gescheitert.
    Repairing {
        open: usize,
    },
    /// Ergebnis einer Prüfung für die Seite, die nur geantwortet hat: `open` Objekte weichen nach der
    /// Reparatur noch ab. Nur Zahlen, keine Schlüssel oder Titel. `behind`: siehe `Behind`.
    CheckDone {
        equal: bool,
        repaired: usize,
        open: usize,
        checked_at: i64,
        behind: Option<String>,
    },
    /// Wie `Error`: Die Bibliothek dieses Geräts (`device`) war auf einem älteren Stand, deshalb lässt
    /// sich etwas nicht einspielen. Der Text dazu entsteht auf jeder Seite selbst.
    Behind {
        device: String,
    },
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
    /// Dieses Gerät holt gerade Anhangdateien bei der Gegenstelle (`on`) oder ist damit fertig. Nur
    /// für deren Anzeige.
    Fetching {
        on: bool,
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
    /// Die Gegenstelle verlässt den Verbund: Ihr Schlüssel (der dieser TLS-Sitzung) wird entfernt,
    /// endgültig wie jedes Entfernen; Antwort `Left`. Trägt bewusst keine Kennung.
    Leave,
    /// Bestätigt `Leave`: Die Entfernung ist gespeichert.
    Left,
    Bye,
    /// Fehler oder Abweisung, nur als Art. Einen Text gibt es auf der Leitung nicht: Was die
    /// Gegenstelle schreibt, wird nie angezeigt; den Text bildet [`peer_error`].
    Error {
        code: String,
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
            Msg::FilesArrived { .. } => "files_arrived",
            Msg::DigestReq { .. } => "digest_req",
            Msg::DigestObjects { .. } => "digest_objects",
            Msg::RepairReq { .. } => "repair_req",
            Msg::Repair(_) => "repair",
            Msg::Repairing { .. } => "repairing",
            Msg::CheckDone { .. } => "check_done",
            Msg::Behind { .. } => "behind",
            Msg::Resync => "resync",
            Msg::ResyncDone => "resync_done",
            Msg::AttReq { .. } => "att_req",
            Msg::AttChunk { .. } => "att_chunk",
            Msg::AttMissing { .. } => "att_missing",
            Msg::Fetching { .. } => "fetching",
            Msg::SnapshotReq => "snapshot_req",
            Msg::SnapshotChunk { .. } => "snapshot_chunk",
            Msg::Pair(_) => "pair",
            Msg::Ping => "ping",
            Msg::Leave => "leave",
            Msg::Left => "left",
            Msg::Bye => "bye",
            Msg::Error { .. } => "error",
        }
    }
}

/// Art einer Abweisung (`SyncError::Rejected`, auf der Leitung in `Msg::Error`). In der Kopplung
/// ist die Gegenstelle noch nicht geprüft: Eine von dort gemeldete Art taugt für den Text, nicht
/// als Beleg.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectCode {
    /// Nicht (mehr) gekoppelt.
    NotPaired,
    /// Die Gegenstelle hat den Schlüssel dieses Geräts schon im TLS-Handshake abgewiesen: Sie
    /// kennt es nicht oder hat es entfernt. Geht nie über die Leitung, sondern entsteht hier.
    UnknownThere,
    /// Das andere Gerät kennt den Schlüssel dieses Geräts als entfernt; nur ein neuer hilft.
    Removed,
    /// Umgekehrt: Dieses Gerät hat den Schlüssel des anderen entfernt; das andere braucht einen neuen.
    /// Geht nie über die Leitung, sondern entsteht hier.
    PeerRemoved,
    /// Beide Geräte haben verschiedene Bibliotheken.
    OtherLibrary,
    /// Die Gerätekennung ist schon mit einem anderen Schlüssel gekoppelt.
    KeyConflict,
    /// Das Gerät meldet sich unter einer anderen Gerätekennung als beim Koppeln; nur neu koppeln
    /// hilft.
    DeviceIdChanged,
    /// Das Gerät nimmt gerade keine Kopplung an (`Running::allow_pairing`).
    PairingClosed,
    /// Es läuft schon eine Kopplung oder ein Schnappschuss.
    Busy,
    /// Ein Mensch hat den Code abgelehnt.
    Declined,
    /// Niemand hat rechtzeitig auf den Code geantwortet. Geht nie über die Leitung, sondern entsteht
    /// hier.
    TimedOut,
}

impl RejectCode {
    /// Arten, die eine Gegenstelle nennen kann. `UnknownThere`, `PeerRemoved` und
    /// `TimedOut` gehören nicht dazu.
    const ALL: [RejectCode; 8] = [
        RejectCode::NotPaired,
        RejectCode::Removed,
        RejectCode::OtherLibrary,
        RejectCode::KeyConflict,
        RejectCode::DeviceIdChanged,
        RejectCode::PairingClosed,
        RejectCode::Busy,
        RejectCode::Declined,
    ];

    /// Wert von `code` in `Msg::Error`.
    pub(crate) fn wire(self) -> &'static str {
        match self {
            RejectCode::NotPaired => "not_paired",
            // Wird nicht verschickt; falls doch, versteht es niemand als diese Art.
            RejectCode::UnknownThere | RejectCode::PeerRemoved | RejectCode::TimedOut => "rejected",
            RejectCode::Removed => "removed",
            RejectCode::OtherLibrary => "other_library",
            RejectCode::KeyConflict => "key_conflict",
            RejectCode::DeviceIdChanged => "device_id_changed",
            RejectCode::PairingClosed => "pairing_closed",
            RejectCode::Busy => "busy",
            RejectCode::Declined => "declined",
        }
    }

    fn from_wire(code: &str) -> Option<RejectCode> {
        RejectCode::ALL.into_iter().find(|c| c.wire() == code)
    }

    /// Text, wenn die **Gegenstelle** dieses Gerät mit dieser Art abweist.
    fn peer_text(self) -> String {
        match self {
            RejectCode::NotPaired => tr!(
                "Auf dem anderen Gerät ist dieses Gerät nicht (mehr) gekoppelt",
                "The other device is not paired with this device (any more)"
            ),
            RejectCode::UnknownThere => tr!(
                "Das andere Gerät kennt dieses Gerät nicht (mehr)",
                "The other device does not know this device (any more)"
            ),
            RejectCode::Removed => tr!(
                "Dieses Gerät wurde aus dem Verbund entfernt; bitte „Neuen Schlüssel erzeugen“ wählen und dann neu koppeln",
                "This device was removed from the group; please choose “Create new key” and then pair again"
            ),
            RejectCode::PeerRemoved => weile_core::sync::peers::removed_text(),
            RejectCode::OtherLibrary => tr!(
                "Das Gerät gehört zu einer anderen Bibliothek.",
                "The device belongs to a different library."
            ),
            RejectCode::KeyConflict => tr!(
                "Auf dem anderen Gerät ist dieses Gerät noch mit einem früheren Schlüssel gekoppelt. Bitte es dort zuerst entfernen.",
                "The other device still has this device paired with an earlier key. Please remove it there first."
            ),
            RejectCode::DeviceIdChanged => tr!(
                "Dieses Gerät hat eine neue Gerätekennung bekommen, das andere kennt nur die alte. Bitte neu koppeln.",
                "This device was given a new device ID, the other one only knows the old one. Please pair again."
            ),
            RejectCode::PairingClosed => tr!(
                "Das andere Gerät nimmt gerade keine Kopplung an. Bitte dort zuerst „Gerät hinzufügen“ wählen.",
                "The other device is not accepting a pairing right now. Please choose “Add device” there first."
            ),
            RejectCode::Busy => tr!(
                "Das andere Gerät ist gerade beschäftigt, bitte später erneut versuchen",
                "The other device is busy right now, please try again later"
            ),
            RejectCode::Declined => tr!(
                "Die Gegenstelle hat die Kopplung abgelehnt",
                "The peer declined pairing"
            ),
            RejectCode::TimedOut => tr!(
                "Kopplung abgebrochen: Niemand hat rechtzeitig geantwortet",
                "Pairing cancelled: nobody answered in time"
            ),
        }
    }
}

/// Die Gegenstelle hat dieses Gerät mit `code` abgewiesen.
pub(crate) fn rejected_by_peer(code: RejectCode) -> SyncError {
    SyncError::rejected_as(code, code.peer_text())
}

/// Fehler aus einer `Error`-Nachricht der Gegenstelle. Der Text entsteht hier aus der Art, in der
/// Sprache dieses Geräts; eine unbekannte Art ergibt einen allgemeinen Text und wird nicht
/// wiedergegeben.
pub(crate) fn peer_error(code: &str) -> SyncError {
    if let Some(c) = RejectCode::from_wire(code) {
        return rejected_by_peer(c);
    }
    SyncError::rejected(match code {
        "paused" => tr!(
            "Verschiedene Weile-Versionen, Abgleich pausiert",
            "Different Weile versions, sync paused"
        ),
        "integrity" => tr!(
            "Die Bibliothek auf dem anderen Gerät ist beschädigt, Abgleich angehalten",
            "The library on the other device is damaged, sync stopped"
        ),
        "import" => tr!(
            "Das andere Gerät konnte Daten nicht übernehmen",
            "The other device could not apply data"
        ),
        "protocol" => tr!(
            "Das andere Gerät meldet einen Protokollfehler",
            "The other device reports a protocol error"
        ),
        _ => tr!(
            "Das andere Gerät hat die Verbindung beendet",
            "The other device ended the connection"
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_texts_are_local() {
        for c in RejectCode::ALL {
            let SyncError::Rejected { code, message } = peer_error(c.wire()) else {
                panic!("{c:?}")
            };
            assert_eq!(code, Some(c));
            assert!(
                !message.is_empty() && !message.contains(c.wire()),
                "{message}"
            );
        }
        // `UnknownThere` stellt nur dieses Gerät selbst fest.
        let local = RejectCode::UnknownThere.wire();
        for evil in [
            "böser Text",
            "",
            "too_large",
            "Removed",
            "unknown_there",
            local,
        ] {
            let SyncError::Rejected { code, message } = peer_error(evil) else {
                panic!("{evil}")
            };
            assert_eq!(code, None);
            assert!(message.starts_with("Das andere Gerät hat"), "{message}");
        }
        // Ein mitgeschickter Text geht schon beim Lesen verloren.
        let m: Msg =
            serde_json::from_str(r#"{"t":"error","code":"busy","message":"böser Text"}"#).unwrap();
        assert_eq!(
            m,
            Msg::Error {
                code: "busy".into()
            }
        );
    }
}
