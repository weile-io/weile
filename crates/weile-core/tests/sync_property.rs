//! Eigenschaftstests (Sync-Etappe 2, Task 11). Der Generator steht in `property_run`.

mod property_run;

use property_run::{property, run_seed};

#[test]
fn two_devices_converge() {
    property("two_devices_converge", 2, 150, false, false);
}

#[test]
fn three_devices_converge() {
    property("three_devices_converge", 3, 60, false, false);
}

/// Weiterarbeiten an Objekten mit offenem Konflikt: konvergiert, und angezeigt wird nach jedem
/// Speichern genau die Eingabe.
#[test]
fn edits_beside_conflicts_converge() {
    let s = property("edits_beside_conflicts_converge", 3, 40, false, true);
    // Ein einzelner Seed (WEILE_SYNC_SEED) trifft es nicht unbedingt.
    if s.seeds >= 40 {
        assert!(s.edits_beside_conflict > s.seeds);
    }
}

#[test]
fn package_files_roundtrip_in_property_run() {
    let s = run_seed(42, 3, true, false, false);
    assert!(s.packages > 0);
}
