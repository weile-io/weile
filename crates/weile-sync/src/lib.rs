//! Abgleich zwischen Weile-Geräten im lokalen Netz.
//!
//! Jedes Gerät hat einen eigenen Schlüssel (`identity`); Verbindungen laufen über TLS 1.3, und
//! beide Seiten erkennen sich am Fingerabdruck dieses Schlüssels (`tls`). Die Regeln des
//! Zusammenführens bleiben in `weile_core::sync`.
//!
//! [`start`] öffnet den einzigen Port; über ihn laufen Kopplung (`pairing`) und Sitzungen
//! (`session`). Ohne Aufruf von `start` lauscht nichts. [`Discovery`] findet andere Geräte im
//! Netz und macht dieses sichtbar; sie ist unabhängig vom Knoten.

mod attachments;
mod cancel;
mod check;
mod discovery;
mod frame;
mod hello;
pub mod identity;
mod join;
mod leftovers;
mod msg;
mod node;
mod pairing;
mod session;
/// Nur für diese Crate und ihre Integrationstests gedacht, keine stabile Schnittstelle.
#[doc(hidden)]
pub mod tls;

pub use cancel::Cancel;
pub use check::CheckReport;
pub use discovery::{library_hash, Announce, Discovery, Found, SERVICE};
pub use identity::{fingerprint_of, Identity};
pub use join::{join, join_with, BeforeReplace, JoinError, JoinOptions, JoinOutcome, JoinPhase};
pub use msg::RejectCode;
pub use node::{
    first_reachable, start, Config, NodeEvent, PairError, PeerProblem, PeerStatus, Running,
    DEFAULT_POLL_MS,
};
#[doc(hidden)]
pub use node::{TestHooks, TestStats};
pub use pairing::{PairingRequest, PAIRING_TIMEOUT};

use weile_core::tr;

pub type Result<T> = std::result::Result<T, SyncError>;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("{}", tr!("Netzwerkfehler: {0}", "Network error: {0}", .0))]
    Io(#[from] std::io::Error),
    #[error("{}", tr!("TLS-Fehler: {0}", "TLS error: {0}", .0))]
    Tls(#[from] rustls::Error),
    #[error("{}", tr!("Protokollfehler: {0}", "Protocol error: {0}", .0))]
    Protocol(String),
    /// `code` nennt die Art, soweit es eine gibt; `message` ist der Text für den Nutzer. Er
    /// entsteht immer auf diesem Gerät, auch wenn die Gegenstelle abgewiesen hat.
    #[error("{}", tr!("Abgewiesen: {message}", "Rejected: {message}"))]
    Rejected {
        code: Option<RejectCode>,
        message: String,
    },
    #[error("{}", tr!("Pausiert: {0}", "Paused: {0}", .0))]
    Paused(String),
    /// Die Bibliothek des Geräts `device` war hinter ihrem eigenen Protokoll (alte Kopie). Hier hilft
    /// kein Aktualisieren, nur neu beitreten. `text` sagt das für dieses Gerät.
    #[error("{text}")]
    BehindOwnHistory { device: String, text: String },
    /// Die eigene Datenbank ist beschädigt (`integrity_check`); es wird nicht abgeglichen.
    #[error("{}", tr!(
        "Bibliothek beschädigt, Abgleich angehalten. Bitte aus einer Sicherung wiederherstellen ({0})",
        "Library damaged, sync stopped. Please restore from a backup ({0})",
        .0
    ))]
    Damaged(String),
    /// Die Bibliothek ließ sich nach dem Ersetzen (Beitritt) nicht wieder öffnen; im Mutex steht
    /// ein schreibgeschützter Platzhalter. Die App behandelt die Bibliothek als nicht verfügbar.
    #[error("{}", tr!("Bibliothek nicht verfügbar: {0}", "Library unavailable: {0}", .0))]
    Unavailable(String),
    /// Eine angestoßene Prüfung kam bis zur Zeitgrenze zu keinem Vergleich, der zählt, weil auf
    /// einer Seite immer wieder etwas geändert wurde. Kein Schaden, nur später noch einmal prüfen.
    #[error("{}", tr!(
        "Gerade wird noch geschrieben. Bitte gleich noch einmal prüfen.",
        "Notes are being edited right now. Please check again in a moment."
    ))]
    StillEditing,
    /// Auf Wunsch dieses Geräts abgebrochen ([`Cancel`]).
    #[error("{}", tr!("Abgebrochen", "Cancelled"))]
    Cancelled,
    #[error(transparent)]
    Core(#[from] weile_core::Error),
}

impl SyncError {
    /// Abweisung ohne eigene Art.
    pub(crate) fn rejected(message: String) -> SyncError {
        SyncError::Rejected {
            code: None,
            message,
        }
    }

    pub(crate) fn rejected_as(code: RejectCode, message: String) -> SyncError {
        SyncError::Rejected {
            code: Some(code),
            message,
        }
    }
}
