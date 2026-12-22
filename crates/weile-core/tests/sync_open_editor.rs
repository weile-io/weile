//! Weiterarbeiten mit offenen Konflikten (Sync-Etappe 4): Nur Wählen und Löschen lösen sie auf.

use std::path::PathBuf;

use serde_json::json;
use weile_core::backup::Reason;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const SEC: i64 = 1_000;
const MIN: i64 = 60 * SEC;
const DAY: i64 = 24 * 60 * MIN;
const T0: i64 = 1_796_000_000_000;

fn block(id: &str, kind: &str, props: serde_json::Value, s: &str) -> Block {
    Block {
        id: id.into(),
        kind: kind.into(),
        props,
        content: Some(json!([{"type": "text", "text": s, "styles": {}}])),
        children: vec![],
    }
}

fn para(id: &str, s: &str) -> Block {
    block(id, "paragraph", json!({}), s)
}

fn task(id: &str, s: &str, checked: bool) -> Block {
    block(id, "checkListItem", json!({ "checked": checked }), s)
}

/// Räumt das Temp-Verzeichnis am Testende weg; vor den Stores gebunden, damit es nach ihnen geht.
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp() -> TempDir {
    let d = std::env::temp_dir().join(format!("weile-open-editor-{}", uuid::Uuid::now_v7()));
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

fn pull(from: &Store, to: &mut Store) {
    let pkg = from
        .export_changes(&to.version_vector().unwrap(), usize::MAX)
        .unwrap();
    to.import_changes(&pkg, T0 + 10 * DAY).unwrap();
}

/// `from` hat eben geschrieben: `to` übernimmt es und muss dasselbe errechnen, was auf `from`
/// **ohne** erneutes Einspielen schon steht (Konflikte, Prüfwerte).
fn arrives(from: &Store, to: &mut Store) {
    pull(from, to);
    assert_eq!(from.sync_conflicts().unwrap(), to.sync_conflicts().unwrap());
    assert_eq!(from.sync_digest().unwrap(), to.sync_digest().unwrap());
    assert!(from.sync_invariant_violations().unwrap().is_empty());
    assert!(to.sync_invariant_violations().unwrap().is_empty());
}

/// Der einzige offene Konflikt.
fn only(s: &Store) -> SyncConflict {
    let mut cs = s.sync_conflicts().unwrap();
    assert_eq!(cs.len(), 1, "{cs:?}");
    cs.remove(0)
}

fn blocks(s: &Store, id: &str) -> Vec<Block> {
    s.get_document(id).unwrap().blocks
}

/// Beide Geräte ändern `base` nebenläufig; `b` später, seine Fassung gewinnt.
fn conflict(base: &[Block], on_a: &[Block], on_b: &[Block]) -> (TempDir, Store, Store, String) {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, base, T0 + MIN).unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    a.save_document(&id, on_a, T0 + 2 * MIN).unwrap();
    b.save_document(&id, on_b, T0 + 3 * MIN).unwrap();
    pull(&a, &mut b);
    arrives(&b, &mut a);
    (d, a, b, id)
}

fn text_conflict() -> (TempDir, Store, Store, String) {
    conflict(
        &[para("x", "eins")],
        &[para("x", "Variante A")],
        &[para("x", "Variante B")],
    )
}

