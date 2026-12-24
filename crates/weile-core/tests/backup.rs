//! Backups: Sichern, Wiederherstellen, Sicherung vor Migrationen (F21).

use std::path::{Path, PathBuf};

use serde_json::json;
use weile_core::backup::{self, Reason};
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const T0: i64 = 1_765_627_501_000;
const DAY: i64 = 86_400_000;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tmp(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("weile-backup-{name}-{}", uuid_like()));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}
fn uuid_like() -> String {
    format!("{}-{:?}", std::process::id(), std::thread::current().id()).replace(['(', ')'], "")
}

fn titles(s: &Store) -> Vec<String> {
    let mut t: Vec<_> = s
        .list_documents(None, None, None)
        .unwrap()
        .into_iter()
        .map(|d| d.title)
        .collect();
    t.sort();
    t
}

fn doc(s: &mut Store, title: &str, now: i64) {
    let id = s.create_document(now, TZ, None).unwrap().id;
    s.set_title(&id, title, now).unwrap();
}

#[test]
fn first_open_makes_a_daily_backup_and_not_again_within_24h() {
    let d = tmp("daily");
    let bdir = d.0.join("backups");
    let (s, warnings) = Store::open_with_backups(&d.0.join("c.db"), &bdir, T0).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(backup::list(&bdir).unwrap().len(), 1);
    assert_eq!(s.daily_backup(&bdir, T0 + DAY - 1).unwrap(), None);
    let next = s.daily_backup(&bdir, T0 + DAY).unwrap().unwrap();
    assert_eq!(next.reason, Reason::Daily);
    assert_eq!(backup::list(&bdir).unwrap().len(), 2);
}

#[test]
fn restore_brings_back_the_old_state_and_saves_the_current_one() {
    let d = tmp("restore");
    let bdir = d.0.join("backups");
    let (mut s, _) = Store::open_with_backups(&d.0.join("c.db"), &bdir, T0).unwrap();
    doc(&mut s, "Alt", T0);
    let saved = s.backup_now(&bdir, Reason::Manual, T0 + 1000).unwrap();
    doc(&mut s, "Neu", T0 + 2000);
    assert_eq!(titles(&s), ["Alt", "Neu"]);

    s.restore_backup(&bdir, &d.0.join("cfg"), &saved.file_name, T0 + 3000)
        .unwrap();
    assert_eq!(titles(&s), ["Alt"]);
    // Suche und abgeleitete Daten passen zum zurückgespielten Stand.
    assert_eq!(s.search("Neu", 10).unwrap().len(), 0);

    // Der Stand vor dem Wiederherstellen liegt als eigenes Backup vor und enthält „Neu“.
    let before = backup::list(&bdir)
        .unwrap()
        .into_iter()
        .find(|b| b.reason == Reason::BeforeRestore)
        .unwrap();
    let mut back = Store::open(&bdir.join(&before.file_name)).unwrap();
    assert_eq!(titles(&back), ["Alt", "Neu"]);
    doc(&mut back, "x", T0); // Backups sind eigenständige Datenbanken
}

/// Ein Fenster mit dem Stand von vorher erkennt an der Zahl, dass es nicht mehr speichern darf.
#[test]
fn generation_changes_with_the_content() {
    let d = tmp("generation");
    let dir = &d.0;
    let mut s = Store::open(&dir.join("weile.db")).unwrap();
    let first = s.generation();
    s.create_document(1, "Europe/Berlin", None).unwrap();
    assert_eq!(s.generation(), first);
    let backup = s.backup_now(dir, Reason::Manual, 1_000).unwrap();
    let missing = s.restore_backup(dir, dir, "weile-gibtsnicht.db", 2_000);
    assert!(missing.is_err());
    assert_eq!(s.generation(), first);
    s.restore_backup(dir, dir, &backup.file_name, 3_000)
        .unwrap();
    let restored = s.generation();
    assert_ne!(restored, first);
    let other = Store::open(&dir.join("andere.db")).unwrap();
    assert!(![first, restored].contains(&other.generation()));
    assert_eq!(other.continuing(first).generation(), first);
}

