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

/// Eine Gegenstelle: Die Geräte dieser Tests sind gekoppelt (zählt beim Zusammenfassen). Kopien
/// übernehmen die Zeile.
fn pair_with_someone(s: &mut Store) {
    s.add_sync_peer(&SyncPeer {
        device_id: "dev-x".into(),
        name: "x".into(),
        fingerprint: "f".repeat(64),
        address: String::new(),
        acked: Default::default(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        app_version: String::new(),
        schema_version: 0,
        paired_at: 1,
        last_check: None,
    })
    .unwrap();
}

fn store_a() -> Store {
    let mut a = Store::open_in_memory()
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    a.ensure_library_id().unwrap();
    pair_with_someone(&mut a);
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
    a.save_document(&id, &[para("b0", "zwei")], T0 + MIN + 1000)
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

fn trashed(s: &Store, id: &str) -> bool {
    s.get_document(id).unwrap().meta.deleted_at.is_some()
}

fn first_text(s: &Store, id: &str, n: usize) -> String {
    let d = s.get_document(id).unwrap();
    d.blocks[n].content.as_ref().unwrap()[0]["text"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn trash_vs_concurrent_edit_restores() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    a.trash(&id, T0 + 2 * MIN).unwrap();
    b.save_document(&id, &[para("b0", "zwei")], T0 + 3 * MIN)
        .unwrap();
    let rb = sync(&a, &mut b).unwrap();
    let ra = sync(&b, &mut a).unwrap();
    assert!(!trashed(&a, &id) && !trashed(&b, &id));
    assert_eq!(
        ra.restored_from_trash,
        vec![SyncObject::Document(id.clone())]
    );
    assert!(rb.restored_from_trash.is_empty());
    assert_eq!(first_text(&a, &id, 0), "zwei");
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
}

#[test]
fn trash_after_seeing_edit_stays_trashed() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    b.save_document(&id, &[para("b0", "zwei")], T0 + 2 * MIN)
        .unwrap();
    sync(&b, &mut a).unwrap();
    a.trash(&id, T0 + 3 * MIN).unwrap();
    let rb = sync(&a, &mut b).unwrap();
    assert!(trashed(&a, &id) && trashed(&b, &id));
    assert!(rb.restored_from_trash.is_empty());
}

#[test]
fn both_trash_stays_trashed() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    a.trash(&id, T0 + 2 * MIN).unwrap();
    b.trash(&id, T0 + 3 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    assert!(trashed(&a, &id) && trashed(&b, &id));
}

/// Konflikt wie in Task 5: beide bearbeiten denselben Block.
fn edit_conflict() -> (TempDir, Store, Store, String) {
    let (d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    a.save_document(&id, &[para("b0", "von a")], T0 + 2 * MIN)
        .unwrap();
    b.save_document(&id, &[para("b0", "von b")], T0 + 3 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    (d, a, b, id)
}

#[test]
fn resolve_block_conflict_everywhere() {
    let (_d, mut a, mut b, id) = edit_conflict();
    let cs = a.sync_conflicts().unwrap();
    assert_eq!(cs.len(), 1);
    assert_eq!(cs, b.sync_conflicts().unwrap());
    let c = &cs[0];
    assert_eq!((c.object_kind.as_str(), c.kind.as_str()), ("block", "edit"));
    let loser = c.other_uids[0].clone();
    let shown_before = first_text(&a, &id, 0);
    a.resolve_conflict(c, &loser, T0 + 4 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    assert!(a.sync_conflicts().unwrap().is_empty());
    assert!(b.sync_conflicts().unwrap().is_empty());
    let after = first_text(&a, &id, 0);
    assert_ne!(after, shown_before);
    assert_eq!(first_text(&b, &id, 0), after);
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    assert!(a.sync_invariant_violations().unwrap().is_empty());
}

#[test]
fn resolve_deleted_conflict_with_delete_removes_block() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    sync(&a, &mut b).unwrap();
    a.save_document(&id, &[para("b0", "eins")], T0 + 2 * MIN)
        .unwrap();
    b.save_document(
        &id,
        &[para("b0", "eins"), para("b1", "zwei bearbeitet")],
        T0 + 3 * MIN,
    )
    .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let cs = a.sync_conflicts().unwrap();
    assert_eq!(cs.len(), 1);
    assert_eq!(cs[0].kind, "deleted");
    assert_eq!(a.get_document(&id).unwrap().blocks.len(), 2);
    let del = cs[0].other_uids[0].clone();
    a.resolve_conflict(&cs[0], &del, T0 + 4 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert!(s.sync_conflicts().unwrap().is_empty());
        assert_eq!(s.get_document(&id).unwrap().blocks.len(), 1);
    }
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
}

#[test]
fn resolve_title_conflict() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    a.set_title(&id, "Titel A", T0 + 2 * MIN).unwrap();
    b.set_title(&id, "Titel B", T0 + 3 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let cs = a.sync_conflicts().unwrap();
    assert_eq!(cs.len(), 1);
    assert_eq!(
        (cs[0].object_kind.as_str(), cs[0].target.as_str()),
        ("document", "title")
    );
    assert_eq!(a.get_document(&id).unwrap().meta.title, "Titel B");
    let pick = cs[0].other_uids[0].clone();
    a.resolve_conflict(&cs[0], &pick, T0 + 4 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    assert_eq!(a.get_document(&id).unwrap().meta.title, "Titel A");
    assert_eq!(b.get_document(&id).unwrap().meta.title, "Titel A");
    assert!(a.sync_conflicts().unwrap().is_empty());
    assert!(b.sync_conflicts().unwrap().is_empty());
}

#[test]
fn resolve_rejects_foreign_uid() {
    let (_d, mut a, _b, id) = edit_conflict();
    let cs = a.sync_conflicts().unwrap();
    let before = a.get_document(&id).unwrap();
    let vec_before = a.version_vector().unwrap();
    assert!(matches!(
        a.resolve_conflict(&cs[0], "gibt-es-nicht", T0 + 4 * MIN),
        Err(Error::Invalid(_))
    ));
    assert_eq!(a.get_document(&id).unwrap(), before);
    assert_eq!(a.version_vector().unwrap(), vec_before);
    // Schon aufgelöst: Zeile gibt es nicht mehr.
    let pick = cs[0].other_uids[0].clone();
    a.resolve_conflict(&cs[0], &pick, T0 + 4 * MIN).unwrap();
    assert!(matches!(
        a.resolve_conflict(&cs[0], &pick, T0 + 5 * MIN),
        Err(Error::Invalid(_))
    ));
}

fn task(id: &str, s: &str, checked: bool) -> Block {
    Block {
        id: id.into(),
        kind: "checkListItem".into(),
        props: json!({ "checked": checked }),
        content: Some(json!([{"type": "text", "text": s, "styles": {}}])),
        children: vec![],
    }
}

fn checked(s: &Store, id: &str, n: usize) -> bool {
    s.get_document(id).unwrap().blocks[n].props["checked"]
        .as_bool()
        .unwrap()
}

/// Spec 4.1: Abhaken und Textänderung sind kein Konflikt. Wählt man beim Textkonflikt die
/// andere Fassung, bleibt das Häkchen der unstrittigen Seite stehen.
#[test]
fn resolve_block_keeps_uncontested_field() {
    let (_d, mut a, mut b) = pair();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[task("b0", "eins", false)], T0 + MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    b.save_document(&id, &[task("b0", "von b", false)], T0 + 2 * MIN)
        .unwrap();
    a.save_document(&id, &[task("b0", "von a", true)], T0 + 3 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert!(checked(s, &id, 0));
        assert_eq!(first_text(s, &id, 0), "von a");
    }
    let cs = a.sync_conflicts().unwrap();
    assert_eq!(cs.len(), 1);
    assert_eq!(cs[0].kind, "edit");
    let pick = cs[0].other_uids[0].clone();
    a.resolve_conflict(&cs[0], &pick, T0 + 4 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert!(s.sync_conflicts().unwrap().is_empty());
        assert!(checked(s, &id, 0), "Häkchen ging verloren");
        assert_eq!(first_text(s, &id, 0), "von b");
    }
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
}

/// Die angezeigte Fassung wählen: Der sichtbare Stand bleibt, der Konflikt ist überall weg.
#[test]
fn resolve_block_picking_winner() {
    let (_d, mut a, mut b, id) = edit_conflict();
    let cs = a.sync_conflicts().unwrap();
    assert_eq!(cs.len(), 1);
    let before = a.get_document(&id).unwrap().blocks;
    a.resolve_conflict(&cs[0], &cs[0].winner_uid, T0 + 4 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert!(s.sync_conflicts().unwrap().is_empty());
        assert_eq!(s.get_document(&id).unwrap().blocks, before);
    }
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
}

/// Löschen gegen Bearbeiten, die Bearbeitung gewählt: Der Block lebt mit ihr weiter.
#[test]
fn resolve_deleted_picking_edit_revives_block() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    sync(&a, &mut b).unwrap();
    a.save_document(&id, &[para("b0", "eins")], T0 + 2 * MIN)
        .unwrap();
    b.save_document(
        &id,
        &[para("b0", "eins"), para("b1", "zwei bearbeitet")],
        T0 + 3 * MIN,
    )
    .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let cs = a.sync_conflicts().unwrap();
    assert_eq!(cs.len(), 1);
    assert_eq!(cs[0].kind, "deleted");
    a.resolve_conflict(&cs[0], &cs[0].winner_uid, T0 + 4 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert!(s.sync_conflicts().unwrap().is_empty());
        assert_eq!(s.get_document(&id).unwrap().blocks.len(), 2);
        assert_eq!(first_text(s, &id, 1), "zwei bearbeitet");
    }
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
}

// ------------------------------------------------------------------ Personen (Task 8)

fn person(first: &str, last: &str) -> PersonData {
    PersonData {
        first_name: first.into(),
        last_name: last.into(),
        ..PersonData::default()
    }
}

fn mention_para(id: &str, person_id: &str) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(json!([
            {"type": "personMention", "props": {"personId": person_id}}
        ])),
        children: vec![],
    }
}

fn phone(v: &str) -> LabeledValue {
    LabeledValue {
        label: "mobil".into(),
        value: v.into(),
    }
}

#[test]
fn person_arrives_and_mentions_resolve() {
    let (_d, mut a, mut b) = pair();
    let p = a
        .create_person(&person("Erika", "Muster"), T0 + MIN)
        .unwrap();
    let doc = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&doc, &[mention_para("b0", &p.id)], T0 + 2 * MIN)
        .unwrap();
    let r = sync(&a, &mut b).unwrap();
    assert_eq!(r.people, vec![p.id.clone()]);
    assert_eq!(b.get_person(&p.id).unwrap(), a.get_person(&p.id).unwrap());
    let named = b.document_people(&doc).unwrap();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].person.id, p.id);
    assert_eq!(named[0].person.display_name, p.display_name);
    assert!(b.sync_invariant_violations().unwrap().is_empty());
}