#[test]
fn typing_on_keeps_the_conflict() {
    let (_d, mut a, mut b, id) = text_conflict();
    let before = only(&a);
    // Auf a ist der Gewinner eine fremde Version.
    a.save_document(&id, &[para("x", "Variante B!")], T0 + 4 * MIN)
        .unwrap();
    let c = only(&a);
    assert_ne!(c.winner_uid, before.winner_uid);
    assert_eq!(c.other_uids, before.other_uids);
    assert_eq!(blocks(&a, &id), [para("x", "Variante B!")]);
    arrives(&a, &mut b);
    // Gleich weitergetippt: zusammengefasst in die eigene Fassung, trotz zweier Köpfe.
    a.save_document(&id, &[para("x", "Variante B!!")], T0 + 4 * MIN + SEC)
        .unwrap();
    assert_eq!(only(&a), c);
    arrives(&a, &mut b);
    assert_eq!(blocks(&b, &id), [para("x", "Variante B!!")]);
    // Auch das andere Gerät schreibt weiter.
    b.save_document(&id, &[para("x", "Variante B?")], T0 + 5 * MIN)
        .unwrap();
    assert_eq!(only(&b).other_uids, before.other_uids);
    arrives(&b, &mut a);
    assert_eq!(blocks(&a, &id), [para("x", "Variante B?")]);
}

/// Auf dem Gewinnergerät im Zeitfenster: dieselbe Version, neue Revision, neben anderen Köpfen.
#[test]
fn coalescing_beside_other_heads_keeps_the_winner() {
    let (_d, mut a, mut b, id) = text_conflict();
    let before = only(&b);
    let versions = b.block_history(&id, "x").unwrap().len();
    b.save_document(&id, &[para("x", "Variante B!")], T0 + 3 * MIN + SEC)
        .unwrap();
    assert_eq!(only(&b), before);
    assert_eq!(b.block_history(&id, "x").unwrap().len(), versions);
    arrives(&b, &mut a);
    assert_eq!(blocks(&a, &id), [para("x", "Variante B!")]);
}

#[test]
fn three_variants_stay_choosable() {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[para("x", "eins")], T0 + MIN)
        .unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    a.save_document(&id, &[para("x", "A")], T0 + 2 * MIN)
        .unwrap();
    b.save_document(&id, &[para("x", "B")], T0 + 3 * MIN)
        .unwrap();
    c.save_document(&id, &[para("x", "C")], T0 + 4 * MIN)
        .unwrap();
    pull(&a, &mut b);
    pull(&c, &mut b);
    pull(&b, &mut a);
    arrives(&a, &mut c);
    let before = only(&a);
    assert_eq!(before.other_uids.len(), 2);
    // Gewinner fremd, dann zusammengefasst.
    for (i, t) in ["C!", "C!!"].iter().enumerate() {
        a.save_document(&id, &[para("x", t)], T0 + 5 * MIN + i as i64 * SEC)
            .unwrap();
        assert_eq!(only(&a).other_uids, before.other_uids);
        arrives(&a, &mut b);
        arrives(&a, &mut c);
    }
    // Gleichzeitig weitergeschrieben: Aus dem alten Gewinner werden zwei Fassungen.
    b.save_document(&id, &[para("x", "C?")], T0 + 6 * MIN)
        .unwrap();
    c.save_document(&id, &[para("x", "C+")], T0 + 7 * MIN)
        .unwrap();
    pull(&b, &mut c);
    arrives(&c, &mut b);
    pull(&c, &mut a);
    arrives(&a, &mut b);
    assert_eq!(only(&a).other_uids.len(), 3);
    assert_eq!(blocks(&a, &id), [para("x", "C+")]);
}

#[test]
fn ticking_a_block_in_conflict_keeps_it() {
    let (_d, mut a, mut b, id) = conflict(
        &[task("x", "eins", false)],
        &[task("x", "Variante A", false)],
        &[task("x", "Variante B", false)],
    );
    let others = only(&a).other_uids;
    for (i, checked) in [true, false].into_iter().enumerate() {
        a.set_task_checked(&id, "x", checked, T0 + (4 + i as i64) * MIN)
            .unwrap();
        assert_eq!(blocks(&a, &id), [task("x", "Variante B", checked)]);
        assert_eq!(only(&a).other_uids, others);
        arrives(&a, &mut b);
    }
}

