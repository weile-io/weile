//! Abgleich zwischen Weile-Geräten im lokalen Netz.
//!
//! Jedes Gerät hat einen eigenen Schlüssel (`identity`); Verbindungen laufen über TLS 1.3, und
//! beide Seiten erkennen sich am Fingerabdruck dieses Schlüssels (`tls`). Die Regeln des
//! Zusammenführens bleiben in `weile_core::sync`.

// Noch ohne Aufrufer; die Sitzung (Aufgabe 10) nutzt sie.
#[allow(dead_code)]
mod frame;
#[allow(dead_code)]
mod hello;
pub mod identity;
#[allow(dead_code)]
mod msg;
#[allow(dead_code)]
mod pairing;
/// Nur für diese Crate und ihre Integrationstests gedacht, keine stabile Schnittstelle.
#[doc(hidden)]
pub mod tls;

pub use identity::{fingerprint_of, Identity};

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
    #[error("{}", tr!("Abgewiesen: {0}", "Rejected: {0}", .0))]
    Rejected(String),
    #[error("{}", tr!("Pausiert: {0}", "Paused: {0}", .0))]
    Paused(String),
    #[error(transparent)]
    Core(#[from] weile_core::Error),
}