#[test]
fn restore_rejects_foreign_or_broken_files() {
    let d = tmp("reject");
    let bdir = d.0.join("backups");
    let (mut s, _) = Store::open_with_backups(&d.0.join("c.db"), &bdir, T0).unwrap();
    for bad in ["../c.db", "c.db", "weile-2024-01-01_000000Z-taeglich.db"] {
        assert!(
            s.restore_backup(&bdir, &d.0.join("cfg"), bad, T0).is_err(),
            "{bad}"
        );
    }
    let broken = "weile-2025-12-13_130000Z-manuell.db";
    std::fs::write(bdir.join(broken), b"kein SQLite").unwrap();
    assert!(s
        .restore_backup(&bdir, &d.0.join("cfg"), broken, T0)
        .is_err());
    // Nichts zurückgespielt, nichts kaputt.
    doc(&mut s, "geht noch", T0);
    assert_eq!(titles(&s), ["geht noch"]);
}

/// Datenbank im Stand von Schema-Version 2 (vor den Aufgaben).
fn v2_database(path: &Path) {
    let c = rusqlite::Connection::open(path).unwrap();
    c.execute_batch(include_str!("../migrations/0001_init.sql"))
        .unwrap();
    c.execute_batch(include_str!("../migrations/0002_people.sql"))
        .unwrap();
    c.pragma_update(None, "user_version", 2).unwrap();
    c.execute(
        "INSERT INTO documents (id, title, anchor_at, anchor_tz, created_at, updated_at) VALUES ('d1', 'Vorher', 1, 'UTC', 1, 1)",
        [],
    )
    .unwrap();
}

#[test]
fn migration_is_preceded_by_a_backup_of_the_old_schema() {
    let d = tmp("migrate");
    let bdir = d.0.join("backups");
    let path = d.0.join("c.db");
    v2_database(&path);
    let (s, _) = Store::open_with_backups(&path, &bdir, T0).unwrap();
    assert_eq!(titles(&s), ["Vorher"]);
    let list = backup::list(&bdir).unwrap();
    let pre = list
        .iter()
        .find(|b| b.reason == Reason::BeforeMigration)
        .unwrap();
    assert_eq!(backup::verify(&bdir.join(&pre.file_name)).unwrap(), 2);
}

#[test]
fn no_migration_without_backup() {
    let d = tmp("nobackup");
    let path = d.0.join("c.db");
    v2_database(&path);
    // Zielordner ist eine Datei: Backup unmöglich.
    let blocker = d.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)",
            rusqlite::params![backup::DIR_SETTING, json!(blocker.join("sub")).to_string()],
        )
        .unwrap();
    }
    let err = Store::open_with_backups(&path, &d.0.join("backups"), T0)
        .err()
        .unwrap()
        .to_string();
    assert!(err.contains("kein Backup"), "{err}");
    let c = rusqlite::Connection::open(&path).unwrap();
    let v: i64 = c
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(v, 2);
}

#[test]
fn configured_dir_is_used_and_newer_schema_is_refused() {
    let d = tmp("dir");
    let own = d.0.join("eigene");
    let (mut s, _) = Store::open_with_backups(&d.0.join("c.db"), &d.0.join("std"), T0).unwrap();
    s.set_setting(backup::DIR_SETTING, &json!(own.to_str().unwrap()))
        .unwrap();
    assert_eq!(s.backup_dir(&d.0.join("std")), own);
    let b = s.backup_now(&d.0.join("std"), Reason::Manual, T0).unwrap();
    assert!(own.join(&b.file_name).is_file());

    // Eine Datenbank aus einer neueren Version öffnet diese Version nicht.
    let newer = d.0.join("neu.db");
    {
        let c = rusqlite::Connection::open(&newer).unwrap();
        c.pragma_update(None, "user_version", db::SCHEMA_VERSION + 1)
            .unwrap();
    }
    assert!(Store::open(&newer).is_err());
}

// ------------------------------------------------------------ Kennung der Bibliothek

#[test]
fn library_id_is_created_once() {
    let d = tmp("libid-once");
    let mut s = Store::open(&d.0.join("c.db")).unwrap();
    assert_eq!(s.library_id().unwrap(), None);
    let a = s.ensure_library_id().unwrap();
    let b = s.ensure_library_id().unwrap();
    assert_eq!(a, b);
    assert_eq!(a.len(), 36);
    assert_eq!(s.library_id().unwrap(), Some(a));
}