#[test]
fn person_fields_merge() {
    let (_d, mut a, mut b) = pair();
    let p = a
        .create_person(&person("Erika", "Muster"), T0 + MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    let mut da = p.data.clone();
    da.company = "Firma A".into();
    a.update_person(&p.id, &da, T0 + 2 * HOUR).unwrap();
    let mut db = p.data.clone();
    db.phones = vec![phone("0123")];
    b.update_person(&p.id, &db, T0 + 3 * HOUR).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let (pa, pb) = (a.get_person(&p.id).unwrap(), b.get_person(&p.id).unwrap());
    assert_eq!(pa, pb);
    assert_eq!(pa.data.company, "Firma A");
    assert_eq!(pa.data.phones, vec![phone("0123")]);
    assert!(a.sync_conflicts().unwrap().is_empty());
    assert!(b.sync_conflicts().unwrap().is_empty());
}

fn person_conflict() -> (TempDir, Store, Store, String) {
    let (d, mut a, mut b) = pair();
    let p = a
        .create_person(&person("Erika", "Muster"), T0 + MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    let mut da = p.data.clone();
    da.company = "Firma A".into();
    da.note = "Notiz A".into();
    a.update_person(&p.id, &da, T0 + 2 * HOUR).unwrap();
    let mut db = p.data.clone();
    db.company = "Firma B".into();
    b.update_person(&p.id, &db, T0 + 3 * HOUR).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    (d, a, b, p.id)
}

#[test]
fn person_field_conflict_marked_and_resolved() {
    let (_d, mut a, mut b, id) = person_conflict();
    let cs = a.sync_conflicts().unwrap();
    assert_eq!(cs.len(), 1);
    assert_eq!(cs, b.sync_conflicts().unwrap());
    assert_eq!(
        (
            cs[0].object_kind.as_str(),
            cs[0].object_id.as_str(),
            cs[0].target.as_str(),
            cs[0].kind.as_str()
        ),
        ("person", id.as_str(), "company", "edit")
    );
    // Höherer Zeitstempel (b) gewinnt; die Notiz von a bleibt trotzdem.
    let shown = a.get_person(&id).unwrap();
    assert_eq!(shown.data.company, "Firma B");
    assert_eq!(shown.data.note, "Notiz A");
    let pick = cs[0].other_uids[0].clone();
    a.resolve_conflict(&cs[0], &pick, T0 + 4 * HOUR).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        assert!(s.sync_conflicts().unwrap().is_empty());
        let p = s.get_person(&id).unwrap();
        assert_eq!(p.data.company, "Firma A");
        assert_eq!(p.data.note, "Notiz A");
    }
    assert_eq!(a.get_person(&id).unwrap(), b.get_person(&id).unwrap());
    assert!(a.sync_invariant_violations().unwrap().is_empty());
}

#[test]
fn person_trash_vs_edit_restores() {
    let (_d, mut a, mut b) = pair();
    let p = a
        .create_person(&person("Erika", "Muster"), T0 + MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    a.trash_person(&p.id, T0 + 2 * HOUR).unwrap();
    let mut db = p.data.clone();
    db.phones = vec![phone("0123")];
    b.update_person(&p.id, &db, T0 + 3 * HOUR).unwrap();
    let rb = sync(&a, &mut b).unwrap();
    let ra = sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        let q = s.get_person(&p.id).unwrap();
        assert!(q.deleted_at.is_none());
        assert_eq!(q.data.phones, vec![phone("0123")]);
    }
    assert_eq!(
        ra.restored_from_trash,
        vec![SyncObject::Person(p.id.clone())]
    );
    assert!(rb.restored_from_trash.is_empty());
    assert_eq!(a.get_person(&p.id).unwrap(), b.get_person(&p.id).unwrap());
}

#[test]
fn person_trash_after_seeing_edit_stays_trashed() {
    let (_d, mut a, mut b) = pair();
    let p = a
        .create_person(&person("Erika", "Muster"), T0 + MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    let mut db = p.data.clone();
    db.note = "x".into();
    b.update_person(&p.id, &db, T0 + 2 * HOUR).unwrap();
    sync(&b, &mut a).unwrap();
    a.trash_person(&p.id, T0 + 3 * HOUR).unwrap();
    let rb = sync(&a, &mut b).unwrap();
    assert!(a.get_person(&p.id).unwrap().deleted_at.is_some());
    assert!(b.get_person(&p.id).unwrap().deleted_at.is_some());
    assert!(rb.restored_from_trash.is_empty());
}

#[test]
fn synced_stores_have_equal_root() {
    let (_d, mut a, mut b) = pair();
    let ida = filled(&mut a, &["eins", "zwei"]);
    let idb = filled(&mut b, &["drei"]);
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    assert_eq!(a.get_document(&ida).unwrap(), b.get_document(&ida).unwrap());
    let (da, db) = (a.sync_digest().unwrap(), b.sync_digest().unwrap());
    assert_eq!(da.buckets.len(), 256);
    assert_eq!(da.root, db.root);
    assert!(differing_buckets(&da, &db).is_empty());
    assert!(a
        .object_digests(None)
        .unwrap()
        .contains_key(&format!("doc:{idb}")));
}

#[test]
fn one_block_change_differs_in_one_bucket() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    sync(&a, &mut b).unwrap();
    a.save_document(
        &id,
        &[para("b0", "eins!"), para("b1", "zwei")],
        T0 + 2 * MIN,
    )
    .unwrap();
    let (da, db) = (a.sync_digest().unwrap(), b.sync_digest().unwrap());
    assert_ne!(da.root, db.root);
    let diff = differing_buckets(&da, &db);
    assert_eq!(diff.len(), 1);
    let (xa, xb) = (
        a.object_digests(Some(diff[0])).unwrap(),
        b.object_digests(Some(diff[0])).unwrap(),
    );
    let key = format!("doc:{id}");
    let differing: Vec<_> = xa
        .keys()
        .filter(|k| xa[*k] != xb.get(*k).cloned().unwrap_or_default())
        .collect();
    assert_eq!(differing, vec![&key]);
}

#[test]
fn held_documents_are_ignored() {
    let (_d, mut a, _b) = pair();
    let before = a.sync_digest().unwrap();
    a.create_document(T0, TZ, None).unwrap();
    assert_eq!(a.sync_digest().unwrap(), before);
}

#[test]
fn history_difference_is_detected() {
    let (d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    a.save_document(&id, &[para("b0", "zwei")], T0 + MIN + 1000)
        .unwrap();
    sync(&a, &mut b).unwrap();
    assert_eq!(a.sync_digest().unwrap().root, b.sync_digest().unwrap().root);
    // Älteste Blockversion samt Protokolleintrag bei B entfernen (Stand bleibt gleich).
    let c = rusqlite::Connection::open(d.0.join("dev-b.db")).unwrap();
    let uid: String = c
        .query_row(
            "SELECT uid FROM block_versions WHERE document_id = ?1 ORDER BY hlc, version_id LIMIT 1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    c.execute("DELETE FROM block_versions WHERE uid = ?1", [&uid])
        .unwrap();
    c.execute("DELETE FROM sync_changes WHERE uid = ?1", [&uid])
        .unwrap();
    drop(c);
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    assert_ne!(a.sync_digest().unwrap().root, b.sync_digest().unwrap().root);
}

/// Reparatur nach der Prüfung (Sync-Etappe 3a, Aufgabe 12): Fehlt B eine Version samt
/// Protokolleintrag, obwohl `sync_seq` sie noch deckt, spielt `objects_for_keys` sie wieder ein.
#[test]
fn lost_version_repaired_by_objects_for_keys() {
    let (d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    a.save_document(&id, &[para("b0", "zwei")], T0 + MIN + 1000)
        .unwrap();
    sync(&a, &mut b).unwrap();
    let vector = b.version_vector().unwrap();
    let c = rusqlite::Connection::open(d.0.join("dev-b.db")).unwrap();
    let uid: String = c
        .query_row(
            "SELECT uid FROM block_versions WHERE document_id = ?1 ORDER BY hlc, version_id LIMIT 1",
            [&id],
            |r| r.get(0),
        )
        .unwrap();
    c.execute("DELETE FROM block_versions WHERE uid = ?1", [&uid])
        .unwrap();
    c.execute("DELETE FROM sync_changes WHERE uid = ?1", [&uid])
        .unwrap();
    drop(c);
    assert_eq!(
        b.version_vector().unwrap(),
        vector,
        "sync_seq deckt die Version weiter"
    );
    let (da, db) = (a.sync_digest().unwrap(), b.sync_digest().unwrap());
    let bucket = differing_buckets(&da, &db);
    assert_eq!(bucket.len(), 1);
    let (xa, xb) = (
        a.object_digests(Some(bucket[0])).unwrap(),
        b.object_digests(Some(bucket[0])).unwrap(),
    );
    let keys: Vec<String> = xa
        .iter()
        .filter(|(k, v)| xb.get(*k) != Some(*v))
        .map(|(k, _)| k.clone())
        .collect();
    assert_eq!(keys, vec![format!("doc:{id}")]);

    let pkg = a.objects_for_keys(&keys).unwrap();
    assert!(pkg.covers.is_empty());
    assert!(pkg.entries.iter().any(|e| e.uid == uid));
    let report = b.import_changes(&pkg, T0 + 10 * MIN).unwrap();
    assert_eq!(
        report.applied, 1,
        "nur die fehlende Version kommt neu hinzu"
    );
    // Die Gegenrichtung ändert bei A nichts.
    let back = b.objects_for_keys(&keys).unwrap();
    assert_eq!(a.import_changes(&back, T0 + 10 * MIN).unwrap().applied, 0);
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
    assert!(b.sync_invariant_violations().unwrap().is_empty());
    assert_eq!(b.version_vector().unwrap(), vector);
}

/// `import_repair` spielt nur ein, was der eigene Versionsvektor schon deckt: Eine Version, die
/// der Paketstrom noch nicht geliefert hat, fällt weg, und der Vektor steigt nicht. Sonst übersprünge
/// der nächste Abgleich einen früheren Eintrag, der noch unterwegs ist.
#[test]
fn import_repair_never_raises_vector() {
    let (d, mut a, mut b) = pair();
    let x = filled(&mut a, &["eins"]);
    let y = filled(&mut a, &["andere"]);
    a.save_document(&x, &[para("b0", "zwei")], T0 + 2 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    // B verliert die jüngste Version von X.
    let c = rusqlite::Connection::open(d.0.join("dev-b.db")).unwrap();
    let lost: String = c
        .query_row(
            "SELECT uid FROM block_versions WHERE document_id = ?1 ORDER BY hlc DESC LIMIT 1",
            [&x],
            |r| r.get(0),
        )
        .unwrap();
    c.execute("DELETE FROM block_versions WHERE uid = ?1", [&lost])
        .unwrap();
    c.execute("DELETE FROM sync_changes WHERE uid = ?1", [&lost])
        .unwrap();
    drop(c);
    // A bearbeitet erst Y, dann X; beides ist noch nicht bei B.
    a.save_document(&y, &[para("b0", "andere!")], T0 + 3 * MIN)
        .unwrap();
    a.save_document(&x, &[para("b0", "drei")], T0 + 4 * MIN)
        .unwrap();
    let vector = b.version_vector().unwrap();
    let pkg = a.objects_for_keys(&[format!("doc:{x}")]).unwrap();
    let report = b.import_repair(&pkg, T0 + 10 * MIN).unwrap();
    assert_eq!(report.applied, 1, "nur die verlorene Version");
    assert_eq!(
        report.ahead, 1,
        "die neue Version von X kommt mit dem Paketstrom"
    );
    assert_eq!(b.version_vector().unwrap(), vector);
    assert!(b.sync_invariant_violations().unwrap().is_empty());
    // Der Paketstrom liefert danach beide Bearbeitungen, auch die frühere an Y.
    sync(&a, &mut b).unwrap();
    assert_eq!(a.get_document(&y).unwrap(), b.get_document(&y).unwrap());
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
}

/// Jeder Schlüssel aus `object_digests` liefert Datensätze, unbekannte Schlüssel nichts.
#[test]
fn objects_for_keys_covers_every_digest_key() {
    let (_d, mut a, _b) = pair();
    let keep = filled(&mut a, &["eins"]);
    let gone = filled(&mut a, &["weg"]);
    a.trash(&gone, T0 + 2 * MIN).unwrap();
    a.purge(&gone, T0 + 3 * MIN).unwrap();
    a.create_person(&person("Erika", "Muster"), T0 + MIN)
        .unwrap();
    let cal = a
        .add_calendar("Arbeit", "https://example.org/a.ics", T0 + MIN)
        .unwrap();
    a.link_event_note(&cal.id, "ev:1@example.org", 0, &keep, T0 + 4 * MIN)
        .unwrap();
    a.record_mail_import("<m1@example.org>", &keep, T0 + 4 * MIN)
        .unwrap();
    let task = Block {
        id: "t".into(),
        kind: blocks::TASK_TYPE.into(),
        props: json!({"checked": false}),
        content: Some(json!([{"type": "text", "text": "Anrufen", "styles": {}}])),
        children: vec![],
    };
    a.save_document(&keep, &[task], T0 + 5 * MIN).unwrap();
    let due = DueInput {
        at: T0 + 30 * MIN,
        all_day: false,
        tz: TZ.into(),
    };
    a.set_task_due(&keep, "t", Some(&due), T0 + 6 * MIN)
        .unwrap();
    let pending = a.pending_reminders(T0 + 31 * MIN, 0).unwrap();
    assert_eq!(pending.len(), 1);
    let due_at = pending[0].due_at.unwrap();
    a.share_reminder(&pending[0], due_at, T0 + 31 * MIN)
        .unwrap();
    let keys: Vec<String> = a.object_digests(None).unwrap().into_keys().collect();
    for prefix in ["doc:", "person:", "del:", "cal:", "evn:", "mail:", "rem:"] {
        assert!(
            keys.iter().any(|k| k.starts_with(prefix)),
            "{prefix} fehlt in {keys:?}"
        );
    }
    for key in &keys {
        let pkg = a.objects_for_keys(std::slice::from_ref(key)).unwrap();
        assert!(!pkg.entries.is_empty(), "{key} ohne Datensätze");
    }
    let all = a.objects_for_keys(&keys).unwrap();
    let all_uids: std::collections::BTreeSet<_> = all.entries.iter().map(|e| &e.uid).collect();
    assert_eq!(all_uids.len(), all.entries.len(), "jede uid einmal");
    assert!(a
        .objects_for_keys(&["doc:unbekannt".into(), "x:y".into()])
        .unwrap()
        .entries
        .is_empty());
}

/// `integrity_problems` meldet eine echte Beschädigung (Index passt nicht zur Tabelle).
#[test]
fn integrity_problems_detects_damaged_index() {
    let (d, mut a, b) = pair();
    filled(&mut a, &["eins"]);
    assert!(a.integrity_problems().unwrap().is_empty());
    drop(b);
    let path = d.0.join("dev-b.db");
    {
        let mut b = Store::open(&path).unwrap().with_device("dev-b").unwrap();
        let id = b.create_document(T0, TZ, None).unwrap().id;
        b.save_document(&id, &[para("b0", "x")], T0 + MIN).unwrap();
        b.save_document(&id, &[para("b0", "y")], T0 + 2 * MIN)
            .unwrap();
    }
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute_batch(
        "PRAGMA writable_schema = ON;
         UPDATE sqlite_schema SET sql = 'CREATE INDEX idx_bv_span ON block_versions((last_edit + valid_from))'
           WHERE name = 'idx_bv_span';
         PRAGMA writable_schema = OFF;",
    )
    .unwrap();
    drop(c);
    let b = Store::open(&path).unwrap().with_device("dev-b").unwrap();
    assert!(!b.integrity_problems().unwrap().is_empty());
}

// ------------------------------------------------------------------ Regressionen (Task 11)

/// Eigenschaftstest, Seed 2000049: Nach einer lokalen Bearbeitung der Metadaten zeigen beide
/// Geräte denselben Titelkonflikt. Seit Etappe 4 bleibt er dabei offen (Abweichung 1).
#[test]
fn regression_seed_2000049() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    a.set_title(&id, "Titel A", T0 + 2 * MIN).unwrap();
    b.set_title(&id, "Titel B", T0 + 3 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let before = a.sync_conflicts().unwrap();
    assert_eq!(before.len(), 1);
    a.set_anchor(&id, T0 - DAY, TZ, T0 + 4 * MIN).unwrap();
    let after = a.sync_conflicts().unwrap();
    assert_eq!(after.len(), 1);
    assert_ne!(after[0].winner_uid, before[0].winner_uid);
    assert_eq!(after[0].other_uids, before[0].other_uids);
    sync(&a, &mut b).unwrap();
    assert_eq!(b.sync_conflicts().unwrap(), after);
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
}

/// Seed 2000042: Ein Block mit Löschkonflikt wird lokal gelöscht (die Löschung nennt beide
/// Köpfe); die Konfliktzeile blieb auf dem löschenden Gerät stehen.
#[test]
fn regression_seed_2000042() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    sync(&a, &mut b).unwrap();
    a.save_document(&id, &[para("b0", "eins")], T0 + 2 * MIN)
        .unwrap();
    b.save_document(
        &id,
        &[para("b0", "eins"), para("b1", "zwei bearbeitet")],
        T0 + 3 * MIN,
    )
    .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    assert_eq!(a.sync_conflicts().unwrap().len(), 1);
    a.save_document(&id, &[para("b0", "eins")], T0 + 4 * MIN)
        .unwrap();
    assert!(a.sync_conflicts().unwrap().is_empty());
    sync(&a, &mut b).unwrap();
    assert!(b.sync_conflicts().unwrap().is_empty());
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
}

/// Seed 2000047: Nach einer Personenänderung zeigen beide Geräte denselben Feldkonflikt. Seit
/// Etappe 4 bleibt er dabei offen (Abweichung 1).
#[test]
fn regression_seed_2000047() {
    let (_d, mut a, mut b, id) = person_conflict();
    let before = a.sync_conflicts().unwrap();
    assert_eq!(before.len(), 1);
    let mut data = a.get_person(&id).unwrap().data;
    data.job_title = "Leitung".into();
    a.update_person(&id, &data, T0 + 4 * HOUR).unwrap();
    let after = a.sync_conflicts().unwrap();
    assert_eq!(after.len(), 1);
    assert_ne!(after[0].winner_uid, before[0].winner_uid);
    assert_eq!(after[0].other_uids, before[0].other_uids);
    sync(&a, &mut b).unwrap();
    assert_eq!(b.sync_conflicts().unwrap(), after);
    assert_eq!(a.sync_digest().unwrap(), b.sync_digest().unwrap());
}

/// Abschlussprüfung: Eine fremde Notiz ohne Titel, von der erst die Dokumentversion angekommen
/// ist (Paket durch `limit` abgeschnitten), ist kein „nie gefülltes“ eigenes Dokument. Der
/// Aufräumlauf beim Start darf sie nicht ohne Grabstein verwerfen.
#[test]
fn partly_arrived_note_is_not_discarded() {
    let (_d, mut a, mut b) = pair();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[para("b0", "Inhalt")], T0 + MIN)
        .unwrap();
    let first = a.export_changes(&b.version_vector().unwrap(), 1).unwrap();
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].kind, ChangeKind::Document);
    b.import_changes(&first, T0 + 10 * MIN).unwrap();
    assert_eq!(b.discard_empty_documents().unwrap(), 0);
    assert!(!b.discard_if_empty(&id).unwrap());
    sync(&a, &mut b).unwrap();
    assert_eq!(b.get_document(&id).unwrap(), a.get_document(&id).unwrap());
    assert_eq!(a.sync_digest().unwrap().root, b.sync_digest().unwrap().root);
}

/// Abschlussprüfung: Eine fremde Strukturversion mit doppelter Block-ID (hier ein Knoten als
/// sein eigenes Kind) würde die Zusammenführung in eine Endlosschleife schicken. Das Paket wird
/// abgewiesen, der Store bleibt unverändert.
#[test]
fn rejects_structure_with_duplicate_block_id() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let e = pkg
        .entries
        .iter_mut()
        .find(|e| e.kind == ChangeKind::Structure)
        .unwrap();
    e.record["structure"] = json!(r#"[{"id":"b0","children":[{"id":"b0","children":[]}]}]"#);
    let vec_before = b.version_vector().unwrap();
    let digest_before = b.sync_digest().unwrap();
    assert!(matches!(
        b.import_changes(&pkg, T0 + 10 * MIN),
        Err(Error::Invalid(_))
    ));
    assert_eq!(b.version_vector().unwrap(), vec_before);
    assert_eq!(b.sync_digest().unwrap(), digest_before);
    assert!(b.get_document(&id).is_err());
}

/// Härtung: Ein Paket, dessen `covers` unter der höchsten gelieferten `seq` eines Geräts liegt,
/// wird abgewiesen; nichts wird eingespielt.
#[test]
fn rejects_covers_below_delivered_seq() {
    let (_d, mut a, mut b) = pair();
    filled(&mut a, &["eins"]);
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let c = pkg.covers.get_mut("dev-a").unwrap();
    *c -= 1;
    let vec_before = b.version_vector().unwrap();
    let digest_before = b.sync_digest().unwrap();
    assert!(matches!(
        b.import_changes(&pkg, T0 + 10 * MIN),
        Err(Error::Invalid(_))
    ));
    assert_eq!(b.version_vector().unwrap(), vec_before);
    assert_eq!(b.sync_digest().unwrap(), digest_before);
    // Fehlt das Gerät in `covers` ganz, ist das kein Anspruch und erlaubt.
    pkg.covers.clear();
    b.import_changes(&pkg, T0 + 10 * MIN).unwrap();
}

/// Härtung: Eine Ersetzung (gleiche `uid`, höhere `rev`) darf ihr Objekt nicht wechseln.
#[test]
fn rejects_replacement_moving_block() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    // Die erste Fassung beansprucht jedes Feld; ersetzt wird erst die zweite.
    a.save_document(&id, &[para("b0", "zw")], T0 + MIN + 500)
        .unwrap();
    sync(&a, &mut b).unwrap();
    a.save_document(&id, &[para("b0", "zwei")], T0 + MIN + 1000)
        .unwrap();
    let mut pkg = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let e = pkg
        .entries
        .iter_mut()
        .find(|e| e.kind == ChangeKind::Block)
        .unwrap();
    assert!(e.rev > 1, "Test braucht eine Ersetzung");
    e.record["block_id"] = json!("anderer");
    let vec_before = b.version_vector().unwrap();
    let digest_before = b.sync_digest().unwrap();
    assert!(matches!(
        b.import_changes(&pkg, T0 + 10 * MIN),
        Err(Error::Invalid(_))
    ));
    assert_eq!(b.version_vector().unwrap(), vec_before);
    assert_eq!(b.sync_digest().unwrap(), digest_before);
}

