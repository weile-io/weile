//! Gegenstellen, Schnappschuss zum Beitreten und Sicherungen pro Gerät (Sync-Etappe 3a, Aufgabe 6).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::json;
use weile_core::backup::{self, Reason, Tags};
use weile_core::library::{self, JoinReport};
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const T0: i64 = 1_796_000_000_000;
const DAY: i64 = 86_400_000;
const DEV_A: &str = "00000001-0000-7000-8000-000000000001";
const DEV_B: &str = "00000002-0000-7000-8000-000000000002";

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tmp(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!(
        "weile-peers-{name}-{}-{}",
        std::process::id(),
        uuid::Uuid::now_v7()
    ));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn open(path: &Path, device: &str) -> Store {
    Store::open(path).unwrap().with_device(device).unwrap()
}

fn open_dir(dir: &Path, device: &str) -> Store {
    std::fs::create_dir_all(dir).unwrap();
    open(&dir.join("weile.db"), device).with_attachments_dir(dir.join("attachments"))
}

fn note(s: &mut Store, title: &str, now: i64) {
    let id = s.create_document(now, TZ, None).unwrap().id;
    s.set_title(&id, title, now).unwrap();
}

/// `device.json`, wie sie vor den Kennungen je Bibliothek aussah.
fn old_device_file(cfg: &Path, id: &str) {
    std::fs::create_dir_all(cfg).unwrap();
    let text = json!({ "deviceId": id }).to_string();
    std::fs::write(cfg.join("device.json"), text).unwrap();
}

fn device_file(cfg: &Path) -> serde_json::Value {
    let text = std::fs::read_to_string(cfg.join("device.json")).unwrap();
    serde_json::from_str(&text).unwrap()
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

fn peer(id: &str, fp: &str) -> SyncPeer {
    SyncPeer {
        device_id: id.into(),
        name: format!("Gerät {id}"),
        fingerprint: fp.into(),
        address: "127.0.0.1:4711".into(),
        acked: BTreeMap::from([("dev-a".to_string(), 7)]),
        last_seen: Some(5),
        last_sync: None,
        last_error: String::new(),
        app_version: "0.2.0".into(),
        schema_version: 18,
        paired_at: 3,
        last_check: None,
    }
}

#[test]
fn peer_roundtrip_and_lookup_by_fingerprint() {
    let mut s = Store::open_in_memory().unwrap();
    assert!(s.sync_peers().unwrap().is_empty());
    let (p1, p2) = (peer("p1", &"a".repeat(64)), peer("p2", &"b".repeat(64)));
    s.add_sync_peer(&p1).unwrap();
    s.add_sync_peer(&p2).unwrap();
    assert_eq!(s.sync_peers().unwrap(), vec![p1.clone(), p2.clone()]);
    assert_eq!(s.peer_by_fingerprint(&"b".repeat(64)).unwrap(), Some(p2));
    assert_eq!(s.peer_by_fingerprint(&"c".repeat(64)).unwrap(), None);
    // Kennung und Fingerabdruck sind eindeutig.
    assert!(s.add_sync_peer(&p1).is_err());
    assert!(s.add_sync_peer(&peer("p3", &"a".repeat(64))).is_err());

    let mut upd = p1.clone();
    upd.address = "10.0.0.2:1".into();
    upd.last_sync = Some(99);
    upd.last_error = "weg".into();
    upd.acked.insert("dev-b".into(), 3);
    s.update_sync_peer(&upd).unwrap();
    assert_eq!(s.peer_by_fingerprint(&"a".repeat(64)).unwrap(), Some(upd));
    assert!(s.update_sync_peer(&peer("fremd", "x")).is_err());

    s.remove_sync_peer("p1").unwrap();
    s.remove_sync_peer("gibt-es-nicht").unwrap();
    assert_eq!(s.sync_peers().unwrap().len(), 1);
    s.leave_sync().unwrap();
    assert!(s.sync_peers().unwrap().is_empty());
}

#[test]
fn snapshot_drops_peers_and_device_settings() {
    let d = tmp("snap");
    let mut a = open(&d.0.join("a.db"), DEV_A);
    note(&mut a, "Eins", T0);
    note(&mut a, "Zwei", T0 + 1000);
    a.set_setting("backupDir", &json!("/irgendwo")).unwrap();
    a.set_setting("theme", &json!("dunkel")).unwrap();
    a.add_sync_peer(&peer("p1", &"a".repeat(64))).unwrap();

    let target = d.0.join("snapshot.db");
    a.sync_snapshot(&target, &["backupDir"]).unwrap();

    let snap = Store::open(&target).unwrap();
    assert_eq!(snap.get_setting("backupDir").unwrap(), None);
    assert_eq!(snap.get_setting("theme").unwrap(), Some(json!("dunkel")));
    assert!(snap.sync_peers().unwrap().is_empty());
    assert_eq!(
        snap.sync_digest().unwrap().root,
        a.sync_digest().unwrap().root
    );
    // Das Original bleibt unberührt.
    assert_eq!(
        a.get_setting("backupDir").unwrap(),
        Some(json!("/irgendwo"))
    );
    assert_eq!(a.sync_peers().unwrap().len(), 1);
    // Ein vorhandenes Ziel wird nicht überschrieben.
    assert!(a.sync_snapshot(&target, &[]).is_err());
}

/// Tritt ein Gerät mit einem älteren Weile bei, führt es nach alten Regeln zusammen. Stünde in seiner Kopie schon die
/// Nummer der neuen, rechnete es nach dem Update nie neu.
#[test]
fn snapshot_does_not_say_which_rules_merged_it() {
    let d = tmp("snap-rule");
    let a = open(&d.0.join("a.db"), DEV_A);
    let rule = |c: &rusqlite::Connection| -> i64 {
        let sql = "SELECT count(*) FROM settings WHERE key = 'merge_rule'";
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    let target = d.0.join("snapshot.db");
    a.sync_snapshot(&target, &[]).unwrap();
    assert_eq!(rule(&rusqlite::Connection::open(&target).unwrap()), 0);
    // Hier bleibt sie, und dieses Weile trägt sie in der Kopie beim Öffnen wieder ein.
    assert!(a.get_setting("merge_rule").unwrap().is_some());
    drop(Store::open(&target).unwrap());
    assert_eq!(rule(&rusqlite::Connection::open(&target).unwrap()), 1);
}

#[test]
fn join_replaces_library_with_backup_first() {
    let d = tmp("join");
    // A: der Verbund, dem B beitritt.
    let mut a = open(&d.0.join("a.db"), DEV_A);
    note(&mut a, "Von A", T0);
    note(&mut a, "Noch von A", T0 + 1000);
    let snapshot = d.0.join("snapshot.db");
    a.sync_snapshot(&snapshot, &[]).unwrap();
    let a_attachments = d.0.join("a-attachments/ab");
    std::fs::create_dir_all(&a_attachments).unwrap();
    std::fs::write(a_attachments.join("datei.bin"), b"anhang").unwrap();

    // B: schon drei eigene Notizen.
    let db_dir = d.0.join("b");
    let backups = d.0.join("b-backups");
    std::fs::create_dir_all(&db_dir).unwrap();
    {
        let mut b = open(&db_dir.join("weile.db"), DEV_B);
        for i in 0..3 {
            note(&mut b, &format!("Von B {i}"), T0 + i);
        }
        assert!(b.version_vector().unwrap().contains_key(DEV_B));
    } // geschlossen: kein Store hält die Datei beim Ersetzen offen

    let report = library::join_from_snapshot(
        &snapshot,
        Some(&d.0.join("a-attachments")),
        &db_dir,
        &backups,
        DEV_B,
        T0 + 5000,
    )
    .unwrap();
    assert_eq!(report.previous_documents, 3);
    let saved = backup::list(&backups).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].reason, Reason::BeforeSync);
    assert_eq!(saved[0].file_name, report.backup_file);
    assert!(report.backup_file.ends_with("-vor-sync-00000002.db"));
    let old = Store::open(&backups.join(&report.backup_file)).unwrap();
    assert_eq!(titles(&old), ["Von B 0", "Von B 1", "Von B 2"]);
    drop(old);
    assert_eq!(
        std::fs::read(db_dir.join("attachments/ab/datei.bin")).unwrap(),
        b"anhang"
    );
    assert!(!db_dir.join("weile.db.join.tmp").exists());

    // Danach: Stand von A, aber B behält seine eigene Gerätekennung.
    let mut b = open(&db_dir.join("weile.db"), DEV_B);
    assert_eq!(titles(&b), ["Noch von A", "Von A"]);
    assert_eq!(b.device_id(), DEV_B);
    assert_eq!(b.sync_digest().unwrap().root, a.sync_digest().unwrap().root);
    // Das Protokoll von A ist vollständig da, das alte von B nicht.
    let vv = b.version_vector().unwrap();
    assert_eq!(vv, a.version_vector().unwrap());
    assert!(!vv.contains_key(DEV_B));
    // Neue Änderungen tragen B, nicht A.
    note(&mut b, "Neu auf B", T0 + 9000);
    let vv = b.version_vector().unwrap();
    assert!(vv.contains_key(DEV_B));
    assert_eq!(vv[DEV_A], a.version_vector().unwrap()[DEV_A]);
    assert!(b.sync_invariant_violations().unwrap().is_empty());
}

