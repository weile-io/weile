//! Erinnerungen je Gerät: Jedes Gerät erinnert selbst, einmal je Fälligkeit; was ein anderes gezeigt hat, zählt hier nicht.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::json;
use weile_core::library::{self, create_from_backup, join_from_snapshot, DB_FILE, DEVICE_SETTINGS};
use weile_core::sync::device;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
const T0: i64 = 1_796_000_000_000;
const NINE: i64 = 9 * 60 * MIN;

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp() -> TempDir {
    let d = std::env::temp_dir().join(format!("weile-reminders-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&d).unwrap();
    TempDir(d)
}

/// Öffnet die Bibliothek von `device` wie die App.
fn open(root: &Path, device: &str) -> Store {
    let db = root.join(device);
    std::fs::create_dir_all(&db).unwrap();
    let cfg = root.join(format!("{device}-cfg"));
    let opened = device::open_library_store(&db, &db.join("backups"), &cfg, T0);
    opened.unwrap().0
}

/// B tritt A bei und öffnet die Kopie.
fn join(root: &Path, a: &Store, now: i64) -> Store {
    let snapshot = root.join("snapshot.db");
    let _ = std::fs::remove_file(&snapshot);
    a.sync_snapshot(&snapshot, DEVICE_SETTINGS).unwrap();
    let db = root.join("b");
    let id = device::new_id();
    let joined = join_from_snapshot(&snapshot, None, &db, &db.join("backups"), &id, now).unwrap();
    let b = Store::open(&db.join(DB_FILE)).unwrap();
    b.with_device(&joined.device_id).unwrap()
}

fn task(id: &str) -> Block {
    Block {
        id: id.into(),
        kind: blocks::TASK_TYPE.into(),
        props: json!({"checked": false}),
        content: Some(json!([{"type": "text", "text": id, "styles": {}}])),
        children: vec![],
    }
}

fn due(s: &mut Store, doc: &str, id: &str, at: i64, all_day: bool) {
    let due = DueInput {
        at,
        all_day,
        tz: TZ.into(),
    };
    s.set_task_due(doc, id, Some(&due), T0).unwrap();
}

/// Eine Notiz mit einer Aufgabe je Eintrag, fällig zu dieser Uhrzeit.
fn tasks(s: &mut Store, entries: &[(&str, i64)]) -> String {
    let doc = s.create_document(T0, TZ, None).unwrap().id;
    let all: Vec<Block> = entries.iter().map(|(id, _)| task(id)).collect();
    s.save_document(&doc, &all, T0).unwrap();
    for (id, at) in entries {
        due(s, &doc, id, *at, false);
    }
    doc
}

fn sync(a: &Store, b: &mut Store) {
    let missing = b.version_vector().unwrap();
    let pkg = a.export_changes(&missing, usize::MAX).unwrap();
    b.import_changes(&pkg, T0).unwrap();
}

/// Was dieses Gerät jetzt zeigt; danach gilt es als gezeigt.
fn remind(s: &mut Store, at: i64) -> Vec<String> {
    let pending = s.pending_reminders(at, NINE).unwrap();
    s.mark_reminded(&pending).unwrap();
    pending.into_iter().map(|t| t.block_id).collect()
}

const NONE: Vec<String> = Vec::new();

#[test]
fn both_devices_remind_once() {
    let d = tmp();
    let mut a = open(&d.0, "a");
    tasks(&mut a, &[("eins", T0 + 30 * MIN), ("zwei", T0 + 30 * MIN)]);
    let mut b = join(&d.0, &a, T0 + MIN);
    let at = T0 + 31 * MIN;
    assert_eq!(remind(&mut a, at), ["eins", "zwei"]);
    sync(&a, &mut b);
    assert_eq!(remind(&mut b, at), ["eins", "zwei"]);
    sync(&b, &mut a);
    assert_eq!(remind(&mut a, at + MIN), NONE);
    assert_eq!(remind(&mut b, at + MIN), NONE);
    // Auch nach einem Neustart.
    let id = b.device_id().to_string();
    drop(b);
    let b = Store::open(&d.0.join("b").join(DB_FILE)).unwrap();
    let mut b = b.with_device(&id).unwrap();
    assert_eq!(remind(&mut b, at + 2 * MIN), NONE);
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
    for s in [&a, &b] {
        assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
    }
}

/// Auf dem anderen Gerät erledigt oder verschoben, bevor dieses erinnert hat.
#[test]
fn done_or_moved_elsewhere_stays_silent() {
    let d = tmp();
    let mut a = open(&d.0, "a");
    let at = T0 + 30 * MIN;
    let doc = tasks(&mut a, &[("fertig", at), ("später", at), ("offen", at)]);
    let mut b = join(&d.0, &a, T0 + MIN);
    a.set_task_checked(&doc, "fertig", true, at).unwrap();
    due(&mut a, &doc, "später", at + 60 * MIN, false);
    sync(&a, &mut b);
    assert_eq!(remind(&mut b, at + MIN), ["offen"]);
    assert_eq!(remind(&mut b, at + 61 * MIN), ["später"]);
}

/// Was ein anderes Gerät gezeigt hat, verlässt es nicht: Die Mengen des Abgleichs wachsen dadurch nicht mehr.
#[test]
fn sent_reminders_stay_on_the_device() {
    let d = tmp();
    let mut a = open(&d.0, "a");
    tasks(&mut a, &[("eins", T0)]);
    let before = a.sync_digest().unwrap();
    assert_eq!(remind(&mut a, T0 + MIN), ["eins"]);
    assert_eq!(a.sync_digest().unwrap(), before);
    let snapshot = d.0.join("s.db");
    a.sync_snapshot(&snapshot, DEVICE_SETTINGS).unwrap();
    let conn = Connection::open(&snapshot).unwrap();
    let left: i64 = conn
        .query_row("SELECT (SELECT count(*) FROM settings WHERE key = 'remindersSent') + (SELECT count(*) FROM reminders_sent)", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

/// Beim ersten Öffnen nach dem Update gilt als gezeigt, was die Bibliothek nennt, auch von anderen Geräten. Was ein
/// Gerät mit einem älteren Weile danach noch zeigt, zählt hier nicht; was dieses selbst unter dem älteren zeigte, schon.
#[test]
fn update_takes_over_what_was_sent() {
    let d = tmp();
    let mut a = open(&d.0, "a");
    let at = T0 + 30 * MIN;
    let doc = tasks(
        &mut a,
        &[
            ("hier", T0),
            ("dort", T0),
            ("neu", T0),
            ("später", at),
            ("alt", at),
        ],
    );
    let own = a.device_id().to_string();
    drop(a);
    let path = d.0.join("a").join(DB_FILE);
    // Der Stand eines älteren Weile: ohne die Einstellung, mit Datensätzen beider Geräte.
    let old = |block: &str, due_at: i64, device: &str| {
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "INSERT INTO reminders_sent (document_id, block_id, due_at, sent_at, uid, origin_device, hlc) \
             VALUES (?1, ?2, ?3, 1, ?2, ?4, 1)",
            rusqlite::params![doc, block, due_at, device],
        )
        .unwrap();
    };
    Connection::open(&path)
        .unwrap()
        .execute("DELETE FROM settings WHERE key = 'remindersSent'", [])
        .unwrap();
    old("hier", T0, &own);
    old("dort", T0, "dev-b");
    let mut a = open(&d.0, "a");
    assert_eq!(remind(&mut a, T0 + MIN), ["neu"]);
    drop(a);
    old("später", at, "dev-b");
    old("alt", at, &own);
    let mut a = open(&d.0, "a");
    assert_eq!(remind(&mut a, at + MIN), ["später"]);
}

/// Der Beitritt: Was schon fällig war, hat das andere Gerät gezeigt. Eine ganztägige Aufgabe von heute kommt noch.
#[test]
fn joining_does_not_flood() {
    let d = tmp();
    let mut a = open(&d.0, "a");
    let doc = tasks(
        &mut a,
        &[
            ("eins", T0),
            ("zwei", T0 + MIN),
            ("fertig", T0),
            ("bald", T0 + 30 * MIN),
            ("heute", T0),
        ],
    );
    due(&mut a, &doc, "heute", T0 - 60 * MIN, true);
    a.set_task_checked(&doc, "fertig", true, T0).unwrap();
    assert_eq!(remind(&mut a, T0 + 2 * MIN), ["eins", "zwei"]);
    let mut b = join(&d.0, &a, T0 + 10 * MIN);
    assert_eq!(remind(&mut b, T0 + 11 * MIN), NONE);
    b.set_task_checked(&doc, "fertig", false, T0 + 11 * MIN)
        .unwrap();
    assert_eq!(remind(&mut b, T0 + 12 * MIN), NONE);
    assert_eq!(remind(&mut b, T0 + 31 * MIN), ["bald"]);
    assert_eq!(remind(&mut b, T0 - 60 * MIN + NINE), ["heute"]);
}

/// Die eingestellte Uhrzeit kommt mit der Bibliothek.
#[test]
fn joining_uses_the_chosen_time() {
    let d = tmp();
    let mut a = open(&d.0, "a");
    let doc = tasks(&mut a, &[("heute", T0)]);
    due(&mut a, &doc, "heute", T0, true);
    let early = json!({"enabled": true, "allDayTime": "00:05"});
    a.set_setting("reminders", &early).unwrap();
    let mut b = join(&d.0, &a, T0 + 10 * MIN);
    assert_eq!(remind(&mut b, T0 + NINE), NONE);
}

/// Neue Gerätekennung, Sicherung, Kopie: Was gezeigt ist, bleibt gezeigt, wie ohne Abgleich.
#[test]
fn new_identity_does_not_repeat() {
    let d = tmp();
    let mut a = open(&d.0, "a");
    tasks(&mut a, &[("eins", T0), ("zwei", T0 + 30 * MIN)]);
    assert_eq!(remind(&mut a, T0 + MIN), ["eins"]);
    let cfg = d.0.join("a-cfg");
    device::renew(&cfg, &mut a, &device::new_id()).unwrap();
    assert_eq!(remind(&mut a, T0 + 2 * MIN), NONE);

    let backups = d.0.join("a").join("backups");
    let info = a
        .backup_now(&backups, backup::Reason::Manual, T0 + 3 * MIN)
        .unwrap();
    assert_eq!(remind(&mut a, T0 + 31 * MIN), ["zwei"]);
    let file = a.backup_dir(&backups).join(&info.file_name);
    // Auf einem anderen Rechner als neue Bibliothek.
    let target = d.0.join("c");
    create_from_backup(&file, &target, library::DEVICE_SETTINGS).unwrap();
    let mut c = open(&d.0, "c");
    assert_eq!(remind(&mut c, T0 + 32 * MIN), ["zwei"]);
    // Zurückgespielt: der Stand der Sicherung.
    a.restore_backup(&backups, &cfg, &info.file_name, T0 + 33 * MIN)
        .unwrap();
    assert_eq!(remind(&mut a, T0 + 34 * MIN), ["zwei"]);
}
