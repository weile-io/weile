//! Kern von Weile: Speicherung in SQLite, Block-Historie, zeitlicher Kontext, Links, Tags, Suche,
//! Personen.
//!
//! Bewusst ohne Tauri-Abhängigkeit, damit die gesamte Logik mit `cargo test` geprüft werden kann.
//! Zeitpunkte sind immer Unix-Millisekunden (UTC) und werden explizit übergeben (`now`),
//! damit Tests deterministisch sind.

pub mod agent_log;
pub mod attachments;
pub mod backup;
pub mod blocks;
pub mod calendar;
pub mod db;
pub mod export;
pub mod graph;
pub mod i18n;
pub mod ical;
pub mod in_use;
pub mod library;
pub mod mail;
pub mod model;
pub mod people;
pub mod reminders;
pub mod second;
mod store;
pub mod sync;
pub use sync::{
    bucket_of, differing_buckets, digest_from_objects, AdoptedOver, ChangeEntry, ChangeKind,
    ChangePackage, ConflictSide, ConflictView, DigestState, ImportReport, LibraryView,
    MaterializeStats, ObjectRequest, PackageEntry, PurgeQuestion, QuestionView, ReplacedVersion,
    SyncConflict, SyncDigest, SyncObject, SyncPeer,
};

pub use agent_log::{AgentLogEntry, AgentLogRef};
pub use graph::{Graph, GraphPerson};
pub use model::*;
pub use store::{Store, DEFAULT_COALESCE_MS, HIT_END, HIT_START, LIBRARY_ID_SETTING};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("Datenbankfehler: {0}", "Database error: {0}", .0))]
    Db(#[from] rusqlite::Error),
    #[error("{}", tr!("JSON-Fehler: {0}", "JSON error: {0}", .0))]
    Json(#[from] serde_json::Error),
    #[error("{}", tr!("Nicht gefunden: {0}", "Not found: {0}", .0))]
    NotFound(String),
    #[error("{}", tr!("Dateifehler: {0}", "File error: {0}", .0))]
    Io(#[from] std::io::Error),
    #[error("{}", tr!("Ungültig: {0}", "Invalid: {0}", .0))]
    Invalid(String),
    /// Eine Protokollnummer eines Geräts steht hier schon für etwas anderes: Seine Bibliothek war auf
    /// einem älteren Stand und hat Nummern ein zweites Mal vergeben.
    #[error("{}", tr!(
        "Protokolleintrag {origin}/{seq} ist schon mit anderem Inhalt belegt",
        "Change log entry {origin}/{seq} is already taken by other content"
    ))]
    LogTaken { origin: String, seq: i64 },
    /// Eine Antwort auf einen Konflikt oder eine Löschabfrage passt nicht mehr zu dem, was offen ist. Fertiger Satz.
    #[error("{0}")]
    Settled(String),
}

impl Error {
    /// Wurde die Arbeit von außen angehalten (Abfrage abgebrochen, Hashen beendet)?
    pub fn is_interrupted(&self) -> bool {
        match self {
            Error::Db(e) => {
                e.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted)
            }
            Error::Io(e) => e.kind() == std::io::ErrorKind::Interrupted,
            _ => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