#[test]
fn join_without_existing_library_makes_no_backup() {
    let d = tmp("join-fresh");
    let mut a = open(&d.0.join("a.db"), DEV_A);
    note(&mut a, "Von A", T0);
    let snapshot = d.0.join("snapshot.db");
    a.sync_snapshot(&snapshot, &[]).unwrap();
    let report = library::join_from_snapshot(
        &snapshot,
        None,
        &d.0.join("neu"),
        &d.0.join("backups"),
        DEV_B,
        T0,
    )
    .unwrap();
    assert_eq!(
        report,
        JoinReport {
            backup_file: String::new(),
            previous_documents: 0,
            device_id: DEV_B.into(),
        }
    );
    assert_eq!(titles(&open(&d.0.join("neu/weile.db"), DEV_B)), ["Von A"]);
}

#[test]
fn failed_join_leaves_old_library_untouched() {
    let d = tmp("join-bad");
    let db_dir = d.0.join("b");
    std::fs::create_dir_all(&db_dir).unwrap();
    {
        let mut b = open(&db_dir.join("weile.db"), DEV_B);
        note(&mut b, "Meine", T0);
    }
    let before = std::fs::read(db_dir.join("weile.db")).unwrap();

    // Kein SQLite.
    let junk = d.0.join("junk.db");
    std::fs::write(&junk, b"das ist keine Datenbank, nur Text, lang genug").unwrap();
    assert!(library::join_from_snapshot(&junk, None, &db_dir, &d.0.join("bk"), DEV_B, T0).is_err());
    // Eine Weile-Datenbank aus einer neueren Version.
    let newer = d.0.join("newer.db");
    open(&d.0.join("x.db"), DEV_A)
        .sync_snapshot(&newer, &[])
        .unwrap();
    rusqlite::Connection::open(&newer)
        .unwrap()
        .pragma_update(None, "user_version", 9999)
        .unwrap();
    assert!(
        library::join_from_snapshot(&newer, None, &db_dir, &d.0.join("bk"), DEV_B, T0).is_err()
    );

    assert_eq!(std::fs::read(db_dir.join("weile.db")).unwrap(), before);
    assert!(!db_dir.join("weile.db.join.tmp").exists());
    assert!(backup::list(&d.0.join("bk")).unwrap().is_empty());
    assert_eq!(titles(&open(&db_dir.join("weile.db"), DEV_B)), ["Meine"]);
}

#[test]
fn backup_names_carry_device_and_prune_only_own() {
    let d = tmp("names");
    let dir = d.0.join("shared");
    let mut a = open(&d.0.join("a.db"), DEV_A);
    let mut b = open(&d.0.join("b.db"), DEV_B);
    note(&mut a, "A", T0);
    note(&mut b, "B", T0);
    for i in 0..10 {
        a.backup_now(&dir, Reason::Daily, T0 + i * DAY).unwrap();
        // Gleiche Sekunde wie bei A: nur das Kürzel trennt die Dateien.
        b.backup_now(&dir, Reason::Daily, T0 + i * DAY).unwrap();
    }
    let all = backup::list(&dir).unwrap();
    let of = |tag: &str| -> usize {
        all.iter()
            .filter(|f| f.file_name.contains(&format!("-taeglich-{tag}")))
            .count()
    };
    // Beide Geräte räumen nur sich selbst auf: keines hat Dateien des anderen gelöscht.
    assert_eq!(of("00000001") + of("00000002"), all.len());
    assert!(
        of("00000001") < 10 && of("00000002") < 10,
        "es wurde aufgeräumt"
    );
    // Bei gleichem Alter bleibt je Gerät dieselbe Zahl: A hat nichts von B mitgezählt.
    assert_eq!(of("00000001"), of("00000002"));
    assert_eq!(
        backup::device_of(&all[0].file_name)
            .as_deref()
            .map(str::len),
        Some(8)
    );

    // Ein Aufräumen von A allein lässt B vollständig stehen.
    let extra = b.backup_now(&dir, Reason::Manual, T0 + 11 * DAY).unwrap();
    let before_b = backup::list(&dir)
        .unwrap()
        .iter()
        .filter(|f| backup::device_of(&f.file_name).as_deref() == Some("00000002"))
        .count();
    a.backup_now(&dir, Reason::Manual, T0 + 40 * DAY).unwrap();
    assert!(dir.join(&extra.file_name).is_file());
    let after = backup::list(&dir).unwrap();
    let count_b = after
        .iter()
        .filter(|f| backup::device_of(&f.file_name).as_deref() == Some("00000002"))
        .count();
    assert_eq!(count_b, before_b);

    // Alte Namen ohne Kürzel bleiben lesbar und gelten für jeden.
    assert_eq!(
        backup::device_of("weile-2025-12-13_120501Z-taeglich.db"),
        None
    );
    assert_eq!(
        backup::device_of("weile-2025-12-13_120501Z-vor-sync-00000001-2.db").as_deref(),
        Some("00000001")
    );
}

/// Sicherungen von vor einem Wechsel der Gerätekennung zählen mit, die anderer Geräte und solche
/// ohne Kürzel (von wem auch immer) am zweiten Ort nicht.
#[test]
fn old_device_backups_are_pruned_too() {
    let d = tmp("prune-former");
    let (lib, bdir, cfg) = (d.0.join("lib"), d.0.join("backups"), d.0.join("cfg"));
    let cloud = d.0.join("cloud");
    for dir in [&lib, &bdir, &cloud] {
        std::fs::create_dir_all(dir).unwrap();
    }
    old_device_file(&cfg, DEV_A);
    let day = |i: i64| T0 + i * DAY;
    let (s, _) = sync::device::open_library_store(&lib, &bdir, &cfg, day(0)).unwrap();
    for i in 1..10 {
        s.backup_now(&bdir, Reason::Daily, day(i)).unwrap();
    }
    let id = s.library_id().unwrap().unwrap();
    // Am zweiten Ort liegen zusätzlich die von Gerät B und eine ohne Kürzel, alle gleich alt.
    let mut others = Vec::new();
    for b in backup::list(&bdir).unwrap() {
        for tag in ["-00000002", ""] {
            let name = b.file_name.replace("-00000001", tag);
            std::fs::copy(bdir.join(&b.file_name), cloud.join(&name)).unwrap();
            others.push(name);
        }
    }
    second::sync(&id, &s.backup_tags().unwrap(), &bdir, &cloud, day(9)).unwrap();
    drop(s);

    // Die Bibliothek weiß ihre Kennung nicht mehr und bekommt eine neue.
    let conn = rusqlite::Connection::open(lib.join("weile.db")).unwrap();
    conn.execute("DELETE FROM settings WHERE key = 'lastDevice'", [])
        .unwrap();
    drop(conn);
    // Die tägliche beim Öffnen trägt schon das neue Kürzel und räumt die alten mit auf.
    let (s, _) = sync::device::open_library_store(&lib, &bdir, &cfg, day(10)).unwrap();
    let new = s.device_id().to_string();
    assert_ne!(new, DEV_A);
    let mut tags = vec!["00000001".to_string(), backup::device_tag(&new)];
    tags.sort();
    assert_eq!(s.device_tags(), tags);
    for i in 11..40 {
        s.backup_now(&bdir, Reason::Daily, day(i)).unwrap();
        second::sync(&id, &s.backup_tags().unwrap(), &bdir, &cloud, day(i)).unwrap();
    }
    let with_tag = |dir: &Path, tag: &str| {
        let all = backup::list(dir).unwrap();
        all.into_iter()
            .filter(|b| backup::device_of(&b.file_name).as_deref() == Some(tag))
            .count()
    };
    for dir in [&bdir, &cloud] {
        // Übrig sind höchstens die Wochen- und Monatsstände.
        assert!(with_tag(dir, "00000001") <= 3, "{}", dir.display());
        assert!(backup::list(dir).unwrap().len() < 20 + others.len());
        assert!(with_tag(dir, &backup::device_tag(&new)) >= 7);
    }
    for name in others {
        assert!(cloud.join(&name).is_file(), "{name}");
    }
}

