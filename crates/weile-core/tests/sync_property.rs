//! Eigenschaftstests (Sync-Etappe 2, Task 11). Der Generator steht in `property_run`.

mod property_run;

use property_run::{property, run_seed};

#[test]
fn two_devices_converge() {
    property("two_devices_converge", 2, 150, false);
}

#[test]
fn three_devices_converge() {
    property("three_devices_converge", 3, 60, false);
}

#[test]
fn package_files_roundtrip_in_property_run() {
    let s = run_seed(42, 3, true, false);
    assert!(s.packages > 0);
}