/// Der angezeigte Stand enthält ein Häkchen der unterlegenen Fassung. Weiterschreiben behält es.
#[test]
fn typing_keeps_an_uncontested_tick_of_the_other_variant() {
    let (_d, mut a, mut b, id) = conflict(
        &[task("x", "eins", false)],
        &[task("x", "Variante A", true)],
        &[task("x", "Variante B", false)],
    );
    let others = only(&a).other_uids;
    assert_eq!(blocks(&a, &id), [task("x", "Variante B", true)]);
    a.save_document(&id, &[task("x", "Variante B!", true)], T0 + 4 * MIN)
        .unwrap();
    assert_eq!(blocks(&a, &id), [task("x", "Variante B!", true)]);
    assert_eq!(only(&a).other_uids, others);
    arrives(&a, &mut b);
}

/// Dasselbe Häkchen zurückgenommen: Neben der anderen Fassung ergäbe das Zusammenführen es wieder
/// (nur sie weicht dann vom gemeinsamen Stand ab). Die Eingabe geht vor, der Konflikt endet.
#[test]
fn unticking_the_tick_of_the_other_variant_holds() {
    let base = [task("x", "eins", false)];
    let on_a = [task("x", "Variante A", true)];
    let on_b = [task("x", "Variante B", false)];
    let want = [task("x", "Variante B", false)];
    // Neue Version (Gewinner fremd) und zusammengefasst (Gewinner eigen, im Fenster).
    let (_d, mut a, mut b, id) = conflict(&base, &on_a, &on_b);
    a.set_task_checked(&id, "x", false, T0 + 4 * MIN).unwrap();
    assert_eq!(blocks(&a, &id), want);
    assert!(a.sync_conflicts().unwrap().is_empty());
    arrives(&a, &mut b);
    assert_eq!(blocks(&b, &id), want);

    let (_d, mut a, mut b, id) = conflict(&base, &on_a, &on_b);
    b.set_task_checked(&id, "x", false, T0 + 3 * MIN + SEC)
        .unwrap();
    assert_eq!(blocks(&b, &id), want);
    arrives(&b, &mut a);
    assert_eq!(blocks(&a, &id), want);
}

/// Text zurück auf den gemeinsamen Ausgangsstand: Er springt nicht auf die andere Fassung um.
#[test]
fn typing_the_original_text_again_holds() {
    let (_d, mut a, mut b, id) = text_conflict();
    a.save_document(&id, &[para("x", "eins")], T0 + 4 * MIN)
        .unwrap();
    assert_eq!(blocks(&a, &id), [para("x", "eins")]);
    arrives(&a, &mut b);
    assert_eq!(blocks(&b, &id), [para("x", "eins")]);
}

#[test]
fn restoring_an_old_version_keeps_the_conflict() {
    let (_d, mut a, mut b, id) = text_conflict();
    a.save_document(&id, &[para("x", "Zwischenstand")], T0 + 4 * MIN)
        .unwrap();
    a.save_document(&id, &[para("x", "Endstand")], T0 + 5 * MIN)
        .unwrap();
    let others = only(&a).other_uids;
    let old = a
        .block_history(&id, "x")
        .unwrap()
        .into_iter()
        .find(|v| v.block.as_ref() == Some(&para("x", "Zwischenstand")))
        .unwrap();
    a.restore_block(&id, old.version_id, T0 + 6 * MIN).unwrap();
    assert_eq!(blocks(&a, &id), [para("x", "Zwischenstand")]);
    assert_eq!(only(&a).other_uids, others);
    arrives(&a, &mut b);
}

#[test]
fn deleting_the_block_settles_it() {
    let (_d, mut a, mut b, id) = text_conflict();
    a.save_document(&id, &[para("n", "neu")], T0 + 4 * MIN)
        .unwrap();
    assert!(a.sync_conflicts().unwrap().is_empty());
    arrives(&a, &mut b);
    assert!(b.sync_conflicts().unwrap().is_empty());
    assert_eq!(blocks(&b, &id), [para("n", "neu")]);
}

