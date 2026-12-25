//! Migration 0016: Versionen werden global eindeutig, bekommen HLC/Revision/Basis und landen
//! im Änderungsprotokoll. Migration 0019: geteilte Einstellungen.

use rusqlite::Connection;
use serde_json::json;
use std::time::Instant;
use weile_core::{db, library, Store};

/// Räumt das Temp-Verzeichnis der Testdatenbank am Testende weg.
struct TempDir(std::path::PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(name: &str) -> (Connection, TempDir) {
    let dir = std::env::temp_dir().join(format!(
        "weile-syncmig-{name}-{}-{}",
        std::process::id(),
        uuid::Uuid::now_v7()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut c = Connection::open(dir.join("w.db")).unwrap();
    db::migrate_to(&mut c, 15).unwrap();
    (c, TempDir(dir))
}

fn seed(c: &Connection) {
    for (i, t) in [1000i64, 2000, 3000].iter().enumerate() {
        c.execute(
            "INSERT INTO block_versions(document_id, block_id, op, type, props, content, valid_from, last_edit)
             VALUES ('d1','b1','update','paragraph','{}','[]',?1,?2)",
            (t - 500, t + i as i64),
        )
        .unwrap();
    }
    c.execute(
        "INSERT INTO block_versions(document_id, block_id, op, valid_from, last_edit)
         VALUES ('d1','b2','create',1500,1600)",
        [],
    )
    .unwrap();
    for t in [1100i64, 2100] {
        c.execute(
            "INSERT INTO structure_versions(document_id, structure, valid_from, last_edit)
             VALUES ('d1','[]',?1,?1)",
            [t],
        )
        .unwrap();
    }
    for t in [1200i64, 2200] {
        c.execute(
            "INSERT INTO document_versions(document_id, title, anchor_at, anchor_tz, valid_from, last_edit)
             VALUES ('d1','T',0,'UTC',?1,?1)",
            [t],
        )
        .unwrap();
    }
    for t in [1300i64, 2300] {
        c.execute(
            "INSERT INTO person_versions(person_id, data, valid_from, last_edit)
             VALUES ('p1','{}',?1,?1)",
            [t],
        )
        .unwrap();
    }
}

/// Zweites Objekt je Tabelle, damit ein falscher PARTITION-BY-Schlüssel auffällt.
fn seed_second(c: &Connection) {
    for t in [1050i64, 2050] {
        c.execute(
            "INSERT INTO block_versions(document_id, block_id, op, valid_from, last_edit)
             VALUES ('d2','b1','update',?1,?1)",
            [t],
        )
        .unwrap();
        c.execute(
            "INSERT INTO structure_versions(document_id, structure, valid_from, last_edit)
             VALUES ('d2','[]',?1,?1)",
            [t],
        )
        .unwrap();
        c.execute(
            "INSERT INTO document_versions(document_id, title, anchor_at, anchor_tz, valid_from, last_edit)
             VALUES ('d2','T2',0,'UTC',?1,?1)",
            [t],
        )
        .unwrap();
        c.execute(
            "INSERT INTO person_versions(person_id, data, valid_from, last_edit)
             VALUES ('p2','{}',?1,?1)",
            [t],
        )
        .unwrap();
    }
}

const TABLES: [&str; 4] = [
    "block_versions",
    "structure_versions",
    "document_versions",
    "person_versions",
];

fn migrated(name: &str) -> (Connection, TempDir) {
    let (mut c, d) = open(name);
    seed(&c);
    seed_second(&c);
    db::migrate(&mut c).unwrap();
    (c, d)
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn backfill_gives_every_version_a_unique_uid() {
    let (c, _dir) = migrated("uid");
    let mut total = 0;
    let mut all = std::collections::HashSet::new();
    for t in TABLES {
        assert_eq!(
            count(&c, &format!("SELECT COUNT(*) FROM {t} WHERE uid IS NULL")),
            0
        );
        let mut st = c.prepare(&format!("SELECT uid FROM {t}")).unwrap();
        for u in st.query_map([], |r| r.get::<_, String>(0)).unwrap() {
            all.insert(u.unwrap());
            total += 1;
        }
    }
    assert_eq!(total, 18);
    assert_eq!(all.len(), total);
}

#[test]
fn backfill_hlc_from_last_edit() {
    let (c, _dir) = migrated("hlc");
    for t in TABLES {
        assert_eq!(
            count(
                &c,
                &format!(
                    "SELECT COUNT(*) FROM {t} WHERE hlc != last_edit << 16 OR origin_device != '' OR rev != 1"
                )
            ),
            0,
            "{t}"
        );
    }
}

#[test]
fn backfill_bases_chain_per_object() {
    let (c, _dir) = migrated("bases");
    let chk = |table: &str, key: &str| {
        let mut st = c
            .prepare(&format!(
                "SELECT {key}, uid, bases FROM {table} ORDER BY version_id"
            ))
            .unwrap();
        let rows: Vec<(String, String, String)> = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        let mut prev: std::collections::HashMap<String, String> = Default::default();
        for (k, uid, bases) in rows {
            let want = match prev.get(&k) {
                None => "[]".to_string(),
                Some(p) => format!("[[\"{p}\",1]]"),
            };
            assert_eq!(bases, want, "{table} {k}");
            prev.insert(k, uid);
        }
    };
    chk("block_versions", "document_id || '/' || block_id");
    chk("structure_versions", "document_id");
    chk("document_versions", "document_id");
    chk("person_versions", "person_id");
}

#[test]
fn backfill_logs_every_version() {
    let (c, _dir) = migrated("log");
    assert_eq!(count(&c, "SELECT COUNT(*) FROM sync_changes"), 18);
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM sync_changes WHERE origin_device != ''"
        ),
        0
    );
    assert_eq!(count(&c, "SELECT MIN(seq) FROM sync_changes"), 1);
    assert_eq!(count(&c, "SELECT MAX(seq) FROM sync_changes"), 18);
    assert_eq!(
        count(&c, "SELECT last_seq FROM sync_seq WHERE origin_device = ''"),
        18
    );
    assert_eq!(count(&c, "SELECT COUNT(*) FROM sync_seq"), 1);
    // seq folgt der hlc-Reihenfolge
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM sync_changes a JOIN sync_changes b ON a.seq < b.seq AND a.hlc > b.hlc"
        ),
        0
    );
    for (kind, t, n) in [
        ("block", "block_versions", 6),
        ("structure", "structure_versions", 4),
        ("document", "document_versions", 4),
        ("person", "person_versions", 4),
    ] {
        assert_eq!(
            count(
                &c,
                &format!("SELECT COUNT(*) FROM sync_changes WHERE kind='{kind}'")
            ),
            n
        );
        assert_eq!(
            count(
                &c,
                &format!(
                    "SELECT COUNT(*) FROM sync_changes s JOIN {t} v ON v.uid = s.uid
                     WHERE s.kind='{kind}' AND s.hlc = v.hlc AND s.rev = v.rev"
                )
            ),
            n
        );
    }
}

