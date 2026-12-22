//! Kalender-Abos und Termin-Notizen im Protokoll (Sync-Etappe 3a, Task 4, Regeln 4.10 und 4.11).
//! Abos werden zeilenweise zusammengeführt (höherer `(hlc, origin_device, id)` gewinnt), Abos mit
//! gleicher Adresse sind eins; Termin-Notizen sind eine Vereinigung.

use std::path::PathBuf;

use serde_json::json;
use weile_core::backup::Reason;
use weile_core::calendar::CalendarEvent;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
const DAY: i64 = 24 * 60 * MIN;
const T0: i64 = 1_796_000_000_000;

const ICS: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:planung\r\nDTSTART:20270115T090000Z\r\nDTEND:20270115T100000Z\r\nSUMMARY:Planung\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:review\r\nDTSTART:20270116T090000Z\r\nDTEND:20270116T100000Z\r\nSUMMARY:Review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

fn para(id: &str, s: &str) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(json!([{"type": "text", "text": s, "styles": {}}])),
        children: vec![],
    }
}

/// Räumt das Temp-Verzeichnis am Testende weg.
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp() -> TempDir {
    let d = std::env::temp_dir().join(format!("weile-calendar-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&d).unwrap();
    TempDir(d)
}

fn store_a() -> Store {
    let mut a = Store::open_in_memory()
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    a.ensure_library_id().unwrap();
    a
}

/// Weiteres Gerät derselben Bibliothek: Sicherung von `a` als eigene Datei.
fn twin(a: &Store, dir: &std::path::Path, device: &str) -> Store {
    let info = a.backup_now(dir, Reason::Manual, T0).unwrap();
    let path = dir.join(format!("{device}.db"));
    std::fs::rename(a.backup_dir(dir).join(&info.file_name), &path).unwrap();
    Store::open(&path).unwrap().with_device(device).unwrap()
}

fn sync(a: &Store, b: &mut Store) -> Result<ImportReport> {
    let pkg = a.export_changes(&b.version_vector()?, usize::MAX)?;
    b.import_changes(&pkg, T0 + 10 * MIN)
}

fn pair() -> (TempDir, Store, Store) {
    let d = tmp();
    let a = store_a();
    let b = twin(&a, &d.0, "dev-b");
    (d, a, b)
}

fn assert_in_sync(a: &Store, b: &Store) {
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
    assert_eq!(a.sync_invariant_violations().unwrap(), Vec::<String>::new());
    assert_eq!(b.sync_invariant_violations().unwrap(), Vec::<String>::new());
}

/// Abruf ohne Netz: die Termine aus [`ICS`] für den Kalender speichern.
fn fetch(s: &mut Store, id: &str) {
    let parsed = ical::parse(ICS, T0, T0 + 400 * DAY, &jiff::tz::TimeZone::UTC);
    s.store_calendar_events(id, &parsed, T0 + 5 * MIN).unwrap();
}

fn events(s: &Store) -> Vec<CalendarEvent> {
    s.calendar_events(T0, T0 + 400 * DAY).unwrap()
}

/// Termin „planung“.
fn planung(s: &Store) -> CalendarEvent {
    let all: Vec<CalendarEvent> = events(s)
        .into_iter()
        .filter(|e| e.uid == "planung")
        .collect();
    assert_eq!(all.len(), 1, "{all:?}");
    all.into_iter().next().unwrap()
}

fn note(s: &mut Store, text: &str, now: i64) -> String {
    let id = s.create_document(now, TZ, None).unwrap().id;
    s.save_document(&id, &[para("p", text)], now).unwrap();
    id
}

/// Ein auf beiden Geräten bekanntes, abgerufenes Abo.
fn shared_calendar(a: &mut Store, b: &mut Store) -> String {
    let id = a
        .add_calendar("Arbeit", "https://example.org/a.ics", T0 + MIN)
        .unwrap()
        .id;
    sync(a, b).unwrap();
    fetch(a, &id);
    fetch(b, &id);
    id
}

#[test]
fn same_url_offline_on_both_gives_one_calendar() {
    let (_d, mut a, mut b) = pair();
    let ca = a
        .add_calendar("Arbeit", "webcal://example.org/a.ics", T0 + MIN)
        .unwrap();
    let cb = b
        .add_calendar("Job", "https://example.org/a.ics", T0 + 2 * MIN)
        .unwrap();
    assert_ne!(ca.id, cb.id);
    fetch(&mut a, &ca.id);
    fetch(&mut b, &cb.id);
    // Auf B gibt es offline schon eine Notiz zum Termin seines eigenen Abos.
    let nb = note(&mut b, "Notiz auf B", T0 + 3 * MIN);
    b.link_event_note(&cb.id, "planung", 0, &nb, T0 + 3 * MIN)
        .unwrap();

    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        let cals = s.calendars().unwrap();
        assert_eq!(cals.len(), 1, "{cals:?}");
        // Das früher angelegte Abo ist kanonisch.
        assert_eq!(cals[0].id, ca.id);
        assert_eq!(cals[0].name, "Arbeit");
    }
    // Der Zwischenspeicher des anderen Abos ist verworfen, ein Abruf für es speichert nichts.
    assert!(events(&b).iter().all(|e| e.calendar_id == ca.id));
    fetch(&mut b, &cb.id);
    assert!(events(&b).iter().all(|e| e.calendar_id == ca.id));

    // Nach dem Abruf jeder Termin genau einmal; die Notiz von B hängt am kanonischen Abo.
    fetch(&mut a, &ca.id);
    fetch(&mut b, &ca.id);
    for s in [&a, &b] {
        let uids: Vec<String> = events(s).into_iter().map(|e| e.uid).collect();
        assert_eq!(uids, ["planung", "review"]);
        let e = planung(s);
        assert_eq!(e.calendar_id, ca.id);
        assert_eq!(e.note_id.as_deref(), Some(nb.as_str()));
    }
    assert_in_sync(&a, &b);
}

#[test]
fn add_calendar_same_url_returns_existing() {
    let mut a = store_a();
    let first = a
        .add_calendar("Arbeit", "https://example.org/a.ics", T0)
        .unwrap();
    let again = a
        .add_calendar("Anders", " webcal://example.org/a.ics ", T0 + MIN)
        .unwrap();
    assert_eq!(again.id, first.id);
    assert_eq!(again.name, "Arbeit");
    assert_eq!(a.calendars().unwrap().len(), 1);
    // Eine andere Adresse ist ein eigenes Abo.
    let other = a
        .add_calendar("Privat", "https://example.org/b.ics", T0 + 2 * MIN)
        .unwrap();
    assert_ne!(other.id, first.id);
    assert_eq!(a.calendars().unwrap().len(), 2);
    assert_eq!(a.sync_invariant_violations().unwrap(), Vec::<String>::new());
}

#[test]
fn event_note_travels_and_links() {
    let (_d, mut a, mut b) = pair();
    let cal = shared_calendar(&mut a, &mut b);
    let doc = note(&mut a, "Protokoll", T0 + 3 * MIN);
    a.link_event_note(&cal, "planung", 0, &doc, T0 + 3 * MIN)
        .unwrap();
    assert_eq!(planung(&a).note_id.as_deref(), Some(doc.as_str()));
    assert_eq!(planung(&b).note_id, None, "auf B noch blass");

    sync(&a, &mut b).unwrap();
    assert_eq!(planung(&b).note_id.as_deref(), Some(doc.as_str()));
    // Zweimal verbinden legt keine zweite Zeile an.
    a.link_event_note(&cal, "planung", 0, &doc, T0 + 4 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    assert!(a.event_note_siblings(&doc).unwrap().is_empty());
    assert_in_sync(&a, &b);
}

#[test]
fn two_notes_same_event_both_kept() {
    let (_d, mut a, mut b) = pair();
    let cal = shared_calendar(&mut a, &mut b);
    let da = note(&mut a, "Notiz auf A", T0 + 3 * MIN);
    a.link_event_note(&cal, "planung", 0, &da, T0 + 3 * MIN)
        .unwrap();
    let db = note(&mut b, "Notiz auf B", T0 + 4 * MIN);
    b.link_event_note(&cal, "planung", 0, &db, T0 + 4 * MIN)
        .unwrap();

    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert!(s.get_document(&da).is_ok());
        assert!(s.get_document(&db).is_ok());
        // Der Termin verweist auf die frühere Notiz.
        assert_eq!(planung(s).note_id.as_deref(), Some(da.as_str()));
        assert_eq!(s.event_note_siblings(&da).unwrap(), vec![db.clone()]);
        assert_eq!(s.event_note_siblings(&db).unwrap(), vec![da.clone()]);
    }
    assert_in_sync(&a, &b);

    // Liegt die frühere im Papierkorb, verweist der Termin auf die andere.
    a.trash(&da, T0 + 5 * MIN).unwrap();
    assert_eq!(planung(&a).note_id.as_deref(), Some(db.as_str()));
    assert!(a.event_note_siblings(&db).unwrap().is_empty());
}

#[test]
fn same_link_on_both_devices_offline_converges() {
    let (_d, mut a, mut b) = pair();
    let cal = shared_calendar(&mut a, &mut b);
    let doc = note(&mut a, "Protokoll", T0 + 3 * MIN);
    sync(&a, &mut b).unwrap();
    // Dieselbe Verbindung offline auf beiden: Beide Zeilen bleiben, sie zählt einmal.
    b.link_event_note(&cal, "planung", 0, &doc, T0 + 4 * MIN)
        .unwrap();
    a.link_event_note(&cal, "planung", 0, &doc, T0 + 5 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert_eq!(planung(s).note_id.as_deref(), Some(doc.as_str()));
        assert!(s.event_note_siblings(&doc).unwrap().is_empty());
        assert_eq!(note_origins(s), ["dev-a", "dev-b"]);
    }
    assert_in_sync(&a, &b);
}

#[test]
fn hidden_document_keeps_event_link() {
    let (_d, mut a, mut b) = pair();
    let cal = shared_calendar(&mut a, &mut b);
    let doc = note(&mut a, "Protokoll", T0 + 3 * MIN);
    a.link_event_note(&cal, "planung", 0, &doc, T0 + 3 * MIN)
        .unwrap();
    a.record_mail_import("k1", &doc, T0 + 3 * MIN).unwrap();
    sync(&a, &mut b).unwrap();

    // A löscht endgültig, B bearbeitet offline: Löschabfrage, auf A ist das Dokument ausgeblendet.
    a.trash(&doc, T0 + 4 * MIN).unwrap();
    a.purge(&doc, T0 + 5 * MIN).unwrap();
    b.save_document(&doc, &[para("p", "weiter")], T0 + 6 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let qs = a.purge_questions().unwrap();
    assert_eq!(qs.len(), 1, "{qs:?}");
    assert!(a.get_document(&doc).is_err());
    assert_eq!(planung(&a).note_id, None, "ausgeblendet zählt nicht");
    // Der Mail-Import bleibt stehen (`Some(None)`: Notiz gerade nicht da).
    assert_eq!(a.mail_import("k1").unwrap(), Some(None));
    assert_eq!(planung(&b).note_id.as_deref(), Some(doc.as_str()));

    // „Behalten“: Das Dokument kommt zurück, der Termin verweist wieder darauf.
    a.answer_purge_question(&qs[0], true, T0 + 20 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    let wanted = a.wanted_objects().unwrap();
    let pkg = b.export_objects(&wanted).unwrap();
    a.import_changes(&pkg, T0 + 30 * MIN).unwrap();
    assert!(a.get_document(&doc).is_ok());
    assert_eq!(planung(&a).note_id.as_deref(), Some(doc.as_str()));
    assert_eq!(planung(&b).note_id.as_deref(), Some(doc.as_str()));
    assert_eq!(a.mail_import("k1").unwrap(), Some(Some(doc.clone())));
    assert_eq!(a.sync_invariant_violations().unwrap(), Vec::<String>::new());
}

#[test]
fn calendar_rename_last_writer_wins() {
    let (d, mut a, mut b) = pair();
    let cal = shared_calendar(&mut a, &mut b);
    let mut c = twin(&b, &d.0, "dev-c");
    a.rename_calendar(&cal, "Von A", T0 + 3 * MIN).unwrap();
    b.rename_calendar(&cal, "Von B", T0 + 4 * MIN).unwrap();

    sync(&a, &mut b).unwrap();
    assert_eq!(b.calendar(&cal).unwrap().name, "Von B", "älter verliert");
    sync(&b, &mut a).unwrap();
    // C bekommt erst die spätere, dann die frühere Umbenennung.
    sync(&b, &mut c).unwrap();
    let pkg = a.export_changes(&Default::default(), usize::MAX).unwrap();
    c.import_changes(&pkg, T0 + 10 * MIN).unwrap();
    for s in [&a, &b, &c] {
        assert_eq!(s.calendar(&cal).unwrap().name, "Von B");
        assert_eq!(s.calendars().unwrap().len(), 1);
    }
    assert_in_sync(&a, &b);
    assert_in_sync(&a, &c);
}

#[test]
fn calendar_removal_travels_and_drops_cache() {
    let (_d, mut a, mut b) = pair();
    let cal = shared_calendar(&mut a, &mut b);
    let doc = note(&mut a, "Protokoll", T0 + 3 * MIN);
    a.link_event_note(&cal, "planung", 0, &doc, T0 + 3 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    assert_eq!(events(&b).len(), 2);

    a.remove_calendar(&cal, T0 + 4 * MIN).unwrap();
    assert!(a.calendars().unwrap().is_empty());
    sync(&a, &mut b).unwrap();
    for s in [&a, &b] {
        assert!(s.calendars().unwrap().is_empty());
        assert!(events(s).is_empty());
        assert!(matches!(s.calendar(&cal), Err(Error::NotFound(_))));
        // Die Notiz bleibt.
        assert!(s.get_document(&doc).is_ok());
    }
    // Ein Abruf, der während des Entfernens lief, speichert nichts.
    fetch(&mut b, &cal);
    assert!(events(&b).is_empty());
    assert_in_sync(&a, &b);

    // Dieselbe Adresse neu abonniert: neues Abo, die alte Notiz hängt wieder am Termin.
    let again = b
        .add_calendar("Arbeit", "https://example.org/a.ics", T0 + 5 * MIN)
        .unwrap();
    assert_ne!(again.id, cal);
    fetch(&mut b, &again.id);
    assert_eq!(planung(&b).note_id.as_deref(), Some(doc.as_str()));
}

#[test]
fn calendars_and_event_notes_from_schema_17_are_logged() {
    let d = tmp();
    let path = d.0.join("alt.db");
    {
        let mut c = rusqlite::Connection::open(&path).unwrap();
        db::migrate_to(&mut c, 17).unwrap();
        c.execute_batch(
            "INSERT INTO documents (id, anchor_at, anchor_tz, created_at, updated_at) \
               VALUES ('d1', 0, 'UTC', 1000, 1000);
             INSERT INTO calendars (id, name, url, created_at, fetched_at) \
               VALUES ('c1', 'Arbeit', 'https://example.org/a.ics', 2000, 3000);
             INSERT INTO calendar_events (calendar_id, uid, instance, start_at, end_at, all_day) \
               VALUES ('c1', 'planung', 0, 5000, 6000, 0);
             INSERT INTO event_notes (calendar_id, uid, instance, document_id) \
               VALUES ('c1', 'planung', 0, 'd1');",
        )
        .unwrap();
    }
    let s = Store::open(&path).unwrap().with_device("dev-a").unwrap();
    let cals = s.calendars().unwrap();
    assert_eq!(cals.len(), 1);
    assert_eq!((cals[0].fetched_at, cals[0].events), (Some(3000), 1));
    let e = &s.calendar_events(0, 10_000).unwrap()[0];
    assert_eq!(e.note_id.as_deref(), Some("d1"));
    let mut kinds: Vec<&str> = s
        .changes_since("dev-a", 0, usize::MAX)
        .unwrap()
        .into_iter()
        .map(|c| c.kind.as_str())
        .filter(|k| ["calendar", "event_note"].contains(k))
        .collect();
    kinds.sort();
    assert_eq!(kinds, ["calendar", "event_note"]);
    assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
}

#[test]
fn foreign_calendar_or_note_with_bad_fields_is_rejected() {
    let (_d, mut a, mut b) = pair();
    let cal = a
        .add_calendar("Arbeit", "https://example.org/a.ics", T0 + MIN)
        .unwrap()
        .id;
    let doc = note(&mut a, "Protokoll", T0 + 2 * MIN);
    a.link_event_note(&cal, "planung", 0, &doc, T0 + 2 * MIN)
        .unwrap();
    let pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let pos = |k: ChangeKind| pkg.entries.iter().position(|e| e.kind == k).unwrap();
    for (kind, field, value) in [
        (
            ChangeKind::Calendar,
            "url",
            json!("webcal://example.org/a.ics"),
        ),
        (ChangeKind::Calendar, "deleted_at", json!("gestern")),
        (ChangeKind::EventNote, "calendar_id", json!("a:b")),
        (ChangeKind::EventNote, "instance", json!(null)),
        (ChangeKind::EventNote, "uid", json!("")),
        (ChangeKind::EventNote, "document_id", json!("")),
    ] {
        let mut bad = pkg.clone();
        bad.entries[pos(kind)].record[field] = value;
        let err = b.import_changes(&bad, T0 + 10 * MIN).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{field}: {err:?}");
    }
    assert!(b.calendars().unwrap().is_empty());
    b.import_changes(&pkg, T0 + 10 * MIN).unwrap();
    assert_eq!(b.calendars().unwrap().len(), 1);

    // Eine neuere Fassung darf `created_at` nicht ändern (es legt die kanonische Kennung fest).
    a.rename_calendar(&cal, "Neu", T0 + 3 * MIN).unwrap();
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let i = pkg
        .entries
        .iter()
        .position(|e| e.kind == ChangeKind::Calendar)
        .unwrap();
    pkg.entries[i].record["created_at"] = json!(T0);
    let err = b.import_changes(&pkg, T0 + 10 * MIN).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err:?}");
    assert_eq!(b.calendar(&cal).unwrap().name, "Arbeit");
}

#[test]
fn rename_after_same_url_merge_keeps_id() {
    let (_d, mut a, mut b) = pair();
    let ca = a
        .add_calendar("Arbeit", "https://example.org/a.ics", T0 + MIN)
        .unwrap();
    b.add_calendar("Job", "webcal://example.org/a.ics", T0 + 2 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    fetch(&mut a, &ca.id);
    fetch(&mut b, &ca.id);

    // Umbenennen stempelt neu, die kanonische Kennung bleibt.
    a.rename_calendar(&ca.id, "Neu", T0 + 5 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    for s in [&a, &b] {
        let cals = s.calendars().unwrap();
        assert_eq!(cals.len(), 1, "{cals:?}");
        assert_eq!(
            (cals[0].id.as_str(), cals[0].name.as_str()),
            (ca.id.as_str(), "Neu")
        );
        assert_eq!(s.calendar(&ca.id).unwrap().name, "Neu");
        assert_eq!(events(s).len(), 2, "Termine bleiben sichtbar");
    }
    assert_in_sync(&a, &b);
}

/// Termin-Notizen, die ein Gerät im Protokoll hat (Ursprungsgeräte, sortiert).
fn note_origins(s: &Store) -> Vec<String> {
    let mut v: Vec<String> = s
        .export_changes(&Default::default(), usize::MAX)
        .unwrap()
        .entries
        .into_iter()
        .filter(|e| e.kind == ChangeKind::EventNote)
        .map(|e| e.origin_device)
        .collect();
    v.sort();
    v
}

#[test]
fn same_link_three_devices_keeps_vectors_equal() {
    let (d, mut a, mut b) = pair();
    let cal = shared_calendar(&mut a, &mut b);
    let doc = note(&mut a, "Protokoll", T0 + 3 * MIN);
    sync(&a, &mut b).unwrap();
    let mut c = twin(&b, &d.0, "dev-c");
    fetch(&mut c, &cal);
    // B verbindet früher, A später; die spätere Verbindung von A ist A's höchste `seq`.
    b.link_event_note(&cal, "planung", 0, &doc, T0 + 4 * MIN)
        .unwrap();
    a.link_event_note(&cal, "planung", 0, &doc, T0 + 5 * MIN)
        .unwrap();
    // C bekommt erst nur die von A.
    sync(&a, &mut c).unwrap();
    for _ in 0..2 {
        sync(&a, &mut b).unwrap();
        sync(&b, &mut a).unwrap();
        sync(&b, &mut c).unwrap();
        sync(&c, &mut b).unwrap();
        sync(&a, &mut c).unwrap();
        sync(&c, &mut a).unwrap();
    }
    let vv = a.version_vector().unwrap();
    for s in [&a, &b, &c] {
        assert_eq!(s.version_vector().unwrap(), vv);
        assert_eq!(planung(s).note_id.as_deref(), Some(doc.as_str()));
        assert!(s.event_note_siblings(&doc).unwrap().is_empty());
        assert_eq!(
            note_origins(s),
            ["dev-a", "dev-b"],
            "beide Verbindungen bleiben"
        );
    }
    assert_in_sync(&a, &b);
    assert_in_sync(&a, &c);
}