/// Dokument mit 300 Strukturversionen und 200 Blöcken mit je 5 Versionen, auf `b` eingespielt.
/// Danach eine fremde Änderung an einem Block: Eingespielt werden nur Köpfe und Basis gelesen.
#[test]
fn import_parses_only_heads() {
    let d = tmp();
    let a = store_a();
    let mut b = twin(&a, &d.0, "dev-b");
    let mut a = a.with_coalesce_ms(0);
    let id = a.create_document(T0, TZ, None).unwrap().id;
    let mut t = T0 + 1000;
    let mut blocks: Vec<Block> = (0..200)
        .map(|i| para(&format!("b{i}"), &format!("Block {i} v0")))
        .collect();
    a.save_document(&id, &blocks, t).unwrap();
    for v in 1..5 {
        t += 1000;
        for (i, blk) in blocks.iter_mut().enumerate() {
            *blk = para(&format!("b{i}"), &format!("Block {i} v{v}"));
        }
        a.save_document(&id, &blocks, t).unwrap();
    }
    // Weitere Strukturversionen durch Vertauschen der ersten beiden Blöcke.
    for _ in 0..300 {
        t += 1000;
        blocks.swap(0, 1);
        a.save_document(&id, &blocks, t).unwrap();
    }
    sync(&a, &mut b).unwrap();
    assert_eq!(b.get_document(&id).unwrap(), a.get_document(&id).unwrap());

    let before = b.materialize_stats();
    t += 1000;
    blocks[7] = para("b7", "fremd geändert");
    a.save_document(&id, &blocks, t).unwrap();
    sync(&a, &mut b).unwrap();
    let after = b.materialize_stats();
    assert_eq!(b.get_document(&id).unwrap(), a.get_document(&id).unwrap());
    let trees = after.trees_parsed - before.trees_parsed;
    let blocks_parsed = after.blocks_parsed - before.blocks_parsed;
    assert!(trees <= 3, "Strukturbäume gelesen: {trees}");
    assert!(blocks_parsed <= 3, "Blockinhalte gelesen: {blocks_parsed}");
}