#[test]
fn backup_carries_library_id() {
    let d = tmp("libid-backup");
    let bdir = d.0.join("backups");
    let mut s = Store::open(&d.0.join("c.db")).unwrap();
    let id = s.ensure_library_id().unwrap();
    let info = s.backup_now(&bdir, Reason::Manual, T0).unwrap();
    assert_eq!(backup::library_id_of(&bdir.join(&info.file_name)), Some(id));
}

#[test]
fn library_id_of_old_backup_is_none() {
    let d = tmp("libid-old");
    let bdir = d.0.join("backups");
    let s = Store::open(&d.0.join("c.db")).unwrap();
    let info = s.backup_now(&bdir, Reason::Manual, T0).unwrap();
    assert_eq!(backup::library_id_of(&bdir.join(&info.file_name)), None);
    assert_eq!(backup::library_id_of(&d.0.join("gibt-es-nicht.db")), None);
}

#[test]
fn open_with_backups_sets_id_before_the_daily_backup() {
    let d = tmp("libid-open");
    let bdir = d.0.join("backups");
    let (s, _) = Store::open_with_backups(&d.0.join("c.db"), &bdir, T0).unwrap();
    let id = s.library_id().unwrap().expect("Kennung");
    let daily = &backup::list(&bdir).unwrap()[0];
    assert_eq!(
        backup::library_id_of(&bdir.join(&daily.file_name)),
        Some(id)
    );
}

#[test]
fn restoring_an_old_backup_keeps_the_library_id() {
    let d = tmp("libid-restore");
    let bdir = d.0.join("backups");
    let mut s = Store::open(&d.0.join("c.db")).unwrap();
    let old = s.backup_now(&bdir, Reason::Manual, T0).unwrap(); // noch ohne Kennung
    let id = s.ensure_library_id().unwrap();
    s.restore_backup(&bdir, &d.0.join("cfg"), &old.file_name, T0 + 1000)
        .unwrap();
    assert_eq!(s.library_id().unwrap(), Some(id));
}

#[test]
fn restoring_keeps_backup_folders_of_today() {
    let d = tmp("restore-dirs");
    let bdir = d.0.join("backups");
    let mut s = Store::open(&d.0.join("c.db")).unwrap();
    let old = s.backup_now(&bdir, Reason::Manual, T0).unwrap(); // vor dem Einrichten
    let second = d.0.join("cloud");
    s.set_setting(
        weile_core::second::DIR_SETTING,
        &json!(second.to_str().unwrap()),
    )
    .unwrap();
    s.restore_backup(&bdir, &d.0.join("cfg"), &old.file_name, T0 + 1000)
        .unwrap();
    assert_eq!(s.second_backup_dir(), Some(second));
}

/// Name der Umgebungsvariablen, mit der [`killed_backup_child`] zum Prozess wird, den der Test darunter beendet.
const CHILD_DIR: &str = "WEILE_TEST_BACKUP_CHILD";

/// Kein eigener Test: sichert als Kindprozess eine größere Bibliothek, bis es beendet wird.
#[test]
fn killed_backup_child() {
    let Some(dir) = std::env::var_os(CHILD_DIR).map(PathBuf::from) else {
        return;
    };
    let s = Store::open(&dir.join("weile.db")).unwrap();
    for i in 0..=i64::MAX {
        s.backup_now(&dir.join("backups"), Reason::Manual, T0 + i * 1000)
            .unwrap();
    }
}

/// Kein eigener Test: sichert als Kindprozess, der keine größeren Dateien schreiben darf, an beide Orte.
#[cfg(unix)]
#[test]
fn full_disk_child() {
    let Some(dir) = std::env::var_os("WEILE_TEST_FULL_DISK_CHILD").map(PathBuf::from) else {
        return;
    };
    let c = rusqlite::Connection::open(dir.join("weile.db")).unwrap();
    backup::create(&c, &dir.join("backups"), Reason::Manual, T0 + DAY, "").unwrap_err();
    let id = backup::library_id_of(&dir.join("weile.db")).unwrap();
    let tags = backup::Tags::default();
    let copied = weile_core::second::sync(&id, &tags, &dir.join("gut"), &dir.join("cloud"), T0);
    // macOS klont die Datei auf demselben Datenträger: Dabei wird nichts geschrieben, also kann es gelingen.
    assert!(copied.is_err() || cfg!(target_os = "macos"));
}