/// Nach dem Zurückspielen gehören die Sicherungen unter der bisherigen Kennung weiter dazu.
#[test]
fn restore_remembers_the_former_device() {
    let d = tmp("restore-former");
    let (bdir, cfg) = (d.0.join("backups"), d.0.join("cfg"));
    let mut s = open(&d.0.join("c.db"), DEV_A);
    let saved = s.backup_now(&bdir, Reason::Manual, T0).unwrap();
    s.restore_backup(&bdir, &cfg, &saved.file_name, T0 + 1000)
        .unwrap();
    let library = s.library_id().unwrap().unwrap();
    let ids = sync::device::known_ids(&cfg, &library);
    assert_eq!(ids, [DEV_A, s.device_id()]);
    assert!(s.device_tags().contains(&"00000001".to_string()));
    assert_eq!(s.device_tags().len(), 2);
}

/// Die eigene Leseverbindung zeigt denselben Stand wie der `Store`, und der bleibt frei, auch zum
/// Schreiben.
#[test]
fn snapshot_from_a_separate_reader() {
    let d = tmp("reader");
    let mut a = open(&d.0.join("a.db"), DEV_A);
    note(&mut a, "Eins", T0);
    a.set_setting("backupDir", &json!("/irgendwo")).unwrap();
    a.add_sync_peer(&peer("p1", &"a".repeat(64))).unwrap();
    let reader = a.open_reader().unwrap();
    // Ein fester Stand, solange gelesen wird; geschrieben werden kann trotzdem.
    reader.execute_batch("BEGIN").unwrap();
    let count = |c: &rusqlite::Connection| -> i64 {
        c.query_row("SELECT count(*) FROM documents", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count(&reader), 1);
    note(&mut a, "Zwei", T0 + 1000);
    assert_eq!(count(&reader), 1);
    reader.execute_batch("COMMIT").unwrap();
    assert!(reader.execute("DELETE FROM documents", []).is_err());

    let target = d.0.join("snapshot.db");
    sync::peers::write_snapshot(&reader, &target, library::DEVICE_SETTINGS).unwrap();
    let snap = Store::open(&target).unwrap();
    assert_eq!(titles(&snap), ["Eins", "Zwei"]);
    assert_eq!(
        snap.sync_digest().unwrap().root,
        a.sync_digest().unwrap().root
    );
    assert_eq!(snap.get_setting("backupDir").unwrap(), None);
    assert!(snap.sync_peers().unwrap().is_empty());

    assert!(Store::open_in_memory().unwrap().open_reader().is_err());
}

#[test]
fn document_count_leaves_out_the_trash() {
    let d = tmp("count");
    let mut s = open(&d.0.join("a.db"), DEV_A);
    assert_eq!(s.document_count().unwrap(), 0);
    note(&mut s, "Eins", T0);
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.set_title(&id, "Zwei", T0).unwrap();
    assert_eq!(s.document_count().unwrap(), 2);
    s.trash(&id, T0 + 1).unwrap();
    assert_eq!(s.document_count().unwrap(), 1);
}

/// Angefangene Übertragungen kommen in keine Sicherung und keine Kopie der Bibliothek.
#[test]
fn part_files_are_never_copied() {
    let d = tmp("parts");
    let (lib, bdir) = (d.0.join("lib"), d.0.join("backups"));
    let mut s = open_dir(&lib, DEV_A);
    s.ensure_library_id().unwrap();
    s.add_attachment("a.txt", "", b"ganz", T0).unwrap();
    let part = lib.join("attachments/.part/halb");
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, b"ha").unwrap();
    s.backup_now(&bdir, Reason::Manual, T0).unwrap();
    s.copy_library(&lib, &d.0.join("umzug")).unwrap();
    let snapshot = d.0.join("snapshot.db");
    s.sync_snapshot(&snapshot, &[]).unwrap();
    drop(s);
    library::join_from_snapshot(&snapshot, None, &lib, &d.0.join("bk"), DEV_A, T0).unwrap();
    // Am zweiten Ort auch dann nicht, wenn im ersten schon eine liegt.
    let cloud = d.0.join("cloud");
    std::fs::create_dir_all(&cloud).unwrap();
    std::fs::create_dir_all(bdir.join("attachments/.part")).unwrap();
    std::fs::write(bdir.join("attachments/.part/halb"), b"ha").unwrap();
    second::sync("x", &Tags::default(), &bdir, &cloud, T0).unwrap();
    for copy in ["umzug", "bk", "cloud"] {
        let att = d.0.join(copy).join("attachments");
        assert_eq!(std::fs::read_dir(&att).unwrap().count(), 1, "{copy}");
        assert!(!att.join(".part").exists(), "{copy}");
    }
}

#[test]
fn restore_leaves_sync() {
    let d = tmp("restore");
    let bdir = d.0.join("backups");
    let mut s = open(&d.0.join("c.db"), DEV_A);
    note(&mut s, "Alt", T0);
    // Die Sicherung enthält die Gegenstelle noch (Sicherungen sind vollständige Datenbanken).
    s.add_sync_peer(&peer("p1", &"a".repeat(64))).unwrap();
    let saved = s.backup_now(&bdir, Reason::Manual, T0 + 1000).unwrap();
    s.restore_backup(&bdir, &d.0.join("cfg"), &saved.file_name, T0 + 2000)
        .unwrap();
    assert!(s.sync_peers().unwrap().is_empty());
    assert_eq!(titles(&s), ["Alt"]);
    // Neue Gerätekennung (R23), auch in `device.json`.
    assert_ne!(s.device_id(), DEV_A);
    assert_eq!(device_file(&d.0.join("cfg"))["deviceId"], s.device_id());
}

/// N2: Lässt sich die neue Gerätekennung nicht speichern, bleibt alles beim Alten (Bibliothek,
/// Gegenstellen, Kennung) — nie die zurückgespielte Bibliothek mit der alten Kennung.
#[test]
fn restore_without_writable_device_file_changes_nothing() {
    let d = tmp("restore-nocfg");
    let bdir = d.0.join("backups");
    let mut s = open(&d.0.join("c.db"), DEV_A);
    note(&mut s, "Alt", T0);
    let saved = s.backup_now(&bdir, Reason::Manual, T0 + 1000).unwrap();
    note(&mut s, "Neu", T0 + 1500);
    s.add_sync_peer(&peer("p1", &"a".repeat(64))).unwrap();
    // Eine Datei, wo der Konfigurationsordner sein soll: `device.json` lässt sich nicht schreiben.
    let cfg = d.0.join("cfg");
    std::fs::write(&cfg, b"kein Ordner").unwrap();
    let err = s
        .restore_backup(&bdir, &cfg, &saved.file_name, T0 + 2000)
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "war {err:?}");
    assert_eq!(s.device_id(), DEV_A);
    let mut t = titles(&s);
    t.sort();
    assert_eq!(t, ["Alt", "Neu"]);
    assert_eq!(s.sync_peers().unwrap().len(), 1);
}

