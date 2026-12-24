//! Eigenschaftstests (Sync-Etappe 2, Task 11). Der Generator steht in `property_run`.

mod property_run;

use property_run::{property, run_seed, Mode};

#[test]
fn two_devices_converge() {
    property("two_devices_converge", 2, 150, Mode::Plain);
}

#[test]
fn three_devices_converge() {
    property("three_devices_converge", 3, 60, Mode::Plain);
}

/// Weiterarbeiten an Objekten mit offenem Konflikt: konvergiert, und angezeigt wird nach jedem
/// Speichern genau die Eingabe.
#[test]
fn edits_beside_conflicts_converge() {
    let s = property("edits_beside_conflicts_converge", 3, 40, Mode::Conflicts);
    // Ein einzelner Seed (WEILE_SYNC_SEED) trifft es nicht unbedingt.
    if s.seeds >= 40 {
        assert!(s.edits_beside_conflict > s.seeds);
    }
}

/// Schlag auf Schlag am selben Objekt, zusammengefasst, mit wiederkehrenden Werten und
/// rückgängig gemachtem Löschen: Keine Eingabe geht still verloren (`origin`).
#[test]
fn rapid_edits_lose_nothing() {
    let s = property("rapid_edits_lose_nothing", 2, 60, Mode::Rapid);
    if s.seeds >= 60 {
        assert!(s.edits_beside_conflict > s.seeds);
    }
}

/// Ein Absatz trifft auf eine nebenläufige Fassung, die noch eine abgehakte Aufgabe war: Das unsichtbare Häkchen am
/// Absatz ist kein Verlust.
#[test]
fn an_invisible_tick_is_no_loss() {
    run_seed(42_400_760, 2, false, Mode::Rapid);
}

/// Eine Fassung ohne Basen gibt einem Block eine Farbe, der nie eine hatte. Damit ist auch strittig, dass er keine
/// hat: Die Wahl der anderen Fassung nimmt die Farbe weg.
#[test]
fn a_color_entered_anew_is_contested() {
    run_seed(62_001_782, 2, false, Mode::Types);
}

/// Ein Gerät gibt ein, was dort schon steht; eine der beiden Fassungen, auf denen das beruht, trägt noch den
/// ersetzten Wert. Das ist keine neue Eingabe: Wer den Wert kennt, darf ihn ersetzen. Einmal am Block, einmal an der Person.
#[test]
fn repeating_what_stands_there_is_no_entry() {
    run_seed(62_050_530, 2, false, Mode::Types);
    run_seed(63_000_987, 3, false, Mode::Types);
}

/// Ein altes Fenster löscht, was es zeigte; ein anderes Gerät macht seine eigene Löschung einer anderen Fassung
/// rückgängig. Damit kommt nicht zurück, was das Fenster bewusst gelöscht hat.
#[test]
fn undoing_one_deletion_leaves_the_other() {
    run_seed(42_500_535, 2, false, Mode::Rapid);
}

/// Wählen mitten im Bearbeiten: Es entscheidet nur, worum es geht.
#[test]
fn choices_lose_nothing() {
    let s = property("choices_lose_nothing", 3, 40, Mode::Choices);
    if s.seeds >= 40 {
        assert!(s.conflicts_resolved > s.seeds);
    }
}

/// Blöcke wechseln die Art, während andere darin schreiben: Was dasteht und was zur Wahl steht, lässt sich laden.
#[test]
fn changing_types_stays_loadable() {
    let s = property("changing_types_stays_loadable", 2, 60, Mode::Types);
    if s.seeds >= 60 {
        assert!(s.conflicts_resolved > s.seeds);
    }
}

#[test]
fn changing_types_on_three_devices_stays_loadable() {
    property(
        "changing_types_on_three_devices_stays_loadable",
        3,
        40,
        Mode::Types,
    );
}

/// Löschen, „Behalten“ und noch einmal Löschen, während immer wieder ein Gerät fehlt.
#[test]
fn keeps_with_absent_devices_converge() {
    let s = property("keeps_with_absent_devices_converge", 3, 60, Mode::Absences);
    if s.seeds >= 60 {
        assert!(s.requests > 0 && s.cautious_purges > 0);
    }
}

#[test]
fn package_files_roundtrip_in_property_run() {
    let s = run_seed(42, 3, true, Mode::Plain);
    assert!(s.packages > 0);
}
