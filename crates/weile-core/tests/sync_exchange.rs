//! Änderungspakete zwischen Stores derselben Bibliothek (Sync-Etappe 2, Task 6).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::json;
use weile_core::backup::Reason;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;
const DAY: i64 = 24 * HOUR;
const T0: i64 = 1_796_000_000_000;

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
    let d = std::env::temp_dir().join(format!("weile-exchange-{}", uuid::Uuid::now_v7()));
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

/// Zweites Gerät derselben Bibliothek: Sicherung von `a` als eigene Datei.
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

fn filled(a: &mut Store, texts: &[&str]) -> String {
    let id = a.create_document(T0, TZ, None).unwrap().id;
    let blocks: Vec<Block> = texts
        .iter()
        .enumerate()
        .map(|(i, t)| para(&format!("b{i}"), t))
        .collect();
    a.save_document(&id, &blocks, T0 + MIN).unwrap();
    id
}

#[test]
fn roundtrip_via_folder() {
    let (d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    let pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let path = pkg.write_to(&d.0.join("out")).unwrap();
    assert!(path.extension().unwrap() == "json");
    let back = ChangePackage::read_from(&path).unwrap();
    assert_eq!(back, pkg);
    let report = b.import_changes(&back, T0 + 10 * MIN).unwrap();
    assert!(report.applied > 0);
    assert_eq!(report.documents, vec![id.clone()]);
    assert_eq!(b.get_document(&id).unwrap(), a.get_document(&id).unwrap());
}

#[test]
fn import_is_idempotent() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    let old = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    b.import_changes(&old, T0 + 10 * MIN).unwrap();
    let again = b.import_changes(&old, T0 + 10 * MIN).unwrap();
    assert_eq!(again.applied, 0);
    assert_eq!(b.get_document(&id).unwrap(), a.get_document(&id).unwrap());
    // Älteres Paket nach neuerem.
    a.save_document(&id, &[para("b0", "zwei")], T0 + 2 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    let doc = b.get_document(&id).unwrap();
    b.import_changes(&old, T0 + 10 * MIN).unwrap();
    assert_eq!(b.get_document(&id).unwrap(), doc);
    assert_eq!(doc, a.get_document(&id).unwrap());
    assert!(b.sync_invariant_violations().unwrap().is_empty());
}

#[test]
fn limit_cut_converges() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins", "zwei", "drei"]);
    let mut rounds = 0;
    loop {
        let pkg = a.export_changes(&b.version_vector().unwrap(), 1).unwrap();
        if pkg.covers.is_empty() {
            break;
        }
        b.import_changes(&pkg, T0 + 10 * MIN).unwrap();
        assert!(b.sync_invariant_violations().unwrap().is_empty());
        rounds += 1;
        assert!(rounds < 100);
    }
    assert!(rounds > 1);
    assert_eq!(b.get_document(&id).unwrap(), a.get_document(&id).unwrap());
}

#[test]
fn reversed_and_duplicated_entries_converge() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    a.save_document(&id, &[para("b0", "neu"), para("b1", "zwei")], T0 + 2 * MIN)
        .unwrap();
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    pkg.entries.reverse();
    let dup = pkg.entries.clone();
    pkg.entries.extend(dup);
    b.import_changes(&pkg, T0 + 10 * MIN).unwrap();
    assert_eq!(b.get_document(&id).unwrap(), a.get_document(&id).unwrap());
}

#[test]
fn forwarding_reaches_third_store() {
    let d = tmp();
    let mut a = store_a();
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    let id = filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    sync(&b, &mut c).unwrap();
    assert_eq!(
        c.version_vector().unwrap()["dev-a"],
        a.version_vector().unwrap()["dev-a"]
    );
    assert_eq!(c.get_document(&id).unwrap(), a.get_document(&id).unwrap());
}