/// Gleitkommazahlen in `props` überstehen das Lesen und Schreiben verlustfrei: Nach einer
/// fremden Titeländerung stimmen beide Stände und ihre Prüfwerte überein.
#[test]
fn float_props_converge_after_foreign_title_change() {
    let (_d, mut a, mut b) = pair();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    let floats = [
        1.0715660391465826e-75,
        4.7682419825587255e-7,
        0.30000000000000004,
        2.2250738585072014e-308,
    ];
    let blocks: Vec<Block> = floats
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let mut blk = para(&format!("f{i}"), "Zahl");
            blk.props = json!({ "w": w });
            blk
        })
        .collect();
    a.save_document(&id, &blocks, T0 + MIN).unwrap();
    sync(&a, &mut b).unwrap();
    b.set_title(&id, "Nur der Titel", T0 + 2 * MIN).unwrap();
    sync(&b, &mut a).unwrap();
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    assert_eq!(a.sync_digest().unwrap().root, b.sync_digest().unwrap().root);
}

/// Text der obersten Blöcke.
fn texts(blocks: &[Block]) -> Vec<String> {
    blocks
        .iter()
        .map(|b| {
            b.content.as_ref().unwrap()[0]["text"]
                .as_str()
                .unwrap()
                .into()
        })
        .collect()
}

