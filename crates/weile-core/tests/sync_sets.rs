//! Mengen im Protokoll (Sync-Etappe 3a, Task 3): verschickte Erinnerungen, Mail-Importe und
//! Anhang-Metadaten reisen mit; bei gleichem Schlüssel gilt der Datensatz mit kleinerem
//! `(hlc, origin_device, uid)`, die anderen bleiben im Protokoll.

mod property_run;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use rusqlite::Connection;
use serde_json::json;
use weile_core::attachments::{self, CheckedFile};
use weile_core::backup::Reason;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
const T0: i64 = 1_796_000_000_000;

/// Räumt das Temp-Verzeichnis am Testende weg.
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp() -> TempDir {
    let d = std::env::temp_dir().join(format!("weile-sets-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&d).unwrap();
    TempDir(d)
}

/// Gerät A als Datei mit Anhangordner, Gerät B als Kopie davon mit eigenem Anhangordner.
fn pair() -> (TempDir, Store, Store) {
    let d = tmp();
    let mut a = Store::open(&d.0.join("dev-a.db"))
        .unwrap()
        .with_device("dev-a")
        .unwrap()
        .with_attachments_dir(d.0.join("att-a"));
    a.ensure_library_id().unwrap();
    let info = a.backup_now(&d.0, Reason::Manual, T0).unwrap();
    let path = d.0.join("dev-b.db");
    std::fs::rename(a.backup_dir(&d.0).join(&info.file_name), &path).unwrap();
    let b = Store::open(&path)
        .unwrap()
        .with_device("dev-b")
        .unwrap()
        .with_attachments_dir(d.0.join("att-b"));
    (d, a, b)
}

fn sync(a: &Store, b: &mut Store) -> Result<ImportReport> {
    let pkg = a.export_changes(&b.version_vector()?, usize::MAX)?;
    b.import_changes(&pkg, T0 + 10 * MIN)
}

fn para(id: &str, s: &str) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(json!([{"type": "text", "text": s, "styles": {}}])),
        children: vec![],
    }
}

fn note(s: &mut Store, text: &str, now: i64) -> String {
    let id = s.create_document(now, TZ, None).unwrap().id;
    s.save_document(&id, &[para("p", text)], now).unwrap();
    id
}

fn assert_in_sync(a: &Store, b: &Store) {
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
    assert_eq!(a.sync_invariant_violations().unwrap(), Vec::<String>::new());
    assert_eq!(b.sync_invariant_violations().unwrap(), Vec::<String>::new());
}

#[test]
fn reminder_records_of_older_versions_travel_and_silence_nobody() {
    let (_d, mut a, mut b) = pair();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    let task = Block {
        id: "t".into(),
        kind: blocks::TASK_TYPE.into(),
        props: json!({"checked": false}),
        content: Some(json!([{"type": "text", "text": "Anrufen", "styles": {}}])),
        children: vec![],
    };
    a.save_document(&id, &[task], T0).unwrap();
    let due = DueInput {
        at: T0 + 30 * MIN,
        all_day: false,
        tz: TZ.into(),
    };
    a.set_task_due(&id, "t", Some(&due), T0 + MIN).unwrap();
    sync(&a, &mut b).unwrap();
    let at = T0 + 31 * MIN;
    assert_eq!(
        b.pending_reminders(at, 0).unwrap().len(),
        1,
        "B kennt die Aufgabe"
    );

    let pending = a.pending_reminders(at, 0).unwrap();
    assert_eq!(pending.len(), 1);
    assert!(a.share_reminder(&pending[0], due.at, at).unwrap());
    assert!(
        a.pending_reminders(at + MIN, 0).unwrap().is_empty(),
        "A hat sie selbst gezeigt"
    );
    sync(&a, &mut b).unwrap();
    let rows = b.object_digests(None).unwrap();
    assert!(rows.keys().any(|k| k.starts_with("rem:")), "{rows:?}");
    let pending = b.pending_reminders(at + MIN, 0).unwrap();
    assert_eq!(pending.len(), 1, "B erinnert selbst");
    b.mark_reminded(&pending).unwrap();
    assert!(b.pending_reminders(at + MIN, 0).unwrap().is_empty());
    sync(&b, &mut a).unwrap();
    assert_in_sync(&a, &b);
}

