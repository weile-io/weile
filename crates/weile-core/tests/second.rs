//! Zweiter Sicherungsort: Kopieren, Prüfen, Aufräumen nur eigener Sicherungen, Status.

use std::path::{Path, PathBuf};

use weile_core::backup::{self, Reason};
use weile_core::second::{self, STALE_MS};
use weile_core::*;

const T0: i64 = 1_765_627_501_000;
const DAY: i64 = 86_400_000;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tmp(name: &str) -> Dir {
    let d = std::env::temp_dir().join(
        format!(
            "weile-second-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        )
        .replace(['(', ')'], ""),
    );
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// Bibliothek mit Kennung und einem Anhang in `<root>/<name>/`; Sicherungen nach `…/backups`.
fn library(root: &Path, name: &str) -> (Store, PathBuf, String) {
    let lib = root.join(name);
    std::fs::create_dir_all(&lib).unwrap();
    let mut s = Store::open(&lib.join("weile.db"))
        .unwrap()
        .with_attachments_dir(lib.join("attachments"));
    let id = s.ensure_library_id().unwrap();
    s.add_attachment("Rechnung.pdf", "application/pdf", b"%PDF-1.4 x", T0)
        .unwrap();
    (s, lib.join("backups"), id)
}

fn names(dir: &Path) -> Vec<String> {
    backup::list(dir)
        .unwrap()
        .into_iter()
        .map(|b| b.file_name)
        .collect()
}

#[test]
fn copies_and_verifies_own_backups() {
    let d = tmp("copy");
    let (s, local, id) = library(&d.0, "lib");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    s.backup_now(&local, Reason::Manual, T0).unwrap();

    let report = second::sync(&id, &[], &local, &second_dir, T0 + 1000).unwrap();
    assert_eq!(report.copied, names(&local));
    assert_eq!(names(&second_dir), names(&local));
    for n in names(&second_dir) {
        backup::verify(&second_dir.join(&n)).unwrap();
    }
    assert_eq!(report.attachments_copied, 1);
    let att: Vec<_> = std::fs::read_dir(second_dir.join("attachments"))
        .unwrap()
        .collect();
    assert_eq!(att.len(), 1, "ein Unterordner <ab>/");
    assert!(!second_dir.join("attachments").join("x.tmp").exists());
}

#[test]
fn second_run_copies_nothing() {
    let d = tmp("again");
    let (s, local, id) = library(&d.0, "lib");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    s.backup_now(&local, Reason::Manual, T0).unwrap();
    second::sync(&id, &[], &local, &second_dir, T0).unwrap();
    let report = second::sync(&id, &[], &local, &second_dir, T0).unwrap();
    assert!(report.copied.is_empty());
    assert_eq!(report.attachments_copied, 0);
}

#[test]
fn size_mismatch_is_copied_again() {
    let d = tmp("size");
    let (s, local, id) = library(&d.0, "lib");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    let info = s.backup_now(&local, Reason::Manual, T0).unwrap();
    second::sync(&id, &[], &local, &second_dir, T0).unwrap();
    // Der Sync-Dienst hat eine halbe Datei hinterlassen.
    let copy = second_dir.join(&info.file_name);
    let bytes = std::fs::read(&copy).unwrap();
    std::fs::write(&copy, &bytes[..bytes.len() / 2]).unwrap();

    let report = second::sync(&id, &[], &local, &second_dir, T0).unwrap();
    assert_eq!(report.copied, vec![info.file_name.clone()]);
    backup::verify(&copy).unwrap();
}

#[test]
fn foreign_backups_are_not_copied() {
    let d = tmp("foreign-copy");
    let (s, local, id) = library(&d.0, "lib");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    s.backup_now(&local, Reason::Manual, T0).unwrap();
    // Eine Sicherung ohne Kennung (älterer Stand) im lokalen Ordner.
    let old = Store::open(&d.0.join("alt.db")).unwrap();
    let old_info = old.backup_now(&local, Reason::Manual, T0 + 1000).unwrap();

    let report = second::sync(&id, &[], &local, &second_dir, T0 + 2000).unwrap();
    assert_eq!(report.copied.len(), 1);
    assert!(!second_dir.join(&old_info.file_name).exists());
}

#[test]
fn prune_leaves_foreign_library_alone() {
    let d = tmp("foreign-prune");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    // Fremde Bibliothek: 10 tägliche Sicherungen im selben zweiten Ordner.
    let (other, other_local, other_id) = library(&d.0, "other");
    for i in 0..10 {
        other
            .backup_now(&other_local, Reason::Daily, T0 + i * DAY)
            .unwrap();
    }
    second::sync(&other_id, &[], &other_local, &second_dir, T0 + 10 * DAY).unwrap();
    let foreign = names(&second_dir);
    // Die lokale Aufbewahrung hat schon aufgeräumt; im zweiten Ordner stehen nur ihre Reste.
    assert!(!foreign.is_empty());

    // Eigene Bibliothek, ebenfalls 10 Tage.
    let (own, own_local, own_id) = library(&d.0, "own");
    let own = own
        .with_device("aaaaaaaa-0000-7000-8000-00000000000a")
        .unwrap();
    for i in 0..10 {
        own.backup_now(&own_local, Reason::Daily, T0 + i * DAY + 1000)
            .unwrap();
    }
    second::sync(
        &own_id,
        &own.device_tags(),
        &own_local,
        &second_dir,
        T0 + 10 * DAY,
    )
    .unwrap();
    let after = names(&second_dir);
    for f in &foreign {
        assert!(after.contains(f), "fremde Sicherung {f} gelöscht");
    }
}

#[test]
fn own_backups_are_pruned_in_second_dir() {
    let d = tmp("prune-own");
    let (s, local, id) = library(&d.0, "lib");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    let s = s
        .with_device("aaaaaaaa-0000-7000-8000-00000000000a")
        .unwrap();
    // Täglich kopieren, so dass der zweite Ordner zunächst alles bekommt.
    for i in 0..10 {
        s.backup_now(&local, Reason::Daily, T0 + i * DAY).unwrap();
        second::sync(&id, &s.device_tags(), &local, &second_dir, T0 + i * DAY).unwrap();
    }
    // Gleiche Regel wie lokal: dieselben Dateien bleiben.
    assert_eq!(names(&second_dir), names(&local));
}

#[test]
fn unreachable_dir_reports_error_and_is_not_created() {
    let d = tmp("unreachable");
    let (s, local, id) = library(&d.0, "lib");
    s.backup_now(&local, Reason::Manual, T0).unwrap();
    let missing = d.0.join("Laufwerk-nicht-da").join("Weile");
    assert!(second::sync(&id, &[], &local, &missing, T0).is_err());
    assert!(!missing.exists());
    assert!(!d.0.join("Laufwerk-nicht-da").exists());
    let st = second::status(&id, &missing, T0);
    assert!(st.error.is_some());
    assert!(st.stale);
}

#[test]
fn status_stale_after_three_days() {
    let d = tmp("stale");
    let (s, local, id) = library(&d.0, "lib");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    let info = s.backup_now(&local, Reason::Manual, T0).unwrap();
    second::sync(&id, &[], &local, &second_dir, T0).unwrap();

    let fresh = second::status(&id, &second_dir, info.created_at + STALE_MS - 1);
    assert_eq!(fresh.newest_at, Some(info.created_at));
    assert!(!fresh.stale);
    assert_eq!(fresh.error, None);
    assert!(second::status(&id, &second_dir, info.created_at + STALE_MS + 1).stale);
    // Ein leerer Ordner (noch nie kopiert) ist ebenfalls veraltet.
    let empty = d.0.join("leer");
    std::fs::create_dir_all(&empty).unwrap();
    assert!(second::status(&id, &empty, T0).stale);
}

#[test]
fn status_counts_only_own_backups() {
    let d = tmp("status-own");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    let (other, other_local, other_id) = library(&d.0, "other");
    other.backup_now(&other_local, Reason::Manual, T0).unwrap();
    second::sync(&other_id, &[], &other_local, &second_dir, T0).unwrap();
    let (_own, _own_local, own_id) = library(&d.0, "own");
    let st = second::status(&own_id, &second_dir, T0);
    assert_eq!(st.newest_at, None);
    assert!(st.stale);
}

#[test]
fn status_detects_service() {
    let d = tmp("service");
    let dir = d.0.join("Dropbox").join("Weile");
    std::fs::create_dir_all(&dir).unwrap();
    let st = second::status("x", &dir, T0);
    assert_eq!(st.service.as_deref(), Some("Dropbox"));
    assert_eq!(st.dir, dir.display().to_string());
}

#[test]
fn store_reads_second_dir_setting() {
    let d = tmp("setting");
    let mut s = Store::open(&d.0.join("c.db")).unwrap();
    assert_eq!(s.second_backup_dir(), None);
    s.set_setting(second::DIR_SETTING, &serde_json::json!(""))
        .unwrap();
    assert_eq!(s.second_backup_dir(), None);
    s.set_setting(second::DIR_SETTING, &serde_json::json!("/x/y"))
        .unwrap();
    assert_eq!(s.second_backup_dir(), Some(PathBuf::from("/x/y")));
}

#[test]
fn name_collision_with_foreign_library_keeps_both() {
    let d = tmp("collision");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    let (own, own_local, own_id) = library(&d.0, "own");
    let info = own.backup_now(&own_local, Reason::Daily, T0).unwrap();
    // Eine fremde Bibliothek hat in derselben Sekunde gesichert: gleicher Name im zweiten Ordner.
    let (other, other_local, _) = library(&d.0, "other");
    let foreign = other.backup_now(&other_local, Reason::Daily, T0).unwrap();
    assert_eq!(foreign.file_name, info.file_name);
    std::fs::copy(
        other_local.join(&foreign.file_name),
        second_dir.join(&info.file_name),
    )
    .unwrap();
    let foreign_bytes = std::fs::read(second_dir.join(&info.file_name)).unwrap();

    let report = second::sync(&own_id, &[], &own_local, &second_dir, T0 + 1000).unwrap();
    assert_eq!(report.copied.len(), 1);
    let own_copy = &report.copied[0];
    assert_ne!(own_copy, &info.file_name);
    assert_eq!(
        backup::library_id_of(&second_dir.join(own_copy)),
        Some(own_id.clone())
    );
    assert_eq!(
        std::fs::read(second_dir.join(&info.file_name)).unwrap(),
        foreign_bytes,
        "fremde Kopie unverändert"
    );
    // Beim nächsten Mal wird nichts erneut kopiert, und der Status sieht die eigene Kopie.
    assert!(
        second::sync(&own_id, &[], &own_local, &second_dir, T0 + 2000)
            .unwrap()
            .copied
            .is_empty()
    );
    assert_eq!(
        second::status(&own_id, &second_dir, T0 + 2000).newest_at,
        Some(info.created_at)
    );
}

#[test]
fn attachment_error_does_not_block_backup_copies() {
    let d = tmp("att-error");
    let (s, local, id) = library(&d.0, "lib");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    // „attachments“ ist im zweiten Ordner eine Datei: Anhänge lassen sich nicht spiegeln.
    std::fs::write(second_dir.join("attachments"), b"x").unwrap();
    let info = s.backup_now(&local, Reason::Manual, T0).unwrap();

    let err = second::sync(&id, &[], &local, &second_dir, T0).unwrap_err();
    assert!(err.to_string().contains("Anh"), "{err}");
    backup::verify(&second_dir.join(&info.file_name)).unwrap();
}

#[test]
fn leftover_tmp_files_are_removed() {
    let d = tmp("tmp-left");
    let (s, local, id) = library(&d.0, "lib");
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(second_dir.join("attachments").join("ab")).unwrap();
    let stale = [
        second_dir.join("weile-2025-12-13_120501Z-taeglich.db.tmp"),
        second_dir
            .join("attachments")
            .join("ab")
            .join("abcdef.pdf.tmp"),
    ];
    let two_hours_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    for f in &stale {
        std::fs::write(f, b"halb").unwrap();
        std::fs::File::options()
            .write(true)
            .open(f)
            .unwrap()
            .set_modified(two_hours_ago)
            .unwrap();
    }
    // Gerade erst angelegt: vielleicht kopiert ein anderer Rechner noch – bleibt.
    let fresh = second_dir.join("weile-2025-12-14_120501Z-taeglich.db.tmp");
    std::fs::write(&fresh, b"halb").unwrap();
    let foreign = second_dir.join("notiz.tmp"); // nicht von Weile
    std::fs::write(&foreign, b"meins").unwrap();
    s.backup_now(&local, Reason::Manual, T0).unwrap();

    second::sync(&id, &[], &local, &second_dir, T0).unwrap();
    for f in &stale {
        assert!(!f.exists(), "{} liegt noch da", f.display());
    }
    assert!(foreign.exists());
    assert!(fresh.exists());
}

#[test]
fn prune_in_second_folder_spares_other_devices_of_the_same_library() {
    let d = tmp("two-devices");
    let (dev_a, dev_b) = (
        "aaaaaaaa-0000-7000-8000-00000000000a",
        "bbbbbbbb-0000-7000-8000-00000000000b",
    );
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    // Zwei Geräte derselben Bibliothek (gleiche Kennung), je eigener lokaler Ordner.
    let (s, _, id) = library(&d.0, "lib");
    let open = |dev: &str, name: &str| -> (Store, PathBuf) {
        let path = d.0.join(format!("{name}.db"));
        s.sync_snapshot(&path, &[]).unwrap();
        let st = Store::open(&path).unwrap().with_device(dev).unwrap();
        (st, d.0.join(format!("{name}-backups")))
    };
    let (a, a_local) = open(dev_a, "a");
    let (b, b_local) = open(dev_b, "b");
    let mut removed_by_a = Vec::new();
    let mut removed_by_b = Vec::new();
    for i in 0..14 {
        a.backup_now(&a_local, Reason::Daily, T0 + i * DAY).unwrap();
        b.backup_now(&b_local, Reason::Daily, T0 + i * DAY).unwrap();
        removed_by_b.extend(
            second::sync(
                &id,
                &[backup::device_tag(dev_b)],
                &b_local,
                &second_dir,
                T0 + i * DAY,
            )
            .unwrap()
            .removed,
        );
        removed_by_a.extend(
            second::sync(
                &id,
                &[backup::device_tag(dev_a)],
                &a_local,
                &second_dir,
                T0 + i * DAY,
            )
            .unwrap()
            .removed,
        );
    }
    let tag = |n: &str, t: &str| n.contains(&format!("-{t}"));
    // Beide räumten auf, aber jeder nur Dateien mit seinem eigenen Kürzel.
    assert!(!removed_by_a.is_empty() && !removed_by_b.is_empty());
    assert!(removed_by_a.iter().all(|n| tag(n, "0000000a")));
    assert!(removed_by_b.iter().all(|n| tag(n, "0000000b")));
    // Im zweiten Ordner liegt von jedem Gerät genau das, was seine eigene Aufbewahrung behält.
    for (local, t) in [(&a_local, "0000000a"), (&b_local, "0000000b")] {
        let mut kept: Vec<_> = names(&second_dir)
            .into_iter()
            .filter(|n| tag(n, t))
            .collect();
        let mut own = names(local);
        kept.sort();
        own.sort();
        assert_eq!(kept, own);
    }
}

/// Eine Kopie ohne Kürzel kann von einem anderen Gerät derselben Bibliothek sein. Älter als jede
/// Aufbewahrung braucht sie niemand mehr.
#[test]
fn untagged_copies_go_after_the_longest_retention() {
    for known in [true, false] {
        untagged_copies(known);
    }
}

fn untagged_copies(known: bool) {
    let d = tmp("untagged");
    let (s, local, id) = library(&d.0, "lib");
    let (_, _, other) = library(&d.0, "andere");
    assert_ne!(id, other);
    let second_dir = d.0.join("cloud");
    std::fs::create_dir_all(&second_dir).unwrap();
    let now = T0 + 400 * DAY;
    let old = s.backup_now(&local, Reason::Daily, T0).unwrap().file_name;
    let newer = T0 + 40 * DAY; // 360 Tage alt
    let newer = s.backup_now(&second_dir, Reason::Daily, newer).unwrap();
    std::fs::copy(local.join(&old), second_dir.join(&old)).unwrap();
    // Gleich alt, aber von einer anderen Bibliothek oder einem anderen Gerät.
    let foreign_lib = Store::open(&d.0.join("andere/weile.db")).unwrap();
    let foreign = foreign_lib
        .backup_now(&second_dir, Reason::Daily, T0 + DAY)
        .unwrap()
        .file_name;
    let foreign_device = old.replace(".db", "-bbbbbbbb.db");
    std::fs::copy(local.join(&old), second_dir.join(&foreign_device)).unwrap();

    // Am selben Tag noch eine: Die übliche Aufbewahrung behielte davon nur eine.
    let same_day = newer.file_name.replace("taeglich", "taeglich-2");
    std::fs::copy(
        second_dir.join(&newer.file_name),
        second_dir.join(&same_day),
    )
    .unwrap();

    // Auch wenn das eigene Kürzel gerade nicht bekannt ist (`device.json` nicht lesbar).
    let tags = match known {
        true => vec![backup::device_tag("aaaaaaaa-0000-7000-8000-00000000000a")],
        false => Vec::new(),
    };
    let report = second::sync(&id, &tags, &local, &second_dir, now).unwrap();
    assert_eq!(report.removed, [old.as_str()]);
    let mut left = names(&second_dir);
    left.sort();
    let mut expected = vec![newer.file_name, same_day, foreign, foreign_device];
    expected.sort();
    assert_eq!(left, expected);
    // Die alte lokale kommt nicht bei jedem Abgleich wieder.
    let again = second::sync(&id, &tags, &local, &second_dir, now).unwrap();
    assert_eq!(again, Default::default());
}