/// B2: Scheitert das Zurückspielen, bevor die Bibliothek ersetzt ist, behält das Gerät seine
/// Kennung (Store und `device.json`) und seine Gegenstellen; sonst wiesen die es danach ab.
#[test]
fn failed_restore_keeps_device_and_peers() {
    let d = tmp("restore-fail");
    let (bdir, cfg, db) = (d.0.join("backups"), d.0.join("cfg"), d.0.join("c.db"));
    let mut s = open(&db, DEV_A).with_attachments_dir(d.0.join("att"));
    s.ensure_library_id().unwrap();
    note(&mut s, "Alt", T0);
    let saved = s.backup_now(&bdir, Reason::Manual, T0 + 1000).unwrap();
    note(&mut s, "Neu", T0 + 1500);
    s.add_sync_peer(&peer("p1", &"a".repeat(64))).unwrap();
    let unchanged = |s: &Store| {
        assert_eq!(s.device_id(), DEV_A);
        let conn = rusqlite::Connection::open(&db).unwrap();
        let sql = "SELECT count(*) FROM settings WHERE key = 'lastDevice'";
        assert_eq!(conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(titles(s), ["Alt", "Neu"]);
        assert_eq!(s.sync_peers().unwrap().len(), 1);
    };

    // Der Schritt davor scheitert: Wo der Anhangordner der Sicherungen hin soll, liegt eine Datei.
    s.add_attachment("a.txt", "text/plain", b"Anhang", T0 + 1600)
        .unwrap();
    let blocked = bdir.join("attachments");
    let _ = std::fs::remove_dir_all(&blocked);
    std::fs::write(&blocked, b"kein Ordner").unwrap();
    s.restore_backup(&bdir, &cfg, &saved.file_name, T0 + 2000)
        .unwrap_err();
    unchanged(&s);
    std::fs::remove_file(&blocked).unwrap();

    // Das Ersetzen selbst scheitert: Eine andere Verbindung hält die Schreibsperre.
    let other = rusqlite::Connection::open(&db).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    s.restore_backup(&bdir, &cfg, &saved.file_name, T0 + 3000)
        .unwrap_err();
    other.execute_batch("ROLLBACK").unwrap();
    unchanged(&s);
    // Versucht, aber nicht benutzt: Es gilt weiter die alte.
    assert_eq!(device_file(&cfg)["deviceId"], DEV_A);

    // Ohne Hindernis klappt es, mit neuer Kennung.
    let id = s
        .restore_backup(&bdir, &cfg, &saved.file_name, T0 + 4000)
        .unwrap();
    assert_ne!(id, DEV_A);
    assert_eq!(s.device_id(), id);
    assert_eq!(device_file(&cfg)["deviceId"], *id);
    assert_eq!(titles(&s), ["Alt"]);
}

/// B spielt eine ältere Sicherung zurück, nachdem A schon Neueres von B kennt. Mit der neuen
/// Kennung kommen Bs neue Einträge bei A an, und Bs verlorene Einträge kommen von A zurück.
#[test]
fn restore_then_resync_converges() {
    let d = tmp("restore-resync");
    let (mut a, mut b, _c) = trio(&d.0);
    note(&mut b, "B vor der Sicherung", T0);
    sync(&b, &mut a, T0);
    let bdir = d.0.join("b-backups");
    let saved = b.backup_now(&bdir, Reason::Manual, T0 + 100).unwrap();
    let lost = b.create_document(T0 + 200, TZ, None).unwrap().id;
    b.set_title(&lost, "B nach der Sicherung", T0 + 200)
        .unwrap();
    sync(&b, &mut a, T0 + 300);
    let known_by_a = a.version_vector().unwrap()["dev-b"];

    let new_id = b
        .restore_backup(&bdir, &d.0.join("cfg-b"), &saved.file_name, T0 + 400)
        .unwrap();
    assert_ne!(new_id, "dev-b");
    assert!(b.version_vector().unwrap()["dev-b"] < known_by_a);
    let fresh = b.create_document(T0 + 500, TZ, None).unwrap().id;
    b.set_title(&fresh, "B nach dem Zurückspielen", T0 + 500)
        .unwrap();
    // Neu koppeln, dann in beide Richtungen abgleichen.
    sync(&b, &mut a, T0 + 600);
    sync(&a, &mut b, T0 + 600);
    assert!(a.get_document(&fresh).is_ok(), "Neues von B kommt an");
    assert!(b.get_document(&lost).is_ok(), "Verlorenes kommt zurück");
    assert_eq!(b.version_vector().unwrap()["dev-b"], known_by_a);
    same(&a, &b);
}

/// Gerät B mit `device.json` und eine Gegenstelle A, die von B mehr kennt als dessen Sicherung.
struct Behind {
    a: Store,
    lib: PathBuf,
    cfg: PathBuf,
    backups: PathBuf,
    saved: String,
    id: String,
}

impl Behind {
    fn new(d: &Path) -> Behind {
        let (lib, cfg, backups) = (d.join("lib"), d.join("cfg"), d.join("bk"));
        std::fs::create_dir_all(&lib).unwrap();
        let mut b = Self::open_in(&lib, &backups, &cfg);
        let id = b.device_id().to_string();
        b.add_sync_peer(&peer("dev-a", &"a".repeat(64))).unwrap();
        note(&mut b, "Alt", T0);
        let saved = b.backup_now(&backups, Reason::Manual, T0 + 100).unwrap();
        for i in 0..5 {
            note(&mut b, &format!("Neu {i}"), T0 + 1000 + i);
        }
        b.sync_snapshot(&d.join("a.db"), &[]).unwrap();
        let a = open(&d.join("a.db"), "dev-a");
        Behind {
            a,
            saved: saved.file_name,
            lib,
            cfg,
            backups,
            id,
        }
    }

    fn open_in(lib: &Path, backups: &Path, cfg: &Path) -> Store {
        let opened = sync::device::open_library_store(lib, backups, cfg, T0);
        opened.unwrap().0
    }

    fn open(&self) -> Store {
        Self::open_in(&self.lib, &self.backups, &self.cfg)
    }

    /// Eine neue Bearbeitung kommt bei A an.
    fn arrives(&mut self, b: &mut Store) {
        let fresh = b.create_document(T0 + 9000, TZ, None).unwrap().id;
        b.set_title(&fresh, "Frisch", T0 + 9000).unwrap();
        sync(b, &mut self.a, T0 + 9000);
        assert!(self.a.get_document(&fresh).is_ok(), "kommt nicht an");
    }

    /// B hat eine neue Kennung, ist nicht mehr gekoppelt, und Neues von dort kommt bei A an.
    fn edit_arrives(&mut self, mut b: Store) {
        self.is_new(&b);
        self.arrives(&mut b);
    }

    fn is_new(&self, b: &Store) {
        assert_ne!(b.device_id(), self.id);
        assert!(!b.device_id().is_empty());
        assert!(b.sync_peers().unwrap().is_empty());
    }

    /// Die Bibliothek hat Kennung und Kopplung behalten, und Neues kommt bei A an.
    fn unchanged(&mut self, b: &mut Store) {
        assert_eq!(b.device_id(), self.id);
        assert_eq!(b.sync_peers().unwrap().len(), 1);
        self.arrives(b);
    }

    /// Wechselt wie die App von `open` zur Bibliothek in `dir`.
    fn switch(&self, open: Store, dir: &Path) -> Store {
        sync::device::record(&self.cfg, &open).unwrap();
        self.start(dir)
    }

    /// Öffnet die Bibliothek in `dir` wie beim Start.
    fn start(&self, dir: &Path) -> Store {
        Self::open_in(dir, &dir.join("backups"), &self.cfg)
    }

    /// Ältere Kopie von B: die Sicherung von Hand in einen Ordner gelegt.
    fn older(&self, dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::copy(self.backups.join(&self.saved), dir.join("weile.db")).unwrap();
    }
}

/// Kein (Kennung, `seq`) steht in beiden Bibliotheken für Verschiedenes.
fn nothing_shared(x: &Path, y: &Path) {
    let conn = rusqlite::Connection::open(x.join("weile.db")).unwrap();
    let other = y.join("weile.db");
    conn.execute("ATTACH ?1 AS y", [other.to_str().unwrap()])
        .unwrap();
    let sql = "SELECT count(*) FROM main.sync_changes a JOIN y.sync_changes b \
               USING (origin_device, seq) WHERE a.uid <> b.uid OR a.hlc <> b.hlc";
    let n: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}

/// War `device.json` beim Start nicht zu lesen, läuft die Bibliothek ohne Gerät. Eine Sicherung
/// zurückzuspielen braucht auch dann eine neue Kennung: Sonst gälte beim nächsten Start die alte für
/// den älteren Stand, und neue Einträge bekämen `seq`, die A schon kennt.
#[test]
fn restore_without_a_device_never_brings_the_old_id_back() {
    for readable_again in [true, false] {
        let d = tmp("restore-nodev");
        let mut t = Behind::new(&d.0);
        let (file, aside) = (t.cfg.join("device.json"), d.0.join("device.json"));
        std::fs::rename(&file, &aside).unwrap();
        // Ein Verweis auf einen Ordner lässt sich nicht lesen, aber ersetzen.
        #[cfg(unix)]
        std::os::unix::fs::symlink(&d.0, &file).unwrap();
        #[cfg(not(unix))]
        std::fs::create_dir(&file).unwrap();
        let mut b = t.open();
        assert_eq!(b.device_id(), "");
        if readable_again {
            #[cfg(unix)]
            std::fs::remove_file(&file).unwrap();
            #[cfg(not(unix))]
            std::fs::remove_dir(&file).unwrap();
            std::fs::rename(&aside, &file).unwrap();
        } else if cfg!(not(unix)) {
            continue;
        }
        b.restore_backup(&t.backups, &t.cfg, &t.saved, T0 + 5000)
            .unwrap();
        assert_eq!(titles(&b), ["Alt"]);
        drop(b);
        let b = t.open();
        t.edit_arrives(b);
        let library = t.a.library_id().unwrap().unwrap();
        let known = sync::device::known_ids(&t.cfg, &library);
        assert_eq!(known.contains(&t.id), readable_again);
    }
}

/// Lässt sich `device.json` weder lesen noch ersetzen, könnte die alte Kennung später wiederkommen:
/// Dann wird nicht zurückgespielt.
#[test]
fn restore_is_refused_if_the_old_id_could_come_back() {
    let d = tmp("restore-refused");
    let t = Behind::new(&d.0);
    let (file, aside) = (t.cfg.join("device.json"), d.0.join("device.json"));
    std::fs::rename(&file, &aside).unwrap();
    std::fs::create_dir(&file).unwrap();
    let mut b = t.open();
    assert_eq!(b.device_id(), "");
    let before = titles(&b);
    let e = b
        .restore_backup(&t.backups, &t.cfg, &t.saved, T0 + 5000)
        .unwrap_err();
    assert!(matches!(e, Error::Invalid(_)), "{e:?}");
    assert_eq!(titles(&b), before);
    // Wieder lesbar: Es geht mit der alten Kennung weiter, nichts ist geändert.
    drop(b);
    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(&aside, &file).unwrap();
    assert_eq!(t.open().device_id(), t.id);
}

/// Was der Nutzer zwischendurch öffnet, bevor er zu seiner Bibliothek zurückkehrt.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Between {
    Unrelated,
    OlderCopy,
    OwnBackup,
    UnrelatedBackup,
}