#[test]
fn rejects_foreign_library() {
    let (_d, mut a, mut b) = pair();
    filled(&mut a, &["eins"]);
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    pkg.library_id = "andere".into();
    assert!(b.import_changes(&pkg, T0 + MIN).is_err());
}

#[test]
fn rejects_schema_mismatch() {
    let (_d, mut a, mut b) = pair();
    filled(&mut a, &["eins"]);
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    pkg.schema_version += 1;
    assert!(b.import_changes(&pkg, T0 + MIN).is_err());
    pkg.schema_version -= 1;
    pkg.format = 2;
    assert!(b.import_changes(&pkg, T0 + MIN).is_err());
}

#[test]
fn rejects_own_package() {
    let (_d, mut a, mut b) = pair();
    filled(&mut b, &["eins"]);
    let pkg = b.export_changes(&BTreeMap::new(), usize::MAX).unwrap();
    assert!(b.import_changes(&pkg, T0 + MIN).is_err());
    let mut empty_sender = pkg.clone();
    empty_sender.from_device = String::new();
    assert!(a.import_changes(&empty_sender, T0 + MIN).is_err());
    let mut ghost = pkg;
    ghost.entries[0].origin_device = String::new();
    assert!(a.import_changes(&ghost, T0 + MIN).is_err());
}

#[test]
fn export_requires_device() {
    let mut s = Store::open_in_memory().unwrap();
    s.ensure_library_id().unwrap();
    assert!(s.export_changes(&BTreeMap::new(), usize::MAX).is_err());
}

#[test]
fn rejects_clock_far_ahead() {
    let (_d, mut a, mut b) = pair();
    filled(&mut a, &["eins", "zwei"]);
    let now = T0 + 10 * MIN;
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    assert!(pkg.entries.len() > 1);
    pkg.entries.last_mut().unwrap().hlc = (now + 2 * DAY) << 16;
    let before = b.version_vector().unwrap();
    assert!(b.import_changes(&pkg, now).is_err());
    assert_eq!(b.version_vector().unwrap(), before);
    assert!(b.sync_invariant_violations().unwrap().is_empty());
    pkg.entries.last_mut().unwrap().hlc = -1;
    assert!(b.import_changes(&pkg, now).is_err());
}

#[test]
fn accepts_clock_slightly_ahead_and_observes() {
    let (_d, mut a, mut b) = pair();
    filled(&mut a, &["eins"]);
    let now = T0 + 10 * MIN;
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let ahead = (now + HOUR) << 16;
    pkg.entries.last_mut().unwrap().hlc = ahead;
    b.import_changes(&pkg, now).unwrap();
    let id = b.create_document(now, TZ, None).unwrap().id;
    b.save_document(&id, &[para("x", "hallo")], now).unwrap();
    let max_local = b
        .changes_since("dev-b", 0, usize::MAX)
        .unwrap()
        .iter()
        .map(|c| c.hlc)
        .max()
        .unwrap();
    assert!(max_local > ahead);
}

#[test]
fn held_document_is_skipped_but_covered() {
    let (_d, mut a, mut b) = pair();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    sync(&a, &mut b).unwrap();
    assert!(b.get_document(&id).is_err());
    assert_eq!(
        b.version_vector().unwrap().get("dev-a"),
        a.version_vector().unwrap().get("dev-a")
    );
    a.save_document(&id, &[para("x", "Inhalt")], T0 + MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    assert_eq!(b.get_document(&id).unwrap(), a.get_document(&id).unwrap());
    assert!(b.sync_invariant_violations().unwrap().is_empty());
}

#[test]
fn seq_collision_is_rejected() {
    let (_d, mut a, mut b) = pair();
    filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    let mut pkg = a.export_changes(&BTreeMap::new(), usize::MAX).unwrap();
    let e = pkg.entries.last_mut().unwrap();
    e.uid = "fremde-uid".into();
    assert!(b.import_changes(&pkg, T0 + 10 * MIN).is_err());
}
