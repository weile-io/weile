//! Geteilte Einstellungen (Sync-Etappe 5, Aufgabe 1): Je Schlüssel gilt der höhere
//! `(hlc, origin_device)`; Listen sind in Einträge zerlegt und werden so vereinigt.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{json, Value};
use weile_core::backup::Reason;
use weile_core::library::{self, DEVICE_SETTINGS};
use weile_core::*;

const MIN: i64 = 60_000;
const T0: i64 = 1_796_000_000_000;

/// Räumt das Temp-Verzeichnis am Testende weg.
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `n` Geräte derselben Bibliothek (`dev-a`, `dev-b`, …), jedes mit eigener Datei `<Gerät>.db`.
fn devices(n: usize) -> (TempDir, Vec<Store>) {
    let d = std::env::temp_dir().join(format!("weile-settings-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&d).unwrap();
    let dir = TempDir(d);
    let names = ["dev-a", "dev-b", "dev-c"];
    let path = |name: &str| dir.0.join(format!("{name}.db"));
    let mut a = Store::open(&path("dev-a"))
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    a.ensure_library_id().unwrap();
    let mut all = vec![a];
    for name in &names[1..n] {
        let info = all[0].backup_now(&dir.0, Reason::Manual, T0).unwrap();
        let from = all[0].backup_dir(&dir.0).join(&info.file_name);
        std::fs::rename(from, path(name)).unwrap();
        let s = Store::open(&path(name)).unwrap();
        all.push(s.with_device(name).unwrap());
    }
    (dir, all)
}

fn pair() -> (TempDir, Store, Store) {
    let (d, mut all) = devices(2);
    let b = all.pop().unwrap();
    (d, all.pop().unwrap(), b)
}

fn sync(a: &Store, b: &mut Store) -> Result<ImportReport> {
    let pkg = a.export_changes(&b.version_vector()?, usize::MAX)?;
    b.import_changes(&pkg, T0 + 10 * MIN)
}

fn assert_in_sync(a: &Store, b: &Store) {
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
    for s in [a, b] {
        assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
    }
}

/// Anzahl der Protokolleinträge des Geräts.
fn seq(s: &Store) -> i64 {
    let vector = s.version_vector().unwrap();
    vector.get(s.device_id()).copied().unwrap_or(0)
}

#[test]
fn later_value_wins_in_any_order() {
    // C bekommt die Stände von A und B einmal in der einen, einmal in der anderen Reihenfolge.
    for a_first in [true, false] {
        let (_d, mut all) = devices(3);
        let (mut c, mut b, mut a) = (all.pop().unwrap(), all.pop().unwrap(), all.pop().unwrap());
        a.set_shared_setting("contextWindowHours", &json!(48), T0 + 2 * MIN)
            .unwrap();
        b.set_shared_setting("contextWindowHours", &json!(6), T0 + MIN)
            .unwrap();
        let order = if a_first { [&a, &b] } else { [&b, &a] };
        for from in order {
            sync(from, &mut c).unwrap();
        }
        sync(&a, &mut b).unwrap();
        sync(&b, &mut a).unwrap();
        for s in [&a, &b, &c] {
            let v = s.shared_setting("contextWindowHours").unwrap();
            assert_eq!(v, Some(json!(48)), "{} a_first={a_first}", s.device_id());
        }
        assert_in_sync(&a, &b);
        assert_in_sync(&a, &c);
        // Wer den fremden Wert kennt, überschreibt ihn, auch mit zurückgestellter Uhr.
        b.set_shared_setting("contextWindowHours", &json!(12), T0 - MIN)
            .unwrap();
        assert!(sync(&b, &mut a).unwrap().settings);
        assert_eq!(
            a.shared_setting("contextWindowHours").unwrap(),
            Some(json!(12))
        );
        assert_in_sync(&a, &b);
    }
}

#[test]
fn emails_added_on_both_sides_are_united() {
    let (_d, mut a, mut b) = pair();
    a.set_my_email(" Ich@Example.org ", true, T0 + MIN).unwrap();
    b.set_my_email("arbeit@example.org", true, T0 + 2 * MIN)
        .unwrap();
    b.hide_unlinked("d1", "p2", T0 + 2 * MIN).unwrap();
    a.hide_unlinked("d1", "p1", T0 + 2 * MIN).unwrap();
    a.hide_unlinked("d2", "p1", T0 + 2 * MIN).unwrap();
    let r = sync(&a, &mut b).unwrap();
    assert!(r.settings && !r.calendars, "{r:?}");
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert_eq!(
            s.my_emails().unwrap(),
            ["arbeit@example.org", "ich@example.org"]
        );
        let hidden = BTreeMap::from([
            ("d1".to_string(), vec!["p1".to_string(), "p2".to_string()]),
            ("d2".to_string(), vec!["p1".to_string()]),
        ]);
        assert_eq!(s.unlinked_hidden().unwrap(), hidden);
    }
    assert_in_sync(&a, &b);
}

#[test]
fn removed_email_stays_removed() {
    let (_d, mut a, mut b) = pair();
    a.set_my_email("ich@example.org", true, T0 + MIN).unwrap();
    a.set_my_email("alt@example.org", true, T0 + MIN).unwrap();
    sync(&a, &mut b).unwrap();
    b.set_my_email("ALT@example.org", false, T0 + 2 * MIN)
        .unwrap();
    // A ändert inzwischen etwas anderes und schickt seinen Stand noch einmal.
    a.set_my_email("neu@example.org", true, T0 + 3 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert_eq!(
            s.my_emails().unwrap(),
            ["ich@example.org", "neu@example.org"]
        );
        let key = "calendar.myEmails:alt@example.org";
        assert_eq!(s.shared_setting(key).unwrap(), None);
    }
    assert_in_sync(&a, &b);
    // Bewusst wieder eingetragen, gilt sie wieder.
    a.set_my_email("alt@example.org", true, T0 + 4 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    assert_eq!(b.my_emails().unwrap().len(), 3);
}

#[test]
fn same_value_writes_no_entry() {
    let (_d, mut a, mut b) = pair();
    // Entfernen, was es nicht gibt, schreibt nichts.
    a.set_my_email("nie@example.org", false, T0).unwrap();
    a.set_shared_setting("reminderTime", &Value::Null, T0)
        .unwrap();
    assert_eq!(seq(&a), 0);
    a.set_shared_setting("reminderTime", &json!("07:30"), T0)
        .unwrap();
    a.set_my_email("ich@example.org", true, T0).unwrap();
    assert_eq!(seq(&a), 2);
    a.set_shared_setting("reminderTime", &json!("07:30"), T0 + MIN)
        .unwrap();
    a.set_my_email("Ich@example.org", true, T0 + MIN).unwrap();
    assert_eq!(seq(&a), 2);
    // Auch nicht, wenn der Wert vom anderen Gerät stammt.
    sync(&a, &mut b).unwrap();
    b.set_shared_setting("reminderTime", &json!("07:30"), T0 + MIN)
        .unwrap();
    assert_eq!(seq(&b), 0);
    assert_in_sync(&a, &b);
}

#[test]
fn unknown_key_is_kept_and_forwarded() {
    let (_d, mut all) = devices(3);
    let (mut c, mut b, mut a) = (all.pop().unwrap(), all.pop().unwrap(), all.pop().unwrap());
    let value = json!({"neu": [1, null, "ä"]});
    a.set_shared_setting("ausDerZukunft:x", &value, T0 + MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut c).unwrap();
    assert_eq!(c.shared_setting("ausDerZukunft:x").unwrap(), Some(value));
    assert_in_sync(&a, &c);
}

#[test]
fn bad_value_is_rejected() {
    let (_d, mut a, mut b) = pair();
    let long = "ä".repeat(512);
    a.set_shared_setting(&long, &json!(1), T0 + MIN).unwrap();
    let pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let before = b.sync_digest().unwrap();
    let with = |change: &dyn Fn(&mut PackageEntry)| {
        let mut p = pkg.clone();
        change(&mut p.entries[0]);
        p
    };
    let nested = format!("{}{}", "[".repeat(200), "]".repeat(200));
    for bad in [
        with(&|e| e.record["value"] = json!("kein JSON")),
        with(&|e| e.record["value"] = json!("")),
        with(&|e| e.record["value"] = json!(true)),
        with(&|e| e.record["value"] = json!(nested)),
        with(&|e| e.record["value"] = json!(format!("\"{}\"", "x".repeat(65_536)))),
        with(&|e| e.uid = String::new()),
        with(&|e| e.uid = "x".repeat(513)),
    ] {
        let err = b.import_changes(&bad, T0 + 10 * MIN).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "war {err:?}");
        assert_eq!(b.sync_digest().unwrap(), before);
    }
    // 512 Zeichen (nicht Bytes) gehen.
    b.import_changes(&pkg, T0 + 10 * MIN).unwrap();
    assert_eq!(b.shared_setting(&long).unwrap(), Some(json!(1)));

    // Dieselben Grenzen beim Schreiben: Sonst wiese jede Gegenstelle das Paket ab.
    let n = seq(&a);
    let big = json!("x".repeat(65_536));
    for r in [
        a.set_shared_setting("", &json!(1), T0),
        a.set_shared_setting(&"x".repeat(513), &json!(1), T0),
        a.set_shared_setting("x", &big, T0),
        a.set_my_email("  ", true, T0),
        a.set_my_email(&"x".repeat(600), true, T0),
        a.hide_unlinked("", "p", T0),
        a.hide_unlinked("d:1", "p", T0),
        a.hide_unlinked("d", "", T0),
    ] {
        assert!(matches!(r, Err(Error::Invalid(_))), "war {r:?}");
    }
    assert_eq!(seq(&a), n);
}

/// Prüfung und Reparatur wie im Netz: Schlüssel mit abweichendem Prüfwert, beide Richtungen.
fn repair(a: &mut Store, b: &mut Store) -> Vec<String> {
    let (da, db) = (
        a.object_digests(None).unwrap(),
        b.object_digests(None).unwrap(),
    );
    let mut keys: Vec<String> = da.keys().chain(db.keys()).cloned().collect();
    keys.retain(|k| da.get(k) != db.get(k));
    keys.sort();
    keys.dedup();
    let (pa, pb) = (
        a.objects_for_keys(&keys).unwrap(),
        b.objects_for_keys(&keys).unwrap(),
    );
    b.import_repair(&pa, T0 + 10 * MIN).unwrap();
    a.import_repair(&pb, T0 + 10 * MIN).unwrap();
    keys
}

#[test]
fn repair_restores_a_changed_setting() {
    let (d, mut a, mut b) = pair();
    let key = "contextWindowHours";
    a.set_shared_setting(key, &json!(24), T0 + MIN).unwrap();
    a.set_shared_setting(key, &json!(48), T0 + 2 * MIN).unwrap();
    a.set_my_email("ich@example.org", true, T0 + 2 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    assert_in_sync(&a, &b);
    for damage in [
        // Zeile und Protokolleintrag fehlen,
        "DELETE FROM sync_settings WHERE key = 'contextWindowHours';
         DELETE FROM sync_changes WHERE uid = 'contextWindowHours';",
        // ein älterer Stand,
        "UPDATE sync_settings SET value = '24', hlc = 5, rev = 1 WHERE key = 'contextWindowHours';
         UPDATE sync_changes SET hlc = 5, rev = 1 WHERE uid = 'contextWindowHours';",
        // nur der Wert ist anders, unter demselben Stempel.
        "UPDATE sync_settings SET value = '24' WHERE key = 'contextWindowHours';",
    ] {
        let c = rusqlite::Connection::open(d.0.join("dev-b.db")).unwrap();
        c.execute_batch(damage).unwrap();
        drop(c);
        assert_ne!(b.shared_setting(key).unwrap(), Some(json!(48)));
        let keys = repair(&mut a, &mut b);
        assert_eq!(keys, ["set:contextWindowHours"], "{damage}");
        assert_eq!(b.shared_setting(key).unwrap(), Some(json!(48)), "{damage}");
        assert_eq!(a.shared_setting(key).unwrap(), Some(json!(48)), "{damage}");
        assert_in_sync(&a, &b);
    }
}

#[test]
fn snapshot_brings_shared_settings() {
    let (d, mut a, _b) = pair();
    a.set_shared_setting("reminderTime", &json!("07:30"), T0 + MIN)
        .unwrap();
    a.set_shared_setting("mailInbox:dev-a", &json!(true), T0 + MIN)
        .unwrap();
    a.set_my_email("ich@example.org", true, T0 + MIN).unwrap();
    a.set_setting("reminders", &json!({"enabled": false}))
        .unwrap();
    let snapshot = d.0.join("snapshot.db");
    a.sync_snapshot(&snapshot, DEVICE_SETTINGS).unwrap();

    let dir = d.0.join("neu");
    std::fs::create_dir_all(&dir).unwrap();
    {
        let mut own = Store::open(&dir.join("weile.db"))
            .unwrap()
            .with_device("dev-n")
            .unwrap();
        own.set_shared_setting("reminderTime", &json!("10:00"), T0 + 2 * MIN)
            .unwrap();
        own.set_my_email("weg@example.org", true, T0).unwrap();
    }
    library::join_from_snapshot(
        &snapshot,
        None,
        &dir,
        &d.0.join("bk"),
        "dev-n",
        T0 + 3 * MIN,
    )
    .unwrap();
    let mut n = Store::open(&dir.join("weile.db"))
        .unwrap()
        .with_device("dev-n")
        .unwrap();
    assert_eq!(
        n.shared_setting("reminderTime").unwrap(),
        Some(json!("07:30"))
    );
    assert_eq!(n.my_emails().unwrap(), ["ich@example.org"]);
    assert_eq!(
        n.mail_devices().unwrap(),
        BTreeMap::from([("dev-a".to_string(), true)])
    );
    // An/aus gehört dem Gerät: Der Wert von A kommt nicht mit.
    assert_eq!(n.get_setting("reminders").unwrap(), None);
    assert_in_sync(&a, &n);
    // Ab da gleichen sich beide ab.
    n.set_shared_setting("mailInbox:dev-a", &json!(false), T0 + 4 * MIN)
        .unwrap();
    sync(&n, &mut a).unwrap();
    assert!(!a.mail_devices().unwrap()["dev-a"]);
    assert_in_sync(&a, &n);
}

/// Fehlertexte stehen in der Ansicht „Sync“ unter „Einzelheiten“ und gehen mit einem Fehlerbericht mit: Sie nennen
/// die Einstellung, nicht den Eintrag.
#[test]
fn errors_do_not_show_the_entry() {
    let (_d, mut a, mut b) = pair();
    a.set_my_email("anna@example.org", true, T0 + MIN).unwrap();
    let pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let year = 365 * 24 * 60 * MIN;
    let broken: [&dyn Fn(&mut PackageEntry); 7] = [
        &|e| e.record["value"] = json!("kein JSON"),
        &|e| e.record["value"] = json!(1),
        &|e| e.record = json!([]),
        &|e| e.rev = 0,
        &|e| e.origin_device = String::new(),
        &|e| e.hlc = -1,
        &|e| e.hlc = (T0 + year) << 16,
    ];
    for (i, change) in broken.iter().enumerate() {
        let mut p = pkg.clone();
        change(&mut p.entries[0]);
        let err = b.import_changes(&p, T0 + 10 * MIN).unwrap_err().to_string();
        assert!(err.contains("calendar.myEmails:"), "{i}: {err}");
        assert!(!err.contains("anna"), "{i}: {err}");
    }
}

/// Kennungen sind über alle Arten eindeutig: Ein Schlüssel, der schon eine andere Art bezeichnet, würde
/// deren Protokolleintrag verdrängen.
#[test]
fn setting_must_not_take_the_id_of_another_kind() {
    let (_d, mut a, mut b) = pair();
    let id = b.add_calendar("Arbeit", "https://example.org/a.ics", T0);
    let id = id.unwrap().id;
    a.set_shared_setting(&id, &json!(true), T0 + MIN).unwrap();
    let before = (b.version_vector().unwrap(), b.sync_digest().unwrap());
    let err = sync(&a, &mut b).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err:?}");
    assert_eq!(
        (b.version_vector().unwrap(), b.sync_digest().unwrap()),
        before
    );
    assert_eq!(b.sync_invariant_violations().unwrap(), Vec::<String>::new());
    assert_eq!(b.shared_setting(&id).unwrap(), None);

    // Umgekehrte Reihenfolge: Die andere Art verdrängt den Eintrag der Einstellung. Der Wert bleibt,
    // und die Prüfung meldet es.
    sync(&b, &mut a).unwrap();
    assert_eq!(a.shared_setting(&id).unwrap(), Some(json!(true)));
    let found = a.sync_invariant_violations().unwrap();
    let text = format!("setting {id}: rev, hlc oder Art weichen vom Protokoll ab");
    assert_eq!(found, [text]);
}

/// In `settings` stünden sie nur auf diesem Gerät: Das Lesen und Schreiben dort fällt auf, statt am
/// geteilten Wert vorbeizugehen.
#[test]
fn shared_keys_are_no_device_settings() {
    let mut s = Store::open_in_memory().unwrap();
    let entries = ["calendar.myEmails:a@example.org", "mailInbox:dev-a"];
    for key in library::SHARED_SETTINGS.iter().chain(&entries) {
        let read = s.get_setting(key);
        assert!(matches!(read, Err(Error::Invalid(_))), "{key}: {read:?}");
        let written = s.set_setting(key, &json!(1));
        assert!(matches!(written, Err(Error::Invalid(_))), "{key}");
    }
    // Die Zugangsdaten bleiben eine Einstellung des Geräts.
    for key in ["mailInbox", "reminders", "contextWindow"] {
        s.set_setting(key, &json!(1)).unwrap();
        assert_eq!(s.get_setting(key).unwrap(), Some(json!(1)));
    }
}

/// Macht die Geräte einander bekannt, wie eine Kopplung.
fn know(s: &mut Store, others: &[&str]) {
    for id in others {
        let peer = SyncPeer {
            device_id: (*id).into(),
            name: format!("Name von {id}"),
            fingerprint: format!("{id:0>64}"),
            address: String::new(),
            acked: Default::default(),
            last_seen: None,
            last_sync: None,
            last_error: String::new(),
            app_version: String::new(),
            schema_version: 19,
            paired_at: 1,
            last_check: None,
        };
        s.add_sync_peer(&peer).unwrap();
    }
}

fn inbox(enabled: bool) -> [(&'static str, Value); 1] {
    [("mailInbox", json!({"enabled": enabled, "host": "imap"}))]
}

fn both_know(a: &mut Store, b: &mut Store) {
    know(a, &["dev-b"]);
    know(b, &["dev-a"]);
}

fn fetching(s: &Store) -> Vec<String> {
    let all = s.mail_devices().unwrap().into_iter();
    all.filter(|(_, on)| *on).map(|(id, _)| id).collect()
}

#[test]
fn only_paired_devices_that_fetch_can_be_turned_off() {
    let (_d, mut a, mut b) = pair();
    both_know(&mut a, &mut b);
    for id in ["dev-a", "dev-b", "früher", "entkoppelt"] {
        b.set_shared_setting(&format!("mailInbox:{id}"), &json!(true), T0)
            .unwrap();
    }
    sync(&b, &mut a).unwrap();
    let names = |s: &Store| {
        let peers = s.mail_peers().unwrap().into_iter();
        peers.map(|p| p.name).collect::<Vec<_>>()
    };
    assert_eq!(names(&a), ["Name von dev-b"]);
    let all = ["dev-b", "früher", "entkoppelt", "erfunden", "dev-a"].map(String::from);
    a.save_mail_inbox(&inbox(true), Some(true), &all, T0 + MIN)
        .unwrap();
    assert_eq!(fetching(&a), ["dev-a", "entkoppelt", "früher"]);
    assert!(!a.mail_devices().unwrap().contains_key("erfunden"));
    assert_eq!(names(&a), [] as [String; 0]);
    // Wer hier nicht einschaltet, schaltet auch dort nichts aus.
    b.save_mail_inbox(&inbox(false), Some(false), &["dev-a".into()], T0 + MIN)
        .unwrap();
    assert!(b.mail_devices().unwrap()["dev-a"]);
    assert!(!b.mail_devices().unwrap()["dev-b"]);
}

/// Konfiguration und Einträge gelten zusammen oder gar nicht, wo immer es scheitert.
#[test]
fn mail_inbox_is_saved_completely_or_not_at_all() {
    let (d, mut a, mut b) = pair();
    both_know(&mut a, &mut b);
    a.save_mail_inbox(&inbox(false), Some(false), &[], T0)
        .unwrap();
    a.set_shared_setting("mailInbox:dev-b", &json!(true), T0)
        .unwrap();
    let state = |s: &Store| {
        let config = s.get_setting("mailInbox").unwrap();
        (config, s.mail_devices().unwrap(), seq(s))
    };
    let before = state(&a);
    let c = rusqlite::Connection::open(d.0.join("dev-a.db")).unwrap();
    for broken in [
        "BEFORE UPDATE ON settings",
        "BEFORE UPDATE ON sync_settings WHEN NEW.key = 'mailInbox:dev-a'",
        "BEFORE UPDATE ON sync_settings WHEN NEW.key = 'mailInbox:dev-b'",
        "BEFORE INSERT ON sync_changes",
    ] {
        c.execute_batch(&format!(
            "CREATE TRIGGER kaputt {broken} BEGIN SELECT RAISE(ABORT, 'kaputt'); END"
        ))
        .unwrap();
        a.save_mail_inbox(&inbox(true), Some(true), &["dev-b".into()], T0 + MIN)
            .unwrap_err();
        assert_eq!(state(&a), before, "{broken}");
        c.execute_batch("DROP TRIGGER kaputt").unwrap();
    }
    // Hier gehören nur Einstellungen dieses Geräts hin.
    for key in ["contextWindowHours", "libraryId", "neu"] {
        a.save_mail_inbox(&[(key, json!(1))], Some(true), &[], T0 + MIN)
            .unwrap_err();
        assert_eq!(state(&a), before);
    }
    a.save_mail_inbox(&inbox(true), Some(true), &["dev-b".into()], T0 + MIN)
        .unwrap();
    assert_eq!(fetching(&a), ["dev-a"]);
}

/// Beide holen ab, und jedes schaltet ohne Verbindung das andere aus: Es bleibt genau das, auf dem es
/// später geschah. Sonst holte danach keines mehr ab.
#[test]
fn devices_turning_each_other_off_leave_the_later_one_on() {
    let (_d, mut a, mut b) = pair();
    both_know(&mut a, &mut b);
    a.save_mail_inbox(&inbox(true), Some(true), &[], T0)
        .unwrap();
    sync(&a, &mut b).unwrap();
    b.save_mail_inbox(&inbox(true), Some(true), &[], T0)
        .unwrap();
    sync(&b, &mut a).unwrap();
    assert_eq!(fetching(&a), ["dev-a", "dev-b"]);
    a.save_mail_inbox(&inbox(true), Some(true), &["dev-b".into()], T0 + MIN)
        .unwrap();
    b.save_mail_inbox(&inbox(true), Some(true), &["dev-a".into()], T0 + 2 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert_eq!(fetching(s), ["dev-b"], "{}", s.device_id());
    }
    assert_eq!(a.mail_set_by().unwrap().as_deref(), Some("dev-b"));
    assert_in_sync(&a, &b);
}

/// In derselben Millisekunde, mit denselben Uhren: Eines bleibt auf jeden Fall an.
#[test]
fn turning_each_other_off_at_the_same_moment_leaves_one_on() {
    let (_d, mut a, mut b) = pair();
    both_know(&mut a, &mut b);
    for (s, id) in [(&mut a, "dev-b"), (&mut b, "dev-a")] {
        s.set_shared_setting(&format!("mailInbox:{id}"), &json!(true), T0)
            .unwrap();
        s.save_mail_inbox(&inbox(true), Some(true), &[id.into()], T0 + MIN)
            .unwrap();
    }
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    assert!(!fetching(&a).is_empty());
    assert_eq!(fetching(&a), fetching(&b));
    assert_in_sync(&a, &b);
}

#[test]
fn saving_the_mail_inbox_again_writes_no_entry() {
    let (_d, mut a, _b) = pair();
    a.save_mail_inbox(&inbox(true), Some(true), &[], T0)
        .unwrap();
    let n = seq(&a);
    assert_eq!(fetching(&a), ["dev-a"]);
    a.save_mail_inbox(&inbox(true), Some(true), &[], T0 + MIN)
        .unwrap();
    assert_eq!(seq(&a), n);
    // Ohne Abgleich (PROD) nur die Einstellung.
    a.save_mail_inbox(&inbox(false), None, &["dev-b".into()], T0 + MIN)
        .unwrap();
    assert_eq!(seq(&a), n);
    assert_eq!(
        a.get_setting("mailInbox").unwrap().unwrap()["enabled"],
        false
    );
}