#[test]
fn migration_is_fast_on_large_library() {
    let (mut c, _dir) = open("fast");
    c.execute_batch("BEGIN").unwrap();
    {
        let mut st = c
            .prepare(
                "INSERT INTO block_versions(document_id, block_id, op, valid_from, last_edit)
                 VALUES (?1, 'b', 'update', ?2, ?2)",
            )
            .unwrap();
        for d in 0..500 {
            for v in 0..40 {
                st.execute((format!("doc{d}"), 1_000_000 + d * 100 + v))
                    .unwrap();
            }
        }
    }
    c.execute_batch("COMMIT").unwrap();
    let t = Instant::now();
    db::migrate(&mut c).unwrap();
    let el = t.elapsed();
    eprintln!("Migration 0016 über 20 000 Versionen: {el:?}");
    assert!(el.as_secs() < 10, "{el:?}");
    assert_eq!(count(&c, "SELECT COUNT(*) FROM sync_changes"), 20_000);
}

#[test]
fn equal_hlc_orders_seq_by_version_id() {
    let (mut c, _dir) = open("tie");
    // Zwei Versionen desselben Blocks mit gleichem last_edit; die uid ist zufällig.
    for _ in 0..2 {
        c.execute(
            "INSERT INTO block_versions(document_id, block_id, op, valid_from, last_edit)
             VALUES ('d1','b1','update',1000,2000)",
            [],
        )
        .unwrap();
    }
    db::migrate(&mut c).unwrap();
    let seqs: Vec<i64> = c
        .prepare(
            "SELECT s.seq FROM block_versions v JOIN sync_changes s ON s.uid = v.uid
             ORDER BY v.version_id",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(seqs.len(), 2);
    assert!(seqs[0] < seqs[1], "{seqs:?}");
}

#[test]
fn migration_17_keeps_log_and_accepts_deletion_kind() {
    let (mut c, _dir) = open("m17");
    seed(&c);
    seed_second(&c);
    db::migrate_to(&mut c, 16).unwrap();
    let dump = |c: &Connection| -> Vec<(String, i64, String, String, i64, i64)> {
        c.prepare("SELECT origin_device, seq, kind, uid, rev, hlc FROM sync_changes ORDER BY seq")
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let before = dump(&c);
    assert_eq!(before.len(), 18);
    db::migrate_to(&mut c, 17).unwrap();
    assert_eq!(db::schema_version(&c).unwrap(), 17);
    assert_eq!(dump(&c), before);
    c.execute(
        "INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) VALUES ('d', 1, 'deletion', 'x', 1, 1)",
        [],
    )
    .unwrap();
    assert!(c
        .execute(
            "INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) VALUES ('d', 2, 'x', 'y', 1, 1)",
            [],
        )
        .is_err());
    // Die Spalte `known` ist da, die Indexe sind neu aufgebaut.
    c.execute("UPDATE document_versions SET known = '{}'", [])
        .unwrap();
    c.execute("UPDATE person_versions SET known = '{}'", [])
        .unwrap();
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM sqlite_master WHERE name = 'idx_sync_changes_hlc'"
        ),
        1
    );
}