/// Eine andere Bibliothek öffnen und zurück: Die eigene behält Kennung und Kopplung, ohne neu zu
/// koppeln, egal was die andere ist und ob dort etwas geschrieben wurde. Die andere hat immer eine
/// eigene Kennung.
#[test]
fn another_library_and_back_keeps_id_and_pairing() {
    use Between::*;
    for between in [Unrelated, OlderCopy, OwnBackup, UnrelatedBackup] {
        for edited in [false, true] {
            println!("{between:?}, bearbeitet: {edited}");
            let d = tmp("back");
            let mut t = Behind::new(&d.0);
            let (x_dir, other) = (t.lib.clone(), d.0.join("andere"));
            let file = t.backups.join(&t.saved);
            match between {
                Unrelated => std::fs::create_dir_all(&other).unwrap(),
                OlderCopy => t.older(&other),
                OwnBackup => {
                    library::create_from_backup(&file, &other, &[]).unwrap();
                }
                UnrelatedBackup => {
                    let mut s = open(&d.0.join("fremd.db"), DEV_B);
                    note(&mut s, "Fremd", T0);
                    let saved = s.backup_now(&d.0.join("fbk"), Reason::Manual, T0).unwrap();
                    let file = d.0.join("fbk").join(&saved.file_name);
                    library::create_from_backup(&file, &other, &[]).unwrap();
                }
            }
            let mut x = t.open();
            t.unchanged(&mut x);
            let mut y = t.switch(x, &other);
            t.is_new(&y);
            let y_id = y.device_id().to_string();
            if edited && matches!(between, OlderCopy | OwnBackup) {
                t.arrives(&mut y);
            } else if edited {
                note(&mut y, "Dort", T0 + 6000);
            }
            let mut x = t.switch(y, &x_dir);
            t.unchanged(&mut x);
            // Hin und her ändert nichts mehr.
            let y = t.switch(x, &other);
            assert_eq!(y.device_id(), y_id);
            let mut x = t.switch(y, &x_dir);
            t.unchanged(&mut x);
            drop(x);
            nothing_shared(&x_dir, &other);
        }
    }
}

/// Stürzt die App ab, während die Kopie bearbeitet ist und ihr Stand nicht festgehalten, bekommt
/// die eigene Bibliothek trotzdem nie die Kennung der Kopie.
#[test]
fn crash_in_a_copy_never_hands_its_id_over() {
    let d = tmp("copy-crash");
    let mut t = Behind::new(&d.0);
    let older = d.0.join("aelter");
    t.older(&older);
    let x = t.open();
    let mut y = t.switch(x, &older);
    t.arrives(&mut y);
    drop(y);
    let mut x = t.open();
    t.unchanged(&mut x);
    drop(x);
    nothing_shared(&t.lib, &older);
}

/// Eine ältere Kopie fällt auch beim Start auf und nachdem eine andere Bibliothek offen war.
#[test]
fn older_copy_at_start_or_after_another_library_gets_a_new_id() {
    for after_another in [false, true] {
        let d = tmp("older-start");
        let mut t = Behind::new(&d.0);
        let (older, other) = (d.0.join("aelter"), d.0.join("andere"));
        t.older(&older);
        std::fs::create_dir_all(&other).unwrap();
        // Beenden schreibt den Stand.
        sync::device::record(&t.cfg, &t.open()).unwrap();
        if after_another {
            drop(t.start(&other));
        }
        let copy = t.start(&older);
        assert_eq!(titles(&copy), ["Alt"]);
        t.edit_arrives(copy);
    }
}

/// Nach einem Absturz liegt der Höchststand zurück, die Bibliothek also davor: Sie behält ihre
/// Kennung.
#[test]
fn library_ahead_of_its_mark_keeps_its_id() {
    let d = tmp("ahead");
    let mut t = Behind::new(&d.0);
    let library = t.a.library_id().unwrap().unwrap();
    let mark = |t: &Behind| device_file(&t.cfg)["libraries"][&library][0]["seq"].clone();
    let before = mark(&t);
    let mut x = t.open();
    t.unchanged(&mut x);
    let ahead = x.version_vector().unwrap()[&t.id];
    assert!(before.as_i64().unwrap() < ahead);
    drop(x);
    let mut x = t.open();
    // Beim Öffnen ist er nachgezogen.
    assert_eq!(mark(&t), ahead);
    t.unchanged(&mut x);
}

/// Umziehen behält Kennung und Kopplung. Der alte Ordner ist danach eine ältere Kopie.
#[test]
fn moving_keeps_the_id_and_the_old_folder_gets_a_new_one() {
    let d = tmp("move");
    let mut t = Behind::new(&d.0);
    let (old, moved) = (t.lib.clone(), d.0.join("umzug"));
    let x = t.open();
    x.copy_library(&old, &moved).unwrap();
    let mut x = t.switch(x, &moved);
    t.unchanged(&mut x);
    let y = t.switch(x, &old);
    t.edit_arrives(y);
    let mut x = t.start(&moved);
    t.unchanged(&mut x);
    drop(x);
    nothing_shared(&old, &moved);
}

/// Zwei gleich neue Kopien behalten beide die Kennung, solange niemand schreibt. Ist eine bearbeitet
/// und ihr Stand festgehalten, liegt die andere zurück und bekommt eine neue: Nie schreiben beide
/// unter derselben.
#[test]
fn two_equal_copies_never_both_write_under_one_id() {
    let d = tmp("equal");
    let mut t = Behind::new(&d.0);
    let (first, second) = (t.lib.clone(), d.0.join("kopie"));
    let x = t.open();
    x.copy_library(&first, &second).unwrap();
    let y = t.switch(x, &second);
    assert_eq!(y.device_id(), t.id);
    let x = t.switch(y, &first);
    assert_eq!(x.device_id(), t.id);
    let mut y = t.switch(x, &second);
    t.unchanged(&mut y);
    let x = t.switch(y, &first);
    t.edit_arrives(x);
    let mut y = t.start(&second);
    t.unchanged(&mut y);
    drop(y);
    nothing_shared(&first, &second);
}

/// Der Ordner liegt auf einem anderen Rechner: Dessen `device.json` kennt die Kennung nicht, auch
/// nicht, wenn sie noch aus der Zeit davor stammt.
#[test]
fn folder_copied_to_another_computer_gets_a_new_id() {
    for old_file in [false, true] {
        let d = tmp("elsewhere");
        let mut t = Behind::new(&d.0);
        let (there, cfg) = (d.0.join("dort"), d.0.join("cfg-dort"));
        t.open().copy_library(&t.lib, &there).unwrap();
        if old_file {
            old_device_file(&cfg, DEV_B);
        }
        let y = Behind::open_in(&there, &d.0.join("bk-dort"), &cfg);
        assert_ne!(y.device_id(), DEV_B);
        t.edit_arrives(y);
        let mut x = t.open();
        t.unchanged(&mut x);
        drop(x);
        nothing_shared(&t.lib, &there);
    }
}

/// `device.json` und Bibliothek von vor den Kennungen je Bibliothek: Kennung und Kopplung bleiben.
#[test]
fn old_device_file_keeps_the_id_and_the_pairing() {
    let d = tmp("old-file");
    let mut t = Behind::new(&d.0);
    let conn = rusqlite::Connection::open(t.lib.join("weile.db")).unwrap();
    conn.execute("DELETE FROM settings WHERE key = 'lastDevice'", [])
        .unwrap();
    drop(conn);
    old_device_file(&t.cfg, &t.id);
    for _ in 0..2 {
        let mut x = t.open();
        t.unchanged(&mut x);
    }
}