#[test]
fn mail_import_dedup_across_devices() {
    let (_d, mut a, mut b) = pair();
    // Offline auf beiden dieselbe Mail importiert, auf A früher.
    let da = note(&mut a, "Mail auf A", T0 + MIN);
    a.record_mail_import("k1", &da, T0 + MIN).unwrap();
    let db = note(&mut b, "Mail auf B", T0 + 2 * MIN);
    b.record_mail_import("k1", &db, T0 + 2 * MIN).unwrap();
    assert_eq!(b.mail_import("k1").unwrap(), Some(Some(db.clone())));

    // B bekommt zuerst den früheren Import: Die sichtbare Zeile wechselt auf A's Notiz.
    sync(&a, &mut b).unwrap();
    assert_eq!(b.mail_import("k1").unwrap(), Some(Some(da.clone())));
    // A bekommt den späteren: Die sichtbare Zeile bleibt.
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert_eq!(s.mail_import("k1").unwrap(), Some(Some(da.clone())));
        assert_eq!(s.mail_import_count().unwrap(), 1);
        // Beide Notizen bleiben.
        assert!(s.get_document(&da).is_ok());
        assert!(s.get_document(&db).is_ok());
    }
    assert_in_sync(&a, &b);
    // Beide Datensätze stehen im Prüfwert: Ein drittes Gerät bekommt beide.
    let digests = a.object_digests(None).unwrap();
    assert!(digests.contains_key("mail:k1"));
}

/// Pfad der Anhangdatei unter `dir` (Ablage wie in `attachments`).
fn att_file(dir: &Path, hash: &str, ext: &str) -> PathBuf {
    dir.join(&hash[..2]).join(format!("{hash}.{ext}"))
}

#[test]
fn attachment_metadata_travels() {
    let (d, mut a, mut b) = pair();
    let added = a
        .add_attachment("Plan.pdf", "application/pdf", b"%PDF-1.4 Plan", T0 + MIN)
        .unwrap();
    let hash = added.attachment.hash.clone();
    let id = a.create_document(T0 + MIN, TZ, None).unwrap().id;
    let file = Block {
        id: "f".into(),
        kind: "file".into(),
        props: json!({"url": added.url, "name": "Plan.pdf", "caption": ""}),
        content: None,
        children: vec![],
    };
    a.save_document(&id, &[file], T0 + MIN).unwrap();
    sync(&a, &mut b).unwrap();

    assert_eq!(b.attachment(&hash).unwrap(), added.attachment);
    assert!(b.attachment_path(&hash).is_err(), "die Datei fehlt noch");
    let key = format!("att:{hash}");
    let da = a.object_digests(None).unwrap();
    let db = b.object_digests(None).unwrap();
    assert!(da.contains_key(&key));
    assert_ne!(da[&key], db[&key]);

    // Liegt die Datei auch auf B, sind die Prüfwerte gleich: Der Unterschied war nur `present`.
    let target = att_file(&d.0.join("att-b"), &hash, "pdf");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::copy(att_file(&d.0.join("att-a"), &hash, "pdf"), &target).unwrap();
    assert_eq!(b.object_digests(None).unwrap()[&key], da[&key]);
    assert_in_sync(&a, &b);
}

#[test]
fn foreign_attachment_with_bad_extension_is_rejected() {
    let (_d, mut a, mut b) = pair();
    a.add_attachment("x.txt", "text/plain", b"x", T0 + MIN)
        .unwrap();
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let e = pkg
        .entries
        .iter_mut()
        .find(|e| e.kind == ChangeKind::Attachment)
        .expect("Anhang im Paket");
    e.record["ext"] = json!("../../x");
    let err = b.import_changes(&pkg, T0 + 10 * MIN).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "war {err:?}");
}

