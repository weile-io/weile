//! Sync-Fundament: hybride logische Uhr, Gerätekennung und Änderungsprotokoll.

pub mod clock;
pub(crate) mod dag;
pub mod device;
pub(crate) mod fields;
pub(crate) mod held;
pub(crate) mod log;
// Bis das Einspielen von Paketen (Task 6) sie nutzt.
#[allow(dead_code)]
pub(crate) mod materialize;
#[allow(dead_code)]
pub(crate) mod record;
pub(crate) mod stamp;
pub(crate) mod tree;

pub use log::{ChangeEntry, ChangeKind};
pub use record::PackageEntry;