#[test]
fn migration_18_event_note_row_uid_is_required() {
    let (mut c, _dir) = open("m18-rowuid");
    db::migrate_to(&mut c, 18).unwrap();
    assert_eq!(db::schema_version(&c).unwrap(), 18);
    // Ein Primärschlüssel aus TEXT erlaubt in SQLite sonst NULL (mehrfach).
    assert!(c
        .execute(
            "INSERT INTO event_notes (calendar_id, uid, instance, document_id, row_uid) \
             VALUES ('c', 'u', 0, 'd', NULL)",
            [],
        )
        .is_err());
    c.execute(
        "INSERT INTO event_notes (calendar_id, uid, instance, document_id, row_uid) \
         VALUES ('c', 'u', 0, 'd', 'r1')",
        [],
    )
    .unwrap();
}

#[test]
fn migration_18_removals_are_final() {
    let (c, _dir) = migrated("m18-removals");
    let fp = "a".repeat(64);
    assert!(c
        .execute(
            "INSERT INTO sync_removals (fingerprint, device_id, removed, hlc) VALUES (?1, 'd', 0, 1)",
            [&fp],
        )
        .is_err());
    c.execute(
        "INSERT INTO sync_removals (fingerprint, device_id, removed, hlc) VALUES (?1, 'd', 1, 1)",
        [&fp],
    )
    .unwrap();
}

// ------------------------------------------------------------------ 0019: geteilte Einstellungen

const T0: i64 = 1_796_000_000_000;

/// Bibliothek mit Schema 18 und diesen Einstellungen (Wert als Text, wie er in der Tabelle steht).
fn library_18(path: &std::path::Path, settings: &[(&str, &str)]) {
    let mut c = Connection::open(path).unwrap();
    db::migrate_to(&mut c, 18).unwrap();
    for (key, value) in settings.iter().chain(&[("libraryId", "\"lib-1\"")]) {
        c.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)",
            [key, value],
        )
        .unwrap();
    }
}