/// Ist der Datenträger voll, bleibt keine Teildatei liegen: Sie nähme den letzten Platz weg.
#[cfg(unix)]
#[test]
fn a_failed_backup_leaves_nothing_behind() {
    let d = tmp("full");
    let db = d.0.join("weile.db");
    let mut s = Store::open(&db).unwrap();
    s.ensure_library_id().unwrap();
    drop(s);
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE ballast (b BLOB);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 600)
         INSERT INTO ballast SELECT randomblob(8000) FROM n;
         PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .unwrap();
    backup::create(&c, &d.0.join("gut"), Reason::Manual, T0, "").unwrap();
    drop(c);
    for dir in ["backups", "cloud"] {
        std::fs::create_dir_all(d.0.join(dir)).unwrap();
    }
    // Ohne das Signal scheitert das Schreiben wie auf einem vollen Datenträger. 2 MiB (je nach Shell 1 MiB).
    let child = std::process::Command::new("sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 2048; exec \"$@\"", "sh"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "full_disk_child"])
        .env("WEILE_TEST_FULL_DISK_CHILD", &d.0)
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stdout)
    );
    let left = |dir: &str| -> Vec<String> {
        let files = std::fs::read_dir(d.0.join(dir)).unwrap().flatten();
        files
            .map(|f| f.file_name().into_string().unwrap())
            .collect()
    };
    assert_eq!(left("backups"), [""; 0]);
    let cloud = left("cloud");
    if cfg!(target_os = "macos") && !cloud.is_empty() {
        assert_eq!(cloud, left("gut")); // geklont, also vollständig, und nichts daneben
    } else {
        assert_eq!(cloud, [""; 0]);
    }
}

/// Wird Weile mitten im Sichern beendet, steht nichts Halbes in der Liste, und der Rest verschwindet später.
#[test]
fn killed_during_a_backup_leaves_no_torn_backup() {
    let d = tmp("killed");
    let bdir = d.0.join("backups");
    let db = d.0.join("weile.db");
    drop(Store::open(&db).unwrap());
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(
        "CREATE TABLE ballast (b BLOB);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 6000)
         INSERT INTO ballast SELECT randomblob(8000) FROM n;",
    )
    .unwrap();
    drop(c);
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "killed_backup_child"])
        .env(CHILD_DIR, &d.0)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // Sobald die erste Datei wächst, ist es mitten darin.
    let written = || {
        let files = std::fs::read_dir(&bdir).into_iter().flatten().flatten();
        files
            .map(|f| f.metadata().map_or(0, |m| m.len()))
            .sum::<u64>()
    };
    while written() < 1_000_000u64 {
        assert!(child.try_wait().unwrap().is_none());
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    for b in backup::list(&bdir).unwrap() {
        backup::verify(&bdir.join(&b.file_name)).unwrap();
    }
    let left = || {
        let files = std::fs::read_dir(&bdir).unwrap().flatten();
        files
            .map(|f| f.file_name().into_string().unwrap())
            .filter(|n| n.starts_with("weile-") && !n.ends_with(".db"))
            .collect::<Vec<_>>()
    };
    assert!(!left().is_empty(), "mitten im Sichern beendet");

    // Eine junge Datei schreibt vielleicht gerade ein anderer Rechner; eine alte ist liegengeblieben.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 60 * 60);
    let age = |p: &Path| {
        let f = std::fs::File::options().write(true).open(p).unwrap();
        f.set_modified(old).unwrap();
    };
    for n in left() {
        age(&bdir.join(n));
    }
    let journal = bdir.join("weile-2025-12-13_120501Z-manuell.db.tmp-journal");
    let foreign = bdir.join("notiz.db.tmp");
    let fresh = bdir.join("weile-2025-12-14_120501Z-taeglich.db.tmp");
    for p in [&journal, &foreign, &fresh] {
        std::fs::write(p, b"x").unwrap();
    }
    age(&journal);
    age(&foreign);
    let s = Store::open(&db).unwrap();
    s.backup_now(&bdir, Reason::Manual, T0 + DAY).unwrap();
    assert_eq!(left(), [fresh.file_name().unwrap().to_str().unwrap()]);
    assert!(foreign.exists());
}