/// Dort gelöscht, hier bearbeitet: Weiterschreiben beantwortet die Frage nicht.
#[test]
fn typing_on_keeps_a_deleted_conflict() {
    let (_d, mut a, mut b, id) = conflict(
        &[para("x", "eins"), para("y", "zwei")],
        &[para("x", "eins")],
        &[para("x", "eins"), para("y", "zwei B")],
    );
    let before = only(&a);
    assert_eq!(before.kind, "deleted");
    a.save_document(
        &id,
        &[para("x", "eins"), para("y", "zwei B!")],
        T0 + 4 * MIN,
    )
    .unwrap();
    let c = only(&a);
    assert_eq!(
        (c.kind.as_str(), &c.other_uids),
        ("deleted", &before.other_uids)
    );
    arrives(&a, &mut b);
    b.resolve_conflict(&only(&b), &c.other_uids[0], T0 + 5 * MIN)
        .unwrap();
    arrives(&b, &mut a);
    assert_eq!(blocks(&a, &id), [para("x", "eins")]);
}

#[test]
fn choosing_settles_it_after_more_typing() {
    let (_d, mut a, mut b, id) = text_conflict();
    a.save_document(&id, &[para("x", "Variante B!")], T0 + 4 * MIN)
        .unwrap();
    pull(&a, &mut b);
    let c = only(&a);
    a.resolve_conflict(&c, &c.other_uids[0], T0 + 4 * MIN + SEC)
        .unwrap();
    assert!(a.sync_conflicts().unwrap().is_empty());
    arrives(&a, &mut b);
    for s in [&a, &b] {
        assert!(s.sync_conflicts().unwrap().is_empty());
        assert_eq!(blocks(s, &id), [para("x", "Variante A")]);
    }
}

/// Titelkonflikt; `a` hat zusätzlich den Zeitpunkt geändert, `b` gewinnt.
fn title_conflict() -> (TempDir, Store, Store, String) {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[para("x", "eins")], T0 + MIN)
        .unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    a.set_title(&id, "Titel A", T0 + 2 * MIN).unwrap();
    a.set_anchor(&id, T0 - DAY, TZ, T0 + 2 * MIN + SEC).unwrap();
    b.set_title(&id, "Titel B", T0 + 3 * MIN).unwrap();
    pull(&a, &mut b);
    arrives(&b, &mut a);
    (d, a, b, id)
}

#[test]
fn title_conflict_survives_title_anchor_and_trash() {
    let (_d, mut a, mut b, id) = title_conflict();
    let before = only(&a);
    assert_eq!(before.target, "title");
    let m = a.set_title(&id, "Titel B!", T0 + 4 * MIN).unwrap();
    assert_eq!((m.title.as_str(), m.anchor_at), ("Titel B!", T0 - DAY));
    assert_ne!(only(&a).winner_uid, before.winner_uid);
    arrives(&a, &mut b);
    let m = a.set_title(&id, "Titel B!!", T0 + 4 * MIN + SEC).unwrap();
    assert_eq!(m, a.get_meta(&id).unwrap());
    arrives(&a, &mut b);
    let m = b.set_anchor(&id, T0 - 2 * DAY, TZ, T0 + 5 * MIN).unwrap();
    assert_eq!(m.anchor_at, T0 - 2 * DAY);
    assert_eq!(only(&b).other_uids, before.other_uids);
    arrives(&b, &mut a);
    a.set_kind(&id, DocumentKind::Topic, T0 + 6 * MIN).unwrap();
    assert_eq!(only(&a).other_uids, before.other_uids);
    arrives(&a, &mut b);
    assert!(a.trash(&id, T0 + 7 * MIN).unwrap().deleted_at.is_some());
    assert_eq!(only(&a).other_uids, before.other_uids);
    arrives(&a, &mut b);
    assert!(b.get_meta(&id).unwrap().deleted_at.is_some());
    let m = b.restore(&id, T0 + 8 * MIN).unwrap();
    assert_eq!((m.deleted_at, m.title.as_str()), (None, "Titel B!!"));
    assert_eq!(only(&b).other_uids, before.other_uids);
    arrives(&b, &mut a);
    assert_eq!(a.get_meta(&id).unwrap(), b.get_meta(&id).unwrap());
}