/// Zurückspielen hält vorher den Höchststand der bisherigen Kennung fest. Auch wenn es vor dem
/// Merken der neuen abstürzt, kommt die alte nicht wieder.
#[test]
fn restore_records_the_mark_first() {
    let d = tmp("restore-mark");
    let mut t = Behind::new(&d.0);
    let mut b = t.open();
    t.arrives(&mut b);
    let seq = b.version_vector().unwrap()[&t.id];
    let new = b
        .restore_backup(&t.backups, &t.cfg, &t.saved, T0 + 9500)
        .unwrap();
    let library = b.library_id().unwrap().unwrap();
    assert_eq!(
        device_file(&t.cfg)["libraries"][&library],
        json!([{ "id": t.id, "seq": seq }, { "id": new, "seq": 0 }])
    );
    drop(b);
    // Ohne Änderung wieder geöffnet, bleibt es bei der neuen.
    assert_eq!(t.open().device_id(), new);
    // Als wäre es gleich nach dem Ersetzen abgestürzt.
    t.older(&t.lib);
    let b = t.open();
    assert_ne!(b.device_id(), new);
    t.edit_arrives(b);
}

/// Der Schnappschuss nennt nicht, unter welcher Kennung der Absender läuft.
#[test]
fn snapshot_leaves_out_the_senders_id() {
    let d = tmp("snapshot-id");
    let t = Behind::new(&d.0);
    let snapshot = d.0.join("schnapp.db");
    let b = t.open();
    let key = sync::device::LAST_DEVICE_SETTING;
    assert_eq!(b.get_setting(key).unwrap(), Some(json!(t.id)));
    b.sync_snapshot(&snapshot, &[]).unwrap();
    let conn = rusqlite::Connection::open(&snapshot).unwrap();
    let sql = "SELECT count(*) FROM settings WHERE instr(value, ?1) > 0";
    let n: i64 = conn.query_row(sql, [&t.id], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
    drop(conn);
    // Nach dem Beitritt steht dort die eigene.
    let db_dir = d.0.join("beigetreten");
    library::join_from_snapshot(&snapshot, None, &db_dir, &t.backups, DEV_B, T0).unwrap();
    let joined = Store::open(&db_dir.join("weile.db")).unwrap();
    assert_eq!(joined.get_setting(key).unwrap(), Some(json!(DEV_B)));
}

/// Lässt sich für eine Bibliothek aus einer Sicherung keine Kennung speichern, wird sie nicht
/// geöffnet, und vom Angelegten bleibt nichts übrig.
#[test]
fn created_library_without_an_id_leaves_nothing_behind() {
    for existed in [false, true] {
        let d = tmp("created");
        let t = Behind::new(&d.0);
        let target = d.0.join("neu");
        if existed {
            std::fs::create_dir(&target).unwrap();
            std::fs::write(target.join(".DS_Store"), b"x").unwrap();
        }
        let file = t.backups.join(&t.saved);
        let report = library::create_from_backup(&file, &target, &[]).unwrap();
        assert_eq!(report.dir_existed, existed);
        std::fs::create_dir(t.cfg.join("device.json.tmp")).unwrap();
        let (bk, now) = (target.join("backups"), T0);
        let e = sync::device::open_created_store(&target, &bk, &t.cfg, now)
            .map(|_| ())
            .unwrap_err();
        assert!(matches!(e, Error::Invalid(_)), "{e:?}");
        library::remove_created(&target, report.dir_existed).unwrap();
        let left: Vec<_> = std::fs::read_dir(&target)
            .map(|r| r.map(|e| e.unwrap().file_name()).collect())
            .unwrap_or_default();
        assert_eq!(left.len(), usize::from(existed), "{left:?}");
        assert_eq!(target.exists(), existed);
        assert_eq!(t.open().device_id(), t.id);
    }
}

#[test]
fn rejoin_with_known_device_id_gets_a_new_one() {
    let d = tmp("rejoin");
    let (mut a, mut b, _c) = trio(&d.0);
    note(&mut b, "Von B", T0);
    sync(&b, &mut a, T0);
    // B tritt erneut bei; A kennt Bs Kennung schon.
    let snapshot = d.0.join("snapshot.db");
    a.sync_snapshot(&snapshot, &[]).unwrap();
    drop(b);
    let db_dir = d.0.join("b-neu");
    let report =
        library::join_from_snapshot(&snapshot, None, &db_dir, &d.0.join("bk"), "dev-b", T0)
            .unwrap();
    assert_ne!(report.device_id, "dev-b");
    let mut b = open(&db_dir.join("weile.db"), &report.device_id);
    note(&mut b, "Neu auf B", T0 + 1000);
    let vv = b.version_vector().unwrap();
    assert_eq!(vv["dev-b"], a.version_vector().unwrap()["dev-b"]);
    assert!(vv[&report.device_id] > 0);
    // Kennt der Schnappschuss die Kennung nicht, bleibt sie.
    let other = library::join_from_snapshot(
        &snapshot,
        None,
        &d.0.join("c-neu"),
        &d.0.join("bk"),
        "dev-z",
        T0,
    )
    .unwrap();
    assert_eq!(other.device_id, "dev-z");
}

#[test]
fn join_keeps_own_device_settings_and_never_leaks_senders() {
    let d = tmp("join-settings");
    let mut a = open(&d.0.join("a.db"), DEV_A);
    note(&mut a, "Von A", T0);
    a.set_setting("backupDir", &json!("/a/backups")).unwrap();
    a.set_setting("secondBackupDir", &json!("/a/cloud"))
        .unwrap();
    a.set_setting("agentToken", &json!("a-token")).unwrap();
    a.set_setting("quickTaskShortcut", &json!("Ctrl+A"))
        .unwrap();
    a.set_setting("contextWindow", &json!(5)).unwrap();
    let snapshot = d.0.join("snapshot.db");
    // Ohne `reset_settings` des Absenders: auch dann darf nichts von A durchsickern.
    a.sync_snapshot(&snapshot, &[]).unwrap();

    let db_dir = d.0.join("b");
    std::fs::create_dir_all(&db_dir).unwrap();
    {
        let mut b = open(&db_dir.join("weile.db"), DEV_B);
        note(&mut b, "Von B", T0);
        b.set_setting("backupDir", &json!("/b/backups")).unwrap();
        b.set_setting("secondBackupDir", &json!("/b/cloud"))
            .unwrap();
        b.set_setting("contextWindow", &json!(9)).unwrap();
        b.set_setting("quickTaskShortcut", &json!("Ctrl+B"))
            .unwrap();
        // `agentToken` hat B nicht.
    }
    library::join_from_snapshot(&snapshot, None, &db_dir, &d.0.join("bk"), DEV_B, T0 + 1).unwrap();
    let b = open(&db_dir.join("weile.db"), DEV_B);
    assert_eq!(
        b.get_setting("backupDir").unwrap(),
        Some(json!("/b/backups"))
    );
    assert_eq!(
        b.get_setting("secondBackupDir").unwrap(),
        Some(json!("/b/cloud"))
    );
    assert_eq!(b.get_setting("agentToken").unwrap(), None);
    assert_eq!(
        b.get_setting("quickTaskShortcut").unwrap(),
        Some(json!("Ctrl+B"))
    );
    // Synchronisierte Einstellungen kommen von A.
    assert_eq!(b.get_setting("contextWindow").unwrap(), Some(json!(5)));
    assert!(library::DEVICE_SETTINGS.contains(&"backupDir"));
}

#[test]
fn save_paired_peer_updates_keeps_address_and_refuses_foreign_key() {
    let mut s = Store::open_in_memory().unwrap();
    let fp_x = "a".repeat(64);
    let x = peer("dev-x", &fp_x);
    s.add_sync_peer(&x).unwrap();

    // Gleiche Kennung, gleicher Schlüssel: aktualisieren, bekannte Adresse bleibt.
    let mut again = peer("dev-x", &fp_x);
    again.name = "Neu".into();
    again.address = String::new();
    again.paired_at = 99;
    let saved = s.save_paired_peer(&again).unwrap();
    assert_eq!(saved.address, "127.0.0.1:4711");
    assert_eq!(saved.name, "Neu");
    assert_eq!(s.sync_peers().unwrap(), vec![saved.clone()]);

    // Gleiche Kennung, anderer Schlüssel: abgewiesen, nichts geändert.
    let thief = peer("dev-x", &"b".repeat(64));
    assert!(matches!(s.save_paired_peer(&thief), Err(Error::Invalid(_))));
    assert_eq!(s.sync_peers().unwrap(), vec![saved]);

    // Gleicher Schlüssel unter neuer Kennung: alte Zeile weicht, in einem Schritt.
    let renamed = peer("dev-y", &fp_x);
    s.save_paired_peer(&renamed).unwrap();
    let all = s.sync_peers().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].device_id, "dev-y");

    // Neue Gegenstelle: eintragen.
    s.save_paired_peer(&peer("dev-z", &"c".repeat(64))).unwrap();
    assert_eq!(s.sync_peers().unwrap().len(), 2);
}

