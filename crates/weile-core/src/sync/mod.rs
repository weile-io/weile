//! Sync-Fundament: hybride logische Uhr, Gerätekennung und Änderungsprotokoll.

pub mod clock;
pub mod device;
pub(crate) mod log;
pub(crate) mod stamp;

pub use log::{ChangeEntry, ChangeKind};