fn dir(name: &str) -> TempDir {
    let d = std::env::temp_dir().join(format!("weile-syncmig-{name}-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&d).unwrap();
    TempDir(d)
}

fn opened(path: &std::path::Path, device: &str) -> Store {
    let s = Store::open(path).unwrap().with_device(device).unwrap();
    assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
    s
}

/// Rohe Zeilen `(key, value)` aus `settings` ohne die, die beim Öffnen entstehen.
fn left_settings(path: &std::path::Path) -> Vec<(String, String)> {
    let c = Connection::open(path).unwrap();
    let rows = c
        .prepare(
            "SELECT key, value FROM settings WHERE key IN \
             ('contextWindowHours','reminders','calendar.myEmails','unlinkedHidden') ORDER BY key",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    rows
}

const FULL_18: &[(&str, &str)] = &[
    ("contextWindowHours", "36"),
    ("reminders", r#"{"allDayTime":"07:30","enabled":false}"#),
    (
        "calendar.myEmails",
        r#"[" Ich@Example.org","arbeit@example.org","ich@example.org",7,null,"  "]"#,
    ),
    (
        "unlinkedHidden",
        r#"{"d1":["p2","p1",3],"d2":["p1"],"d3":"p1","":["p1"]}"#,
    ),
];

fn assert_full(s: &Store) {
    let shared = |k: &str| s.shared_setting(k).unwrap();
    assert_eq!(shared("contextWindowHours"), Some(json!(36)));
    assert_eq!(shared("reminderTime"), Some(json!("07:30")));
    assert_eq!(
        s.my_emails().unwrap(),
        ["arbeit@example.org", "ich@example.org"]
    );
    let hidden = json!({"d1": ["p1", "p2"], "d2": ["p1"]});
    assert_eq!(json!(s.unlinked_hidden().unwrap()), hidden);
}

#[test]
fn settings_move_to_schema_19() {
    let d = dir("m19");
    let path = d.0.join("voll.db");
    library_18(&path, FULL_18);
    {
        // Vor der Zuordnung: ohne Gerät, `hlc` 0, je Zeile ein Eintrag.
        let mut c = Connection::open(&path).unwrap();
        db::migrate(&mut c).unwrap();
        assert_eq!(db::schema_version(&c).unwrap(), 19);
        assert_eq!(count(&c, "SELECT COUNT(*) FROM sync_settings"), 7);
        assert_eq!(
            count(
                &c,
                "SELECT COUNT(*) FROM sync_settings s JOIN sync_changes l ON l.uid = s.key
                 WHERE l.kind = 'setting' AND s.origin_device = '' AND l.origin_device = ''
                   AND s.hlc = 0 AND l.hlc = 0 AND s.rev = 1 AND l.rev = 1"
            ),
            7
        );
    }
    let mut s = opened(&path, "dev-a");
    assert_full(&s);
    assert_eq!(s.version_vector().unwrap()["dev-a"], 7);
    assert_eq!(
        left_settings(&path),
        [("reminders".to_string(), r#"{"enabled":false}"#.to_string())]
    );
    // Eine spätere Änderung gewinnt, auch wenn die Uhr auf 1970 steht.
    s.set_shared_setting("contextWindowHours", &json!(12), 0)
        .unwrap();
    assert_eq!(
        s.shared_setting("contextWindowHours").unwrap(),
        Some(json!(12))
    );
    assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());

    // Kaputte Werte werden übersprungen, die übrigen kommen trotzdem mit.
    let long = format!("[\"{}\",\"ich@example.org\"]", "x".repeat(600));
    let broken: &[&[(&str, &str)]] = &[
        &[
            ("contextWindowHours", "\"viel\""),
            ("reminders", r#"{"allDayTime":"25:00","enabled":"ja"}"#),
            ("calendar.myEmails", &long),
            ("unlinkedHidden", r#"["d1"]"#),
        ],
        &[
            ("contextWindowHours", "{kaputt"),
            ("reminders", "{kaputt"),
            ("calendar.myEmails", r#"["ich@example.org"]"#),
            ("unlinkedHidden", "{kaputt"),
        ],
        &[
            ("contextWindowHours", "1e999"),
            ("reminders", r#"{"allDayTime":930}"#),
            ("calendar.myEmails", r#"["ich@example.org"]"#),
            ("unlinkedHidden", "null"),
        ],
    ];
    for (i, settings) in broken.iter().enumerate() {
        let path = d.0.join(format!("kaputt-{i}.db"));
        library_18(&path, settings);
        let s = opened(&path, "dev-a");
        assert_eq!(s.my_emails().unwrap(), ["ich@example.org"], "{i}");
        assert_eq!(s.version_vector().unwrap()["dev-a"], 1, "{i}");
        assert_eq!(left_settings(&path), [], "{i}");
    }

    // Der andere Teil kaputt: An/aus bleibt trotzdem bzw. die Uhrzeit.
    let path = d.0.join("halb-1.db");
    library_18(
        &path,
        &[("reminders", r#"{"allDayTime":"x","enabled":false}"#)],
    );
    let s = opened(&path, "dev-a");
    assert_eq!(s.shared_setting("reminderTime").unwrap(), None);
    assert_eq!(
        s.get_setting("reminders").unwrap(),
        Some(json!({"enabled": false}))
    );
    let path = d.0.join("halb-2.db");
    library_18(&path, &[("reminders", r#"{"allDayTime":"23:59"}"#)]);
    let s = opened(&path, "dev-a");
    let time = s.shared_setting("reminderTime").unwrap();
    assert_eq!(time, Some(json!("23:59")));

    // Ohne Einstellungen entsteht nichts.
    let path = d.0.join("leer.db");
    library_18(&path, &[]);
    assert!(opened(&path, "dev-a").version_vector().unwrap().is_empty());
}

/// Zahlen am Rand des Darstellbaren brechen das Umstellen nicht ab: Sonst ließe sich die Bibliothek
/// nicht mehr öffnen.
#[test]
fn migration_skips_extreme_numbers() {
    let d = dir("m19-zahl");
    let cases = [
        ("-9223372036854775808", false),
        ("9223372036854775807", false),
        ("-9223372036854775809", false),
        ("1e300", false),
        ("-1e300", false),
        ("-1e999", false),
        ("-5", true),
        ("36.5", true),
    ];
    for (i, (value, kept)) in cases.into_iter().enumerate() {
        let path = d.0.join(format!("{i}.db"));
        library_18(&path, &[("contextWindowHours", value)]);
        let s = opened(&path, "dev-a");
        let got = s.shared_setting("contextWindowHours").unwrap();
        assert_eq!(got.is_some(), kept, "{value}: {got:?}");
    }
}

/// Jede übernommene Adresse ist genau die, die `set_my_email` anspricht: Sie lässt sich entfernen.
/// Was entsteht, nimmt auch jede Gegenstelle an.
#[test]
fn migrated_lists_can_be_changed_and_sent() {
    let d = dir("m19-adressen");
    let (pa, pb) = (d.0.join("a.db"), d.0.join("b.db"));
    let long = "x".repeat(600);
    let emails = json!([
        "Ärger@Example.org",
        "\tTab@example.org\n",
        "\u{a0}breit@example.org",
        "ärger@example.org",
        "ΟΔΟΣ@example.org",
        "ich@example.org",
        format!("a\0{long}"),
    ]);
    let hidden = json!({"d1": ["p1", format!("p\0{long}")], format!("d\0{long}"): ["p1"]});
    library_18(
        &pa,
        &[
            ("calendar.myEmails", &emails.to_string()),
            ("unlinkedHidden", &hidden.to_string()),
        ],
    );
    library_18(&pb, &[]);
    let (mut a, mut b) = (opened(&pa, "dev-a"), opened(&pb, "dev-b"));
    let mine = a.my_emails().unwrap();
    assert_eq!(
        mine,
        [
            "breit@example.org",
            "ich@example.org",
            "tab@example.org",
            "ärger@example.org",
            "οδος@example.org",
        ]
    );
    assert_eq!(json!(a.unlinked_hidden().unwrap()), json!({"d1": ["p1"]}));
    let sync = |from: &Store, to: &mut Store| {
        let known = to.version_vector().unwrap();
        let pkg = from.export_changes(&known, usize::MAX).unwrap();
        to.import_changes(&pkg, T0).unwrap();
    };
    sync(&a, &mut b);
    assert_eq!(b.my_emails().unwrap(), mine);
    for address in &mine {
        b.set_my_email(address, false, T0).unwrap();
    }
    sync(&b, &mut a);
    for s in [&a, &b] {
        assert_eq!(s.my_emails().unwrap(), Vec::<String>::new());
    }

    // Eine halbe Ersatzdarstellung ist kein Text: SQLite nähme sie an, beim Lesen scheiterte der Abgleich.
    let path = d.0.join("halb.db");
    library_18(
        &path,
        &[
            ("calendar.myEmails", r#"["\ud800@example.org"]"#),
            ("unlinkedHidden", r#"{"d1":["\ud800"]}"#),
        ],
    );
    let s = opened(&path, "dev-c");
    assert_eq!(s.my_emails().unwrap(), Vec::<String>::new());
    s.export_changes(&Default::default(), usize::MAX).unwrap();
}

/// 09:00 stand auch in `reminders`, wenn nie jemand eine Uhrzeit gewählt hat: Die gewählte des anderen
/// Geräts gilt, egal welche Kennung größer ist.
#[test]
fn chosen_reminder_time_beats_the_default_after_migration() {
    for (default, chosen) in [("dev-a", "dev-b"), ("dev-b", "dev-a")] {
        let d = dir("m19-zeit");
        let (pd, pc) = (d.0.join("d.db"), d.0.join("c.db"));
        let time = |t: &str| json!({"allDayTime": t, "enabled": true}).to_string();
        library_18(&pd, &[("reminders", &time("09:00"))]);
        library_18(&pc, &[("reminders", &time("07:30"))]);
        let (mut std, mut own) = (opened(&pd, default), opened(&pc, chosen));
        assert_eq!(std.shared_setting("reminderTime").unwrap(), None);
        let sync = |from: &Store, to: &mut Store| {
            let known = to.version_vector().unwrap();
            let pkg = from.export_changes(&known, usize::MAX).unwrap();
            to.import_changes(&pkg, T0).unwrap();
        };
        sync(&std, &mut own);
        sync(&own, &mut std);
        for s in [&std, &own] {
            let time = s.shared_setting("reminderTime").unwrap();
            assert_eq!(time, Some(json!("07:30")), "{default} {}", s.device_id());
        }
        assert_eq!(std.sync_digest().unwrap(), own.sync_digest().unwrap());
    }
}

#[test]
fn paired_devices_agree_after_migration() {
    for a_first in [true, false] {
        let d = dir("m19-paar");
        let (pa, pb) = (d.0.join("a.db"), d.0.join("b.db"));
        library_18(
            &pa,
            &[
                ("contextWindowHours", "48"),
                ("reminders", r#"{"allDayTime":"10:00","enabled":true}"#),
                (
                    "calendar.myEmails",
                    r#"["a@example.org","beide@example.org"]"#,
                ),
                ("unlinkedHidden", r#"{"d1":["p1"]}"#),
            ],
        );
        library_18(
            &pb,
            &[
                ("reminders", r#"{"allDayTime":"07:30","enabled":false}"#),
                (
                    "calendar.myEmails",
                    r#"["beide@example.org","b@example.org"]"#,
                ),
                ("unlinkedHidden", r#"{"d1":["p2"]}"#),
            ],
        );
        let (mut a, mut b) = (opened(&pa, "dev-a"), opened(&pb, "dev-b"));
        let sync = |from: &Store, to: &mut Store| {
            let known = to.version_vector().unwrap();
            let pkg = from.export_changes(&known, usize::MAX).unwrap();
            to.import_changes(&pkg, T0).unwrap()
        };
        if a_first {
            sync(&a, &mut b);
            sync(&b, &mut a);
        } else {
            sync(&b, &mut a);
            sync(&a, &mut b);
        }
        for s in [&a, &b] {
            let shared = |k: &str| s.shared_setting(k).unwrap();
            // Bei Gleichstand gilt die größere Gerätekennung.
            assert_eq!(shared("reminderTime"), Some(json!("07:30")));
            assert_eq!(shared("contextWindowHours"), Some(json!(48)));
            assert_eq!(
                s.my_emails().unwrap(),
                ["a@example.org", "b@example.org", "beide@example.org"]
            );
            assert_eq!(
                json!(s.unlinked_hidden().unwrap()),
                json!({"d1": ["p1", "p2"]})
            );
            assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
        }
        assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
        // An/aus bleibt je Gerät.
        let enabled = |s: &Store| s.get_setting("reminders").unwrap().unwrap()["enabled"].clone();
        assert_eq!((enabled(&a), enabled(&b)), (json!(true), json!(false)));
        // Danach gewinnt, wer zuletzt ändert, auch das Gerät mit der kleineren Kennung.
        a.set_shared_setting("reminderTime", &json!("06:00"), T0)
            .unwrap();
        sync(&a, &mut b);
        assert_eq!(
            b.shared_setting("reminderTime").unwrap(),
            Some(json!("06:00"))
        );
        assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
    }
}

/// Sicherung mit Schema 18: Zurückspielen, neue Bibliothek daraus und Beitritt behalten, was jetzt
/// geteilt ist, obwohl `reminders` als Geräteeinstellung aus der Kopie verschwindet.
#[test]
fn backup_of_schema_18_keeps_shared_settings() {
    let d = dir("m19-sicherung");
    let mut settings = FULL_18.to_vec();
    settings.push(("agentToken", "\"geheim-vom-alten\""));
    let backups = d.0.join("backups");
    std::fs::create_dir_all(&backups).unwrap();
    let name = "weile-2026-11-24_120000Z-manuell.db";
    let file = backups.join(name);
    library_18(&file, &settings);
    {
        // Eine ganztägige Aufgabe: heute um 07:30 fällig, um 09:00 wäre sie noch offen.
        let c = Connection::open(&file).unwrap();
        c.execute_batch(&format!(
            "INSERT INTO documents (id, anchor_at, anchor_tz, created_at, updated_at) VALUES ('d', 1, 'UTC', 1, 1);
             INSERT INTO tasks (document_id, block_id, checked, text, status, due_at, due_all_day)
               VALUES ('d', 't', 0, 'Anrufen', 'open', {T0}, 1);"
        ))
        .unwrap();
    }

    // Neue Bibliothek daraus.
    let created = d.0.join("neu");
    library::create_from_backup(&file, &created, library::DEVICE_SETTINGS).unwrap();
    let s = opened(&created.join(library::DB_FILE), "dev-neu");
    assert_full(&s);
    assert_eq!(s.get_setting("reminders").unwrap(), None);
    assert_eq!(s.get_setting("agentToken").unwrap(), None);
    drop(s);
    let bytes = std::fs::read(created.join(library::DB_FILE)).unwrap();
    let secret = b"geheim-vom-alten";
    assert!(!bytes.windows(secret.len()).any(|w| w == secret));

    // In eine laufende Bibliothek zurückgespielt.
    let mut s = opened(&d.0.join("laufend.db"), "dev-a");
    s.set_shared_setting("reminderTime", &json!("11:00"), T0)
        .unwrap();
    s.set_my_email("spaeter@example.org", true, T0).unwrap();
    s.restore_backup(&backups, &d.0.join("cfg"), name, T0 + 1)
        .unwrap();
    assert_full(&s);
    assert_eq!(
        s.get_setting("reminders").unwrap(),
        Some(json!({"enabled": false}))
    );
    assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
    drop(s);

    // Als Schnappschuss: Geräteeinstellungen des Beitretenden bleiben, die des anderen nicht.
    let joined = d.0.join("beitritt");
    std::fs::create_dir_all(&joined).unwrap();
    let db_file = joined.join(library::DB_FILE);
    {
        let mut own = opened(&db_file, "dev-b");
        own.set_setting("reminders", &json!({"enabled": true}))
            .unwrap();
        own.set_shared_setting("reminderTime", &json!("11:00"), T0)
            .unwrap();
    }
    let eight = T0 + 8 * 3_600_000;
    library::join_from_snapshot(&file, None, &joined, &d.0.join("bk"), "dev-b", eight).unwrap();
    let s = opened(&db_file, "dev-b");
    assert_full(&s);
    assert_eq!(
        s.get_setting("reminders").unwrap(),
        Some(json!({"enabled": true}))
    );
    assert_eq!(s.get_setting("agentToken").unwrap(), None);
    // Um 07:30 hat schon das andere Gerät erinnert.
    let nine = 9 * 3_600_000;
    assert!(s.pending_reminders(T0 + nine, nine).unwrap().is_empty());
}
