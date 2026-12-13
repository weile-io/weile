//! Bibliotheksordner (F22): Kopieren beim Verschieben und Aufräumen des alten Ordners.

use std::path::PathBuf;

use context_core::backup::Reason;
use context_core::library;
use context_core::*;

const T0: i64 = 1_765_627_501_000;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tmp(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!(
        "context-lib-{name}-{}-{:?}",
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
        context_core::backup::list(&b.join("backups"))
            .unwrap()
            .len(),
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