#[test]
fn migration_18_backfills_uids() {
    let d = tmp();
    let path = d.0.join("w.db");
    {
        let mut c = Connection::open(&path).unwrap();
        db::migrate_to(&mut c, 17).unwrap();
        c.execute_batch(
            "INSERT INTO reminders_sent (document_id, block_id, due_at, sent_at) VALUES ('d1', 'b1', 100, 2000);
             INSERT INTO reminders_sent (document_id, block_id, due_at, sent_at) VALUES ('d1', 'b2', 100, 2000);
             INSERT INTO mail_imports (message_key, document_id, imported_at) VALUES ('k1', NULL, 3000);
             INSERT INTO attachments (hash, name, mime, ext, size, created_at)
               VALUES ('aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 'a.txt', 'text/plain', 'txt', 1, 4000);",
        )
        .unwrap();
        db::migrate(&mut c).unwrap();
        assert_eq!(db::schema_version(&c).unwrap(), db::SCHEMA_VERSION);
        let rows: Vec<(String, i64, i64, String)> = c
            .prepare(
                "SELECT uid, hlc, sent_at, origin_device FROM reminders_sent \
                 UNION ALL SELECT uid, hlc, imported_at, origin_device FROM mail_imports \
                 UNION ALL SELECT uid, hlc, created_at, origin_device FROM attachments",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(rows.len(), 4);
        let uids: std::collections::BTreeSet<&String> = rows.iter().map(|r| &r.0).collect();
        assert_eq!(uids.len(), 4, "eindeutige uid");
        for (uid, hlc, at, origin) in &rows {
            assert_eq!(uid.len(), 32);
            assert!(*hlc > 0);
            assert_eq!(*hlc, at << 16);
            assert_eq!(origin, "");
        }
        // Jede Zeile steht im Protokoll.
        let logged: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sync_changes WHERE kind IN ('reminder', 'mail_import', 'attachment')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(logged, 4);
        // Neue Arten sind erlaubt, unbekannte nicht.
        for kind in ["calendar", "event_note"] {
            c.execute(
                "INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) VALUES ('x', ?1, ?2, ?2, 1, 1)",
                rusqlite::params![if kind == "calendar" { 1 } else { 2 }, kind],
            )
            .unwrap();
        }
        assert!(c
            .execute(
                "INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) VALUES ('x', 3, 'y', 'y', 1, 1)",
                [],
            )
            .is_err());
        c.execute("DELETE FROM sync_changes WHERE origin_device = 'x'", [])
            .unwrap();
        c.execute("DELETE FROM sync_seq WHERE origin_device = 'x'", [])
            .unwrap();
    }
    let s = Store::open(&path).unwrap().with_device("dev-a").unwrap();
    assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
    let unclaimed: i64 = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT (SELECT COUNT(*) FROM reminders_sent WHERE origin_device != 'dev-a') \
                  + (SELECT COUNT(*) FROM mail_imports WHERE origin_device != 'dev-a') \
                  + (SELECT COUNT(*) FROM attachments WHERE origin_device != 'dev-a') \
                  + (SELECT COUNT(*) FROM sync_changes WHERE origin_device != 'dev-a')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(unclaimed, 0);
    assert_eq!(s.mail_import("k1").unwrap(), Some(None));
}

#[test]
fn sets_converge_in_property_run() {
    let s = property_run::property(
        "sets_converge_in_property_run",
        3,
        30,
        property_run::Mode::Sets,
    );
    // Ein Teil der Seeds (`WEILE_SYNC_PART`) trifft nicht unbedingt jeden Fall.
    if s.seeds >= 30 {
        assert!(s.reminders > 0 && s.mail_imports > 0 && s.settings > 0);
        assert!(
            s.set_duplicates > 0,
            "offline doppelt erzeugte Schlüssel kommen vor"
        );
    }
}

#[test]
fn same_attachment_under_two_names_converges() {
    let (_d, mut a, mut b) = pair();
    // Derselbe Inhalt offline auf beiden, unter verschiedener Endung; A war früher.
    let first = a
        .add_attachment("Foto.jpg", "image/jpeg", b"jpegdaten", T0 + MIN)
        .unwrap();
    b.add_attachment("Foto.jpeg", "image/jpeg", b"jpegdaten", T0 + 2 * MIN)
        .unwrap();
    let hash = first.attachment.hash.clone();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert_eq!(s.attachment(&hash).unwrap(), first.attachment);
        let (_, path) = s.attachment_path(&hash).unwrap();
        assert_eq!(
            path.extension().unwrap(),
            "jpg",
            "Datei folgt der sichtbaren Endung"
        );
        assert_eq!(std::fs::read(path).unwrap(), b"jpegdaten");
    }
    assert_in_sync(&a, &b);
}

/// Anhang auf A, eingebunden in ein Dokument, Metadaten nach B übertragen (Datei fehlt dort).
fn attachment_on_a_only(a: &mut Store, b: &mut Store) -> String {
    let added = a
        .add_attachment("Plan.pdf", "application/pdf", b"%PDF-1.4 Plan", T0 + MIN)
        .unwrap();
    let id = a.create_document(T0 + MIN, TZ, None).unwrap().id;
    let file = Block {
        id: "f".into(),
        kind: "file".into(),
        props: json!({"url": added.url, "name": "Plan.pdf", "caption": ""}),
        content: None,
        children: vec![],
    };
    a.save_document(&id, &[file], T0 + MIN).unwrap();
    sync(a, b).unwrap();
    added.attachment.hash
}

#[test]
fn missing_attachment_listed_and_stored() {
    let (d, mut a, mut b) = pair();
    let hash = attachment_on_a_only(&mut a, &mut b);
    assert!(a.missing_attachments().unwrap().is_empty());
    assert_eq!(b.missing_attachments().unwrap(), vec![hash.clone()]);

    let incoming = d.0.join("incoming");
    std::fs::create_dir_all(&incoming).unwrap();
    // Falscher Inhalt: abgewiesen, die Quelle bleibt, am Ziel liegt nichts.
    let wrong = incoming.join("falsch");
    std::fs::write(&wrong, b"%PDF-1.4 Plon").unwrap();
    let err = b.store_attachment_file(&hash, &wrong).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "war {err:?}");
    assert!(wrong.is_file());
    assert_eq!(b.missing_attachments().unwrap(), vec![hash.clone()]);
    let target = att_file(&d.0.join("att-b"), &hash, "pdf");
    assert!(!target.exists());

    // Kein Hash (wird zum Pfad) oder unbekannte Metadaten.
    let err = b.store_attachment_file("../../x", &wrong).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "war {err:?}");
    let other = "0".repeat(64);
    let err = b.store_attachment_file(&other, &wrong).unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "war {err:?}");

    // Richtiger Inhalt: verschoben, nichts mehr fehlt, keine Reste im Ordner.
    let right = incoming.join("richtig");
    std::fs::write(&right, b"%PDF-1.4 Plan").unwrap();
    b.store_attachment_file(&hash, &right).unwrap();
    assert!(!right.exists());
    assert!(b.missing_attachments().unwrap().is_empty());
    let (_, path) = b.attachment_path(&hash).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"%PDF-1.4 Plan");
    let names: Vec<_> = std::fs::read_dir(target.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec![format!("{hash}.pdf")]);
    assert_in_sync(&a, &b);
}

