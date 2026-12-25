//! Sync-Fundament: hybride logische Uhr, Gerätekennung und Änderungsprotokoll.

pub(crate) mod basis;
pub mod clock;
pub mod conflicts;
pub(crate) mod dag;
pub(crate) mod deletion;
pub mod device;
pub(crate) mod digest;
pub(crate) mod edit;
pub(crate) mod fields;
pub(crate) mod held;
pub(crate) mod log;
pub(crate) mod materialize;
pub mod package;
pub mod peers;
pub(crate) mod record;
pub mod review;
pub(crate) mod sets;
pub(crate) mod settings;
pub(crate) mod stamp;
pub(crate) mod tree;

pub use conflicts::SyncConflict;
pub use deletion::{ObjectRequest, PurgeQuestion};
pub use digest::{
    bucket_of, differing_buckets, digest_from_objects, DigestState, LibraryView, SyncDigest,
};
pub use log::{ChangeEntry, ChangeKind};
#[doc(hidden)]
pub use materialize::MaterializeStats;
pub use package::{ChangePackage, ImportReport, SyncObject};
pub use peers::SyncPeer;
pub use record::PackageEntry;
pub use review::{AdoptedOver, ConflictSide, ConflictView, QuestionView, ReplacedVersion};
