//! Kern von context: Speicherung in SQLite, Block-Historie, zeitlicher Kontext, Links, Tags, Suche.
//!
//! Bewusst ohne Tauri-Abhängigkeit, damit die gesamte Logik mit `cargo test` geprüft werden kann.
//! Zeitpunkte sind immer Unix-Millisekunden (UTC) und werden explizit übergeben (`now`),
//! damit Tests deterministisch sind.

pub mod blocks;
pub mod db;
pub mod model;
mod store;

pub use model::*;
pub use store::{Store, DEFAULT_COALESCE_MS};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Datenbankfehler: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("JSON-Fehler: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Nicht gefunden: {0}")]
    NotFound(String),
    #[error("Ungültig: {0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