/// Geprüft wird ohne den `Store`. Was bis zum Ablegen geschieht, schadet nicht: Der alte Name wird
/// überschrieben, es wird aufgeräumt, dieselbe Datei kommt ein zweites Mal an.
#[test]
fn checked_file_survives_until_it_is_placed() {
    let (d, mut a, mut b) = pair();
    let hash = attachment_on_a_only(&mut a, &mut b);
    let dir = d.0.join("att-b");
    let part = dir.join(attachments::PART_DIR).join(&hash);
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    let arrive = || {
        std::fs::write(&part, b"%PDF-1.4 Plan").unwrap();
        CheckedFile::check(&dir, &hash, &part, &AtomicBool::new(false)).unwrap()
    };
    let (first, second) = (arrive(), arrive());
    std::fs::write(&part, b"ganz etwas anderes").unwrap();
    assert!(b.gc_attachments().unwrap().is_empty());
    b.place_attachment_file(first).unwrap();
    let (_, path) = b.attachment_path(&hash).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.4 Plan");
    b.place_attachment_file(second).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"%PDF-1.4 Plan");
    // Übrig ist nur, was jemand am alten Platz abgelegt hat.
    assert_eq!(std::fs::read(&part).unwrap(), b"ganz etwas anderes");
    let left = std::fs::read_dir(part.parent().unwrap()).unwrap().count();
    assert_eq!(left, 1);
}

/// Ist der Anhang inzwischen aufgeräumt (niemand verweist mehr auf ihn), entsteht keine
/// herrenlose Datei.
#[test]
fn checked_file_of_a_forgotten_attachment_is_not_placed() {
    let (d, mut a, mut b) = pair();
    let hash = attachment_on_a_only(&mut a, &mut b);
    let (dir, part) = (d.0.join("att-b"), d.0.join("teil"));
    std::fs::write(&part, b"%PDF-1.4 Plan").unwrap();
    let checked = CheckedFile::check(&dir, &hash, &part, &AtomicBool::new(false)).unwrap();
    for doc in b.documents_with_attachment(&hash).unwrap() {
        b.trash(&doc, T0 + MIN).unwrap();
        b.purge(&doc, T0 + MIN).unwrap();
    }
    b.gc_attachments().unwrap();
    let err = b.place_attachment_file(checked).unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "war {err:?}");
    assert!(!att_file(&dir, &hash, "pdf").exists());
    assert!(part.is_file());
}