/// Drei Geräte derselben Bibliothek (B und C als Kopien von A).
fn trio(d: &Path) -> (Store, Store, Store) {
    let mut a = open(&d.join("a.db"), "dev-a");
    a.ensure_library_id().unwrap();
    let copy = |name: &str, device: &str| {
        let info = a.backup_now(d, Reason::Manual, T0).unwrap();
        let path = d.join(name);
        std::fs::rename(a.backup_dir(d).join(&info.file_name), &path).unwrap();
        open(&path, device)
    };
    let b = copy("b.db", "dev-b");
    let c = copy("c.db", "dev-c");
    (a, b, c)
}

fn sync(from: &Store, to: &mut Store, now: i64) -> ImportReport {
    let pkg = from.export_changes(&to.version_vector().unwrap(), usize::MAX);
    to.import_changes(&pkg.unwrap(), now).unwrap()
}

fn ids(s: &Store) -> Vec<String> {
    s.sync_peers()
        .unwrap()
        .into_iter()
        .map(|p| p.device_id)
        .collect()
}

fn same(a: &Store, b: &Store) {
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
    for s in [a, b] {
        assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
    }
}

#[test]
fn removed_peer_is_forgotten_everywhere_and_stays_removed() {
    let d = tmp("remove");
    let (mut a, mut b, mut c) = trio(&d.0);
    let (fp_a, fp_b, fp_c) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
    a.save_paired_peer(&peer("dev-b", &fp_b)).unwrap();
    a.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    b.save_paired_peer(&peer("dev-a", &fp_a)).unwrap();
    b.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    c.save_paired_peer(&peer("dev-a", &fp_a)).unwrap();
    sync(&a, &mut b, T0);
    sync(&b, &mut a, T0);
    same(&a, &b);

    // A entfernt C: A vergisst C sofort, B beim Einspielen.
    let gone = a.remove_paired_peer("dev-c", T0 + 1000).unwrap();
    assert_eq!(gone.map(|p| p.fingerprint), Some(fp_c.clone()));
    assert_eq!(ids(&a), ["dev-b"]);
    assert!(a.peer_removed(&fp_c).unwrap());
    assert!(a.remove_paired_peer("dev-c", T0 + 1001).unwrap().is_none());
    let report = sync(&a, &mut b, T0 + 2000);
    assert_eq!(report.peers_removed, ["dev-c"]);
    assert_eq!(ids(&b), ["dev-a"]);
    assert!(b.peer_removed(&fp_c).unwrap());
    assert_eq!(b.peer_by_fingerprint(&fp_c).unwrap(), None);
    same(&a, &b);
    let rep = a
        .objects_for_keys(&[format!("rmv:{fp_c}")])
        .unwrap()
        .entries;
    assert_eq!(rep.len(), 1);
    assert_eq!(rep[0].kind, ChangeKind::DeviceRemoval);

    // C bekommt den Datensatz über sich selbst: Nichts ändert sich an seinen Gegenstellen.
    let report = sync(&a, &mut c, T0 + 2000);
    assert!(report.peers_removed.is_empty());
    assert_eq!(ids(&c), ["dev-a"]);

    // Eine veraltete Zeile (Abwehr in der Tiefe) gilt nicht als gekoppelt.
    b.add_sync_peer(&peer("dev-c", &fp_c)).unwrap();
    assert_eq!(b.peer_by_fingerprint(&fp_c).unwrap(), None);
    b.remove_sync_peer("dev-c").unwrap();

    // Entfernen ist endgültig: Der Schlüssel lässt sich auf keinem Gerät wieder koppeln.
    for s in [&mut a, &mut b] {
        let e = s.save_paired_peer(&peer("dev-c", &fp_c)).unwrap_err();
        assert!(matches!(e, Error::Invalid(_)), "{e:?}");
        assert!(s.peer_removed(&fp_c).unwrap());
        assert_eq!(s.peer_by_fingerprint(&fp_c).unwrap(), None);
    }
    assert_eq!(ids(&a), ["dev-b"]);
    assert_eq!(ids(&b), ["dev-a"]);

    // C mit neuem Schlüssel (gleiche Kennung) koppelt wie ein neues Gerät; die Entfernung des
    // alten Schlüssels bleibt bestehen.
    let fp_c2 = "d".repeat(64);
    a.save_paired_peer(&peer("dev-c", &fp_c2)).unwrap();
    assert_eq!(
        a.peer_by_fingerprint(&fp_c2).unwrap().map(|p| p.device_id),
        Some("dev-c".to_string())
    );
    assert!(a.peer_removed(&fp_c).unwrap());
    assert!(!a.peer_removed(&fp_c2).unwrap());
    let report = sync(&a, &mut b, T0 + 3000);
    assert!(report.peers_removed.is_empty());
    assert_eq!(ids(&b), ["dev-a"], "B koppelt nicht von selbst");
    assert!(b.peer_removed(&fp_c).unwrap());
    same(&a, &b);
}

#[test]
fn removal_cannot_be_undone_by_a_record() {
    let d = tmp("final");
    let (mut a, mut b, _c) = trio(&d.0);
    let fp_c = "c".repeat(64);
    a.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    b.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    a.remove_paired_peer("dev-c", T0 + 1000).unwrap();
    // Ein gefälschter, späterer Datensatz „nicht entfernt“ (etwa vom entfernten Gerät selbst
    // unter fremder Herkunft) wird abgewiesen.
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let e = pkg
        .entries
        .iter_mut()
        .find(|e| e.kind == ChangeKind::DeviceRemoval)
        .unwrap();
    e.record["removed"] = json!(0);
    assert!(matches!(
        b.import_changes(&pkg, T0 + 2000),
        Err(Error::Invalid(_))
    ));
    assert_eq!(ids(&b), ["dev-c"]);
    assert!(!b.peer_removed(&fp_c).unwrap());
    // Der echte Datensatz wirkt.
    sync(&a, &mut b, T0 + 3000);
    assert!(b.peer_removed(&fp_c).unwrap());
    assert!(ids(&b).is_empty());
    same(&a, &b);
}

#[test]
fn concurrent_removals_converge() {
    let d = tmp("both");
    let (mut a, mut b, _c) = trio(&d.0);
    let fp_c = "c".repeat(64);
    a.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    b.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    sync(&a, &mut b, T0);
    sync(&b, &mut a, T0);
    // A und B entfernen C unabhängig voneinander.
    a.remove_paired_peer("dev-c", T0 + 1000).unwrap();
    b.remove_paired_peer("dev-c", T0 + 2000).unwrap();
    sync(&a, &mut b, T0 + 3000);
    sync(&b, &mut a, T0 + 3000);
    for s in [&a, &b] {
        assert!(s.peer_removed(&fp_c).unwrap());
        assert!(ids(s).is_empty());
    }
    same(&a, &b);
}

#[test]
fn removal_of_own_key_by_itself_is_rejected() {
    let d = tmp("own");
    let (mut a, mut b, _c) = trio(&d.0);
    let fp_c = "c".repeat(64);
    a.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    b.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    a.remove_paired_peer("dev-c", T0 + 1000).unwrap();
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let e = pkg
        .entries
        .iter_mut()
        .find(|e| e.kind == ChangeKind::DeviceRemoval)
        .unwrap();
    // Ein Datensatz, mit dem dev-a über seinen eigenen Schlüssel entscheiden würde.
    e.record["device_id"] = json!("dev-a");
    assert!(matches!(
        b.import_changes(&pkg, T0 + 2000),
        Err(Error::Invalid(_))
    ));
    assert_eq!(ids(&b), ["dev-c"]);
}