/// Beim Tippen in einer offenen Notiz kommt von B eine Zeile, und das nächste Speichern hier löscht sie
/// wieder (bekannte Grenze). In der Historie steht sie trotzdem, auf beiden Geräten, auch mitten in
/// einer zusammengefassten Bearbeitungsphase.
#[test]
fn overwritten_text_of_another_device_stays_in_the_history() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    let t = T0 + 5 * MIN;
    a.save_document(&id, &[para("b0", "eins, ich")], t).unwrap();
    sync(&a, &mut b).unwrap();
    // Mitten in der Phase von A, und ein Absatz, den B neu schreibt.
    let line = [para("b0", "eins, ich"), para("x", "Zeile von B")];
    b.save_document(&id, &line, t + 3000).unwrap();
    sync(&b, &mut a).unwrap();
    assert_eq!(texts(&a.get_document(&id).unwrap().blocks).len(), 2);
    a.save_document(&id, &[para("b0", "eins, ich tippe")], t + 5000)
        .unwrap();
    a.save_document(&id, &[para("b0", "eins, ich tippe weiter")], t + 9000)
        .unwrap();
    sync(&a, &mut b).unwrap();
    for s in [&a, &b] {
        assert_eq!(
            texts(&s.get_document(&id).unwrap().blocks),
            ["eins, ich tippe weiter"]
        );
        let points: Vec<i64> = s.history(&id).unwrap().iter().map(|p| p.at).collect();
        // Die eigenen Zwischenstände bleiben zusammengefasst.
        assert_eq!(points, [T0 + MIN, t + 3000, t + 9000]);
        let at = texts(&s.document_at(&id, t + 3000).unwrap());
        assert_eq!(at[1], "Zeile von B");
        let last = texts(&s.document_at(&id, t + 9000).unwrap());
        assert_eq!(last, ["eins, ich tippe weiter"]);
    }
}

/// Beide tippen gleichzeitig am selben Absatz: Die Punkte zeigen je die Fassung ihres Geräts, auch wenn
/// die andere später begann.
#[test]
fn points_of_overlapping_phases_show_their_own_version() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins"]);
    sync(&a, &mut b).unwrap();
    let t = T0 + 5 * MIN;
    for (at, text) in [(0, "B"), (4000, "B tippt"), (8000, "B tippt lange")] {
        b.save_document(&id, &[para("b0", text)], t + at).unwrap();
    }
    a.save_document(&id, &[para("b0", "A")], t + 2000).unwrap();
    a.save_document(&id, &[para("b0", "A dazwischen")], t + 5000)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    for s in [&a, &b] {
        let points: Vec<i64> = s.history(&id).unwrap().iter().map(|p| p.at).collect();
        assert_eq!(points, [T0 + MIN, t + 5000, t + 8000]);
        let at = |at: i64| texts(&s.document_at(&id, at).unwrap());
        assert_eq!(at(t + 5000), ["A dazwischen"]);
        assert_eq!(at(t + 8000), ["B tippt lange"]);
    }
}
