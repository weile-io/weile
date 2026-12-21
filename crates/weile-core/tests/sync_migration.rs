//! Migration 0016: Versionen werden global eindeutig, bekommen HLC/Revision/Basis und landen
//! im Änderungsprotokoll.

use rusqlite::Connection;
use std::time::Instant;
use weile_core::db;

fn open(name: &str) -> Connection {
    let dir = std::env::temp_dir().join(format!(
        "weile-syncmig-{name}-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut c = Connection::open(dir.join("w.db")).unwrap();
    db::migrate_to(&mut c, 15).unwrap();
    c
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

const TABLES: [&str; 4] = [
    "block_versions",
    "structure_versions",
    "document_versions",
    "person_versions",
];

fn migrated(name: &str) -> Connection {
    let mut c = open(name);
    seed(&c);
    db::migrate(&mut c).unwrap();
    c
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn backfill_gives_every_version_a_unique_uid() {
    let c = migrated("uid");
    let mut total = 0;
    let mut all = std::collections::HashSet::new();
    for t in TABLES {
        assert_eq!(count(&c, &format!("SELECT COUNT(*) FROM {t} WHERE uid IS NULL")), 0);
        let mut st = c.prepare(&format!("SELECT uid FROM {t}")).unwrap();
        for u in st.query_map([], |r| r.get::<_, String>(0)).unwrap() {
            all.insert(u.unwrap());
            total += 1;
        }
    }
    assert_eq!(total, 10);
    assert_eq!(all.len(), total);
}

#[test]
fn backfill_hlc_from_last_edit() {
    let c = migrated("hlc");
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
    let c = migrated("bases");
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
    let c = migrated("log");
    assert_eq!(count(&c, "SELECT COUNT(*) FROM sync_changes"), 10);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM sync_changes WHERE origin_device != ''"), 0);
    assert_eq!(count(&c, "SELECT MIN(seq) FROM sync_changes"), 1);
    assert_eq!(count(&c, "SELECT MAX(seq) FROM sync_changes"), 10);
    // seq folgt der hlc-Reihenfolge
    assert_eq!(
        count(
            &c,
            "SELECT COUNT(*) FROM sync_changes a JOIN sync_changes b ON a.seq < b.seq AND a.hlc > b.hlc"
        ),
        0
    );
    for (kind, t, n) in [
        ("block", "block_versions", 4),
        ("structure", "structure_versions", 2),
        ("document", "document_versions", 2),
        ("person", "person_versions", 2),
    ] {
        assert_eq!(count(&c, &format!("SELECT COUNT(*) FROM sync_changes WHERE kind='{kind}'")), n);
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
    let mut c = open("fast");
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
                st.execute((format!("doc{d}"), 1_000_000 + d * 100 + v)).unwrap();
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
