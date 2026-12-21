//! Lese-Schnittstelle des Änderungsprotokolls (Sync-Etappe 1): `changes_since` und
//! `version_vector` über die öffentliche API.

use serde_json::json;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
const T0: i64 = 1_796_000_000_000; // fester Startzeitpunkt

fn para(id: &str, s: &str) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(json!([{"type": "text", "text": s, "styles": {}}])),
        children: vec![],
    }
}

/// Räumt das Temp-Verzeichnis der Dateidatenbank am Testende weg.
struct TempDir(std::path::PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn changes_since_pages_in_order() {
    let mut s = Store::open_in_memory()
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    for i in 0..5 {
        let id = s.create_document(T0 + i * MIN, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0 + i * MIN)
            .unwrap();
    }

    let all = s.changes_since("dev-a", 0, 1000).unwrap();
    assert!(
        all.len() >= 5,
        "mindestens fünf Einträge, war {}",
        all.len()
    );
    assert!(all.iter().all(|e| e.origin_device == "dev-a"));
    assert!(
        all.windows(2).all(|w| w[0].seq < w[1].seq),
        "aufsteigend nach seq"
    );

    // Seitenweise mit Limit 2 gelesen ergibt dieselbe Folge, ohne Dubletten.
    let mut paged = Vec::new();
    let mut cursor = 0;
    loop {
        let page = s.changes_since("dev-a", cursor, 2).unwrap();
        assert!(page.len() <= 2);
        match page.last() {
            Some(last) => {
                cursor = last.seq;
                paged.extend(page);
            }
            None => break,
        }
    }
    assert_eq!(paged, all);

    // Erste Seite: genau zwei Einträge mit steigender seq, der Rest folgt ab dem letzten seq.
    let first = s.changes_since("dev-a", 0, 2).unwrap();
    assert_eq!(first.len(), 2);
    assert!(first[0].seq < first[1].seq);
    let next = s.changes_since("dev-a", first[1].seq, 2).unwrap();
    assert_eq!(next.first().map(|e| e.seq), all.get(2).map(|e| e.seq));
    assert!(next.iter().all(|e| e.seq > first[1].seq));

    // Unbekanntes Gerät liefert nichts.
    assert!(s.changes_since("dev-x", 0, 10).unwrap().is_empty());
}

#[test]
fn version_vector_reports_highest_seq_per_device() {
    let dir = std::env::temp_dir().join(format!("weile-sync-store-vv-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _guard = TempDir(dir.clone());
    let path = dir.join("lib.db");

    let id = {
        let mut s = Store::open(&path).unwrap().with_device("dev-a").unwrap();
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        id
    };
    {
        // Kopie auf anderem Gerät, dort weiterbearbeitet.
        let mut s = Store::open(&path).unwrap().with_device("dev-b").unwrap();
        s.save_document(&id, &[para("a", "y")], T0 + 60 * MIN)
            .unwrap();
    }

    let s = Store::open(&path).unwrap().with_device("dev-b").unwrap();
    let vv = s.version_vector().unwrap();
    assert_eq!(vv.len(), 2, "beide Geräte im Vektor: {vv:?}");
    for dev in ["dev-a", "dev-b"] {
        let entries = s.changes_since(dev, 0, 10_000).unwrap();
        let max = entries.iter().map(|e| e.seq).max().unwrap();
        assert_eq!(vv.get(dev), Some(&max), "höchstes seq von {dev}");
    }
}

#[test]
fn coalesced_change_reappears_after_cursor() {
    let mut s = Store::open_in_memory()
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[para("a", "x")], T0).unwrap();

    let before = s.changes_since("dev-a", 0, 10_000).unwrap();
    let block_uid = before
        .iter()
        .find(|e| e.kind == ChangeKind::Block)
        .expect("Blockeintrag vorhanden")
        .uid
        .clone();
    let cursor = before.last().unwrap().seq;

    // Innerhalb des Zusammenfassungsfensters: gleiche uid, neue Revision.
    s.save_document(&id, &[para("a", "xy")], T0 + 5_000)
        .unwrap();

    let after = s.changes_since("dev-a", cursor, 10_000).unwrap();
    let again = after
        .iter()
        .find(|e| e.uid == block_uid)
        .expect("zusammengefasster Eintrag erscheint nach dem Merkwert");
    assert_eq!(again.rev, 2);
    assert_eq!(again.kind, ChangeKind::Block);
    assert!(again.seq > cursor);
    assert_eq!(
        s.changes_since("dev-a", 0, 10_000)
            .unwrap()
            .iter()
            .filter(|e| e.uid == block_uid)
            .count(),
        1,
        "je uid genau ein Eintrag"
    );
}

#[test]
fn purge_keeps_high_water_mark() {
    let mut s = Store::open_in_memory()
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    let a = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&a, &[para("a", "x")], T0).unwrap();
    // Dokument b besitzt den höchsten Eintrag.
    let b = s.create_document(T0 + MIN, TZ, None).unwrap().id;
    s.save_document(&b, &[para("b", "y")], T0 + MIN).unwrap();

    let before = s.version_vector().unwrap()["dev-a"];

    s.trash(&b, T0 + 2 * MIN).unwrap();
    s.purge(&b, T0).unwrap();

    let after = s.version_vector().unwrap()["dev-a"];
    assert!(
        after >= before,
        "Vektor schrumpft nicht: {after} < {before}"
    );
    // Der Grabstein (Task 9 der Etappe 2) ist ein neuer Eintrag; gemeint sind die Versionen.
    let surviving_max = s
        .changes_since("dev-a", 0, 10_000)
        .unwrap()
        .iter()
        .filter(|e| e.kind != ChangeKind::Deletion)
        .map(|e| e.seq)
        .max()
        .unwrap();
    assert!(
        after > surviving_max,
        "Merkwert bleibt über dem verbleibenden Maximum ({after} > {surviving_max})"
    );
}

#[test]
fn device_with_all_entries_purged_stays_in_vector() {
    let mut s = Store::open_in_memory()
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    let c = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&c, &[para("c", "x")], T0).unwrap();
    s.trash(&c, T0 + MIN).unwrap();
    s.purge(&c, T0).unwrap();

    // Nur der Grabstein bleibt im Protokoll.
    let left = s.changes_since("dev-a", 0, 10_000).unwrap();
    assert!(
        left.iter().all(|e| e.kind == ChangeKind::Deletion),
        "{left:?}"
    );
    let vv = s.version_vector().unwrap();
    assert!(
        vv.get("dev-a").is_some_and(|&seq| seq > 0),
        "dev-a bleibt im Vektor: {vv:?}"
    );
}
