//! Bibliotheksordner (F22): Kopieren beim Verschieben und Aufräumen des alten Ordners.

use std::path::PathBuf;

use weile_core::backup::Reason;
use weile_core::library;
use weile_core::*;

const T0: i64 = 1_765_627_501_000;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tmp(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!(
        "weile-lib-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn library_in(dir: &std::path::Path) -> Store {
    Store::open(&dir.join(library::DB_FILE))
        .unwrap()
        .with_attachments_dir(dir.join("attachments"))
}

#[test]
fn copy_takes_database_attachments_and_backups_along() {
    let d = tmp("copy");
    let (a, b) = (d.0.join("alt"), d.0.join("neu"));
    std::fs::create_dir_all(&a).unwrap();
    let mut s = library_in(&a);
    let id = s.create_document(T0, "UTC", None).unwrap().id;
    s.set_title(&id, "Umzug", T0).unwrap();
    let att = s
        .add_attachment("bild.png", "image/png", b"png", T0)
        .unwrap();
    s.backup_now(&a.join("backups"), Reason::BeforeMove, T0)
        .unwrap();

    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(b.join(".DS_Store"), b"").unwrap(); // zählt nicht als Inhalt
    s.copy_library(&a, &b).unwrap();

    let moved = library_in(&b);
    assert_eq!(moved.get_meta(&id).unwrap().title, "Umzug");
    let (_, path) = moved.attachment_path(&att.attachment.hash).unwrap();
    assert!(path.starts_with(&b));
    assert_eq!(
        weile_core::backup::list(&b.join("backups")).unwrap().len(),
        1
    );
    // Das Original ist unverändert da.
    assert!(library::has_library(&a));
}

#[test]
fn copy_refuses_non_empty_folders_and_leaves_them_alone() {
    let d = tmp("busy");
    let (a, b) = (d.0.join("alt"), d.0.join("voll"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(b.join("wichtig.txt"), b"bleibt").unwrap();
    let s = library_in(&a);
    let err = s.copy_library(&a, &b).unwrap_err().to_string();
    assert!(err.contains("nicht leer"), "{err}");
    assert_eq!(std::fs::read(b.join("wichtig.txt")).unwrap(), b"bleibt");
    assert!(!b.join(library::DB_FILE).exists());
}

#[test]
fn removing_the_old_library_keeps_foreign_files() {
    let d = tmp("remove");
    let a = d.0.join("alt");
    std::fs::create_dir_all(&a).unwrap();
    {
        let mut s = library_in(&a);
        s.add_attachment("x.txt", "", b"x", T0).unwrap();
        s.backup_now(&a.join("backups"), Reason::Manual, T0)
            .unwrap();
    }
    std::fs::write(a.join("eigene-notiz.txt"), b"meins").unwrap();
    library::remove_library_files(&a).unwrap();
    assert!(!library::has_library(&a));
    assert!(!a.join("attachments").exists() && !a.join("backups").exists());
    assert_eq!(std::fs::read(a.join("eigene-notiz.txt")).unwrap(), b"meins");

    // Ohne fremde Dateien verschwindet auch der Ordner.
    let c = d.0.join("leer");
    std::fs::create_dir_all(&c).unwrap();
    drop(library_in(&c));
    library::remove_library_files(&c).unwrap();
    assert!(!c.exists());
}

#[test]
fn verify_rejects_folders_without_library() {
    let d = tmp("verify");
    assert!(library::verify_library(&d.0).is_err());
    drop(library_in(&d.0));
    library::verify_library(&d.0).unwrap();
}

// ------------------------------------------------------- Bibliothek aus Sicherung anlegen

/// Bibliothek mit Dokument und Anhang, gesichert nach `<dir>/backups`; gibt Sicherung und Kennung zurück.
fn backed_up(dir: &std::path::Path) -> (PathBuf, String, String) {
    std::fs::create_dir_all(dir).unwrap();
    let mut s = library_in(dir);
    let id = s.ensure_library_id().unwrap();
    let doc = s.create_document(T0, "UTC", None).unwrap().id;
    s.set_title(&doc, "Gerettet", T0).unwrap();
    let att = s
        .add_attachment("bild.png", "image/png", b"png", T0)
        .unwrap();
    let info = s
        .backup_now(&dir.join("backups"), Reason::Manual, T0)
        .unwrap();
    (
        dir.join("backups").join(info.file_name),
        id,
        att.attachment.hash,
    )
}

#[test]
fn restore_creates_openable_library() {
    let d = tmp("from-backup");
    let (file, _, hash) = backed_up(&d.0.join("alt"));
    let target = d.0.join("neu");
    std::fs::create_dir_all(&target).unwrap();

    let report = library::create_from_backup(&file, &target, &[]).unwrap();
    assert!(!report.attachments_missing);
    assert_eq!(report.attachments_copied, 1);
    library::verify_library(&target).unwrap();
    let s = library_in(&target);
    let titles: Vec<_> = s
        .list_documents(None, None, None)
        .unwrap()
        .into_iter()
        .map(|d| d.title)
        .collect();
    assert_eq!(titles, vec!["Gerettet".to_string()]);
    let (_, path) = s.attachment_path(&hash).unwrap();
    assert!(path.is_file());
    assert!(!target.join("weile.db.tmp").exists());
}

#[test]
fn restore_keeps_library_id() {
    let d = tmp("from-backup-id");
    let (file, id, _) = backed_up(&d.0.join("alt"));
    let target = d.0.join("neu");
    library::create_from_backup(&file, &target, &[]).unwrap();
    assert_eq!(library_in(&target).library_id().unwrap(), Some(id));
}

#[test]
fn restore_without_attachments_warns() {
    let d = tmp("from-backup-noatt");
    let (file, _, _) = backed_up(&d.0.join("alt"));
    // Nur die Datei liegt woanders, ohne attachments/ daneben.
    let lone = d.0.join("einzeln");
    std::fs::create_dir_all(&lone).unwrap();
    let copy = lone.join(file.file_name().unwrap());
    std::fs::copy(&file, &copy).unwrap();
    let target = d.0.join("neu");
    let report = library::create_from_backup(&copy, &target, &[]).unwrap();
    assert!(report.attachments_missing);
    assert_eq!(report.attachments_copied, 0);
    library::verify_library(&target).unwrap();
}

#[test]
fn restore_into_non_empty_dir_fails() {
    let d = tmp("from-backup-full");
    let (file, _, _) = backed_up(&d.0.join("alt"));
    let target = d.0.join("neu");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("notiz.txt"), b"meins").unwrap();
    assert!(library::create_from_backup(&file, &target, &[]).is_err());
    let left: Vec<_> = std::fs::read_dir(&target).unwrap().collect();
    assert_eq!(left.len(), 1);
    assert_eq!(std::fs::read(target.join("notiz.txt")).unwrap(), b"meins");
}

#[test]
fn restore_from_newer_version_fails() {
    let d = tmp("from-backup-newer");
    let (file, _, _) = backed_up(&d.0.join("alt"));
    {
        let c = rusqlite::Connection::open(&file).unwrap();
        c.pragma_update(None, "user_version", db::SCHEMA_VERSION + 1)
            .unwrap();
    }
    let target = d.0.join("neu");
    assert!(library::create_from_backup(&file, &target, &[]).is_err());
    assert!(!target.join(library::DB_FILE).exists());
}

#[test]
fn restore_resets_machine_specific_paths() {
    let d = tmp("from-backup-paths");
    let dir = d.0.join("alt");
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = library_in(&dir);
    for (k, v) in [
        ("backupDir", dir.join("backups").to_str().unwrap()),
        ("exportDir", "/alt/export"),
        ("secondBackupDir", "/cloud/Weile"),
    ] {
        s.set_setting(k, &serde_json::json!(v)).unwrap();
    }
    let info = s
        .backup_now(&dir.join("backups"), Reason::Manual, T0)
        .unwrap();
    let target = d.0.join("neu");
    library::create_from_backup(
        &dir.join("backups").join(&info.file_name),
        &target,
        &["backupDir", "exportDir"],
    )
    .unwrap();
    let n = library_in(&target);
    assert_eq!(n.get_setting("backupDir").unwrap(), None);
    assert_eq!(n.get_setting("exportDir").unwrap(), None);
    assert_eq!(n.second_backup_dir(), Some(PathBuf::from("/cloud/Weile")));
}