fn peer(id: &str) -> SyncPeer {
    SyncPeer {
        device_id: id.into(),
        name: id.into(),
        fingerprint: "f".repeat(64),
        address: String::new(),
        acked: Default::default(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        app_version: String::new(),
        schema_version: 18,
        paired_at: T0,
        last_check: None,
    }
}

#[test]
fn gc_waits_for_full_sync() {
    let (d, mut a, mut b) = pair();
    let orphan = a
        .add_attachment("weg.txt", "text/plain", b"verwaist", T0 + MIN)
        .unwrap()
        .attachment
        .hash;
    let orphan_file = att_file(&d.0.join("att-a"), &orphan, "txt");
    a.add_sync_peer(&peer("dev-b")).unwrap();
    assert!(a.gc_attachments_synced(false).unwrap().is_empty());
    assert!(orphan_file.is_file());
    assert!(a.attachment(&orphan).is_ok());
    assert_eq!(a.gc_attachments_synced(true).unwrap(), vec![orphan.clone()]);
    assert!(!orphan_file.exists());
    assert!(a.attachment(&orphan).is_err());

    // Fehlt eine Datei (unvollständig empfangen), wird auch bei vollem Abgleich nichts gelöscht.
    let hash = attachment_on_a_only(&mut a, &mut b);
    let orphan = b
        .add_attachment("weg.txt", "text/plain", b"verwaist", T0 + MIN)
        .unwrap()
        .attachment
        .hash;
    b.add_sync_peer(&peer("dev-a")).unwrap();
    assert_eq!(b.missing_attachments().unwrap(), vec![hash]);
    assert!(b.gc_attachments_synced(true).unwrap().is_empty());
    assert!(b.attachment(&orphan).is_ok());

    // Ohne Gegenstellen wie `gc_attachments`.
    b.leave_sync().unwrap();
    assert_eq!(b.gc_attachments_synced(false).unwrap(), vec![orphan]);
}

/// N1: Wann ein Gerät verwaiste Anhänge aufräumt, hängt von seinen Gegenstellen ab (U7); die
/// Prüfung darf den Unterschied nicht sehen und die Reparatur bringt den Datensatz nicht zurück.
#[test]
fn orphan_attachment_is_left_out_of_the_check() {
    let (_d, mut a, mut b) = pair();
    let hash = attachment_on_a_only(&mut a, &mut b);
    let key = format!("att:{hash}");
    assert!(a.object_digests(None).unwrap().contains_key(&key));
    // B hat eine Gegenstelle, die fehlt: B räumt nicht auf. A ohne Gegenstellen räumt sofort auf.
    b.add_sync_peer(&peer("dev-c")).unwrap();
    let doc = a.list_documents(None, None, None).unwrap()[0].id.clone();
    a.trash(&doc, T0 + 2 * MIN).unwrap();
    a.purge(&doc, T0 + 3 * MIN).unwrap();
    assert!(a.attachment(&hash).is_err());
    sync(&a, &mut b).unwrap();
    assert!(b.attachment(&hash).is_ok());
    assert!(!b.object_digests(None).unwrap().contains_key(&key));
    assert_in_sync(&a, &b);
    let pkg = b.objects_for_keys(std::slice::from_ref(&key)).unwrap();
    assert!(pkg.entries.is_empty(), "{:?}", pkg.entries);
}

#[test]
fn gc_searches_only_after_a_deletion() {
    let (d, mut a, _b) = pair();
    a.add_sync_peer(&peer("dev-b")).unwrap();
    // Nach dem Öffnen wird einmal gesucht, danach erst wieder nach einem Aufruf ohne
    // vollständigen Abgleich (so meldet jedes endgültige Löschen).
    assert!(a.gc_attachments_synced(true).unwrap().is_empty());
    let orphan = a
        .add_attachment("weg.txt", "text/plain", b"verwaist", T0 + MIN)
        .unwrap()
        .attachment
        .hash;
    let orphan_file = att_file(&d.0.join("att-a"), &orphan, "txt");
    assert!(a.gc_attachments_synced(true).unwrap().is_empty());
    assert!(orphan_file.is_file());
    assert!(a.gc_attachments_synced(false).unwrap().is_empty());
    assert_eq!(a.gc_attachments_synced(true).unwrap(), vec![orphan]);
    assert!(!orphan_file.exists());
}

#[test]
fn align_failure_does_not_fail_import() {
    let (d, mut a, mut b) = pair();
    let first = a
        .add_attachment("Foto.jpg", "image/jpeg", b"jpegdaten", T0 + MIN)
        .unwrap();
    b.add_attachment("Foto.jpeg", "image/jpeg", b"jpegdaten", T0 + 2 * MIN)
        .unwrap();
    let hash = first.attachment.hash.clone();
    // Am Zielpfad der Umbenennung liegt ein Ordner: Das Umbenennen scheitert.
    let blocker = att_file(&d.0.join("att-b"), &hash, "jpg");
    std::fs::create_dir_all(blocker.join("drin")).unwrap();
    let r = sync(&a, &mut b).unwrap();
    assert!(r.applied > 0);
    assert_eq!(b.attachment(&hash).unwrap(), first.attachment);
}