/// Zeitpunkt der anderen Fassung zurückgestellt: gilt, wie beim Häkchen am Block.
#[test]
fn resetting_the_anchor_of_the_other_variant_holds() {
    let (_d, mut a, mut b, id) = title_conflict();
    let m = a.set_anchor(&id, T0, TZ, T0 + 4 * MIN).unwrap();
    assert_eq!((m.anchor_at, m.title.as_str()), (T0, "Titel B"));
    arrives(&a, &mut b);
    assert_eq!(b.get_meta(&id).unwrap().anchor_at, T0);
}

/// Konflikt am Feld `company`; `a` hat zusätzlich die Notiz geändert, `b` gewinnt.
fn person_conflict() -> (TempDir, Store, Store, Person) {
    let d = tmp();
    let mut a = store_a();
    let data = PersonData {
        first_name: "Erika".into(),
        last_name: "Muster".into(),
        ..PersonData::default()
    };
    let id = a.create_person(&data, T0 + MIN).unwrap().id;
    let mut b = twin(&a, &d.0, "dev-b");
    let mut on_a = data.clone();
    on_a.company = "Firma A".into();
    on_a.note = "Notiz A".into();
    a.update_person(&id, &on_a, T0 + 2 * MIN).unwrap();
    let mut on_b = data;
    on_b.company = "Firma B".into();
    b.update_person(&id, &on_b, T0 + 3 * MIN).unwrap();
    pull(&a, &mut b);
    arrives(&b, &mut a);
    let p = a.get_person(&id).unwrap();
    (d, a, b, p)
}

#[test]
fn person_field_conflict_survives_other_fields() {
    let (_d, mut a, mut b, p) = person_conflict();
    let before = only(&a);
    assert_eq!(before.target, "company");
    let mut data = p.data.clone();
    for (i, job) in ["Leitung", "Leitung Einkauf"].iter().enumerate() {
        data.job_title = (*job).into();
        let saved = a
            .update_person(&p.id, &data, T0 + 4 * MIN + i as i64 * SEC)
            .unwrap();
        assert_eq!(saved.data, data);
        assert_eq!(only(&a).other_uids, before.other_uids);
        arrives(&a, &mut b);
    }
    data.company = "Firma B GmbH".into();
    b.update_person(&p.id, &data, T0 + 5 * MIN).unwrap();
    assert_eq!(only(&b).other_uids, before.other_uids);
    arrives(&b, &mut a);
    b.trash_person(&p.id, T0 + 6 * MIN).unwrap();
    assert_eq!(only(&b).other_uids, before.other_uids);
    arrives(&b, &mut a);
    let back = a.restore_person(&p.id, T0 + 7 * MIN).unwrap();
    assert_eq!((back.deleted_at, back.data), (None, data));
    arrives(&a, &mut b);
    let c = only(&b);
    b.resolve_conflict(&c, &c.other_uids[0], T0 + 8 * MIN)
        .unwrap();
    arrives(&b, &mut a);
    assert!(a.sync_conflicts().unwrap().is_empty());
    assert_eq!(a.get_person(&p.id).unwrap().data.company, "Firma A");
}

/// Die Notiz der anderen Fassung geleert: gilt, wie beim Häkchen am Block.
#[test]
fn clearing_a_person_field_of_the_other_variant_holds() {
    let (_d, mut a, mut b, p) = person_conflict();
    let mut data = p.data.clone();
    assert_eq!(data.note, "Notiz A");
    data.note = String::new();
    let saved = a.update_person(&p.id, &data, T0 + 4 * MIN).unwrap();
    assert_eq!(saved.data, data);
    arrives(&a, &mut b);
    assert_eq!(b.get_person(&p.id).unwrap().data, data);
}