#[test]
fn snapshot_leaves_out_held_empty_notes() {
    let d = tmp("held");
    let mut a = open(&d.0.join("a.db"), DEV_A);
    note(&mut a, "Mit Inhalt", T0);
    // Leer und gehalten (Regel 4.9): gehört nur A.
    let held = a.create_document(T0 + 1000, TZ, None).unwrap().id;
    let snapshot = d.0.join("snapshot.db");
    a.sync_snapshot(&snapshot, &[]).unwrap();
    let b = open(&snapshot, DEV_B);
    assert!(b.get_document(&held).is_err(), "gehaltene Notiz kopiert");
    assert_eq!(titles(&b), ["Mit Inhalt"]);
    // Der Vektor bleibt: Die gehaltenen Einträge gelten als gedeckt.
    assert_eq!(b.version_vector().unwrap(), a.version_vector().unwrap());
    assert_eq!(b.sync_digest().unwrap().root, a.sync_digest().unwrap().root);
    assert!(b.sync_invariant_violations().unwrap().is_empty());
    // A selbst behält sie.
    assert!(a.get_document(&held).is_ok());
}

#[test]
fn failing_cleanup_after_commit_keeps_import_and_removed_peers() {
    let d = tmp("postcommit");
    let (mut a, b, _c) = trio(&d.0);
    let mut b = b.with_attachments_dir(d.0.join("b-att"));
    let fp_c = "c".repeat(64);
    a.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    b.save_paired_peer(&peer("dev-c", &fp_c)).unwrap();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.set_title(&id, "Weg damit", T0).unwrap();
    sync(&a, &mut b, T0);
    // Ein unbenutzter Anhang auf B, dessen Datei sich nicht löschen lässt (ein Ordner).
    let orphan = b
        .add_attachment("weg.txt", "text/plain", b"verwaist", T0)
        .unwrap()
        .attachment
        .hash;
    let (_, file) = b.attachment_path(&orphan).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir_all(file.join("drin")).unwrap();
    // A löscht die Notiz endgültig und entfernt C (Bs einzige Gegenstelle), in einem Paket. Nach
    // dem Commit räumt B ohne Gegenstelle Anhänge auf; das scheitert.
    a.trash(&id, T0 + 100).unwrap();
    a.purge(&id, T0 + 200).unwrap();
    a.remove_paired_peer("dev-c", T0 + 300).unwrap();
    let pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let report = b.import_changes(&pkg, T0 + 400).unwrap();
    assert_eq!(report.peers_removed, ["dev-c"]);
    assert!(!report.removed.is_empty());
    assert!(b.get_document(&id).is_err());
    assert!(b.sync_peers().unwrap().is_empty());
    same(&a, &b);
}

/// Prüfwerte über eine zweite Verbindung stehen für den Versionsvektor, der mit ihnen kommt: Was
/// währenddessen geschrieben wird, steckt in keinem von beiden.
#[test]
fn digest_over_a_reader_is_one_state() {
    let d = tmp("view");
    let mut s = open_dir(&d.0.join("a"), DEV_A);
    let id = s.create_document(T0, "Europe/Berlin", None).unwrap().id;
    s.set_title(&id, "alt", T0).unwrap();
    let expected = s.object_digests(None).unwrap();
    let vector = s.version_vector().unwrap();
    let reader = s.open_reader().unwrap();
    let dir = s.attachments_dir().unwrap().to_path_buf();
    let view = LibraryView::new(&reader, Some(&dir));
    let state = view
        .digest_state(|| {
            s.set_title(&id, "neu", T0 + 60_000).unwrap();
        })
        .unwrap();
    assert_eq!(state.objects, expected);
    assert_eq!(state.vector, vector);
    assert!(!state.files_missing);
    let after = view.digest_state(|| ()).unwrap();
    assert_ne!(after.vector, vector);
    assert_eq!(after.objects, s.object_digests(None).unwrap());
    assert_eq!(view.integrity_problems().unwrap(), Vec::<String>::new());
}

/// Eine abgebrochene Abfrage ist als solche zu erkennen.
#[test]
fn interrupted_digest_says_so() {
    let d = tmp("interrupt");
    let mut s = open_dir(&d.0.join("a"), DEV_A);
    for i in 0..20 {
        note(&mut s, "Notiz", T0 + i * 1000);
    }
    let reader = s.open_reader().unwrap();
    let handle = reader.get_interrupt_handle();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let order = std::sync::atomic::Ordering::SeqCst;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !stop.load(order) {
                handle.interrupt();
            }
        });
        let start = std::time::Instant::now();
        let view = LibraryView::new(&reader, None);
        let e = loop {
            if let Err(e) = view.digest_state(|| ()) {
                break Some(e);
            }
            if start.elapsed().as_secs() > 20 {
                break None;
            }
        };
        stop.store(true, order);
        assert!(e.expect("nie abgebrochen").is_interrupted());
    });
    assert!(!Error::NotFound("x".into()).is_interrupted());
}

/// Ob eine Anhangdatei da ist, liest der Prüfwert vom Datenträger. Eine, die währenddessen ankommt
/// oder umbenannt wird, zählt als da: Sonst wäre das ein Unterschied bei gleichem Vektor.
#[test]
fn files_moving_during_the_digest_count_as_present() {
    let d = tmp("present");
    let mut s = open_dir(&d.0.join("a"), DEV_A);
    let added = s.add_attachment("a.txt", "", b"inhalt", T0).unwrap();
    let hash = added.attachment.hash;
    let id = s.create_document(T0, "Europe/Berlin", None).unwrap().id;
    let block = Block {
        id: "f".into(),
        kind: "file".into(),
        props: json!({"url": added.url, "name": "a.txt", "caption": ""}),
        content: None,
        children: vec![],
    };
    s.save_document(&id, &[block], T0 + 1).unwrap();
    let expected = s.object_digests(None).unwrap();
    let path = s.attachment_path(&hash).unwrap().1;
    let away = path.with_extension("weg");
    let reader = s.open_reader().unwrap();
    let dir = s.attachments_dir().unwrap().to_path_buf();
    let view = LibraryView::new(&reader, Some(&dir));

    // Sie fehlt wirklich.
    std::fs::rename(&path, &away).unwrap();
    let state = view.digest_state(|| ()).unwrap();
    assert!(state.files_missing);
    assert_ne!(state.objects, expected);
    assert_eq!(state.objects, s.object_digests(None).unwrap());
    std::fs::rename(&away, &path).unwrap();

    // Die Endung wechselt, nachdem der Stand feststeht (wie nach dem Einspielen).
    let other = path.with_extension("md");
    let writer = rusqlite::Connection::open(d.0.join("a/weile.db")).unwrap();
    let state = view
        .digest_state(|| {
            writer
                .execute("UPDATE attachments SET ext = 'md'", [])
                .unwrap();
            std::fs::rename(&path, &other).unwrap();
        })
        .unwrap();
    assert!(!state.files_missing);
    assert_eq!(state.objects, expected);
}

/// Was eine Kopie für ein anderes Gerät oder eine andere Bibliothek nicht enthalten soll, steht auch
/// nicht mehr als gelöschter Rest in der Datei.
#[test]
fn deleted_settings_leave_no_bytes_in_the_copies() {
    let d = tmp("reste");
    let token = |name: &str| format!("geheimes-token-von-{name}");
    let holds = |file: &Path, text: &str| {
        let bytes = std::fs::read(file).unwrap();
        bytes.windows(text.len()).any(|w| w == text.as_bytes())
    };
    let make = |name: &str, device: &str| {
        let lib = d.0.join(name);
        std::fs::create_dir_all(&lib).unwrap();
        let mut s = open(&lib.join("weile.db"), device);
        s.set_setting("agentToken", &json!(token(name))).unwrap();
        s
    };
    let a = make("a", DEV_A);
    let snapshot = d.0.join("snapshot.db");
    let settings = library::DEVICE_SETTINGS;
    a.sync_snapshot(&snapshot, settings).unwrap();
    assert!(!holds(&snapshot, &token("a")), "Schnappschuss");

    let backup = a
        .backup_now(&d.0.join("backups"), Reason::Manual, T0)
        .unwrap();
    let backup = d.0.join("backups").join(backup.file_name);
    assert!(holds(&backup, &token("a")), "Gegenprobe");
    let created = d.0.join("aus-sicherung");
    library::create_from_backup(&backup, &created, settings).unwrap();
    assert!(
        !holds(&created.join("weile.db"), &token("a")),
        "neue Bibliothek"
    );

    // Die Sicherung statt des Schnappschusses: So hat die Quelle etwas zu verlieren.
    let b = make("b", DEV_B);
    drop(b);
    let (dir, saved) = (d.0.join("b"), d.0.join("b/backups"));
    library::join_from_snapshot(&backup, None, &dir, &saved, DEV_B, T0).unwrap();
    assert!(holds(&dir.join("weile.db"), &token("b")));
    assert!(!holds(&dir.join("weile.db"), &token("a")), "Beitritt");
}
