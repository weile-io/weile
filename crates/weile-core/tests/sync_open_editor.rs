//! Weiterarbeiten mit offenen Konflikten (Sync-Etappe 4): Nur Wählen und Löschen lösen sie auf.

#[path = "property_run/editor.rs"]
mod editor;

use std::path::PathBuf;

use editor::Editor;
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
#[track_caller]
fn only(s: &Store) -> SyncConflict {
    let mut cs = s.sync_conflicts().unwrap();
    assert_eq!(cs.len(), 1, "{cs:?}");
    cs.remove(0)
}

/// Gespeicherte Fassung `uid`.
fn record(s: &Store, uid: &str) -> serde_json::Value {
    let all = s.export_changes(&Default::default(), usize::MAX).unwrap();
    all.entries
        .into_iter()
        .find(|e| e.uid == uid)
        .unwrap()
        .record
}

/// Was der Konflikt neben dem Gewinner zur Wahl stellt: Text eines Blocks, Titel oder Personenfeld.
fn others(s: &Store, c: &SyncConflict) -> Vec<String> {
    let mut all: Vec<String> = c.other_uids.iter().map(|u| value(s, c, u)).collect();
    all.sort();
    all.dedup();
    all
}

fn value(s: &Store, c: &SyncConflict, uid: &str) -> String {
    let r = record(s, uid);
    let parse = |v: &serde_json::Value| match v {
        serde_json::Value::String(t) => serde_json::from_str(t).unwrap(),
        v => v.clone(),
    };
    let v = match c.object_kind.as_str() {
        "block" => parse(&r["content"])[0]["text"].clone(),
        "document" => r["title"].clone(),
        _ => parse(&r["data"])[&c.target].clone(),
    };
    v.as_str().unwrap_or("").to_string()
}

fn blocks(s: &Store, id: &str) -> Vec<Block> {
    s.get_document(id).unwrap().blocks
}

/// Beide Geräte ändern `base` nebenläufig; `b` später, seine Fassung gewinnt.
fn conflict(base: &[Block], on_a: &[Block], on_b: &[Block]) -> (TempDir, Store, Store, String) {
    let (d, mut a, b, id) = conflict_only_on_b(base, on_a, on_b);
    arrives(&b, &mut a);
    (d, a, b, id)
}

/// Wie `conflict`, aber `a` kennt die Fassung von `b` noch nicht.
fn conflict_only_on_b(
    base: &[Block],
    on_a: &[Block],
    on_b: &[Block],
) -> (TempDir, Store, Store, String) {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, base, T0 + MIN).unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    a.save_document(&id, on_a, T0 + 2 * MIN).unwrap();
    b.save_document(&id, on_b, T0 + 3 * MIN).unwrap();
    pull(&a, &mut b);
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

/// Dasselbe Häkchen zurückgenommen: Es fällt in der Fassung, aus der es kam. Der Text bleibt strittig.
#[test]
fn unticking_the_tick_of_the_other_variant_holds() {
    let base = [task("x", "eins", false)];
    let on_a = [task("x", "Variante A", true)];
    let on_b = [task("x", "Variante B", false)];
    let want = [task("x", "Variante B", false)];
    // Aus der Fassung von `a`: hier eigen, dort fremd.
    for on_first in [true, false] {
        let (_d, mut a, mut b, id) = conflict(&base, &on_a, &on_b);
        let (s, t) = if on_first {
            (&mut a, &mut b)
        } else {
            (&mut b, &mut a)
        };
        s.set_task_checked(&id, "x", false, T0 + 3 * MIN + SEC)
            .unwrap();
        assert_eq!(blocks(s, &id), want);
        assert_eq!(others(s, &only(s)), ["Variante A"]);
        arrives(s, t);
        assert_eq!(blocks(t, &id), want);
    }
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
    let (d, mut a, b, id) = title_conflict_only_on_b();
    arrives(&b, &mut a);
    (d, a, b, id)
}

fn title_conflict_only_on_b() -> (TempDir, Store, Store, String) {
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
    // Der Zeitpunkt kam aus der Fassung mit „Titel A“ und wird dort geändert.
    assert_eq!(others(&b, &only(&b)), ["Titel A"]);
    arrives(&b, &mut a);
    let before = only(&a);
    a.set_kind(&id, DocumentKind::Topic, T0 + 6 * MIN).unwrap();
    assert_eq!(only(&a).other_uids, before.other_uids);
    arrives(&a, &mut b);
    assert!(a.trash(&id, T0 + 7 * MIN).unwrap().deleted_at.is_some());
    // Der Papierkorb gilt dem ganzen Dokument: Auch die andere Fassung ist fortgeschrieben.
    assert_eq!(others(&a, &only(&a)), ["Titel A"]);
    arrives(&a, &mut b);
    assert!(b.get_meta(&id).unwrap().deleted_at.is_some());
    let m = b.restore(&id, T0 + 8 * MIN).unwrap();
    assert_eq!((m.deleted_at, m.title.as_str()), (None, "Titel B!!"));
    assert_eq!(others(&b, &only(&b)), ["Titel A"]);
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
    let (d, mut a, b, _) = person_conflict_only_on_b();
    arrives(&b, &mut a);
    let p = a.list_people(None, None).unwrap().remove(0);
    (d, a, b, p)
}

fn person_conflict_only_on_b() -> (TempDir, Store, Store, Person) {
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
    assert_eq!(others(&b, &only(&b)), ["Firma A"]);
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

// ------------------------------------------------------------------ Nur eigene Änderungen
//
// Eine Version neben anderen Köpfen enthält nur, was hier geändert wurde. Übernähme sie auch die
// angezeigten Werte der unterlegenen Fassung, überstimmte sie deren nächste Änderung still.

/// Zwei Eingaben auf `b`: zusammengefasst in die eigene Gewinnerfassung bzw. neue Version und
/// darin zusammengefasst.
const TYPING: [[i64; 2]; 2] = [
    [T0 + 3 * MIN + SEC, T0 + 3 * MIN + 2 * SEC],
    [T0 + 4 * MIN, T0 + 4 * MIN + SEC],
];

fn exchange(a: &mut Store, b: &mut Store) {
    pull(a, b);
    arrives(b, a);
}

/// Wie `task`, mit Textfarbe.
fn colored(s: &str, color: &str) -> Block {
    block("x", "paragraph", json!({ "textColor": color }), s)
}

#[test]
fn a_later_untick_by_the_other_author_counts() {
    for times in TYPING {
        for untick_at in [T0 + 3 * MIN + 30 * SEC, T0 + 5 * MIN] {
            let (_d, mut a, mut b, id) = conflict_only_on_b(
                &[task("x", "eins", false)],
                &[task("x", "Variante A", true)],
                &[task("x", "Variante B", false)],
            );
            for (t, at) in ["Variante B!", "Variante B!!"].iter().zip(times) {
                b.save_document(&id, &[task("x", t, true)], at).unwrap();
                assert_eq!(blocks(&b, &id), [task("x", t, true)]);
                assert_eq!(only(&b).kind, "edit");
            }
            a.set_task_checked(&id, "x", false, untick_at).unwrap();
            exchange(&mut a, &mut b);
            assert_eq!(only(&a).other_uids.len(), 1);
            // Auch wenn später: `a` hat den Text nicht angefasst, der von `b` bleibt der spätere.
            for s in [&a, &b] {
                assert_eq!(blocks(s, &id), [task("x", "Variante B!!", false)]);
            }
        }
    }
}

/// `b` ändert dasselbe Feld selbst und schreibt dann weiter: Seine Änderung bleibt in seiner
/// Fassung und steht gegen die neue von `a` zur Wahl.
#[test]
fn a_field_changed_on_both_sides_stays_a_conflict() {
    for times in TYPING {
        for (a_at, shown) in [(T0 + 3 * MIN + 1, "blue"), (T0 + 5 * MIN, "green")] {
            let (_d, mut a, mut b, id) = conflict_only_on_b(
                &[colored("eins", "default")],
                &[colored("Variante A", "red")],
                &[colored("Variante B", "default")],
            );
            b.save_document(&id, &[colored("Variante B", "blue")], times[0])
                .unwrap();
            b.save_document(&id, &[colored("Variante B!", "blue")], times[1])
                .unwrap();
            let on_b = only(&b).winner_uid;
            a.save_document(&id, &[colored("Variante A", "green")], a_at)
                .unwrap();
            exchange(&mut a, &mut b);
            let c = only(&a);
            assert!(c.winner_uid == on_b || c.other_uids.contains(&on_b));
            for s in [&a, &b] {
                assert_eq!(blocks(s, &id)[0].props["textColor"], shown);
            }
            // Die andere Farbe ist wählbar. Beide Farben ersetzten das Rot in der Fassung von `a`.
            let other = if shown == "blue" { "green" } else { "blue" };
            let mut uids = c.other_uids.iter().chain([&c.winner_uid]);
            let pick = uids
                .find(|u| record(&a, u)["props"].to_string().contains(other))
                .unwrap();
            a.resolve_conflict(&c, pick, T0 + 6 * MIN).unwrap();
            assert_eq!(blocks(&a, &id), [colored("Variante A", other)]);
            arrives(&a, &mut b);
        }
    }
}

#[test]
fn a_later_anchor_by_the_other_author_counts() {
    for times in TYPING {
        let (_d, mut a, mut b, id) = title_conflict_only_on_b();
        for (t, at) in ["Titel B!", "Titel B!!"].iter().zip(times) {
            let m = b.set_title(&id, t, at).unwrap();
            assert_eq!((m.title.as_str(), m.anchor_at), (*t, T0 - DAY));
        }
        // Vor der letzten Eingabe auf `b`, dort noch nicht bekannt.
        a.set_anchor(&id, T0 - 3 * DAY, TZ, T0 + 3 * MIN).unwrap();
        exchange(&mut a, &mut b);
        assert_eq!(only(&a).target, "title");
        for s in [&a, &b] {
            let m = s.get_meta(&id).unwrap();
            assert_eq!((m.title.as_str(), m.anchor_at), ("Titel B!!", T0 - 3 * DAY));
        }
    }
}

/// Auch auf `b` verschoben: Der spätere Zeitpunkt gilt, weiteres Tippen ändert daran nichts.
#[test]
fn an_anchor_moved_on_both_sides_follows_the_later_one() {
    for times in TYPING {
        for (a_at, shown) in [(T0 + 3 * MIN, 4), (T0 + 5 * MIN, 3)] {
            let (_d, mut a, mut b, id) = title_conflict_only_on_b();
            b.set_anchor(&id, T0 - 4 * DAY, TZ, times[0]).unwrap();
            b.set_title(&id, "Titel B!", times[1]).unwrap();
            a.set_anchor(&id, T0 - 3 * DAY, TZ, a_at).unwrap();
            exchange(&mut a, &mut b);
            only(&a);
            for s in [&a, &b] {
                assert_eq!(s.get_meta(&id).unwrap().anchor_at, T0 - shown * DAY);
            }
        }
    }
}

/// Um den Zeitpunkt streiten Fassungen ohne Konfliktzeile. Gewinnt ihn ein drittes Gerät, lässt
/// eine Eingabe im Titel ihn stehen, beendet den Titelkonflikt nicht und überstimmt auch dessen
/// nächste Änderung nicht.
#[test]
fn an_anchor_won_by_a_third_device_stays_its_own() {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[para("x", "eins")], T0 + MIN)
        .unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    a.set_title(&id, "Titel A", T0 + 2 * MIN).unwrap();
    b.set_title(&id, "Titel B", T0 + 3 * MIN).unwrap();
    b.set_anchor(&id, T0 - DAY, TZ, T0 + 3 * MIN + SEC).unwrap();
    c.set_anchor(&id, T0 - 2 * DAY, TZ, T0 + 4 * MIN).unwrap();
    pull(&a, &mut b);
    pull(&c, &mut b);
    let m = b.set_title(&id, "Titel B!", T0 + 6 * MIN).unwrap();
    assert_eq!((m.title.as_str(), m.anchor_at), ("Titel B!", T0 - 2 * DAY));
    only(&b);
    c.set_anchor(&id, T0 - 3 * DAY, TZ, T0 + 5 * MIN).unwrap();
    pull(&b, &mut a);
    pull(&c, &mut b);
    pull(&c, &mut a);
    arrives(&b, &mut a);
    arrives(&b, &mut c);
    only(&b);
    let m = b.get_meta(&id).unwrap();
    assert_eq!((m.title.as_str(), m.anchor_at), ("Titel B!", T0 - 3 * DAY));
}

#[test]
fn a_later_person_field_by_the_other_author_counts() {
    for times in TYPING {
        let (_d, mut a, mut b, p) = person_conflict_only_on_b();
        let mut on_b = b.get_person(&p.id).unwrap().data;
        assert_eq!(on_b.note, "Notiz A");
        for (job, at) in ["Leitung", "Leitung Einkauf"].iter().zip(times) {
            on_b.job_title = (*job).into();
            assert_eq!(b.update_person(&p.id, &on_b, at).unwrap().data, on_b);
        }
        let mut on_a = a.get_person(&p.id).unwrap().data;
        on_a.note = "Notiz A, neu".into();
        a.update_person(&p.id, &on_a, T0 + 3 * MIN).unwrap();
        exchange(&mut a, &mut b);
        assert_eq!(only(&a).target, "company");
        on_b.note = "Notiz A, neu".into();
        for s in [&a, &b] {
            assert_eq!(s.get_person(&p.id).unwrap().data, on_b);
        }
    }
}

#[test]
fn a_person_field_changed_on_both_sides_becomes_a_conflict() {
    for times in TYPING {
        let (_d, mut a, mut b, p) = person_conflict_only_on_b();
        let mut on_b = b.get_person(&p.id).unwrap().data;
        on_b.note = "Notiz B".into();
        b.update_person(&p.id, &on_b, times[0]).unwrap();
        on_b.job_title = "Leitung".into();
        b.update_person(&p.id, &on_b, times[1]).unwrap();
        let mut on_a = a.get_person(&p.id).unwrap().data;
        on_a.note = "Notiz A, neu".into();
        a.update_person(&p.id, &on_a, T0 + 3 * MIN).unwrap();
        exchange(&mut a, &mut b);
        let targets: Vec<String> = a
            .sync_conflicts()
            .unwrap()
            .into_iter()
            .map(|c| c.target)
            .collect();
        assert_eq!(targets, ["company", "note"]);
        assert_eq!(a.get_person(&p.id).unwrap().data, on_b);
    }
}

/// Unverändert gespeichert: keine neue Fassung, auch nicht neben anderen Köpfen.
#[test]
fn saving_without_a_change_writes_no_version() {
    let (_d, mut a, _b, id) = conflict(
        &[task("x", "eins", false)],
        &[task("x", "Variante A", true)],
        &[task("x", "Variante B", false)],
    );
    let before = a.version_vector().unwrap();
    let shown = blocks(&a, &id);
    a.save_document(&id, &shown, T0 + 4 * MIN).unwrap();
    assert_eq!(a.version_vector().unwrap(), before);

    let (_d, mut a, _b, id) = title_conflict();
    let before = a.version_vector().unwrap();
    let m = a.get_meta(&id).unwrap();
    a.set_title(&id, &m.title, T0 + 4 * MIN).unwrap();
    a.set_anchor(&id, m.anchor_at, &m.anchor_tz, T0 + 4 * MIN)
        .unwrap();
    a.restore(&id, T0 + 4 * MIN).unwrap();
    assert_eq!(a.version_vector().unwrap(), before);
    assert_eq!(a.get_meta(&id).unwrap(), m);

    let (_d, mut a, _b, p) = person_conflict();
    let before = a.version_vector().unwrap();
    a.update_person(&p.id, &p.data, T0 + 4 * MIN).unwrap();
    a.restore_person(&p.id, T0 + 4 * MIN).unwrap();
    assert_eq!(a.version_vector().unwrap(), before);
}

// ------------------------------------------------------------------ Herkunft der Werte
//
// Ein Wert, den eine Version nur mitschreibt, überstimmt keine Änderung eines anderen Geräts.

/// Zeitpunkte einer Eingabe auf `a`: vor, zwischen und nach denen aus `TYPING`.
const ON_A: [i64; 3] = [T0 + 3 * MIN + 1, T0 + 3 * MIN + SEC + 1, T0 + 5 * MIN];

/// `n` Geräte mit demselben Dokument (ein Block `x`).
fn devices(n: usize) -> (TempDir, Vec<Store>, String) {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[task("x", "eins", false)], T0 + MIN)
        .unwrap();
    let mut all = vec![];
    for name in ["dev-b", "dev-c"].iter().take(n - 1) {
        all.push(twin(&a, &d.0, name));
    }
    all.insert(0, a);
    (d, all, id)
}

/// Alle tauschen mit allen aus; danach zeigen alle dasselbe.
fn exchange_all(all: &mut [Store]) {
    for _ in 0..2 {
        for i in 0..all.len() {
            for j in 0..all.len() {
                if i != j {
                    let pkg = all[i]
                        .export_changes(&all[j].version_vector().unwrap(), usize::MAX)
                        .unwrap();
                    all[j].import_changes(&pkg, T0 + 10 * DAY).unwrap();
                }
            }
        }
    }
    for s in &all[1..] {
        assert_eq!(s.sync_digest().unwrap(), all[0].sync_digest().unwrap());
        assert_eq!(
            s.sync_conflicts().unwrap(),
            all[0].sync_conflicts().unwrap()
        );
    }
}

fn days(s: &Store, id: &str) -> i64 {
    (s.get_meta(id).unwrap().anchor_at - T0) / DAY
}

/// T1: Das Häkchen stammt von `b`; `a` kennt es, nimmt es zurück, `b` schreibt weiter.
#[test]
fn unticking_the_winner_holds_against_typing() {
    for times in TYPING {
        for at in ON_A {
            let (_d, mut a, mut b, id) = conflict(
                &[task("x", "eins", false)],
                &[task("x", "Variante A", false)],
                &[task("x", "Variante B", true)],
            );
            let others = only(&a).other_uids;
            a.set_task_checked(&id, "x", false, at).unwrap();
            for (t, at) in ["Variante B!", "Variante B!!"].iter().zip(times) {
                b.save_document(&id, &[task("x", t, true)], at).unwrap();
            }
            exchange(&mut a, &mut b);
            for s in [&a, &b] {
                assert_eq!(blocks(s, &id), [task("x", "Variante B!!", false)]);
                assert!(only(s).other_uids.contains(&others[0]));
            }
        }
    }
}

/// T2: wie T1 mit Titel und Zeitpunkt.
#[test]
fn moving_the_winners_anchor_holds_against_typing_the_title() {
    for times in TYPING {
        for at in ON_A {
            let (_d, mut all, id) = devices(2);
            all[0].set_title(&id, "Titel A", T0 + 2 * MIN).unwrap();
            all[1]
                .set_title(&id, "Titel B", T0 + 3 * MIN - SEC)
                .unwrap();
            all[1].set_anchor(&id, T0 - DAY, TZ, T0 + 3 * MIN).unwrap();
            exchange_all(&mut all);
            let others = only(&all[0]).other_uids;
            all[0].set_anchor(&id, T0 - 3 * DAY, TZ, at).unwrap();
            for (t, at) in ["Titel B!", "Titel B!!"].iter().zip(times) {
                all[1].set_title(&id, t, at).unwrap();
            }
            exchange_all(&mut all);
            let m = all[0].get_meta(&id).unwrap();
            assert_eq!((m.title.as_str(), days(&all[0], &id)), ("Titel B!!", -3));
            assert!(only(&all[0]).other_uids.contains(&others[0]));
        }
    }
}

/// T3: `a` legt in den Papierkorb und holt zurück, `b` hat nur den Papierkorb gesehen.
#[test]
fn restoring_holds_against_a_title_typed_in_the_trash() {
    for times in TYPING {
        for at in ON_A {
            let (_d, mut a, mut b, id) = title_conflict();
            a.trash(&id, T0 + 3 * MIN).unwrap();
            arrives(&a, &mut b);
            a.restore(&id, at).unwrap();
            for (t, at) in ["Titel B!", "Titel B!!"].iter().zip(times) {
                b.set_title(&id, t, at).unwrap();
            }
            exchange(&mut a, &mut b);
            for s in [&a, &b] {
                let m = s.get_meta(&id).unwrap();
                assert_eq!((m.title.as_str(), m.deleted_at), ("Titel B!!", None));
                only(s);
            }
        }
    }
}

/// T4: Drei Geräte; `a` wählt einen Titel, `b` tippt darin weiter, den Zeitpunkt hatte `c` verschoben.
#[test]
fn an_anchor_everyone_saw_survives_choosing_and_typing() {
    for times in TYPING {
        for at in ON_A {
            for pick_winner in [false, true] {
                let (_d, mut all, id) = devices(3);
                all[0].set_title(&id, "Titel A", T0 + 2 * MIN).unwrap();
                all[1].set_title(&id, "Titel B", T0 + 3 * MIN - 2).unwrap();
                all[1]
                    .set_anchor(&id, T0 - DAY, TZ, T0 + 3 * MIN - 1)
                    .unwrap();
                exchange_all(&mut all);
                all[2]
                    .set_anchor(&id, T0 - 2 * DAY, TZ, T0 + 3 * MIN)
                    .unwrap();
                exchange_all(&mut all);
                let c = only(&all[0]);
                let pick = if pick_winner {
                    &c.winner_uid
                } else {
                    &c.other_uids[0]
                };
                all[0].resolve_conflict(&c, pick, at).unwrap();
                for (t, at) in ["Titel B!", "Titel B!!"].iter().zip(times) {
                    all[1].set_title(&id, t, at).unwrap();
                }
                exchange_all(&mut all);
                assert_eq!(days(&all[0], &id), -2);
                only(&all[0]);
            }
        }
    }
}

/// Um den Zeitpunkt streiten zwei Fassungen ohne Konfliktzeile. Ein Titel auf `a` ändert ihn nicht.
#[test]
fn an_unrelated_edit_does_not_vote_on_a_contested_anchor() {
    let (_d, mut all, id) = devices(2);
    all[0].set_anchor(&id, T0 - DAY, TZ, T0 + 2 * MIN).unwrap();
    all[1]
        .set_anchor(&id, T0 - 2 * DAY, TZ, T0 + 3 * MIN)
        .unwrap();
    exchange_all(&mut all);
    all[1]
        .set_anchor(&id, T0 - 3 * DAY, TZ, T0 + 4 * MIN)
        .unwrap();
    all[0].set_title(&id, "Titel", T0 + 5 * MIN).unwrap();
    exchange_all(&mut all);
    assert_eq!(days(&all[0], &id), -3);
    assert_eq!(all[1].get_meta(&id).unwrap().title, "Titel");
}

/// Ohne offenen Konflikt: Zeitpunkt, dann gleich der Titel auf demselben Gerät.
#[test]
fn typing_a_title_right_after_moving_does_not_move_again() {
    let (_d, mut all, id) = devices(2);
    all[1].set_anchor(&id, T0 - DAY, TZ, T0 + 3 * MIN).unwrap();
    exchange_all(&mut all);
    all[0]
        .set_anchor(&id, T0 - 3 * DAY, TZ, T0 + 3 * MIN + SEC)
        .unwrap();
    all[1]
        .set_title(&id, "Titel", T0 + 3 * MIN + 2 * SEC)
        .unwrap();
    exchange_all(&mut all);
    assert_eq!(days(&all[0], &id), -3);
}

/// Rückgängig gemacht heißt neu eingegeben: Beide Texte stehen zur Wahl, keiner geht still verloren.
#[test]
fn deleting_and_undoing_keeps_the_others_text() {
    let (_d, mut all, id) = devices(2);
    all[1]
        .save_document(&id, &[task("x", "neu", false)], T0 + 2 * MIN)
        .unwrap();
    all[0].save_document(&id, &[], T0 + 3 * MIN).unwrap();
    all[0]
        .save_document(&id, &[task("x", "eins", false)], T0 + 4 * MIN)
        .unwrap();
    exchange_all(&mut all);
    assert_eq!(blocks(&all[0], &id), [task("x", "eins", false)]);
    assert_eq!(others(&all[0], &only(&all[0])), ["neu"]);
}

/// Gleich zurückgenommen: Die Rücknahme gilt, auch wenn `b` den Text schon hatte und dann nur abhakt.
#[test]
fn undoing_within_the_window_holds() {
    let (_d, mut all, id) = devices(2);
    all[0]
        .save_document(&id, &[task("x", "neu", false)], T0 + 5 * MIN)
        .unwrap();
    exchange_all(&mut all);
    all[0]
        .save_document(&id, &[task("x", "eins", false)], T0 + 5 * MIN + SEC)
        .unwrap();
    all[1]
        .set_task_checked(&id, "x", true, T0 + 5 * MIN + 2 * SEC)
        .unwrap();
    exchange_all(&mut all);
    assert_eq!(blocks(&all[0], &id), [task("x", "eins", true)]);
    assert!(all[0].sync_conflicts().unwrap().is_empty());
}

/// Wählen ändert nur die strittige Stelle; das Häkchen des anderen Geräts gilt.
#[test]
fn choosing_keeps_a_concurrent_change_of_another_field() {
    for pick_winner in [false, true] {
        for at in ON_A {
            let (_d, mut a, mut b, id) = conflict(
                &[task("x", "eins", false)],
                &[task("x", "Variante A", false)],
                &[task("x", "Variante B", false)],
            );
            b.set_task_checked(&id, "x", true, T0 + 4 * MIN).unwrap();
            let c = only(&a);
            let (pick, text) = if pick_winner {
                (&c.winner_uid, "Variante B")
            } else {
                (&c.other_uids[0], "Variante A")
            };
            a.resolve_conflict(&c, pick, at).unwrap();
            exchange(&mut a, &mut b);
            for s in [&a, &b] {
                assert_eq!(blocks(s, &id), [task("x", text, true)]);
                assert!(s.sync_conflicts().unwrap().is_empty());
            }
        }
    }
}

/// `c` arbeitet an einem anderen Feld einer unberührten Kopie weiter: Die Wahl bleibt getroffen, auch
/// wenn sie den schon geltenden Wert bestätigt.
#[test]
fn a_choice_does_not_come_back_with_an_untouched_copy() {
    for from in [0, 1] {
        for pick_winner in [false, true] {
            let (_d, mut all, id) = devices(3);
            for (i, t) in ["A", "B"].iter().enumerate() {
                all[i]
                    .save_document(&id, &[task("x", t, false)], T0 + (2 + i as i64) * MIN)
                    .unwrap();
            }
            // `c` kennt nur eine der beiden Fassungen und hakt ab, später als die Wahl.
            let (from, c) = if from == 0 {
                let (l, r) = all.split_at_mut(2);
                (&l[0], &mut r[0])
            } else {
                let (l, r) = all.split_at_mut(2);
                (&l[1], &mut r[0])
            };
            pull(from, c);
            c.set_task_checked(&id, "x", true, T0 + 9 * MIN).unwrap();
            let (l, r) = all.split_at_mut(1);
            pull(&r[0], &mut l[0]);
            let c = only(&all[0]);
            let (pick, text) = if pick_winner {
                (&c.winner_uid, "B")
            } else {
                (&c.other_uids[0], "A")
            };
            all[0].resolve_conflict(&c, pick, T0 + 5 * MIN).unwrap();
            exchange_all(&mut all);
            assert_eq!(blocks(&all[0], &id), [task("x", text, true)]);
            assert!(all[0].sync_conflicts().unwrap().is_empty());
        }
    }
}

/// Beide ändern gleich, ein Gerät nimmt es zurück: strittig, solange es die andere Änderung nicht
/// kannte, sonst gilt die Rücknahme.
#[test]
fn an_equal_change_undone_on_one_side_is_never_silent() {
    for undo_at in [T0 + 2 * MIN + SEC, T0 + 6 * MIN] {
        for seen in [false, true] {
            let (_d, mut all, id) = devices(2);
            for (i, s) in all.iter_mut().enumerate() {
                s.save_document(&id, &[task("x", "neu", false)], T0 + (2 + i as i64) * MIN)
                    .unwrap();
            }
            if seen {
                exchange_all(&mut all);
                assert!(all[0].sync_conflicts().unwrap().is_empty());
            }
            all[0]
                .save_document(&id, &[task("x", "eins", false)], undo_at)
                .unwrap();
            exchange_all(&mut all);
            if seen {
                assert_eq!(blocks(&all[0], &id), [task("x", "eins", false)]);
                assert!(all[0].sync_conflicts().unwrap().is_empty());
            } else {
                assert_eq!(only(&all[0]).other_uids.len(), 1);
            }
        }
    }
}

/// Beide legten in den Papierkorb, der Titel ist strittig. `b` holt zurück, `a` verschiebt ungesehen.
#[test]
fn restoring_survives_an_anchor_moved_in_the_trash() {
    let (_d, mut all, id) = devices(2);
    all[0].trash(&id, T0 + 2 * MIN).unwrap();
    all[1].set_title(&id, "Titel B", T0 + 3 * MIN).unwrap();
    all[0].set_title(&id, "Titel A", T0 + 4 * MIN).unwrap();
    all[1].trash(&id, T0 + 5 * MIN).unwrap();
    exchange_all(&mut all);
    only(&all[0]);
    all[1].restore(&id, T0 + 6 * MIN).unwrap();
    all[0].set_anchor(&id, T0 - DAY, TZ, T0 + 7 * MIN).unwrap();
    exchange_all(&mut all);
    let m = all[0].get_meta(&id).unwrap();
    assert_eq!((m.deleted_at, days(&all[0], &id)), (None, -1));
}

/// Eine veraltete Kopie des Textes kann gelten, aber nie ohne Konflikt.
#[test]
fn an_outdated_copy_is_always_marked() {
    for at in [T0 + 4 * MIN + 1, T0 + 5 * MIN] {
        let (_d, mut all, id) = devices(2);
        all[1]
            .save_document(&id, &[task("x", "B", false)], T0 + 4 * MIN)
            .unwrap();
        exchange_all(&mut all);
        all[0].set_task_checked(&id, "x", true, at).unwrap();
        all[1]
            .save_document(&id, &[task("x", "B!", false)], T0 + 4 * MIN + SEC)
            .unwrap();
        exchange_all(&mut all);
        only(&all[0]);
        assert_eq!(blocks(&all[0], &id)[0].props, json!({ "checked": true }));
    }
}

/// Fassungen je Block bei „abhaken, gleich danach tippen“: gekoppelt getrennt, sonst wie immer eine.
#[test]
fn only_paired_devices_split_versions_by_field() {
    for paired in [false, true] {
        let mut s = Store::open_in_memory()
            .unwrap()
            .with_device("dev-a")
            .unwrap();
        s.ensure_library_id().unwrap();
        if paired {
            pair_with_someone(&mut s);
        }
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[task("x", "eins", false)], T0 + MIN)
            .unwrap();
        for (i, (t, done)) in [("eins", true), ("zwei", true), ("drei", true)]
            .into_iter()
            .enumerate()
        {
            s.save_document(&id, &[task("x", t, done)], T0 + 5 * MIN + i as i64 * SEC)
                .unwrap();
        }
        let versions = s.block_history(&id, "x").unwrap().len();
        assert_eq!(versions, if paired { 3 } else { 2 });
    }
}

// ------------------------------------------------------------------ Nur, worum es geht
//
// Eine Bearbeitung löst die Köpfe mit den angezeigten Werten der geänderten Felder ab, eine Wahl nur
// die Stelle, die sie entscheidet.

/// Eine Person auf zwei Geräten; `on_a` und `on_b` ändern sie nebenläufig, `b` später.
fn person_on_two(
    on_a: impl Fn(&mut PersonData),
    on_b: impl Fn(&mut PersonData),
) -> (TempDir, Store, Store, String) {
    let d = tmp();
    let mut a = store_a();
    let mut data = PersonData {
        last_name: "Muster".into(),
        ..PersonData::default()
    };
    let id = a.create_person(&data, T0 + MIN).unwrap().id;
    let mut b = twin(&a, &d.0, "dev-b");
    let mut other = data.clone();
    on_a(&mut data);
    a.update_person(&id, &data, T0 + 2 * MIN).unwrap();
    on_b(&mut other);
    b.update_person(&id, &other, T0 + 3 * MIN).unwrap();
    exchange(&mut a, &mut b);
    (d, a, b, id)
}

fn row(s: &Store, target: &str) -> Option<SyncConflict> {
    let all = s.sync_conflicts().unwrap();
    all.into_iter().find(|c| c.target == target)
}

/// Schickt die neuen Fassungen von `from` einzeln an `to` und prüft nach jeder.
fn trickle(from: &Store, to: &mut Store, check: impl Fn(&Store)) {
    loop {
        let known = to.version_vector().unwrap();
        if known == from.version_vector().unwrap() {
            break;
        }
        let pkg = from.export_changes(&known, 1).unwrap();
        to.import_changes(&pkg, T0 + 10 * DAY).unwrap();
        check(to);
    }
    arrives(from, to);
}

#[test]
fn choosing_a_person_field_leaves_the_others_open() {
    for pick_winner in [false, true] {
        let (_d, mut a, mut b, id) = person_on_two(
            |p| (p.note, p.company) = ("nA".into(), "cA".into()),
            |p| (p.note, p.company) = ("nB".into(), "cB".into()),
        );
        let c = row(&a, "note").unwrap();
        let (pick, want) = if pick_winner {
            (&c.winner_uid, "nB")
        } else {
            (&c.other_uids[0], "nA")
        };
        a.resolve_conflict(&c, pick, T0 + 4 * MIN).unwrap();
        arrives(&a, &mut b);
        let c = only(&b);
        assert_eq!(
            (c.target.as_str(), others(&b, &c)),
            ("company", vec!["cA".into()])
        );
        let p = b.get_person(&id).unwrap().data;
        assert_eq!((p.note.as_str(), p.company.as_str()), (want, "cB"));
        // Beide Köpfe tragen jetzt den gewählten Wert: Weiterschreiben löst ihn in beiden ab.
        for (i, t) in ["n!", "n!!"].iter().enumerate() {
            let mut p = b.get_person(&id).unwrap().data;
            p.note = (*t).into();
            assert_eq!(
                b.update_person(&id, &p, T0 + 5 * MIN + i as i64 * SEC)
                    .unwrap()
                    .data,
                p
            );
            assert_eq!(only(&b).target, "company");
            arrives(&b, &mut a);
        }
        let c = only(&a);
        a.resolve_conflict(&c, &c.other_uids[0], T0 + 6 * MIN)
            .unwrap();
        arrives(&a, &mut b);
        assert!(b.sync_conflicts().unwrap().is_empty());
        let p = b.get_person(&id).unwrap().data;
        assert_eq!((p.note.as_str(), p.company.as_str()), ("n!!", "cA"));
        // Ohne offenen Konflikt fasst die nächste Bearbeitung die Köpfe zusammen.
        b.update_person(
            &id,
            &PersonData {
                note: "Ende".into(),
                ..p
            },
            T0 + 7 * MIN,
        )
        .unwrap();
        arrives(&b, &mut a);
        assert_eq!(a.get_person(&id).unwrap().data.company, "cA");
    }
}

/// Die Wahl eines Titels lässt den Zeitpunkt, wie er ist, auch gegen eine gleichzeitige Änderung.
#[test]
fn choosing_a_title_touches_nothing_else() {
    for pick_winner in [false, true] {
        let (_d, mut a, mut b, id) = title_conflict();
        b.set_anchor(&id, T0 - 5 * DAY, TZ, T0 + 4 * MIN).unwrap();
        let c = only(&a);
        let (pick, want) = if pick_winner {
            (&c.winner_uid, "Titel B")
        } else {
            (&c.other_uids[0], "Titel A")
        };
        a.resolve_conflict(&c, pick, T0 + 5 * MIN).unwrap();
        assert_eq!(days(&a, &id), -1);
        exchange(&mut a, &mut b);
        assert!(a.sync_conflicts().unwrap().is_empty());
        assert_eq!(
            (a.get_meta(&id).unwrap().title.as_str(), days(&a, &id)),
            (want, -5)
        );
    }
}

/// Text und Farbe strittig: Der geltende Text ist von `b`, die geltende Farbe (Rot) von `a`.
fn text_and_color() -> (TempDir, Store, Store, String) {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[colored("eins", "default")], T0 + MIN)
        .unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    let save = |s: &mut Store, t: &str, color: &str, at: i64| {
        s.save_document(&id, &[colored(t, color)], T0 + at * MIN)
            .unwrap();
    };
    save(&mut a, "Variante A", "default", 2);
    save(&mut b, "eins", "blue", 3);
    save(&mut b, "Variante B", "blue", 4);
    save(&mut a, "Variante A", "red", 5);
    exchange(&mut a, &mut b);
    assert_eq!(blocks(&a, &id), [colored("Variante B", "red")]);
    (d, a, b, id)
}

#[test]
fn typing_replaces_only_the_shown_text() {
    let (_d, mut a, mut b, id) = text_and_color();
    for (i, t) in ["Variante B!", "Variante B!!"].iter().enumerate() {
        a.save_document(&id, &[colored(t, "red")], T0 + 6 * MIN + i as i64 * SEC)
            .unwrap();
        assert_eq!(blocks(&a, &id), [colored(t, "red")]);
        arrives(&a, &mut b);
        let c = only(&a);
        let mut texts = others(&a, &c);
        texts.push(value(&a, &c, &c.winner_uid));
        texts.sort();
        assert_eq!(texts, ["Variante A", t]);
    }
    // Das zweite Mal zusammengefasst.
    assert_eq!(a.block_history(&id, "x").unwrap().len(), 6);
}

/// Ein Speichern ändert Text und Farbe, die aus verschiedenen Fassungen kommen: je eine Version.
/// Kommt erst die eine an, geht nichts verloren.
#[test]
fn one_save_may_replace_two_variants() {
    let (_d, mut a, mut b, id) = text_and_color();
    let before = a.block_history(&id, "x").unwrap().len();
    for i in 0..2 {
        let want = [colored(&format!("neu {i}"), ["green", "pink"][i])];
        a.save_document(&id, &want, T0 + 6 * MIN + i as i64 * SEC)
            .unwrap();
        assert_eq!(blocks(&a, &id), want);
        assert_eq!(a.block_history(&id, "x").unwrap().len(), before + 2);
        trickle(&a, &mut b, |b| {
            assert_eq!(b.sync_conflicts().unwrap().len(), 1)
        });
        assert_eq!(blocks(&b, &id), want);
    }
    let c = only(&a);
    let mut texts = others(&a, &c);
    texts.push(value(&a, &c, &c.winner_uid));
    assert!(texts.contains(&"Variante A".to_string()), "{texts:?}");
}

#[test]
fn typing_replaces_only_the_shown_person_field() {
    let d = tmp();
    let mut a = store_a();
    let data = PersonData {
        last_name: "Muster".into(),
        ..PersonData::default()
    };
    let id = a.create_person(&data, T0 + MIN).unwrap().id;
    let mut b = twin(&a, &d.0, "dev-b");
    let with = |note: &str, company: &str| PersonData {
        note: note.into(),
        company: company.into(),
        ..data.clone()
    };
    a.update_person(&id, &with("nA", ""), T0 + 2 * MIN).unwrap();
    b.update_person(&id, &with("", "cB"), T0 + 3 * MIN).unwrap();
    b.update_person(&id, &with("nB", "cB"), T0 + 4 * MIN)
        .unwrap();
    a.update_person(&id, &with("nA", "cA"), T0 + 5 * MIN)
        .unwrap();
    exchange(&mut a, &mut b);
    let mut p = a.get_person(&id).unwrap().data;
    assert_eq!((p.note.as_str(), p.company.as_str()), ("nB", "cA"));
    p.note = "nB!".into();
    assert_eq!(a.update_person(&id, &p, T0 + 6 * MIN).unwrap().data, p);
    arrives(&a, &mut b);
    assert_eq!(others(&b, &row(&b, "note").unwrap()), ["nA"]);
    assert_eq!(others(&b, &row(&b, "company").unwrap()), ["cB"]);
}

/// Ein unstrittiger Wert aus der unterlegenen Fassung: Darüberzuschreiben ist kein Konflikt mit sich selbst.
#[test]
fn typing_over_an_uncontested_value_of_the_other_variant_is_no_conflict() {
    let (_d, mut a, mut b, p) = person_conflict();
    let mut data = p.data.clone();
    assert_eq!(data.note, "Notiz A");
    for (i, t) in ["Notiz!", "Notiz!!"].iter().enumerate() {
        data.note = (*t).into();
        let at = T0 + 4 * MIN + i as i64 * SEC;
        assert_eq!(b.update_person(&p.id, &data, at).unwrap().data, data);
        assert_eq!(only(&b).target, "company");
        arrives(&b, &mut a);
    }
}

/// Dort gelöscht, hier von beiden verschieden weitergeschrieben: „Behalten“ hebt nur das Löschen auf,
/// danach stehen beide Texte zur Wahl.
#[test]
fn keeping_a_deleted_block_leaves_both_texts() {
    // Mit und ohne Eingabe vor dem Löschen, die `b` nicht kannte.
    for typed_before in [false, true] {
        for late_delete in [false, true] {
            let d = tmp();
            let mut a = store_a();
            let id = a.create_document(T0, TZ, None).unwrap().id;
            let y = para("y", "y");
            let save = |s: &mut Store, t: Option<&str>, at: i64| {
                let mut blocks = vec![y.clone()];
                blocks.extend(t.map(|t| para("x", t)));
                s.save_document(&id, &blocks, T0 + at * MIN).unwrap();
            };
            save(&mut a, Some("eins"), 1);
            let mut b = twin(&a, &d.0, "dev-b");
            if typed_before {
                save(&mut a, Some("verworfen"), 2);
            }
            save(&mut a, None, 4);
            save(&mut b, Some("B1"), 3);
            exchange(&mut a, &mut b);
            assert_eq!(only(&a).kind, "deleted");
            save(&mut a, Some("B1 von A"), 5);
            save(&mut b, Some("B1 von B"), 6);
            exchange(&mut a, &mut b);
            // „Löschen“ träfe beide: Auch die andere Fassung ist zu sehen, auf jedem Gerät.
            for s in [&a, &b] {
                let v = view(s);
                assert_eq!(v.sides[0].block, Some(para("x", "B1 von B")));
                let more: Vec<_> = v.more.iter().map(|m| (&*m.device, &m.block)).collect();
                assert_eq!(more, [("dev-a", &Some(para("x", "B1 von A")))]);
                assert!(!v.more[0].current);
            }
            let asked = only(&a);
            assert_eq!(asked.kind, "deleted");
            a.resolve_conflict(&asked, &asked.winner_uid, T0 + 7 * MIN)
                .unwrap();
            if late_delete {
                // `b` antwortet gleichzeitig mit „Löschen“: Beide Texte bleiben behaltbar.
                b.resolve_conflict(&asked, &asked.other_uids[0], T0 + 8 * MIN)
                    .unwrap();
                exchange(&mut a, &mut b);
                let asked = only(&b);
                assert_eq!(asked.kind, "deleted");
                b.resolve_conflict(&asked, &asked.winner_uid, T0 + 9 * MIN)
                    .unwrap();
                arrives(&b, &mut a);
            } else {
                trickle(&a, &mut b, |b| {
                    only(b);
                });
            }
            for s in [&a, &b] {
                let c = only(s);
                assert_eq!(
                    (c.kind.as_str(), others(s, &c)),
                    ("edit", vec!["B1 von A".into()])
                );
                assert!(blocks(s, &id).contains(&para("x", "B1 von B")));
            }
            let c = only(&a);
            a.resolve_conflict(&c, &c.other_uids[0], T0 + 10 * MIN)
                .unwrap();
            arrives(&a, &mut b);
            assert!(b.sync_conflicts().unwrap().is_empty());
            assert!(blocks(&b, &id).contains(&para("x", "B1 von A")));
        }
    }
}

/// Der Autor nimmt sein Löschen zurück, während drüben schon „Behalten“ gewählt wurde: Die Antwort galt
/// einem gelöschten Text. Beide stehen zur Wahl.
#[test]
fn undoing_a_deletion_holds_against_an_answer() {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    let y = para("y", "y");
    let save = |s: &mut Store, t: Option<&str>, at: i64| {
        let mut blocks = vec![y.clone()];
        blocks.extend(t.map(|t| para("x", t)));
        s.save_document(&id, &blocks, T0 + at * MIN).unwrap();
    };
    save(&mut a, Some("eins"), 1);
    let mut b = twin(&a, &d.0, "dev-b");
    save(&mut a, Some("Text A"), 2);
    save(&mut a, None, 3);
    save(&mut b, Some("Text B"), 4);
    pull(&a, &mut b);
    let asked = only(&b);
    assert_eq!(asked.kind, "deleted");
    b.resolve_conflict(&asked, &asked.winner_uid, T0 + 5 * MIN)
        .unwrap();
    save(&mut a, Some("Text A"), 6);
    exchange(&mut a, &mut b);
    for s in [&a, &b] {
        let c = only(s);
        let mut texts = others(s, &c);
        texts.push(value(s, &c, &c.winner_uid));
        texts.sort();
        assert_eq!(texts, ["Text A", "Text B"]);
    }
}

/// Beide löschen denselben Block und nehmen es gleichzeitig zurück, jeder mit seinem Text.
#[test]
fn undoing_two_deletions_keeps_both_texts() {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    let y = para("y", "y");
    let save = |s: &mut Store, t: Option<&str>, at: i64| {
        let mut blocks = vec![y.clone()];
        blocks.extend(t.map(|t| para("x", t)));
        s.save_document(&id, &blocks, T0 + at * MIN).unwrap();
    };
    save(&mut a, Some("eins"), 1);
    let mut b = twin(&a, &d.0, "dev-b");
    save(&mut a, Some("Text A"), 2);
    save(&mut a, None, 3);
    save(&mut b, None, 4);
    exchange(&mut a, &mut b);
    save(&mut a, Some("Text A"), 5);
    save(&mut b, Some("eins"), 6);
    exchange(&mut a, &mut b);
    let c = only(&a);
    let mut texts = others(&a, &c);
    texts.push(value(&a, &c, &c.winner_uid));
    texts.sort();
    assert_eq!(texts, ["Text A", "eins"]);
    // Weiterschreiben nach dem Zurücknehmen ist wieder gewöhnlich, auch gegen den, der nicht mitschrieb.
    a.resolve_conflict(&c, &c.winner_uid, T0 + 7 * MIN).unwrap();
    arrives(&a, &mut b);
    save(&mut b, Some("weiter"), 8);
    arrives(&b, &mut a);
    assert!(a.sync_conflicts().unwrap().is_empty());
}

/// Der Papierkorb gilt allen Fassungen. Stünde er nur in der mit dem Titel, müsste `b`, das den Zeitpunkt der
/// anderen verschiebt, ihn neu behaupten und überstimmte das Zurückholen auf `a`.
#[test]
fn restoring_holds_against_an_anchor_in_another_variant() {
    let (_d, mut all, id) = devices(2);
    all[1].set_title(&id, "Titel B", T0 + 2 * MIN).unwrap();
    all[0].set_title(&id, "Titel A", T0 + 3 * MIN).unwrap();
    all[1].set_anchor(&id, T0 - DAY, TZ, T0 + 4 * MIN).unwrap();
    exchange_all(&mut all);
    assert_eq!(others(&all[0], &only(&all[0])), ["Titel B"]);
    all[0].trash(&id, T0 + 5 * MIN).unwrap();
    exchange_all(&mut all);
    all[0].restore(&id, T0 + 6 * MIN).unwrap();
    all[1]
        .set_anchor(&id, T0 - 2 * DAY, TZ, T0 + 7 * MIN)
        .unwrap();
    exchange_all(&mut all);
    let m = all[0].get_meta(&id).unwrap();
    assert_eq!((m.deleted_at, days(&all[0], &id)), (None, -2));
    assert_eq!(others(&all[0], &only(&all[0])), ["Titel B"]);
}

// ------------------------------------------------------------------ Löschungen ohne Ansprüche, Zahl der Köpfe

/// `n` Geräte mit einem Absatz `x` neben `y`; `save` speichert ihn mit Text und Farbe oder ohne ihn.
fn beside_y(n: usize) -> (TempDir, Vec<Store>, String) {
    let (d, mut all, id) = devices(n);
    save_x(&mut all[0], &id, Some(("eins", "default")), 2);
    exchange_all(&mut all);
    (d, all, id)
}

fn save_x(s: &mut Store, id: &str, x: Option<(&str, &str)>, at: i64) {
    let mut blocks = vec![para("y", "y")];
    blocks.extend(x.map(|(t, color)| colored(t, color)));
    s.save_document(id, &blocks, T0 + at * MIN).unwrap();
    assert_eq!(self::blocks(s, id), blocks);
}

/// Text und Farbe von `x`.
fn shown_x(s: &Store, id: &str) -> Option<(String, String)> {
    let b = blocks(s, id).into_iter().find(|b| b.id == "x")?;
    let text = b.content.unwrap()[0]["text"].as_str().unwrap().to_string();
    Some((text, b.props["textColor"].as_str().unwrap().to_string()))
}

fn x(text: &str, color: &str) -> Option<(String, String)> {
    Some((text.into(), color.into()))
}

fn answer_keep(s: &mut Store, at: i64) {
    let asked = only(s);
    assert_eq!(asked.kind, "deleted");
    s.resolve_conflict(&asked, &asked.winner_uid, T0 + at * MIN)
        .unwrap();
}

/// Alle Texte des einzigen Konflikts.
fn texts(s: &Store) -> Vec<String> {
    let c = only(s);
    let mut all = others(s, &c);
    all.push(value(s, &c, &c.winner_uid));
    all.sort();
    all
}

/// Nach „Behalten“ ist nur strittig, was auch ohne das Löschen strittig wäre: Die Wahl des Textes lässt die
/// später gesetzte Farbe stehen.
#[test]
fn a_kept_block_keeps_what_was_not_contested() {
    for deleted in [false, true] {
        let (_d, mut all, id) = beside_y(2);
        if deleted {
            save_x(&mut all[0], &id, None, 3);
        }
        save_x(&mut all[1], &id, Some(("B1", "default")), 4);
        exchange_all(&mut all);
        save_x(&mut all[1], &id, Some(("von B", "default")), 5);
        save_x(&mut all[0], &id, Some(("von A", "red")), 6);
        exchange_all(&mut all);
        if deleted {
            let before = shown_x(&all[0], &id);
            answer_keep(&mut all[0], 7);
            assert_eq!(shown_x(&all[0], &id), before);
            exchange_all(&mut all);
        }
        save_x(&mut all[0], &id, Some(("von A", "blue")), 8);
        exchange_all(&mut all);
        assert_eq!(shown_x(&all[1], &id), x("von A", "blue"));
        let c = only(&all[1]);
        let pick = c
            .other_uids
            .iter()
            .find(|u| value(&all[1], &c, u) == "von B");
        all[1]
            .resolve_conflict(&c, pick.unwrap(), T0 + 9 * MIN)
            .unwrap();
        exchange_all(&mut all);
        assert_eq!(shown_x(&all[0], &id), x("von B", "blue"), "{deleted}");
        assert!(all[0].sync_conflicts().unwrap().is_empty());
    }
}

/// „Löschen“ auf dem einen und „Behalten“ auf dem anderen Gerät, dann doch behalten und weitergeschrieben: Die
/// Löschung kannte beide Texte, ersetzt ist nur der angezeigte.
#[test]
fn typing_after_keeping_leaves_the_other_text() {
    let (_d, mut all, id) = beside_y(2);
    save_x(&mut all[0], &id, None, 3);
    save_x(&mut all[1], &id, Some(("eins!", "default")), 4);
    exchange_all(&mut all);
    save_x(&mut all[0], &id, Some(("von A", "default")), 5);
    save_x(&mut all[1], &id, Some(("von B", "default")), 6);
    exchange_all(&mut all);
    let asked = only(&all[1]);
    all[1]
        .resolve_conflict(&asked, &asked.other_uids[0], T0 + 7 * MIN)
        .unwrap();
    answer_keep(&mut all[0], 8);
    exchange_all(&mut all);
    answer_keep(&mut all[1], 9);
    assert_eq!(shown_x(&all[1], &id), x("von B", "default"));
    save_x(&mut all[1], &id, Some(("von B!", "default")), 10);
    exchange_all(&mut all);
    assert_eq!(texts(&all[0]), ["von A", "von B!"]);
}

/// Rückgängig, wiederholt, rückgängig: Der Text ist neu eingegeben, die Antwort von `b` kannte ihn nicht.
#[test]
fn undoing_twice_holds_against_an_answer() {
    let (_d, mut all, id) = beside_y(2);
    save_x(&mut all[0], &id, Some(("Text A", "default")), 3);
    save_x(&mut all[0], &id, None, 4);
    save_x(&mut all[1], &id, Some(("Text B", "default")), 5);
    let (a, b) = all.split_at_mut(1);
    pull(&a[0], &mut b[0]);
    save_x(&mut all[0], &id, Some(("Text A", "default")), 6);
    save_x(&mut all[0], &id, None, 7);
    save_x(&mut all[0], &id, Some(("Text A", "default")), 8);
    answer_keep(&mut all[1], 9);
    exchange_all(&mut all);
    assert_eq!(texts(&all[0]), ["Text A", "Text B"]);
}

/// Dasselbe, wenn `b` den gelöschten Block neu schreibt, statt zu antworten.
#[test]
fn undoing_twice_holds_against_retyping() {
    let (_d, mut all, id) = beside_y(2);
    save_x(&mut all[0], &id, Some(("Text A", "default")), 3);
    save_x(&mut all[0], &id, None, 4);
    exchange_all(&mut all);
    save_x(&mut all[0], &id, Some(("Text A", "default")), 6);
    save_x(&mut all[0], &id, None, 7);
    save_x(&mut all[0], &id, Some(("Text A", "default")), 8);
    save_x(&mut all[1], &id, Some(("Text B", "default")), 9);
    exchange_all(&mut all);
    assert_eq!(texts(&all[0]), ["Text A", "Text B"]);
}

/// Textkonflikt an `x`, angezeigt „von B“; blau gefärbt hat ihn nur `a`, unstrittig.
fn conflict_beside_y() -> (TempDir, Vec<Store>, String) {
    let (d, mut all, id) = beside_y(2);
    save_x(&mut all[0], &id, Some(("von A", "blue")), 3);
    save_x(&mut all[1], &id, Some(("von B", "default")), 4);
    exchange_all(&mut all);
    assert_eq!(shown_x(&all[0], &id), x("von B", "blue"));
    assert_eq!(texts(&all[0]), ["von A", "von B"]);
    (d, all, id)
}

fn choose_text(s: &mut Store, text: &str, at: i64) {
    let c = only(s);
    let mut uids = c.other_uids.iter().chain([&c.winner_uid]);
    let pick = uids.find(|u| value(s, &c, u) == text).unwrap().clone();
    s.resolve_conflict(&c, &pick, T0 + at * MIN).unwrap();
}

/// Löschen und zurücknehmen auf einem Gerät: Derselbe Konflikt steht wieder da, und die Wahl entscheidet wieder
/// nur den Text.
#[test]
fn undoing_a_deletion_brings_the_conflict_back() {
    for text in ["von A", "von B"] {
        let (_d, mut all, id) = conflict_beside_y();
        let a = &mut all[0];
        save_x(a, &id, None, 5);
        assert!(a.sync_conflicts().unwrap().is_empty());
        save_x(a, &id, Some(("von B", "blue")), 6);
        assert_eq!(texts(a), ["von A", "von B"]);
        choose_text(a, text, 7);
        assert_eq!(shown_x(a, &id), x(text, "blue"));
        assert!(a.sync_conflicts().unwrap().is_empty());
    }
}

/// Auf dem anderen Gerät ebenso, ob es das Löschen dazwischen sah oder nicht, auch nach
/// „rückgängig, wiederholt, rückgängig“.
#[test]
fn an_undone_deletion_brings_the_conflict_back_everywhere() {
    for (rounds, seen) in [(1, false), (1, true), (2, false), (2, true)] {
        let (_d, mut all, id) = conflict_beside_y();
        for round in 0..rounds {
            save_x(&mut all[0], &id, None, 5 + 2 * round);
            if seen {
                exchange_all(&mut all);
                assert_eq!(shown_x(&all[1], &id), None);
            }
            save_x(&mut all[0], &id, Some(("von B", "blue")), 6 + 2 * round);
        }
        exchange_all(&mut all);
        assert_eq!(shown_x(&all[1], &id), x("von B", "blue"));
        assert_eq!(texts(&all[1]), ["von A", "von B"], "{rounds} {seen}");
        choose_text(&mut all[1], "von A", 20);
        exchange_all(&mut all);
        assert_eq!(shown_x(&all[0], &id), x("von A", "blue"));
        assert!(all[0].sync_conflicts().unwrap().is_empty());
    }
}

/// Zugleich umgefärbt ist es eine andere Eingabe: Sie entscheidet wie jedes neue Schreiben.
#[test]
fn undoing_a_deletion_with_a_change_decides() {
    let (_d, mut all, id) = conflict_beside_y();
    save_x(&mut all[0], &id, None, 5);
    save_x(&mut all[0], &id, Some(("von B", "red")), 6);
    exchange_all(&mut all);
    assert_eq!(shown_x(&all[1], &id), x("von B", "red"));
    assert!(all[1].sync_conflicts().unwrap().is_empty());
}

/// Zahl der Köpfe eines Blocks bzw. der Metadaten (`block`: `None`) des Dokuments.
fn head_count(s: &Store, block: Option<&str>) -> usize {
    let kind = block.map_or(ChangeKind::Document, |_| ChangeKind::Block);
    let all: Vec<PackageEntry> = s
        .export_changes(&Default::default(), usize::MAX)
        .unwrap()
        .entries
        .into_iter()
        .filter(|e| e.kind == kind && block.is_none_or(|b| e.record["block_id"] == b))
        .collect();
    let bases: Vec<(String, i64)> = all
        .iter()
        .flat_map(|e| match &e.record["bases"] {
            serde_json::Value::String(s) => serde_json::from_str::<Vec<(String, i64)>>(s).unwrap(),
            v => serde_json::from_value(v.clone()).unwrap(),
        })
        .collect();
    let named = |e: &&PackageEntry| bases.iter().any(|(u, r)| *u == e.uid && *r >= e.rev);
    all.iter().filter(|e| !named(e)).count()
}

/// Köpfe nach jeder von acht Runden, in denen beide Geräte dasselbe tun (`act`: Gerät, Runde, Zeit) und
/// danach tauschen.
fn heads_per_round(
    all: &mut [Store],
    block: Option<&str>,
    act: impl Fn(&mut Store, usize, i64, i64),
) -> Vec<usize> {
    (0..8)
        .map(|round| {
            for (n, s) in all.iter_mut().enumerate() {
                act(s, n, round, T0 + (10 + 2 * round + n as i64) * MIN);
            }
            exchange_all(all);
            head_count(&all[0], block)
        })
        .collect()
}

/// Beide haken in jeder Runde ab, neben einem offenen Textkonflikt: Was gleich aussieht, wird eine Fassung.
#[test]
fn ticking_on_both_sides_adds_no_heads() {
    let (_d, mut all, id) = devices(2);
    for (n, t) in ["Variante A", "Variante B"].iter().enumerate() {
        all[n]
            .save_document(&id, &[task("x", t, false)], T0 + (2 + n as i64) * MIN)
            .unwrap();
    }
    exchange_all(&mut all);
    let heads = heads_per_round(&mut all, Some("x"), |s, _, round, at| {
        s.set_task_checked(&id, "x", round % 2 == 0, at).unwrap();
    });
    assert!(heads.iter().all(|h| *h == heads[0]), "{heads:?}");
    assert_eq!(others(&all[0], &only(&all[0])), ["Variante A"]);
    // Die Wahl löst auch die Köpfe ab, die die Zeile nicht nennt.
    let c = only(&all[0]);
    assert_eq!(c.other_uids.len(), 1);
    let pick = c.other_uids[0].clone();
    all[0].resolve_conflict(&c, &pick, T0 + 60 * MIN).unwrap();
    exchange_all(&mut all);
    assert!(all[1].sync_conflicts().unwrap().is_empty());
    assert_eq!(head_count(&all[1], Some("x")), 1);
}

/// Löschen und zurücknehmen neben einem offenen Konflikt, auf einem oder auf beiden Geräten.
#[test]
fn deleting_and_undoing_adds_no_heads() {
    for both in [false, true] {
        let (_d, mut all, id) = conflict_beside_y();
        let heads = heads_per_round(&mut all, Some("x"), |s, n, _, at| {
            if n == 0 || both {
                let shown = blocks(s, &id);
                s.save_document(&id, &shown[..1], at).unwrap();
                s.save_document(&id, &shown, at + 10 * SEC).unwrap();
            }
        });
        let most = if both { 4 } else { 2 };
        assert!(heads.iter().all(|h| *h == most), "{heads:?}");
        assert_eq!(shown_x(&all[1], &id), x("von B", "blue"));
        assert_eq!(texts(&all[1]), ["von A", "von B"]);
        assert_eq!(only(&all[1]).other_uids.len(), 1);
    }
}

/// Häkchen und Text: Jede Runde bringt zwei neue Texte zur Wahl, mehr nicht.
#[test]
fn ticking_and_typing_on_both_sides_grows_linearly() {
    let (_d, mut all, id) = devices(2);
    for (n, t) in ["Variante A", "Variante B"].iter().enumerate() {
        all[n]
            .save_document(&id, &[task("x", t, false)], T0 + (2 + n as i64) * MIN)
            .unwrap();
    }
    exchange_all(&mut all);
    let heads = heads_per_round(&mut all, Some("x"), |s, n, round, at| {
        s.set_task_checked(&id, "x", round % 2 == 0, at).unwrap();
        let text = format!("Runde {round} von {n}");
        s.save_document(&id, &[task("x", &text, round % 2 == 0)], at + 40 * SEC)
            .unwrap();
    });
    let linear = |(i, h): (usize, &usize)| *h <= 4 * (i + 2);
    assert!(heads.iter().enumerate().all(linear), "{heads:?}");
}

/// Papierkorb und zurück auf beiden Geräten, neben einem Titelkonflikt.
#[test]
fn trashing_on_both_sides_adds_no_heads() {
    let (_d, mut all, id) = devices(2);
    all[0].set_title(&id, "Titel A", T0 + 2 * MIN).unwrap();
    all[1].set_title(&id, "Titel B", T0 + 3 * MIN).unwrap();
    exchange_all(&mut all);
    let heads = heads_per_round(&mut all, None, |s, _, round, at| {
        if round % 2 == 0 {
            s.trash(&id, at).unwrap();
        } else {
            s.restore(&id, at).unwrap();
        }
    });
    assert!(heads.iter().all(|h| *h <= 4), "{heads:?}");
    let c = only(&all[0]);
    assert_eq!(others(&all[0], &c), ["Titel A"]);
    assert_eq!(c.other_uids.len(), 1);
    let pick = c.other_uids[0].clone();
    all[0].resolve_conflict(&c, &pick, T0 + 60 * MIN).unwrap();
    exchange_all(&mut all);
    assert!(all[1].sync_conflicts().unwrap().is_empty());
    assert_eq!(all[1].get_meta(&id).unwrap().title, "Titel A");
}

// ------------------------------------------------------------------ Neue Regeln nach einem Update

/// Schreibt in `path`, was die Regel vor Etappe 4 errechnete (die spätere Fassung gilt ganz, die Zeile
/// nennt nur ihren Gegner), und nimmt die Nummer der Regeln heraus.
fn age(path: &std::path::Path) {
    let c = rusqlite::Connection::open(path).unwrap();
    let n = c
        .execute(
            "UPDATE blocks SET props = ?1 WHERE block_id = 'x'",
            [json!({ "checked": false }).to_string()],
        )
        .unwrap();
    assert_eq!(n, 1);
    c.execute("UPDATE people SET data = json_set(data, '$.note', '')", [])
        .unwrap();
    c.execute("DELETE FROM sync_conflicts", []).unwrap();
    let n = c
        .execute("DELETE FROM settings WHERE key = 'merge_rule'", [])
        .unwrap();
    assert_eq!(n, 1);
}

/// Text auf beiden, Häkchen nur auf `a`; dazu eine Person mit Firma auf beiden, Notiz nur auf `a`.
fn before_the_update() -> (TempDir, Store, String, String) {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[task("x", "eins", false)], T0 + MIN)
        .unwrap();
    let data = PersonData {
        last_name: "Muster".into(),
        ..PersonData::default()
    };
    let p = a.create_person(&data, T0 + MIN).unwrap().id;
    let mut b = twin(&a, &d.0, "dev-b");
    a.save_document(&id, &[task("x", "Variante A", true)], T0 + 2 * MIN)
        .unwrap();
    b.save_document(&id, &[task("x", "Variante B", false)], T0 + 3 * MIN)
        .unwrap();
    let with = |company: &str, note: &str| PersonData {
        company: company.into(),
        note: note.into(),
        ..data.clone()
    };
    a.update_person(&p, &with("cA", "nA"), T0 + 2 * MIN)
        .unwrap();
    b.update_person(&p, &with("cB", ""), T0 + 3 * MIN).unwrap();
    exchange(&mut a, &mut b);
    (d, a, id, p)
}

fn assert_new_rule(s: &Store, peer: &Store, id: &str, p: &str) {
    assert_eq!(blocks(s, id), [task("x", "Variante B", true)]);
    assert_eq!(s.get_person(p).unwrap(), peer.get_person(p).unwrap());
    assert_eq!(s.get_person(p).unwrap().data.note, "nA");
    assert!(s.get_task(id, "x").unwrap().checked);
    assert_eq!(s.sync_conflicts().unwrap(), peer.sync_conflicts().unwrap());
    assert_eq!(s.sync_conflicts().unwrap().len(), 2);
    assert!(s.sync_invariant_violations().unwrap().is_empty());
}

/// Beide Geräte haben alle Versionen, eines noch das Ergebnis der alten Regel: Kein Einspielen führt das
/// je wieder zusammen, das Öffnen mit der neuen Regel schon.
#[test]
fn opening_after_an_update_merges_again_once() {
    let (d, a, id, p) = before_the_update();
    let path = d.0.join("dev-c.db");
    drop(twin(&a, &d.0, "dev-c"));
    age(&path);
    let s = Store::open(&path).unwrap();
    assert_new_rule(&s, &a, &id, &p);
    assert_eq!(s.sync_digest().unwrap(), a.sync_digest().unwrap());
    assert_eq!(s.version_vector().unwrap(), a.version_vector().unwrap());
    drop(s);
    // Nur einmal: Ein weiteres Öffnen rechnet nicht noch einmal.
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute("DELETE FROM sync_conflicts", []).unwrap();
    drop(c);
    let s = Store::open(&path).unwrap();
    assert!(s.sync_conflicts().unwrap().is_empty());
}

/// Eine Sicherung von vor dem Update trägt das alte Ergebnis.
#[test]
fn restoring_an_old_backup_merges_again() {
    let (d, a, id, p) = before_the_update();
    let dir = d.0.join("backups");
    let mut s = twin(&a, &d.0, "dev-c");
    let saved = s.backup_now(&dir, Reason::Manual, T0 + DAY).unwrap();
    age(&s.backup_dir(&dir).join(&saved.file_name));
    s.restore_backup(&dir, &d.0.join("cfg"), &saved.file_name, T0 + 2 * DAY)
        .unwrap();
    assert_new_rule(&s, &a, &id, &p);
}

/// Lässt sich eine Fassung nicht lesen, geht die Bibliothek trotzdem auf, unverändert; später gelingt es.
#[test]
fn a_failed_merge_after_an_update_does_not_block_opening() {
    let (d, a, id, p) = before_the_update();
    let path = d.0.join("dev-c.db");
    drop(twin(&a, &d.0, "dev-c"));
    age(&path);
    let edit = |sql: &str| {
        let c = rusqlite::Connection::open(&path).unwrap();
        assert!(c.execute(sql, []).unwrap() > 0);
    };
    // Dokumente kommen zuerst: Ihr neuer Stand muss mit der Person zurückgenommen werden.
    edit("UPDATE person_versions SET data = 'x' || data");
    let s = Store::open(&path).unwrap();
    assert_eq!(blocks(&s, &id), [task("x", "Variante B", false)]);
    assert!(s.sync_conflicts().unwrap().is_empty());
    assert!(s.get_setting("merge_rule").unwrap().is_none());
    drop(s);
    edit("UPDATE person_versions SET data = substr(data, 2)");
    assert_new_rule(&Store::open(&path).unwrap(), &a, &id, &p);
}

// Fassungen, deren Basis noch fehlt

/// `to` übernimmt von `from` nur den nächsten Eintrag, wie aus einem abgeschnittenen Paket.
fn pull_one(from: &Store, to: &mut Store) {
    let pkg = from
        .export_changes(&to.version_vector().unwrap(), 1)
        .unwrap();
    assert_eq!(pkg.entries.len(), 1);
    to.import_changes(&pkg, T0 + 10 * DAY).unwrap();
}

/// `c` hat den Zeitpunkt verschoben, bekommt eine Titelkette in Stücken und arbeitet nach dem ersten weiter: Der
/// Zeitpunkt bleibt verschoben, und was `c` eingab, gilt.
fn date_survives(
    act: fn(&mut Store, &str),
    prepare: fn(&mut [Store], &str),
) -> (TempDir, Vec<Store>, String) {
    let (d, mut all, id) = devices(3);
    all[2]
        .set_anchor(&id, T0 - 3 * DAY, TZ, T0 + 2 * MIN)
        .unwrap();
    prepare(&mut all, &id);
    let [a, _, c] = all.as_mut_slice() else {
        unreachable!()
    };
    pull_one(a, c);
    act(c, &id);
    exchange_all(&mut all);
    assert_eq!(days(&all[2], &id), -3);
    (d, all, id)
}

/// `b` schreibt einen Titel, `a` leert ihn wieder: Um den Titel gibt es bei `c` keinen Konflikt.
fn title_chain(all: &mut [Store], id: &str) {
    let [a, b, _] = all else { unreachable!() };
    b.set_title(id, "von B", T0 + 3 * MIN).unwrap();
    pull(b, a);
    a.set_title(id, "", T0 + 3 * MIN + SEC).unwrap();
}

/// Wie `title_chain`, aber `b` hat seine Fassung danach noch fortgeschrieben: Ihr Eintrag steht jetzt hinter dem
/// von `a`, der sie als Basis nennt.
fn title_chain_with_extended_base(all: &mut [Store], id: &str) {
    title_chain(all, id);
    let [a, b, _] = all else { unreachable!() };
    b.set_title(id, "von B!", T0 + 3 * MIN + 2 * SEC).unwrap();
    pull(b, a);
}

#[test]
fn a_cut_package_brings_bases_first() {
    let (_d, mut all, id) = devices(3);
    title_chain(&mut all, &id);
    let [a, _, c] = all.as_mut_slice() else {
        unreachable!()
    };
    for title in ["von B", ""] {
        pull_one(a, c);
        assert_eq!(c.get_meta(&id).unwrap().title, title);
        assert!(c.wanted_objects().unwrap().is_empty());
    }
}

#[test]
fn an_edit_between_two_cut_packages_keeps_the_moved_date() {
    for prepare in [title_chain, title_chain_with_extended_base] {
        let (_d, all, id) = date_survives(
            |c, id| {
                c.set_title(id, "von C", T0 + 5 * MIN).unwrap();
            },
            prepare,
        );
        assert_eq!(all[0].get_meta(&id).unwrap().title, "von C");
        date_survives(
            |c, id| {
                c.trash(id, T0 + 5 * MIN).unwrap();
            },
            prepare,
        );
    }
}

/// Die Blockreihenfolge gilt immer als Ganzes: Gegen einen vorläufigen Stand hilft hier nur die Reihenfolge im Paket.
#[test]
fn an_edit_between_two_cut_packages_keeps_a_moved_block() {
    for cut in 1..=4 {
        let (_d, mut all, id) = devices(3);
        let save = |s: &mut Store, order: &[&str], at: i64| {
            let blocks: Vec<Block> = order.iter().map(|b| para(b, b)).collect();
            s.save_document(&id, &blocks, at).unwrap();
        };
        let order = |s: &Store| -> Vec<String> {
            let shown = blocks(s, &id);
            shown.into_iter().map(|b| b.id).collect()
        };
        save(&mut all[0], &["x", "y"], T0 + 2 * MIN);
        exchange_all(&mut all);
        let [a, b, c] = all.as_mut_slice() else {
            unreachable!()
        };
        save(c, &["y", "x"], T0 + 3 * MIN);
        save(b, &["x", "y", "von B"], T0 + 4 * MIN);
        pull(b, a);
        save(a, &["x", "y", "von B", "von A"], T0 + 5 * MIN);
        for _ in 0..cut {
            pull_one(a, c);
        }
        let mut shown = blocks(c, &id);
        shown.push(para("von C", "von C"));
        c.save_document(&id, &shown, T0 + 6 * MIN).unwrap();
        exchange_all(&mut all);
        let mut end = order(&all[0]);
        assert_eq!(end.len(), 5);
        end.retain(|b| b.len() == 1);
        assert_eq!(end, ["y", "x"], "nach {cut} Einträgen");
    }
}

// ------------------------------------------------------------------ Speichern mit Ausgangsstand
//
// `b` hat die Notiz offen; inzwischen kommt etwas von `a` an. Danach muss auf beiden dasselbe stehen.

/// Dokument mit `base` auf zwei Geräten, auf `b` geöffnet.
fn opened(base: &[Block]) -> (TempDir, Store, Store, Editor) {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, base, T0 + MIN).unwrap();
    let b = twin(&a, &d.0, "dev-b");
    let e = Editor::open(&b, &id);
    (d, a, b, e)
}

/// `b` hat gespeichert: Prüfwerte in Ordnung, und `a` errechnet dasselbe.
fn settled(a: &mut Store, b: &mut Store) {
    arrives(b, a);
    exchange(a, b);
}

/// `a` speichert ohne Ausgangsstand, `b` bekommt es.
fn foreign(a: &mut Store, b: &mut Store, id: &str, blocks: &[Block], at: i64) {
    a.save_document(id, blocks, at).unwrap();
    pull(a, b);
}

fn version_count(s: &Store, id: &str, block: &str) -> usize {
    s.block_history(id, block).unwrap().len()
}

#[test]
fn foreign_block_is_not_deleted_by_an_old_editor() {
    let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins")]);
    let id = e.id.clone();
    foreign(
        &mut a,
        &mut b,
        &id,
        &[para("x", "eins"), para("y", "neu")],
        T0 + 2 * MIN,
    );
    let r = e.put(&mut b, para("x", "zwei"), T0 + 3 * MIN);
    let want = [para("x", "zwei"), para("y", "neu")];
    let merged = r.merged.unwrap();
    assert_eq!(merged.blocks, want);
    assert_eq!(merged.heads, b.document_heads(&id).unwrap());
    assert_eq!((r.updated, r.deleted), (vec!["x".to_string()], vec![]));
    settled(&mut a, &mut b);
    assert_eq!(blocks(&a, &id), want);
    assert!(a.sync_conflicts().unwrap().is_empty());
}

#[test]
fn other_blocks_take_the_foreign_text() {
    let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins"), para("y", "zwei")]);
    let id = e.id.clone();
    foreign(
        &mut a,
        &mut b,
        &id,
        &[para("x", "eins"), para("y", "zwei A")],
        T0 + 2 * MIN,
    );
    let r = e.put(&mut b, para("x", "eins B"), T0 + 3 * MIN);
    let want = [para("x", "eins B"), para("y", "zwei A")];
    assert_eq!(r.merged.unwrap().blocks, want);
    settled(&mut a, &mut b);
    assert_eq!(blocks(&a, &id), want);
    assert!(a.sync_conflicts().unwrap().is_empty());
}

#[test]
fn same_block_becomes_a_conflict() {
    let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins")]);
    let id = e.id.clone();
    foreign(&mut a, &mut b, &id, &[para("x", "von A")], T0 + 2 * MIN);
    e.put(&mut b, para("x", "von B"), T0 + 3 * MIN);
    assert_eq!(blocks(&b, &id), [para("x", "von B")]);
    let c = only(&b);
    assert_eq!(value(&b, &c, &c.winner_uid), "von B");
    assert_eq!(others(&b, &c), ["von A"]);
    settled(&mut a, &mut b);
    assert_eq!(blocks(&a, &id), [para("x", "von B")]);
}

/// Mit den Marken aus `saved` weiter, ohne den fremden Stand je übernommen zu haben: im Fenster und danach.
#[test]
fn same_block_conflict_survives_two_more_saves() {
    for step in [SEC, MIN] {
        let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins")]);
        let id = e.id.clone();
        foreign(&mut a, &mut b, &id, &[para("x", "von A")], T0 + 2 * MIN);
        for (i, t) in ["von B", "von B!", "von B!!"].iter().enumerate() {
            e.put(&mut b, para("x", t), T0 + 3 * MIN + i as i64 * step);
            assert_eq!(blocks(&b, &id), [para("x", t)]);
            assert_eq!(others(&b, &only(&b)), ["von A"]);
            assert_eq!(texts(&b).len(), 2);
            settled(&mut a, &mut b);
        }
    }
}

#[test]
fn tick_here_text_there_is_no_conflict() {
    let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false)]);
    let id = e.id.clone();
    for (i, t) in ["zwei", "zwei!", "zwei!!", "zwei!!!"].iter().enumerate() {
        let at = T0 + 2 * MIN + i as i64 * SEC;
        foreign(&mut a, &mut b, &id, &[task("x", t, false)], at);
    }
    let r = e.put(&mut b, task("x", "eins", true), T0 + 3 * MIN);
    let want = [task("x", "zwei!!!", true)];
    assert_eq!(r.merged.unwrap().blocks, want);
    settled(&mut a, &mut b);
    assert_eq!(blocks(&a, &id), want);
    assert!(a.sync_conflicts().unwrap().is_empty());
}

/// Der Editor kennt schon die erste Revision der fremden Fassung, `a` schreibt dieselbe dreimal fort.
#[test]
fn the_other_devices_version_was_continued() {
    let (_d, mut a, mut b, e) = opened(&[task("x", "eins", false)]);
    let id = e.id;
    foreign(
        &mut a,
        &mut b,
        &id,
        &[task("x", "zwei", false)],
        T0 + 2 * MIN,
    );
    let e = Editor::open(&b, &id);
    let versions = version_count(&b, &id, "x");
    for (i, t) in ["zwei!", "zwei!!", "zwei!!!"].iter().enumerate() {
        let at = T0 + 2 * MIN + (i as i64 + 1) * SEC;
        foreign(&mut a, &mut b, &id, &[task("x", t, false)], at);
    }
    assert_eq!(version_count(&b, &id, "x"), versions);
    // Häkchen: beides gilt.
    let before = b.sync_conflicts().unwrap();
    assert!(before.is_empty());
    e.clone().put(&mut b, task("x", "zwei", true), T0 + 3 * MIN);
    assert_eq!(blocks(&b, &id), [task("x", "zwei!!!", true)]);
    assert!(b.sync_conflicts().unwrap().is_empty());
    settled(&mut a, &mut b);
    // Text aus einem zweiten Fenster mit demselben alten Stand: strittig, und die Eingabe steht da.
    e.clone()
        .put(&mut b, task("x", "zwei B", false), T0 + 4 * MIN);
    assert_eq!(blocks(&b, &id), [task("x", "zwei B", true)]);
    assert_eq!(others(&b, &only(&b)), ["zwei!!!"]);
    settled(&mut a, &mut b);
}

#[test]
fn contested_text_and_a_tick_in_one_save() {
    let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false)]);
    let id = e.id.clone();
    foreign(
        &mut a,
        &mut b,
        &id,
        &[task("x", "von A", false)],
        T0 + 2 * MIN,
    );
    e.put(&mut b, task("x", "von B", true), T0 + 3 * MIN);
    assert_eq!(blocks(&b, &id), [task("x", "von B", true)]);
    let c = only(&b);
    assert_eq!(others(&b, &c), ["von A"]);
    settled(&mut a, &mut b);
    a.resolve_conflict(&c, &c.other_uids[0], T0 + 4 * MIN)
        .unwrap();
    arrives(&a, &mut b);
    assert_eq!(blocks(&b, &id), [task("x", "von A", true)]);
}

#[test]
fn same_change_on_both_sides_is_no_conflict() {
    let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false)]);
    let id = e.id.clone();
    foreign(
        &mut a,
        &mut b,
        &id,
        &[task("x", "zwei", true)],
        T0 + 2 * MIN,
    );
    let versions = version_count(&b, &id, "x");
    let r = e.put(&mut b, task("x", "zwei", true), T0 + 3 * MIN);
    assert_eq!((r.updated, r.merged), (vec![], None));
    assert_eq!(version_count(&b, &id, "x"), versions);
    settled(&mut a, &mut b);
    assert!(a.sync_conflicts().unwrap().is_empty());
}

/// Zwei Fassungen standen schon zur Wahl, als der Editor lud; eine dritte kommt dazu. Ersetzt wird nur die
/// gezeigte.
#[test]
fn a_contested_edit_beside_an_open_conflict() {
    let (_d, mut a, mut b, id) = text_conflict();
    let mut e = Editor::open(&b, &id);
    foreign(&mut a, &mut b, &id, &[para("x", "von A")], T0 + 4 * MIN);
    e.put(&mut b, para("x", "von B"), T0 + 5 * MIN);
    assert_eq!(blocks(&b, &id), [para("x", "von B")]);
    assert_eq!(others(&b, &only(&b)), ["Variante A", "von A"]);
    settled(&mut a, &mut b);
}

#[test]
fn block_removed_here_edited_there_is_a_deleted_conflict() {
    let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins"), para("y", "zwei")]);
    let id = e.id.clone();
    foreign(
        &mut a,
        &mut b,
        &id,
        &[para("x", "eins"), para("y", "zwei A")],
        T0 + 2 * MIN,
    );
    let r = e.remove(&mut b, "y", T0 + 3 * MIN);
    let want = [para("x", "eins"), para("y", "zwei A")];
    assert_eq!(r.merged.unwrap().blocks, want);
    assert!(r.deleted.is_empty());
    let c = only(&b);
    assert_eq!((c.kind.as_str(), c.target.as_str()), ("deleted", "y"));
    settled(&mut a, &mut b);
    // Die Löschung gewählt: weg.
    a.resolve_conflict(&c, &c.other_uids[0], T0 + 4 * MIN)
        .unwrap();
    arrives(&a, &mut b);
    assert_eq!(blocks(&b, &id), [para("x", "eins")]);
}

#[test]
fn block_removed_there_edited_here_stays() {
    let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins"), para("y", "zwei")]);
    let id = e.id.clone();
    foreign(&mut a, &mut b, &id, &[para("x", "eins")], T0 + 2 * MIN);
    let want = [para("x", "eins"), para("y", "zwei B")];
    e.put(&mut b, want[1].clone(), T0 + 3 * MIN);
    assert_eq!(blocks(&b, &id), want);
    assert_eq!(only(&b).kind, "deleted");
    settled(&mut a, &mut b);
    assert_eq!(blocks(&a, &id), want);
}

/// Dort gelöscht, hier bearbeitet, und beim Laden standen zwei Fassungen zur Wahl: Beide kommen zurück.
#[test]
fn a_removed_conflict_edited_here_comes_back_whole() {
    let (_d, mut a, mut b, id) = conflict(
        &[task("x", "eins", false), para("y", "y")],
        &[task("x", "Variante A", true), para("y", "y")],
        &[task("x", "Variante B", false), para("y", "y")],
    );
    let mut e = Editor::open(&b, &id);
    foreign(&mut a, &mut b, &id, &[para("y", "y")], T0 + 4 * MIN);
    e.put(&mut b, task("x", "von B", true), T0 + 5 * MIN);
    assert_eq!(blocks(&b, &id)[0], task("x", "von B", true));
    let c = only(&b);
    assert_eq!(c.kind, "deleted");
    b.resolve_conflict(&c, &c.winner_uid, T0 + 6 * MIN).unwrap();
    assert_eq!(others(&b, &only(&b)), ["Variante A"]);
    settled(&mut a, &mut b);
}

/// Hier entfernt und wieder eingefügt, mit der Marke der eigenen Löschung.
#[test]
fn removing_and_reinserting_restores_the_conflict() {
    let (_d, mut a, mut b, id) = conflict_beside_y_two();
    let mut e = Editor::open(&b, &id);
    let before = e.blocks.clone();
    e.remove(&mut b, "x", T0 + 5 * MIN);
    assert!(b.sync_conflicts().unwrap().is_empty());
    e.blocks = before.clone();
    let r = e.save(&mut b, T0 + 6 * MIN).unwrap();
    assert_eq!(r.created, ["x"]);
    assert_eq!(blocks(&b, &id), before);
    assert_eq!(others(&b, &only(&b)), ["Variante A"]);
    settled(&mut a, &mut b);
}

fn conflict_beside_y_two() -> (TempDir, Store, Store, String) {
    conflict(
        &[para("x", "eins"), para("y", "y")],
        &[para("x", "Variante A"), para("y", "y")],
        &[para("x", "Variante B"), para("y", "y")],
    )
}

/// Wieder eingefügt, während drüben weitergeschrieben wurde: Beide Texte stehen zur Wahl.
#[test]
fn reinserting_beside_an_unseen_edit_keeps_both() {
    let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins"), para("y", "y")]);
    let id = e.id.clone();
    let before = e.blocks.clone();
    e.remove(&mut b, "x", T0 + 2 * MIN);
    foreign(
        &mut a,
        &mut b,
        &id,
        &[para("x", "von A"), para("y", "y")],
        T0 + 3 * MIN,
    );
    e.blocks = before.clone();
    e.save(&mut b, T0 + 4 * MIN).unwrap();
    assert_eq!(blocks(&b, &id), before);
    assert_eq!(others(&b, &only(&b)), ["von A"]);
    settled(&mut a, &mut b);
}

#[test]
fn order_changed_on_both_sides_keeps_all_blocks() {
    let all = |ids: &[&str]| ids.iter().map(|i| para(i, i)).collect::<Vec<_>>();
    let (_d, mut a, mut b, mut e) = opened(&all(&["p", "q", "r", "s"]));
    let id = e.id.clone();
    foreign(
        &mut a,
        &mut b,
        &id,
        &all(&["q", "p", "r", "neu-a", "s"]),
        T0 + 2 * MIN,
    );
    e.blocks = all(&["p", "q", "s", "r", "neu-b"]);
    e.save(&mut b, T0 + 3 * MIN).unwrap();
    let ids: Vec<String> = blocks(&b, &id).into_iter().map(|b| b.id).collect();
    assert_eq!(ids, ["q", "p", "neu-a", "s", "r", "neu-b"]);
    settled(&mut a, &mut b);
    // Noch einmal verschoben, ohne den fremden Stand übernommen zu haben.
    e.blocks = all(&["neu-b", "p", "q", "s", "r"]);
    e.save(&mut b, T0 + 3 * MIN + SEC).unwrap();
    // „q“ steht drüben ganz vorn, „neu-a“ hinter dem letzten Block, der auf beiden Seiten gleich steht.
    let ids: Vec<String> = blocks(&b, &id).into_iter().map(|b| b.id).collect();
    assert_eq!(ids, ["q", "neu-a", "neu-b", "p", "s", "r"]);
    settled(&mut a, &mut b);
}

#[test]
fn trashed_there_edited_here_comes_back() {
    let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins")]);
    let id = e.id.clone();
    a.trash(&id, T0 + 2 * MIN).unwrap();
    pull(&a, &mut b);
    assert!(b.get_meta(&id).unwrap().deleted_at.is_some());
    // Ohne Bearbeitung bleibt sie dort.
    assert!(e.clone().save(&mut b, T0 + 3 * MIN).is_err());
    let r = e.put(&mut b, para("x", "zwei"), T0 + 3 * MIN);
    assert_eq!(r.merged.unwrap().heads, b.document_heads(&id).unwrap());
    settled(&mut a, &mut b);
    for s in [&a, &b] {
        assert_eq!(s.get_meta(&id).unwrap().deleted_at, None);
        assert_eq!(blocks(s, &id), [para("x", "zwei")]);
    }
}

#[test]
fn trashed_here_before_loading_is_still_refused() {
    let (_d, _a, mut b, e) = opened(&[para("x", "eins")]);
    let id = e.id;
    b.trash(&id, T0 + 2 * MIN).unwrap();
    let mut e = Editor::open(&b, &id);
    e.blocks = vec![para("x", "zwei")];
    let err = e.save(&mut b, T0 + 3 * MIN).unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err}");
    assert!(b.get_meta(&id).unwrap().deleted_at.is_some());
}

#[test]
fn purged_there_edited_here_reports_not_found() {
    let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins")]);
    let id = e.id.clone();
    a.trash(&id, T0 + 2 * MIN).unwrap();
    a.purge(&id, T0 + 2 * MIN + SEC).unwrap();
    pull(&a, &mut b);
    e.blocks = vec![para("x", "zwei")];
    let err = e.save(&mut b, T0 + 3 * MIN).unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "{err}");
}

#[test]
fn title_and_person_follow_the_same_rules() {
    // Titel: strittig.
    let (_d, mut a, mut b, e) = opened(&[para("x", "eins")]);
    let id = e.id;
    let heads = b.document_heads(&id).unwrap().meta;
    a.set_title(&id, "von A", T0 + 2 * MIN).unwrap();
    pull(&a, &mut b);
    let (m, _) = b
        .set_title_from(&id, "von B", "", &heads, T0 + 3 * MIN)
        .unwrap();
    assert_eq!(m.title, "von B");
    assert_eq!(others(&b, &only(&b)), ["von A"]);
    settled(&mut a, &mut b);
    // Titel nicht geändert: bleibt fremd. Dasselbe eingegeben: nichts zu tun.
    let (m, _) = b.set_title_from(&id, "", "", &heads, T0 + 4 * MIN).unwrap();
    assert_eq!(m.title, "von B");
    // Titel: Nur der Zeitpunkt kam dazu.
    let heads = b.document_heads(&id).unwrap().meta;
    a.set_anchor(&id, T0 - DAY, TZ, T0 + 5 * MIN).unwrap();
    pull(&a, &mut b);
    let rows = b.sync_conflicts().unwrap().len();
    let (m, _) = b
        .set_title_from(&id, "neu", "von B", &heads, T0 + 6 * MIN)
        .unwrap();
    assert_eq!((m.title.as_str(), m.anchor_at), ("neu", T0 - DAY));
    assert_eq!(b.sync_conflicts().unwrap().len(), rows);
    settled(&mut a, &mut b);
    // Dort im Papierkorb: Der Titel holt die Notiz zurück.
    let heads = b.document_heads(&id).unwrap().meta;
    a.trash(&id, T0 + 7 * MIN).unwrap();
    pull(&a, &mut b);
    let (m, _) = b
        .set_title_from(&id, "neuer", "neu", &heads, T0 + 8 * MIN)
        .unwrap();
    assert_eq!((m.title.as_str(), m.deleted_at), ("neuer", None));
    settled(&mut a, &mut b);
    assert_eq!(a.get_meta(&id).unwrap().deleted_at, None);

    // Person: ein Feld strittig, eines nur hier, eines nur dort.
    let before = PersonData {
        first_name: "Erika".into(),
        ..PersonData::default()
    };
    let p = a.create_person(&before, T0 + 9 * MIN).unwrap().id;
    pull(&a, &mut b);
    let heads = b.person_heads(&p).unwrap();
    let mut on_a = before.clone();
    on_a.company = "Firma A".into();
    on_a.note = "Notiz A".into();
    a.update_person(&p, &on_a, T0 + 10 * MIN).unwrap();
    pull(&a, &mut b);
    let mut on_b = before.clone();
    on_b.company = "Firma B".into();
    on_b.job_title = "Leitung".into();
    let at = T0 + 11 * MIN;
    let (saved, _) = b
        .update_person_from(&p, &on_b, &before, &heads, at)
        .unwrap();
    let mut want = on_b.clone();
    want.note = "Notiz A".into();
    assert_eq!(saved.data, want);
    let of_person = |s: &Store| {
        let mut all = s.sync_conflicts().unwrap();
        all.retain(|c| c.object_kind == "person");
        all
    };
    let c = of_person(&b);
    assert_eq!((c.len(), c[0].target.as_str()), (1, "company"));
    assert_eq!(others(&b, &c[0]), ["Firma A"]);
    settled(&mut a, &mut b);
    // Dort im Papierkorb: kommt zurück; wer ihn kannte, wird abgewiesen.
    let heads = b.person_heads(&p).unwrap();
    a.trash_person(&p, T0 + 12 * MIN).unwrap();
    pull(&a, &mut b);
    let knew = b.person_heads(&p).unwrap();
    let mut next = want.clone();
    next.note = "Notiz B".into();
    let at = T0 + 13 * MIN;
    assert!(b.update_person_from(&p, &next, &want, &knew, at).is_err());
    let (saved, _) = b.update_person_from(&p, &next, &want, &heads, at).unwrap();
    assert_eq!((saved.data, saved.deleted_at), (next, None));
    settled(&mut a, &mut b);
    assert_eq!(a.get_person(&p).unwrap().deleted_at, None);
}

#[test]
fn second_window_does_not_overwrite_the_first() {
    let (_d, mut a, mut b, mut one) = opened(&[para("x", "eins"), para("y", "zwei")]);
    let id = one.id.clone();
    let mut two = one.clone();
    one.put(&mut b, para("x", "Fenster 1"), T0 + 2 * MIN);
    two.put(&mut b, para("y", "Fenster 2"), T0 + 2 * MIN + SEC);
    assert_eq!(
        blocks(&b, &id),
        [para("x", "Fenster 1"), para("y", "Fenster 2")]
    );
    assert!(b.sync_conflicts().unwrap().is_empty());
    two.put(&mut b, para("x", "auch hier"), T0 + 2 * MIN + 2 * SEC);
    assert_eq!(texts(&b), ["Fenster 1", "auch hier"]);
    settled(&mut a, &mut b);
}

/// Das zweite Fenster kennt eine frühere Revision derselben Fassung: Es fasst nicht in sie zusammen.
#[test]
fn second_window_does_not_coalesce_into_a_continued_version() {
    for paired in [true, false] {
        let (_d, mut a, mut b, mut one) = opened(&[task("x", "eins", false)]);
        if !paired {
            b.remove_sync_peer("dev-x").unwrap();
        }
        let id = one.id.clone();
        one.put(&mut b, task("x", "zwei", false), T0 + 2 * MIN);
        let mut two = Editor::open(&b, &id);
        one.put(&mut b, task("x", "zwei!", false), T0 + 2 * MIN + SEC);
        let versions = version_count(&b, &id, "x");
        // Nur der Text: Mit dem Häkchen dazu fasste es ohnehin nicht zusammen.
        two.put(&mut b, task("x", "zwei?", false), T0 + 2 * MIN + 2 * SEC);
        assert!(version_count(&b, &id, "x") > versions);
        assert_eq!(blocks(&b, &id), [task("x", "zwei?", false)]);
        assert_eq!(texts(&b), ["zwei!", "zwei?"]);
        settled(&mut a, &mut b);
        // Das erste schreibt weiter: Auch das ersetzt nur Eigenes.
        one.put(&mut b, task("x", "zwei!!", false), T0 + 2 * MIN + 3 * SEC);
        assert_eq!(texts(&b), ["zwei!!", "zwei?"]);
        settled(&mut a, &mut b);
    }
}

/// Häkchen hier, Text dort, und der Editor schreibt weiter, ohne den fremden Text übernommen zu haben. Die eigene
/// Fassung enthält ihn; er ist trotzdem nicht bekannt und darf nicht still verschwinden, auch nicht beim Löschen.
#[test]
fn typing_on_after_an_unseen_text_keeps_it() {
    let ticked = || {
        let (d, mut a, mut b, mut e) = opened(&[task("x", "eins", false), para("y", "y")]);
        let on_a = [task("x", "von A", false), para("y", "y")];
        foreign(&mut a, &mut b, &e.id, &on_a, T0 + 2 * MIN);
        e.put(&mut b, task("x", "eins", true), T0 + 3 * MIN);
        settled(&mut a, &mut b);
        (d, a, b, e)
    };
    let (_d, mut a, mut b, mut e) = ticked();
    e.put(&mut b, task("x", "von B", true), T0 + 3 * MIN + SEC);
    assert_eq!(blocks(&b, &e.id)[0], task("x", "von B", true));
    assert_eq!(others(&b, &only(&b)), ["von A"]);
    settled(&mut a, &mut b);

    let (_d, mut a, mut b, mut e) = ticked();
    e.remove(&mut b, "x", T0 + 4 * MIN);
    assert_eq!(only(&b).kind, "deleted");
    assert_eq!(blocks(&b, &e.id)[0], task("x", "von A", true));
    settled(&mut a, &mut b);
}

/// Die eigene Eingabe von eben zurückgenommen, während sie drüben überschrieben wurde: Sie gilt.
#[test]
fn going_back_after_an_unseen_text_holds() {
    let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false)]);
    let id = e.id.clone();
    foreign(
        &mut a,
        &mut b,
        &id,
        &[task("x", "eins", true)],
        T0 + 2 * MIN,
    );
    e.put(&mut b, task("x", "zwei", false), T0 + 3 * MIN);
    assert_eq!(blocks(&b, &id), [task("x", "zwei", true)]);
    pull(&b, &mut a);
    foreign(
        &mut a,
        &mut b,
        &id,
        &[task("x", "von A", true)],
        T0 + 4 * MIN,
    );
    e.put(&mut b, task("x", "eins", false), T0 + 5 * MIN);
    assert_eq!(blocks(&b, &id), [task("x", "eins", true)]);
    assert_eq!(others(&b, &only(&b)), ["von A"]);
    settled(&mut a, &mut b);
}

/// Die Marke nennt eine Fassung, die hier fehlt: Die Eingabe gilt, das Vorhandene bleibt wählbar.
#[test]
fn a_mark_may_name_a_missing_version() {
    let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false)]);
    let id = e.id.clone();
    foreign(
        &mut a,
        &mut b,
        &id,
        &[task("x", "von A", true)],
        T0 + 2 * MIN,
    );
    let mut base = {
        e.blocks = vec![task("x", "von B", false)];
        e.base()
    };
    let missing = r#"[["019b0000-0000-7000-8000-000000000000",1]]"#;
    base.edited[0].heads = Some(missing.into());
    let r = b
        .save_document_from(&id, &e.blocks, &base, T0 + 3 * MIN)
        .unwrap();
    assert_eq!(blocks(&b, &id), [task("x", "von B", true)]);
    assert_eq!(others(&b, &only(&b)), ["von A"]);
    settled(&mut a, &mut b);
    // Mit der neuen Marke weiter.
    base.edited[0].heads = r.saved.get("x").cloned();
    base.edited[0].before = Some(e.blocks[0].clone());
    e.blocks = vec![task("x", "von B!", false)];
    b.save_document_from(&id, &e.blocks, &base, T0 + 4 * MIN)
        .unwrap();
    assert_eq!(others(&b, &only(&b)), ["von A"]);
    settled(&mut a, &mut b);
}

/// Zwei Fenster auf `b`: Das zweite schrieb „zwei“, so lud das erste, und schreibt dieselbe Fassung zu „T“ weiter.
/// Dann kommt „von A“ und gilt.
fn continued_to_the_input() -> (TempDir, Store, Store, Editor) {
    let base = [task("x", "eins", false), para("y", "y")];
    let (d, mut a, mut b, mut two) = opened(&base);
    let id = two.id.clone();
    two.put(&mut b, task("x", "zwei", false), T0 + 2 * MIN);
    let one = Editor::open(&b, &id);
    two.put(&mut b, task("x", "T", false), T0 + 2 * MIN + SEC);
    assert_eq!(version_count(&b, &id, "x"), 2);
    let on_a = [task("x", "von A", false), para("y", "y")];
    foreign(&mut a, &mut b, &id, &on_a, T0 + 3 * MIN);
    assert_eq!(texts(&b), ["T", "von A"]);
    assert_eq!(blocks(&b, &id), on_a);
    (d, a, b, one)
}

/// Eine Fassung, die der Editor kennt, lautet inzwischen selbst wie die Eingabe, es gilt aber eine dritte.
#[test]
fn an_input_another_version_already_holds_is_shown() {
    let (_d, mut a, mut b, mut e) = continued_to_the_input();
    let id = e.id.clone();
    // Auch der andere Block derselben Speicherung kommt an.
    e.blocks = vec![task("x", "T", false), para("y", "y!")];
    let r = e.save(&mut b, T0 + 4 * MIN).unwrap();
    assert_eq!(r.merged, None);
    assert_eq!(blocks(&b, &id), [task("x", "T", false), para("y", "y!")]);
    assert_eq!(others(&b, &only(&b)), ["von A"]);
    settled(&mut a, &mut b);
    // Weitertippen häuft nichts an.
    let versions = version_count(&b, &id, "x");
    for n in 1..=5 {
        let text = format!("T{}", "!".repeat(n));
        e.put(
            &mut b,
            task("x", &text, false),
            T0 + 4 * MIN + n as i64 * SEC,
        );
        assert_eq!(blocks(&b, &id)[0], task("x", &text, false));
        assert!(others(&b, &only(&b)).contains(&"von A".into()));
        settled(&mut a, &mut b);
    }
    assert!(version_count(&b, &id, "x") <= versions + 1);
    let c = only(&b);
    let from_a = c.other_uids.iter().find(|u| value(&b, &c, u) == "von A");
    b.resolve_conflict(&c, from_a.unwrap(), T0 + 5 * MIN)
        .unwrap();
    assert_eq!(blocks(&b, &id)[0], task("x", "von A", false));
    settled(&mut a, &mut b);
    assert!(a.sync_conflicts().unwrap().is_empty());
}

/// Dasselbe, und danach gelöscht: „von A“ hat der Editor nie gesehen, es bleibt.
#[test]
fn removing_after_such_an_input_keeps_the_unseen_text() {
    let (_d, mut a, mut b, mut e) = continued_to_the_input();
    e.put(&mut b, task("x", "T", false), T0 + 4 * MIN);
    e.remove(&mut b, "x", T0 + 5 * MIN);
    assert!(blocks(&b, &e.id).iter().any(|b| b.id == "x"));
    settled(&mut a, &mut b);
    // „Behalten“: „von A“ gilt oder steht zur Wahl.
    let c = only(&b);
    assert_eq!(c.kind, "deleted");
    b.resolve_conflict(&c, &c.winner_uid, T0 + 6 * MIN).unwrap();
    assert!(texts(&b).contains(&"von A".into()), "{:?}", texts(&b));
    settled(&mut a, &mut b);
}

/// Die gezeigte Fassung ist gelöscht, der Block lebt durch die andere weiter und ist dort schon eine Aufgabe. Mit der
/// Bearbeitung käme das spätere „Absatz“ zurück: Die Eingabe gilt trotzdem, „von A“ bleibt wählbar.
#[test]
fn an_input_beside_a_removed_version_is_shown() {
    let (_d, mut a, mut b, first) = opened(&[para("x", "eins"), para("y", "y")]);
    let id = first.id;
    let on_a = [task("x", "von A", false), para("y", "y")];
    a.save_document(&id, &on_a, T0 + 2 * MIN).unwrap();
    // Gelöscht und neu geschrieben; so lädt der Editor. Ein anderes Fenster löscht wieder.
    b.save_document(&id, &[para("y", "y")], T0 + 3 * MIN)
        .unwrap();
    let again = [para("x", "neu"), para("y", "y")];
    b.save_document(&id, &again, T0 + 4 * MIN).unwrap();
    let mut e = Editor::open(&b, &id);
    b.save_document(&id, &[para("y", "y")], T0 + 5 * MIN)
        .unwrap();
    pull(&a, &mut b);
    assert_eq!(blocks(&b, &id), on_a);

    e.blocks = vec![task("x", "von B", false), para("y", "y!")];
    e.save(&mut b, T0 + 6 * MIN).unwrap();
    assert_eq!(blocks(&b, &id), e.blocks);
    settled(&mut a, &mut b);
    e.put(&mut b, task("x", "von B!", false), T0 + 6 * MIN + SEC);
    assert_eq!(blocks(&b, &id), e.blocks);
    settled(&mut a, &mut b);
    // Die Zeile fragt erst nach der Löschung, nach „Behalten“ nach dem Text.
    let c = only(&b);
    assert_eq!(c.kind, "deleted");
    b.resolve_conflict(&c, &c.winner_uid, T0 + 6 * MIN + 2 * SEC)
        .unwrap();
    settled(&mut a, &mut b);
    // Nur die Eingabe und was der Editor nicht sah, kein „Absatz“ mit seinem Text daneben.
    let c = only(&b);
    assert_eq!(texts(&b), ["von A", "von B!"]);
    assert_eq!(c.other_uids.len(), 1, "{c:?}");
    choose(&mut b, "von A", T0 + 7 * MIN);
    assert_eq!(blocks(&b, &id)[0], task("x", "von A", false));
    settled(&mut a, &mut b);
}

/// Der Editor sieht „von A“ und in der Konfliktzeile „von B“. „von A“ lautet inzwischen wie seine Eingabe, es gilt eine
/// dritte. Seine Eingabe löst „von B“ trotzdem nicht ab: Geändert hat er nur, was er zeigte.
#[test]
fn an_input_does_not_replace_the_other_variant_of_the_row() {
    let (_d, mut a, mut b, e) = opened(&[para("x", "eins")]);
    let id = e.id;
    let dir = tmp();
    let mut c = twin(&a, &dir.0, "dev-c");
    b.save_document(&id, &[para("x", "von B")], T0 + 2 * MIN)
        .unwrap();
    a.save_document(&id, &[para("x", "von A")], T0 + 3 * MIN)
        .unwrap();
    pull(&a, &mut b);
    assert_eq!(texts(&b), ["von A", "von B"]);
    let mut e = Editor::open(&b, &id);
    a.save_document(&id, &[para("x", "T")], T0 + 3 * MIN + SEC)
        .unwrap();
    c.save_document(&id, &[para("x", "von C")], T0 + 4 * MIN)
        .unwrap();
    pull(&a, &mut b);
    pull(&c, &mut b);
    assert_eq!(blocks(&b, &id), [para("x", "von C")]);

    e.put(&mut b, para("x", "T"), T0 + 5 * MIN);
    assert_eq!(blocks(&b, &id), [para("x", "T")]);
    let all = offered(&b);
    assert!(
        all.contains(&"von B".into()) && all.contains(&"von C".into()),
        "{all:?}"
    );
    settled(&mut a, &mut b);
}

/// Dasselbe mit dem Titel.
#[test]
fn a_title_does_not_replace_the_other_variant_of_the_row() {
    let (_d, mut a, mut b, e) = opened(&[para("x", "eins")]);
    let id = e.id;
    let dir = tmp();
    let mut c = twin(&a, &dir.0, "dev-c");
    a.set_title(&id, "von A", T0 + 2 * MIN).unwrap();
    b.set_title(&id, "von B", T0 + 3 * MIN).unwrap();
    // „von B“ gilt; die Fassung mit „von A“ ist die jüngere, denn sie bekam noch einen Zeitpunkt.
    let at = T0 + 3 * MIN + SEC;
    a.set_anchor(&id, T0 - DAY, TZ, at).unwrap();
    pull(&a, &mut b);
    let heads = b.document_heads(&id).unwrap().meta;
    assert_eq!(b.get_meta(&id).unwrap().title, "von B");
    // Auf `a` heißt sie weiter „von A“; das andere Fenster schreibt „von B“ fort.
    b.set_title(&id, "T", T0 + 3 * MIN + 2 * SEC).unwrap();
    c.set_title(&id, "von C", T0 + 4 * MIN).unwrap();
    pull(&c, &mut b);
    let m = b.set_title_from(&id, "T", "von B", &heads, T0 + 5 * MIN);
    assert_eq!(m.unwrap().0.title, "T");
    let all = offered(&b);
    assert!(
        all.contains(&"von A".into()) && all.contains(&"von C".into()),
        "{all:?}"
    );
    settled(&mut a, &mut b);
}

/// Titel und Personenfeld: Auch hier gilt eine Eingabe, die eine bekannte Fassung schon enthält.
#[test]
fn a_title_and_a_person_field_another_version_already_holds_are_shown() {
    let (_d, mut a, mut b, e) = opened(&[para("x", "eins")]);
    let id = e.id;
    b.set_title(&id, "zwei", T0 + 2 * MIN).unwrap();
    let heads = b.document_heads(&id).unwrap().meta;
    b.set_title(&id, "T", T0 + 2 * MIN + SEC).unwrap();
    a.set_title(&id, "von A", T0 + 3 * MIN).unwrap();
    pull(&a, &mut b);
    // Gleichzeitig, hier noch unbekannt: ein anderer Zeitpunkt.
    a.set_anchor(&id, T0 - DAY, TZ, T0 + 3 * MIN + SEC).unwrap();
    let at = T0 + 4 * MIN;
    let (m, _) = b.set_title_from(&id, "T", "zwei", &heads, at).unwrap();
    assert_eq!(m.title, "T");
    assert_eq!(offered(&b), ["von A"]);
    pull(&a, &mut b);
    settled(&mut a, &mut b);
    let m = b.get_meta(&id).unwrap();
    assert_eq!((m.title.as_str(), m.anchor_at), ("T", T0 - DAY));
    b.set_title(&id, "T!", T0 + 5 * MIN).unwrap();
    assert!(offered(&b).contains(&"von A".into()));
    settled(&mut a, &mut b);
    choose(&mut b, "von A", T0 + 6 * MIN);
    settled(&mut a, &mut b);
    assert_eq!(a.get_meta(&id).unwrap().title, "von A");
    assert!(a.sync_conflicts().unwrap().is_empty());

    let person = |company: &str| PersonData {
        first_name: "Erika".into(),
        company: company.into(),
        ..PersonData::default()
    };
    let p = a.create_person(&person("eins"), T0 + 7 * MIN).unwrap().id;
    pull(&a, &mut b);
    b.update_person(&p, &person("zwei"), T0 + 8 * MIN).unwrap();
    let heads = b.person_heads(&p).unwrap();
    b.update_person(&p, &person("T"), T0 + 8 * MIN + SEC)
        .unwrap();
    a.update_person(&p, &person("von A"), T0 + 9 * MIN).unwrap();
    pull(&a, &mut b);
    // Gleichzeitig, hier noch unbekannt: eine Notiz.
    let mut on_a = person("von A");
    on_a.note = "Notiz A".into();
    a.update_person(&p, &on_a, T0 + 9 * MIN + SEC).unwrap();
    let at = T0 + 10 * MIN;
    let (saved, _) = b
        .update_person_from(&p, &person("T"), &person("zwei"), &heads, at)
        .unwrap();
    assert_eq!(saved.data, person("T"));
    assert_eq!(offered(&b), ["von A"]);
    pull(&a, &mut b);
    settled(&mut a, &mut b);
    // Die Notiz gilt oder steht zur Wahl.
    let rows = b.sync_conflicts().unwrap();
    let note = rows.iter().find(|c| c.target == "note");
    let shown = b.get_person(&p).unwrap().data.note;
    assert!(shown == "Notiz A" || others(&b, note.unwrap()).contains(&"Notiz A".into()));
}

/// Das Häkchen stand schon da, geschrieben ist nichts: Marke und `before` bleiben beide die alten. Danach getippt gelten
/// Häkchen und Text.
#[test]
fn a_tick_that_was_already_there_stays_when_typing_on() {
    let (_d, mut a, mut b, mut two) = opened(&[task("x", "eins", true), para("y", "y")]);
    let id = two.id.clone();
    let on_a = [task("x", "von A", true), para("y", "y")];
    a.save_document(&id, &on_a, T0 + 2 * MIN).unwrap();
    two.put(&mut b, task("x", "eins", false), T0 + 3 * MIN);
    let mut one = Editor::open(&b, &id);
    two.remove(&mut b, "x", T0 + 4 * MIN);
    pull(&a, &mut b);
    assert_eq!(blocks(&b, &id), on_a);

    let r = one.put(&mut b, task("x", "eins", true), T0 + 5 * MIN);
    assert!(r.is_empty() && r.saved.is_empty(), "{r:?}");
    one.put(&mut b, task("x", "von B", true), T0 + 6 * MIN);
    assert_eq!(blocks(&b, &id)[0], task("x", "von B", true));
    settled(&mut a, &mut b);
    // „von A“ bleibt wählbar, wenn nötig nach „Behalten“.
    let c = only(&b);
    if c.kind == "deleted" {
        b.resolve_conflict(&c, &c.winner_uid, T0 + 7 * MIN).unwrap();
        settled(&mut a, &mut b);
    }
    assert_eq!(texts(&b), ["von A", "von B"]);
    assert_eq!(blocks(&b, &id)[0], task("x", "von B", true));
}

/// Der Titel stand schon da, geschrieben ist nichts. Weiter geht es mit dem gelieferten Paar aus Titel und Marke oder mit
/// dem alten: Ein noch unbekannter Zeitpunkt vom anderen Gerät bleibt.
#[test]
fn a_title_that_was_already_there_keeps_the_unseen_date() {
    for adopt in [true, false] {
        let (_d, mut a, mut b, e) = opened(&[para("x", "x")]);
        let id = e.id;
        b.set_title(&id, "eins", T0 + MIN).unwrap();
        settled(&mut a, &mut b);
        let mut pair = ("eins".to_string(), b.document_heads(&id).unwrap().meta);
        a.set_title(&id, "T", T0 + 2 * MIN).unwrap();
        pull(&a, &mut b);
        let (m, mark) = b
            .set_title_from(&id, "T", &pair.0, &pair.1, T0 + 3 * MIN)
            .unwrap();
        if adopt {
            pair = (m.title, mark);
        }
        a.set_title(&id, "von A", T0 + 4 * MIN).unwrap();
        pull(&a, &mut b);
        a.set_anchor(&id, T0 - DAY, TZ, T0 + 5 * MIN).unwrap();
        let m = b.set_title_from(&id, "T!", &pair.0, &pair.1, T0 + 6 * MIN);
        assert_eq!(m.unwrap().0.title, "T!");
        assert_eq!(offered(&b), ["von A"]);
        pull(&a, &mut b);
        settled(&mut a, &mut b);
        let m = b.get_meta(&id).unwrap();
        assert_eq!((m.title.as_str(), m.anchor_at), ("T!", T0 - DAY), "{adopt}");
        assert_eq!(offered(&b), ["von A"]);
    }
}

/// Eine Person mit dieser Firma und Notiz.
fn at_company(company: &str, note: &str) -> PersonData {
    PersonData {
        first_name: "Erika".into(),
        company: company.into(),
        note: note.into(),
        ..PersonData::default()
    }
}

/// Eine Person „eins“ auf beiden Geräten, mit der Marke des Formulars auf `b`.
fn form_on_b(a: &mut Store, b: &mut Store) -> (String, Heads) {
    let p = a.create_person(&at_company("eins", ""), T0).unwrap().id;
    pull(a, b);
    let heads = b.person_heads(&p).unwrap();
    (p, heads)
}

/// Das andere Gerät hakt ab und nimmt es zurück. Der Editor, der inzwischen selbst abhakte (schon da, nichts
/// geschrieben), tippt weiter: Sein Häkchen gilt, das Zurückgenommene bleibt wählbar.
#[test]
fn a_change_taken_back_by_the_other_device_stays_selectable() {
    for text in ["eins", "von A"] {
        let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false), para("y", "y")]);
        let id = e.id.clone();
        let on_a = |done| [task("x", text, done), para("y", "y")];
        foreign(&mut a, &mut b, &id, &on_a(true), T0 + 2 * MIN);
        let r = e.put(&mut b, task("x", "eins", true), T0 + 3 * MIN);
        assert!(r.is_empty() && r.saved.is_empty(), "{r:?}");
        foreign(&mut a, &mut b, &id, &on_a(false), T0 + 4 * MIN);
        e.put(&mut b, task("x", "von B", true), T0 + 5 * MIN);
        settled(&mut a, &mut b);
        assert_eq!(blocks(&b, &id)[0], task("x", "von B", true));
        // Die andere Fassung nimmt das Häkchen zurück, und den Text nur, wenn auch er strittig war.
        let c = only(&b);
        assert_eq!(c.other_uids.len(), 1, "{c:?}");
        b.resolve_conflict(&c, &c.other_uids[0], T0 + 6 * MIN)
            .unwrap();
        settled(&mut a, &mut b);
        let kept = if text == "eins" { "von B" } else { text };
        assert_eq!(blocks(&b, &id)[0], task("x", kept, false));
        assert!(a.sync_conflicts().unwrap().is_empty());
    }
}

#[test]
fn a_person_field_taken_back_by_the_other_device_stays_selectable() {
    let (_d, mut a, mut b, _) = opened(&[para("x", "x")]);
    let (p, heads) = form_on_b(&mut a, &mut b);
    let before = at_company("eins", "");
    a.update_person(&p, &at_company("T", ""), T0 + 2 * MIN)
        .unwrap();
    pull(&a, &mut b);
    b.update_person_from(&p, &at_company("T", ""), &before, &heads, T0 + 3 * MIN)
        .unwrap();
    a.update_person(&p, &before, T0 + 4 * MIN).unwrap();
    pull(&a, &mut b);
    assert_eq!(b.get_person(&p).unwrap().data, before);
    // Nichts geschrieben: Das Formular behielt Marke und `before`.
    let input = at_company("T", "Notiz");
    let (saved, _) = b
        .update_person_from(&p, &input, &before, &heads, T0 + 5 * MIN)
        .unwrap();
    assert_eq!(saved.data, input);
    settled(&mut a, &mut b);
    assert_eq!(offered(&b), ["eins"]);
    assert_eq!(a.get_person(&p).unwrap().data, input);
}

/// Häkchen und Text in einem, das Häkchen stand von `a` schon da. Löscht `a` seinen Block, ohne das zu kennen, bleibt
/// beides, was hier eingegeben ist.
#[test]
fn a_tick_saved_with_a_contested_text_survives_the_other_version() {
    let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false), para("y", "y")]);
    let id = e.id.clone();
    let on_a = [task("x", "von A", true), para("y", "y")];
    foreign(&mut a, &mut b, &id, &on_a, T0 + 2 * MIN);
    e.put(&mut b, task("x", "von B", true), T0 + 3 * MIN);
    assert_eq!(texts(&b), ["von A", "von B"]);
    a.save_document(&id, &[para("y", "y")], T0 + 4 * MIN)
        .unwrap();
    pull(&a, &mut b);
    settled(&mut a, &mut b);
    assert_eq!(blocks(&b, &id)[0], task("x", "von B", true));
    let c = only(&b);
    assert_eq!(c.kind, "deleted");
    b.resolve_conflict(&c, &c.winner_uid, T0 + 5 * MIN).unwrap();
    settled(&mut a, &mut b);
    assert_eq!(blocks(&b, &id)[0], task("x", "von B", true));
}

/// Dasselbe an einer Person: `a` nimmt die Notiz zurück, ohne zu wissen, dass sie auch hier eingegeben ist.
#[test]
fn a_person_field_saved_with_a_contested_one_survives_the_other_version() {
    let (_d, mut a, mut b, _) = opened(&[para("x", "x")]);
    let (p, heads) = form_on_b(&mut a, &mut b);
    a.update_person(&p, &at_company("von A", "N"), T0 + 2 * MIN)
        .unwrap();
    pull(&a, &mut b);
    let (input, before) = (at_company("von B", "N"), at_company("eins", ""));
    let (saved, _) = b
        .update_person_from(&p, &input, &before, &heads, T0 + 3 * MIN)
        .unwrap();
    assert_eq!(saved.data, input);
    assert_eq!(offered(&b), ["von A"]);
    a.update_person(&p, &at_company("von A", ""), T0 + 4 * MIN)
        .unwrap();
    pull(&a, &mut b);
    settled(&mut a, &mut b);
    // Die Rücknahme ist später und gilt; die Notiz bleibt wählbar.
    let mut all = offered(&b);
    all.push(b.get_person(&p).unwrap().data.note);
    assert!(all.contains(&"N".into()), "{all:?}");
}

/// Der gewöhnliche Fall bleibt ohne Konfliktzeile: Häkchen hier, Text dort, auch nacheinander und beim Weitertippen.
#[test]
fn changes_to_different_fields_make_no_rows() {
    let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false), para("y", "y")]);
    let id = e.id.clone();
    let quiet = |a: &mut Store, b: &mut Store, want: Block| {
        settled(a, b);
        assert_eq!(blocks(b, &id)[0], want);
        assert!(b.sync_conflicts().unwrap().is_empty());
    };
    let text = |t: &str, done| [task("x", t, done), para("y", "y")];
    foreign(&mut a, &mut b, &id, &text("von A", false), T0 + 2 * MIN);
    // Der Editor bleibt bei seinem Text und hakt ab, nimmt es zurück und hakt wieder ab.
    for (n, done) in [true, false, true].into_iter().enumerate() {
        let at = T0 + (3 + n as i64) * MIN;
        e.put(&mut b, task("x", "eins", done), at);
        quiet(&mut a, &mut b, task("x", "von A", done));
    }
    // Drüben ändert sich noch einmal, was er nicht anfasst.
    foreign(&mut a, &mut b, &id, &text("von A!", true), T0 + 7 * MIN);
    e.put(&mut b, task("x", "eins", false), T0 + 8 * MIN);
    quiet(&mut a, &mut b, task("x", "von A!", false));
    e.put(&mut b, task("x", "eins", true), T0 + 8 * MIN + SEC);
    quiet(&mut a, &mut b, task("x", "von A!", true));

    let (p, mut heads) = form_on_b(&mut a, &mut b);
    let mut shown = at_company("eins", "");
    a.update_person(&p, &at_company("von A", ""), T0 + 9 * MIN)
        .unwrap();
    pull(&a, &mut b);
    for (n, note) in ["n", "no", "not"].into_iter().enumerate() {
        let mut input = shown.clone();
        input.note = note.into();
        let at = T0 + 10 * MIN + n as i64 * SEC;
        let (saved, mark) = b
            .update_person_from(&p, &input, &shown, &heads, at)
            .unwrap();
        assert_eq!(saved.data, at_company("von A", note));
        (shown, heads) = (saved.data, mark);
        settled(&mut a, &mut b);
        assert!(b.sync_conflicts().unwrap().is_empty());
    }
}

/// Nie gekoppelt: Was ein anderes Fenster änderte oder zurücknahm, ergibt hier keine Konfliktzeile.
#[test]
fn a_device_without_peers_gets_no_rows_from_a_second_window() {
    let open = |base: &[Block]| {
        let mut s = Store::open_in_memory()
            .unwrap()
            .with_device("dev-a")
            .unwrap();
        s.ensure_library_id().unwrap();
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, base, T0).unwrap();
        let e = Editor::open(&s, &id);
        (s, e)
    };
    // Text drüben in die anlegende Version zusammengefasst, Häkchen hier.
    let (mut s, mut e) = open(&[task("x", "eins", false)]);
    let id = e.id.clone();
    s.save_document(&id, &[task("x", "zwei", false)], T0 + 5 * SEC)
        .unwrap();
    assert_eq!(version_count(&s, &id, "x"), 1);
    e.put(&mut s, task("x", "eins", true), T0 + 10 * SEC);
    assert_eq!(blocks(&s, &id), [task("x", "zwei", true)]);
    assert_eq!(offered(&s), [""; 0]);
    // Drüben geändert und später zurückgenommen, hier dasselbe Feld.
    for (there, here) in [
        (task("x", "eins", true), task("x", "eins", true)),
        (task("x", "zwei", false), task("x", "drei", false)),
    ] {
        let (mut s, mut e) = open(&[task("x", "eins", false)]);
        let id = e.id.clone();
        s.save_document(&id, &[there], T0 + MIN).unwrap();
        s.save_document(&id, &[task("x", "eins", false)], T0 + 2 * MIN)
            .unwrap();
        e.put(&mut s, here.clone(), T0 + 3 * MIN);
        assert_eq!(blocks(&s, &id), [here]);
        assert_eq!(offered(&s), [""; 0]);
    }
}

#[test]
fn a_person_without_peers_gets_no_rows_from_a_second_window() {
    let mut s = Store::open_in_memory()
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    s.ensure_library_id().unwrap();
    let before = at_company("eins", "");
    // Notiz drüben in die anlegende Version zusammengefasst, Firma hier.
    let p = s.create_person(&before, T0).unwrap().id;
    let heads = s.person_heads(&p).unwrap();
    s.update_person(&p, &at_company("eins", "N"), T0 + 5 * SEC)
        .unwrap();
    let (saved, _) = s
        .update_person_from(&p, &at_company("zwei", ""), &before, &heads, T0 + 10 * SEC)
        .unwrap();
    assert_eq!(saved.data, at_company("zwei", "N"));
    assert_eq!(offered(&s), [""; 0]);
    // Firma drüben geändert und später zurückgenommen.
    let p = s.create_person(&before, T0).unwrap().id;
    let heads = s.person_heads(&p).unwrap();
    s.update_person(&p, &at_company("T", ""), T0 + MIN).unwrap();
    s.update_person(&p, &before, T0 + 2 * MIN).unwrap();
    s.update_person_from(&p, &at_company("zwei", ""), &before, &heads, T0 + 3 * MIN)
        .unwrap();
    assert_eq!(offered(&s), [""; 0]);
}

fn marked(heads: &Heads) -> usize {
    serde_json::from_str::<Vec<serde_json::Value>>(heads)
        .unwrap()
        .len()
}

/// Gekoppelt: Häkchen hier, Text dort, das Weitertippen dort in dieselbe Version zusammengefasst. Niemand hat das
/// Häkchen neu eingegeben, auch wenn die gezeigte Version inzwischen eine spätere Revision hat.
#[test]
fn a_later_revision_with_another_text_does_not_contest_the_tick() {
    // Neu: Der Block entsteht hier, kurz bevor er geöffnet wird. Älter: Er besteht seit Minuten.
    for age in [SEC, 10 * MIN] {
        let (_d, mut a, mut b, e) = opened(&[para("y", "y")]);
        let id = e.id.clone();
        let of = |text: &str, done| [para("y", "y"), task("x", text, done)];
        let at = T0 + 20 * MIN;
        b.save_document(&id, &of("eins", false), at - age).unwrap();
        b.save_document(&id, &of("eins z", false), at).unwrap();
        let mut e = Editor::open(&b, &id);
        let n = version_count(&b, &id, "x");
        b.save_document(&id, &of("eins zwei", false), at + 5 * SEC)
            .unwrap();
        assert_eq!(version_count(&b, &id, "x"), n);
        e.put(&mut b, task("x", "eins z", true), at + 10 * SEC);
        assert_eq!(blocks(&b, &id), of("eins zwei", true));
        // Eine gewöhnliche Bearbeitung: Es bleibt kein zweiter Kopf stehen.
        assert_eq!(marked(&b.document_heads(&id).unwrap().blocks["x"]), 1);
        settled(&mut a, &mut b);
        assert_eq!(offered(&b), [""; 0]);

        let p = b
            .create_person(&at_company("eins", ""), at - age)
            .unwrap()
            .id;
        b.update_person(&p, &at_company("eins", "N"), at).unwrap();
        let heads = b.person_heads(&p).unwrap();
        b.update_person(&p, &at_company("eins", "Notiz"), at + 5 * SEC)
            .unwrap();
        assert_ne!(heads, b.person_heads(&p).unwrap());
        let (before, input) = (at_company("eins", "N"), at_company("zwei", "N"));
        let (saved, _) = b
            .update_person_from(&p, &input, &before, &heads, at + 10 * SEC)
            .unwrap();
        assert_eq!(saved.data, at_company("zwei", "Notiz"));
        assert_eq!(marked(&b.person_heads(&p).unwrap()), 1);
        settled(&mut a, &mut b);
        assert_eq!(offered(&b), [""; 0]);
    }
}

/// Die Kopplung endet, während der Editor noch offen ist: Was das andere Gerät zurücknahm, bleibt trotzdem wählbar.
#[test]
fn a_change_taken_back_stays_selectable_after_the_pairing_ends() {
    let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false)]);
    let id = e.id.clone();
    foreign(
        &mut a,
        &mut b,
        &id,
        &[task("x", "eins", true)],
        T0 + 2 * MIN,
    );
    let r = e.put(&mut b, task("x", "eins", true), T0 + 3 * MIN);
    assert!(r.is_empty() && r.saved.is_empty(), "{r:?}");
    foreign(
        &mut a,
        &mut b,
        &id,
        &[task("x", "eins", false)],
        T0 + 4 * MIN,
    );
    b.remove_sync_peer("dev-x").unwrap();
    e.put(&mut b, task("x", "von B", true), T0 + 5 * MIN);
    assert_eq!(blocks(&b, &id), [task("x", "von B", true)]);
    let c = only(&b);
    b.resolve_conflict(&c, &c.other_uids[0], T0 + 6 * MIN)
        .unwrap();
    assert_eq!(blocks(&b, &id), [task("x", "von B", false)]);
}

#[test]
fn a_person_field_taken_back_stays_selectable_after_the_pairing_ends() {
    let (_d, mut a, mut b, _) = opened(&[para("x", "x")]);
    let (p, heads) = form_on_b(&mut a, &mut b);
    let before = at_company("eins", "");
    a.update_person(&p, &at_company("T", ""), T0 + 2 * MIN)
        .unwrap();
    pull(&a, &mut b);
    b.update_person_from(&p, &at_company("T", ""), &before, &heads, T0 + 3 * MIN)
        .unwrap();
    a.update_person(&p, &before, T0 + 4 * MIN).unwrap();
    pull(&a, &mut b);
    b.remove_sync_peer("dev-x").unwrap();
    let input = at_company("T", "Notiz");
    let (saved, _) = b
        .update_person_from(&p, &input, &before, &heads, T0 + 5 * MIN)
        .unwrap();
    assert_eq!(saved.data, input);
    assert_eq!(offered(&b), ["eins"]);
}

/// Nach dem Ende der Kopplung schreibt nur noch dieses Gerät: Ein zweites Fenster ergibt keine Konfliktzeile, auch
/// nicht auf dem, was vom anderen Gerät stammt.
#[test]
fn own_writes_after_the_pairing_ends_make_no_rows() {
    let (_d, mut a, mut b, e) = opened(&[task("x", "eins", false)]);
    let id = e.id;
    foreign(
        &mut a,
        &mut b,
        &id,
        &[task("x", "von A", false)],
        T0 + 2 * MIN,
    );
    let (p, _) = form_on_b(&mut a, &mut b);
    let before = at_company("von A", "");
    a.update_person(&p, &before, T0 + 2 * MIN).unwrap();
    pull(&a, &mut b);
    b.remove_sync_peer("dev-x").unwrap();
    for here in [task("x", "von A", true), task("x", "von B", false)] {
        let shown = blocks(&b, &id);
        let mut e = Editor::open(&b, &id);
        b.save_document(
            &id,
            &[task("x", "zwei", !here.props["checked"].as_bool().unwrap())],
            T0 + 3 * MIN,
        )
        .unwrap();
        b.save_document(&id, &shown, T0 + 4 * MIN).unwrap();
        e.put(&mut b, here.clone(), T0 + 5 * MIN);
        assert_eq!(blocks(&b, &id), [here]);
        assert_eq!(offered(&b), [""; 0]);
    }
    let heads = b.person_heads(&p).unwrap();
    b.update_person(&p, &at_company("T", ""), T0 + 3 * MIN)
        .unwrap();
    b.update_person(&p, &before, T0 + 4 * MIN).unwrap();
    b.update_person_from(&p, &at_company("von B", ""), &before, &heads, T0 + 5 * MIN)
        .unwrap();
    assert_eq!(offered(&b), [""; 0]);
}

/// Das andere Gerät ändert den gezeigten Text und nimmt es binnen Sekunden zurück, in derselben Version: Diese spätere
/// Revision hat es neu eingegeben, der Editor kennt sie nicht.
#[test]
fn a_text_entered_again_in_the_shown_version_stays_selectable() {
    let (_d, mut a, mut b, e) = opened(&[para("x", "eins")]);
    let id = e.id;
    let (p, _) = form_on_b(&mut a, &mut b);
    let at = T0 + 2 * MIN;
    foreign(&mut a, &mut b, &id, &[para("x", "t1")], at);
    a.update_person(&p, &at_company("t1", ""), at).unwrap();
    pull(&a, &mut b);
    let (mut e, heads) = (Editor::open(&b, &id), b.person_heads(&p).unwrap());
    let n = version_count(&a, &id, "x");
    for (i, text) in ["t2", "t1"].into_iter().enumerate() {
        let at = at + (5 + 5 * i as i64) * SEC;
        a.save_document(&id, &[para("x", text)], at).unwrap();
        a.update_person(&p, &at_company(text, ""), at).unwrap();
    }
    assert_eq!(version_count(&a, &id, "x"), n);
    pull(&a, &mut b);

    e.put(&mut b, para("x", "B"), T0 + 3 * MIN);
    assert_eq!(blocks(&b, &id), [para("x", "B")]);
    assert_eq!(offered(&b), ["t1"]);
    let (saved, _) = b
        .update_person_from(
            &p,
            &at_company("B", ""),
            &at_company("t1", ""),
            &heads,
            T0 + 3 * MIN,
        )
        .unwrap();
    assert_eq!(saved.data, at_company("B", ""));
    settled(&mut a, &mut b);
    assert_eq!(offered(&b), ["t1", "t1"]);
}

/// Der angelegte Block selbst ist gezeigt, dort kommt innerhalb von 30 s nur Text dazu.
#[test]
fn a_tick_here_and_a_text_there_within_seconds_make_no_row() {
    let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false)]);
    let id = e.id.clone();
    b.save_document(&id, &[task("x", "zwei", false)], T0 + MIN + 5 * SEC)
        .unwrap();
    e.put(&mut b, task("x", "eins", true), T0 + MIN + 10 * SEC);
    assert_eq!(blocks(&b, &id), [task("x", "zwei", true)]);
    settled(&mut a, &mut b);
    assert_eq!(offered(&b), [""; 0]);
}

/// Zweimal über Ungesehenes geschrieben, dann gelöscht: Der ungesehene Text bleibt, ob zusammengefasst wurde oder nicht.
#[test]
fn removing_after_editing_twice_keeps_the_unseen_text() {
    for apart in [SEC, 2 * MIN] {
        let (_d, mut a, mut b, mut e) = opened(&[task("x", "eins", false), para("y", "y")]);
        let on_a = [task("x", "von A", false), para("y", "y")];
        foreign(&mut a, &mut b, &e.id.clone(), &on_a, T0 + 2 * MIN);
        let at = T0 + 3 * MIN;
        e.put(&mut b, task("x", "eins", true), at);
        e.put(
            &mut b,
            block(
                "x",
                "checkListItem",
                json!({ "checked": true, "rot": true }),
                "eins",
            ),
            at + apart,
        );
        assert_eq!(texts_of(&b, &e.id), ["von A", "y"]);
        e.remove(&mut b, "x", at + 5 * MIN);
        assert_eq!(texts_of(&b, &e.id), ["von A", "y"]);
        settled(&mut a, &mut b);
        assert_eq!(only(&b).kind, "deleted");
    }
}

/// Die Texte der Blöcke, wie angezeigt.
fn texts_of(s: &Store, id: &str) -> Vec<String> {
    let text = |b: &Block| {
        b.content.as_ref().unwrap()[0]["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    blocks(s, id).iter().map(text).collect()
}

/// Was die offenen Konflikte neben den Gewinnern bieten.
fn offered(s: &Store) -> Vec<String> {
    let all = s.sync_conflicts().unwrap();
    all.iter().flat_map(|c| others(s, c)).collect()
}

/// Wählt im einzigen Konflikt die Fassung mit diesem Text.
fn choose(s: &mut Store, text: &str, at: i64) {
    let c = only(s);
    let uid = c.other_uids.iter().find(|u| value(s, &c, u) == text);
    s.resolve_conflict(&c, uid.unwrap(), at).unwrap();
}

/// Nur eine wirkliche Änderung holt eine Notiz aus dem Papierkorb zurück.
#[test]
fn an_unchanged_block_does_not_restore_a_trashed_note() {
    let (_d, mut a, mut b, e) = opened(&[para("x", "eins")]);
    let id = e.id.clone();
    let mut base = e.base();
    base.edited = vec![EditedBlock {
        id: "x".into(),
        heads: b.document_heads(&id).unwrap().blocks.get("x").cloned(),
        before: Some(para("x", "eins")),
    }];
    a.trash(&id, T0 + 2 * MIN).unwrap();
    pull(&a, &mut b);
    let r = b.save_document_from(&id, &e.blocks, &base, T0 + 3 * MIN);
    assert!(matches!(r, Err(Error::Invalid(_))), "{r:?}");
    assert!(b.get_meta(&id).unwrap().deleted_at.is_some());
    settled(&mut a, &mut b);
}

#[test]
fn an_unreadable_mark_is_an_error() {
    let (_d, _a, mut b, mut e) = opened(&[para("x", "eins")]);
    let id = e.id.clone();
    e.blocks = vec![para("x", "zwei"), para("neu", "neu")];
    let good = e.base();
    let mut bad = [good.clone(), good.clone(), good];
    bad[0].edited[0].heads = Some("kaputt".into());
    bad[1].structure = Some(String::new());
    bad[2].meta = "{}".into();
    for base in &bad {
        let err = b
            .save_document_from(&id, &e.blocks, base, T0 + 2 * MIN)
            .unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{err}");
    }
    assert_eq!(blocks(&b, &id), [para("x", "eins")]);
    assert!(b
        .set_title_from(&id, "neu", "", "kaputt", T0 + 2 * MIN)
        .is_err());
}

/// Blöcke, die weder als bearbeitet noch als entfernt genannt sind, bleiben, wie sie sind.
#[test]
fn unnamed_blocks_are_never_touched() {
    let (_d, mut a, mut b, mut e) = opened(&[para("x", "eins"), para("y", "zwei")]);
    let id = e.id.clone();
    e.blocks = vec![para("x", "eins!")];
    let mut base = e.base();
    base.removed.clear();
    base.structure = None;
    let r = b
        .save_document_from(&id, &e.blocks, &base, T0 + 2 * MIN)
        .unwrap();
    let want = [para("x", "eins!"), para("y", "zwei")];
    assert_eq!(r.merged.unwrap().blocks, want);
    settled(&mut a, &mut b);
    assert_eq!(blocks(&a, &id), want);
}

/// Ohne Unbekanntes entsteht mit Ausgangsstand genau, was `save_document` schreibt.
#[test]
fn without_unknown_versions_nothing_changes() {
    let steps: [(i64, Vec<Block>); 8] = [
        (2 * MIN, vec![task("x", "eins!", false), para("y", "zwei")]),
        (
            2 * MIN + SEC,
            vec![task("x", "eins!!", false), para("y", "zwei")],
        ),
        (
            2 * MIN + 2 * SEC,
            vec![task("x", "eins!!", true), para("y", "zwei")],
        ),
        (
            2 * MIN + 3 * SEC,
            vec![
                para("y", "zwei"),
                para("z", "drei"),
                task("x", "eins!!", true),
            ],
        ),
        (
            2 * MIN + 4 * SEC,
            vec![para("z", "drei"), task("x", "eins!!", true)],
        ),
        (
            2 * MIN + 5 * SEC,
            vec![
                para("y", "zwei"),
                para("z", "drei"),
                task("x", "eins!!", true),
            ],
        ),
        (
            4 * MIN,
            vec![Block {
                children: vec![para("z", "drei?")],
                ..para("y", "zwei")
            }],
        ),
        (4 * MIN + SEC, vec![para("y", "zwei"), para("z", "drei?")]),
    ];
    // Gekoppelt und nicht, ohne und mit offenem Konflikt.
    for (paired, conflicted) in [(true, false), (false, false), (true, true)] {
        let base = [task("x", "eins", false), para("y", "zwei")];
        let shapes = |with_base: bool| {
            let (_d, _a, mut b, mut e) = opened(&base);
            let id = e.id.clone();
            if conflicted {
                let (d, _, c, cid) = conflict(
                    &base,
                    &[task("x", "von A", false), para("y", "zwei")],
                    &[task("x", "von B", false), para("y", "zwei")],
                );
                b = c;
                e = Editor::open(&b, &cid);
                std::mem::forget(d);
            } else if !paired {
                b.remove_sync_peer("dev-x").unwrap();
            }
            let id = if conflicted { e.id.clone() } else { id };
            let mut out = vec![];
            for (at, blocks) in &steps {
                let at = T0 + 4 * MIN + at;
                let r = if with_base {
                    e.blocks = blocks.clone();
                    let mut r = e.save(&mut b, at).unwrap();
                    assert_eq!(r.merged, None);
                    r.saved.clear();
                    r.saved_structure = None;
                    r
                } else {
                    b.save_document(&id, blocks, at).unwrap()
                };
                assert_eq!(b.get_document(&id).unwrap().blocks, *blocks);
                out.push(format!("{r:?} {:?}", shape(&b)));
            }
            out
        };
        assert_eq!(shapes(true), shapes(false), "{paired} {conflicted}");
    }
}

/// Alle Einträge ohne zufällige Kennungen: `uid`s und Uhr als laufende Nummern.
fn shape(s: &Store) -> Vec<String> {
    let all = s.export_changes(&Default::default(), usize::MAX).unwrap();
    let uids: Vec<&String> = all.entries.iter().map(|e| &e.uid).collect();
    all.entries
        .iter()
        .map(|e| {
            let mut r = e.record.clone();
            let fields = r.as_object_mut().unwrap();
            for k in ["uid", "hlc", "document_id", "known"] {
                fields.remove(k);
            }
            let mut text = format!("{:?} {} {} {r}", e.kind, e.origin_device, e.rev);
            for (i, u) in uids.iter().enumerate() {
                text = text.replace(u.as_str(), &format!("#{i}"));
            }
            text
        })
        .collect()
}

// ------------------------------------------------------------------ Ansehen und beantworten (review.rs)

#[track_caller]
fn view(s: &Store) -> ConflictView {
    let mut all = s.conflict_views(None).unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

/// Wählt aus `v` die Fassung an der Stelle `side`.
fn pick(s: &mut Store, v: &ConflictView, side: usize, now: i64) -> Result<()> {
    s.resolve_shown_conflict(&v.conflict, &v.seen, &v.sides[side].uid, now)
}

#[track_caller]
fn is_settled(r: Result<()>, text: &str) {
    match r {
        Err(Error::Settled(t)) => assert!(t.starts_with(text), "{t}"),
        r => panic!("{r:?}"),
    }
}
const DECIDED: &str = "Das ist schon entschieden.";
const CHANGED: &str = "Hier hat sich inzwischen etwas geändert.";

/// Jede Seite ist genau das, was ihre Wahl ergibt.
#[test]
fn a_conflict_shows_what_choosing_gives() {
    let base = [task("x", "eins", false), para("y", "y")];
    let on_a = [task("x", "Variante A", true), para("y", "y")];
    let on_b = [task("x", "Variante B", false), para("y", "y")];
    for side in 0..2 {
        let (_d, mut a, mut b, id) = conflict(&base, &on_a, &on_b);
        a.set_title(&id, "Einkauf", T0 + 4 * MIN).unwrap();
        let v = view(&a);
        assert_eq!((v.title.as_str(), &v.conflict), ("Einkauf", &only(&a)));
        let of = |s: &ConflictSide| (s.device.clone(), s.at, s.current, s.text.clone());
        let sides: Vec<_> = v.sides.iter().map(of).collect();
        let want = |device: &str, at: i64, current| (device.to_string(), T0 + at, current, None);
        assert_eq!(
            sides,
            [want("dev-b", 3 * MIN, true), want("dev-a", 2 * MIN, false)]
        );
        // Das Häkchen ist unstrittig und gilt in beiden.
        assert_eq!(v.sides[0].block, Some(task("x", "Variante B", true)));
        assert_eq!(v.sides[1].block, Some(task("x", "Variante A", true)));
        assert_eq!(v.fields, ["content"]);
        pick(&mut a, &v, side, T0 + 5 * MIN).unwrap();
        assert_eq!(Some(&blocks(&a, &id)[0]), v.sides[side].block.as_ref());
        arrives(&a, &mut b);
        assert_eq!(b.conflict_views(None).unwrap(), []);
    }
}

#[test]
fn a_conflict_names_what_differs_beside_the_text() {
    let red = |c: &str| block("x", "paragraph", json!({ "textColor": c }), "eins");
    let (_d, a, _b, id) = conflict(&[red("default")], &[red("red")], &[red("blue")]);
    let v = view(&a);
    assert_eq!(v.fields, ["props.textColor"]);
    let shown: Vec<_> = v.sides.iter().map(|s| s.block.clone().unwrap()).collect();
    assert_eq!(shown, [red("blue"), red("red")]);
    assert_eq!(a.conflict_views(Some(&id)).unwrap(), [v]);
    assert_eq!(a.conflict_views(Some("andere")).unwrap(), []);
}

#[test]
fn a_title_and_a_person_field_show_their_values() {
    let (_d, a, _b, _) = title_conflict();
    let v = view(&a);
    let texts = |v: &ConflictView| -> Vec<Option<String>> {
        v.sides.iter().map(|s| s.text.clone()).collect()
    };
    let some = |t: &str| Some(t.to_string());
    assert_eq!(texts(&v), [some("Titel B"), some("Titel A")]);
    assert_eq!(
        (v.title.as_str(), v.fields.as_slice()),
        ("Titel B", &["title".to_string()][..])
    );
    assert!(v.sides.iter().all(|s| s.block.is_none()));

    let d = tmp();
    let mut a = store_a();
    let mut p = PersonData {
        first_name: "Erika".into(),
        ..PersonData::default()
    };
    let id = a.create_person(&p, T0).unwrap().id;
    let mut b = twin(&a, &d.0, "dev-b");
    let mail = |label: &str, value: &str| LabeledValue {
        label: label.into(),
        value: value.into(),
    };
    p.emails = vec![mail("Arbeit", "a@x.example"), mail("", "b@x.example")];
    a.update_person(&id, &p, T0 + MIN).unwrap();
    p.emails = vec![mail("Privat", "a@x.example")];
    b.update_person(&id, &p, T0 + 2 * MIN).unwrap();
    pull(&a, &mut b);
    arrives(&b, &mut a);
    let v = view(&a);
    assert_eq!(
        (v.title.as_str(), v.fields.as_slice()),
        ("Erika", &["emails".to_string()][..])
    );
    let want = [
        some("Privat: a@x.example"),
        some("Arbeit: a@x.example\nb@x.example"),
    ];
    assert_eq!(texts(&v), want);
    pick(&mut a, &v, 1, T0 + 3 * MIN).unwrap();
    assert_eq!(a.get_person(&id).unwrap().data.emails.len(), 2);
}

/// Geändert gegen gelöscht, ohne weitere Fassung daneben.
#[test]
fn a_deleted_conflict_shows_the_block_and_no_block() {
    let (_d, mut a, _b, id) = conflict(
        &[para("x", "eins"), para("y", "y")],
        &[para("y", "y")],
        &[para("x", "B"), para("y", "y")],
    );
    let v = view(&a);
    let sides: Vec<_> = v
        .sides
        .iter()
        .map(|s| (s.current, s.block.clone()))
        .collect();
    assert_eq!(sides, [(true, Some(para("x", "B"))), (false, None)]);
    assert_eq!(v.sides[1].device, "dev-a");
    assert_eq!((v.conflict.kind.as_str(), v.fields.len()), ("deleted", 0));
    assert_eq!(v.more, []);
    pick(&mut a, &v, 1, T0 + 5 * MIN).unwrap();
    assert_eq!(blocks(&a, &id), [para("y", "y")]);
}

#[test]
fn a_second_answer_is_settled() {
    let (_d, mut a, mut b, id) = text_conflict();
    let (on_a, on_b) = (view(&a), view(&b));
    assert_eq!(on_a, on_b);
    pick(&mut a, &on_a, 1, T0 + 5 * MIN).unwrap();
    pull(&a, &mut b);
    is_settled(pick(&mut b, &on_b, 0, T0 + 6 * MIN), DECIDED);
    assert_eq!(blocks(&b, &id), [para("x", "Variante A")]);
}

/// Die Konfliktzeile bleibt dieselbe, wenn eine Fassung nur fortgeschrieben wird. Gewählt würde trotzdem etwas, das
/// niemand gesehen hat, bzw. es verschwände.
#[test]
fn nothing_is_chosen_that_was_not_shown() {
    let (_d, _a, mut b, id) = text_conflict();
    let v = view(&b);
    b.save_document(&id, &[para("x", "Variante B!")], T0 + 3 * MIN + SEC)
        .unwrap();
    assert_eq!(only(&b), v.conflict);
    for side in 0..2 {
        is_settled(pick(&mut b, &v, side, T0 + 4 * MIN), CHANGED);
    }
    assert_eq!(blocks(&b, &id), [para("x", "Variante B!")]);
    let v = view(&b);
    pick(&mut b, &v, 1, T0 + 4 * MIN).unwrap();

    let (_d, _a, mut b, id) = title_conflict();
    let v = view(&b);
    // Eine Bearbeitung daneben stört nicht.
    b.save_document(&id, &[para("x", "zwei")], T0 + 3 * MIN + SEC)
        .unwrap();
    assert_eq!(view(&b).seen, v.seen);
    b.set_title(&id, "Titel B!", T0 + 3 * MIN + SEC).unwrap();
    is_settled(pick(&mut b, &v, 1, T0 + 4 * MIN), CHANGED);
}

/// Im Papierkorb steht nichts zur Wahl, und eine Wahl aus der alten Ansicht holt es nicht heraus.
#[test]
fn a_trashed_object_has_nothing_to_choose() {
    let (d, a, b, p) = person_conflict();
    let person = (d, a, b, p.id);
    let cases = [
        (text_conflict(), false),
        (title_conflict(), false),
        (person, true),
    ];
    for ((_d, mut a, mut b, id), person) in cases {
        let trashed = |s: &Store| {
            let at = if person {
                s.get_person(&id).unwrap().deleted_at
            } else {
                s.get_meta(&id).unwrap().deleted_at
            };
            at.is_some()
        };
        let old = view(&b);
        assert_eq!(b.open_conflict_count().unwrap(), 1);
        if person {
            a.trash_person(&id, T0 + 5 * MIN).unwrap();
        } else {
            a.trash(&id, T0 + 5 * MIN).unwrap();
        }
        arrives(&a, &mut b);
        for s in [&a, &b] {
            assert!(trashed(s));
            assert_eq!(s.conflict_views(None).unwrap(), []);
            assert_eq!(s.conflict_views(Some(&id)).unwrap(), []);
            assert_eq!(s.open_conflict_count().unwrap(), 0);
        }
        let before = b.version_vector().unwrap();
        for side in 0..2 {
            is_settled(pick(&mut b, &old, side, T0 + 6 * MIN), CHANGED);
        }
        assert_eq!(b.version_vector().unwrap(), before);
        assert!(trashed(&b));
        // Wiederhergestellt steht er wieder da.
        if person {
            a.restore_person(&id, T0 + 7 * MIN).unwrap();
        } else {
            a.restore(&id, T0 + 7 * MIN).unwrap();
        }
        arrives(&a, &mut b);
        assert_eq!(b.open_conflict_count().unwrap(), 1);
        let again = view(&b);
        pick(&mut b, &again, 1, T0 + 8 * MIN).unwrap();
        arrives(&b, &mut a);
        for s in [&a, &b] {
            assert!(!trashed(s));
            assert_eq!(s.open_conflict_count().unwrap(), 0);
        }
    }
}

/// Zwei Konflikte in einer Notiz: Jeder wird für sich beantwortet, der andere bleibt, wie er gezeigt wurde.
#[test]
fn two_conflicts_in_one_note_are_answered_one_by_one() {
    for (title, first) in [(false, 0), (false, 1), (true, 0), (true, 1)] {
        let d = tmp();
        let mut a = store_a();
        let id = a.create_document(T0, TZ, None).unwrap().id;
        let both = |s: &mut Store, text: &str, at: i64| {
            let y = if title { "zwei" } else { text };
            s.save_document(&id, &[para("x", text), para("y", y)], T0 + at)
                .unwrap();
            if title {
                s.set_title(&id, text, T0 + at).unwrap();
            }
        };
        both(&mut a, "zwei", MIN);
        let mut b = twin(&a, &d.0, "dev-b");
        both(&mut a, "A", 20 * MIN);
        both(&mut b, "B", 30 * MIN);
        pull(&a, &mut b);
        arrives(&b, &mut a);
        let shown = a.conflict_views(Some(&id)).unwrap();
        let targets: Vec<_> = shown.iter().map(|v| v.conflict.target.as_str()).collect();
        assert_eq!(targets, if title { ["title", "x"] } else { ["x", "y"] });
        let (one, other) = (&shown[first], &shown[1 - first]);
        pick(&mut a, one, 1, T0 + 40 * MIN).unwrap();
        let left = view(&a);
        assert_eq!(
            (&left.conflict, &left.sides, &left.seen),
            (&other.conflict, &other.sides, &other.seen)
        );
        is_settled(pick(&mut a, one, 0, T0 + 41 * MIN), DECIDED);
        pick(&mut a, other, 0, T0 + 42 * MIN).unwrap();
        arrives(&a, &mut b);
        for s in [&a, &b] {
            assert_eq!(s.conflict_views(None).unwrap(), []);
            let doc = s.get_document(&id).unwrap();
            let of = |v: &ConflictView| if v == one { "A" } else { "B" };
            assert_eq!(doc.blocks[0], para("x", of(&shown[usize::from(title)])));
            if title {
                assert_eq!(doc.meta.title, of(&shown[0]));
            } else {
                assert_eq!(doc.blocks[1], para("y", of(&shown[1])));
            }
        }
    }
}

/// Neben einer Löschung zeigt der Konflikt nur eine Fassung. Kommt still eine weitere dazu, löscht „Löschen“ sie nicht.
#[test]
fn deleting_does_not_take_a_variant_that_came_later() {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    let y = para("y", "y");
    a.save_document(&id, &[para("x", "eins"), y.clone()], T0 + MIN)
        .unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    a.save_document(&id, std::slice::from_ref(&y), T0 + 4 * MIN)
        .unwrap();
    b.save_document(&id, &[para("x", "B"), y.clone()], T0 + 3 * MIN)
        .unwrap();
    c.save_document(&id, &[para("x", "C"), y.clone()], T0 + 2 * MIN)
        .unwrap();
    pull(&b, &mut a);
    let v = view(&a);
    pull(&c, &mut a);
    assert_eq!((&only(&a), &view(&a).sides), (&v.conflict, &v.sides));
    is_settled(pick(&mut a, &v, 1, T0 + 5 * MIN), CHANGED);
    assert_eq!(blocks(&a, &id)[0], para("x", "B"));
}

/// Marken von `s` und von vorher: was ein Editor meldet, der eben übernommen hat.
fn adopted(before: &DocumentHeads, s: &Store, id: &str) -> AdoptedOver {
    let now = s.document_heads(id).unwrap();
    let old = |b: &String| before.blocks.get(b).cloned();
    let blocks = now.blocks.iter().chain(&before.blocks);
    AdoptedOver {
        meta: (now.meta != before.meta).then(|| before.meta.clone()),
        structure: (now.structure != before.structure).then(|| before.structure.clone()),
        blocks: blocks
            .filter(|(b, _)| before.blocks.get(*b) != now.blocks.get(*b))
            .map(|(b, _)| (b.clone(), old(b)))
            .collect(),
    }
}

#[test]
fn an_adopted_change_names_its_device() {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    let object = SyncObject::Document(id.clone());
    let save = |s: &mut Store, x: &str, y: &str, at: i64| {
        s.save_document(&id, &[para("x", x), para("y", y)], T0 + at * MIN)
            .unwrap();
    };
    save(&mut a, "eins", "zwei", 1);
    let mut b = twin(&a, &d.0, "dev-b");
    let heads = |s: &Store| s.document_heads(&id).unwrap();
    let from = |s: &Store, before: &DocumentHeads| {
        s.last_foreign_device(&object, &adopted(before, s, &id))
            .unwrap()
    };
    // Von B, auch wenn hier danach an anderer Stelle gespeichert wurde.
    let shown = heads(&a);
    save(&mut b, "eins B", "zwei", 2);
    pull(&b, &mut a);
    save(&mut a, "eins B", "zwei A", 3);
    assert_eq!(from(&a, &shown).as_deref(), Some("dev-b"));
    // Aus einem anderen Fenster: B's Änderung war hier schon zu sehen.
    let shown = heads(&a);
    save(&mut a, "eins B und A", "zwei A", 5);
    assert_eq!(from(&a, &shown), None);
    // Fortgeschrieben unter derselben Kennung, gelöscht, neu, Titel.
    pull(&a, &mut b);
    save(&mut b, "x", "zwei A", 10);
    pull(&b, &mut a);
    let shown = heads(&a);
    b.save_document(
        &id,
        &[para("x", "xx"), para("y", "zwei A")],
        T0 + 10 * MIN + SEC,
    )
    .unwrap();
    pull(&b, &mut a);
    assert_eq!(from(&a, &shown).as_deref(), Some("dev-b"));
    let shown = heads(&a);
    b.save_document(&id, &[para("x", "xx"), para("neu", "neu")], T0 + 11 * MIN)
        .unwrap();
    pull(&b, &mut a);
    let over = adopted(&shown, &a, &id);
    assert_eq!(over.blocks.len(), 2);
    for block in ["y", "neu"] {
        let only = AdoptedOver {
            blocks: over
                .blocks
                .clone()
                .into_iter()
                .filter(|(b, _)| b == block)
                .collect(),
            ..Default::default()
        };
        assert_eq!(
            a.last_foreign_device(&object, &only).unwrap().as_deref(),
            Some("dev-b")
        );
    }
    let shown = heads(&a);
    b.set_title(&id, "Titel", T0 + 12 * MIN).unwrap();
    pull(&b, &mut a);
    assert_eq!(from(&a, &shown).as_deref(), Some("dev-b"));
}

/// Von mehreren das Gerät der jüngsten Änderung, gleich in welcher Reihenfolge sie ankommen und in welchem Block.
#[test]
fn the_newest_adopted_change_names_the_device() {
    for (c_first, b_above) in [(true, true), (false, true), (true, false), (false, false)] {
        let d = tmp();
        let mut a = store_a();
        let id = a.create_document(T0, TZ, None).unwrap().id;
        a.save_document(&id, &[para("x", "eins"), para("y", "zwei")], T0 + MIN)
            .unwrap();
        let shown = a.document_heads(&id).unwrap();
        let mut b = twin(&a, &d.0, "dev-b");
        let mut c = twin(&a, &d.0, "dev-c");
        let above = [para("x", "neu"), para("y", "zwei")];
        let below = [para("x", "eins"), para("y", "neu")];
        let (on_b, on_c) = if b_above {
            (&above, &below)
        } else {
            (&below, &above)
        };
        b.save_document(&id, on_b, T0 + 3 * MIN).unwrap();
        c.save_document(&id, on_c, T0 + 2 * MIN).unwrap();
        for from in if c_first { [&c, &b] } else { [&b, &c] } {
            pull(from, &mut a);
        }
        let over = adopted(&shown, &a, &id);
        let device = a.last_foreign_device(&SyncObject::Document(id), &over);
        assert_eq!(device.unwrap().as_deref(), Some("dev-b"));
    }
}

/// Ein Block vom Laptop, in Fenster 2 gelöscht und, nachdem Fenster 1 das übernahm, dort wieder geholt: Das ist eine
/// Änderung von hier.
#[test]
fn an_undone_deletion_is_not_the_change_of_the_other_device() {
    for undone in [3 * MIN + SEC, 20 * MIN] {
        let d = tmp();
        let mut a = store_a();
        let id = a.create_document(T0, TZ, None).unwrap().id;
        a.save_document(&id, &[para("y", "y")], T0 + MIN).unwrap();
        let mut b = twin(&a, &d.0, "dev-b");
        let both = [para("x", "von B"), para("y", "y")];
        b.save_document(&id, &both, T0 + 2 * MIN).unwrap();
        pull(&b, &mut a);
        a.save_document(&id, &both[1..], T0 + 3 * MIN).unwrap();
        let shown = a.document_heads(&id).unwrap();
        a.save_document(&id, &both, T0 + undone).unwrap();
        let object = SyncObject::Document(id.clone());
        let over = adopted(&shown, &a, &id);
        assert_eq!(over.blocks.get("x"), Some(&None));
        assert_eq!(a.last_foreign_device(&object, &over).unwrap(), None);
        // Schreibt B danach weiter, kam es von dort.
        pull(&a, &mut b);
        let on_b = [para("x", "von B!"), para("y", "y")];
        b.save_document(&id, &on_b, T0 + 30 * MIN).unwrap();
        pull(&b, &mut a);
        let over = adopted(&shown, &a, &id);
        let device = a.last_foreign_device(&object, &over).unwrap();
        assert_eq!(device.as_deref(), Some("dev-b"));
    }
}

#[test]
fn an_adopted_person_names_its_device() {
    let d = tmp();
    let mut a = store_a();
    let mut p = PersonData {
        first_name: "Erika".into(),
        ..PersonData::default()
    };
    let id = a.create_person(&p, T0).unwrap().id;
    let mut b = twin(&a, &d.0, "dev-b");
    let from = |s: &Store, meta: String| {
        let over = AdoptedOver {
            meta: Some(meta),
            ..Default::default()
        };
        s.last_foreign_device(&SyncObject::Person(id.clone()), &over)
            .unwrap()
    };
    let shown = a.person_heads(&id).unwrap();
    p.note = "B".into();
    b.update_person(&id, &p, T0 + MIN).unwrap();
    pull(&b, &mut a);
    assert_eq!(from(&a, shown).as_deref(), Some("dev-b"));
    let shown = a.person_heads(&id).unwrap();
    p.note = "A".into();
    a.update_person(&id, &p, T0 + 2 * MIN).unwrap();
    assert_eq!(from(&a, shown), None);
}

/// Der jüngste Eintrag ist der Papierkorb selbst, zurückgeholt hat sie die ältere Bearbeitung.
#[test]
fn a_restored_note_names_the_device_that_edited_it() {
    for person in [false, true] {
        let d = tmp();
        let mut a = store_a();
        let data = |note: &str| PersonData {
            first_name: "Erika".into(),
            note: note.into(),
            ..PersonData::default()
        };
        let id = if person {
            a.create_person(&data(""), T0).unwrap().id
        } else {
            let id = a.create_document(T0, TZ, None).unwrap().id;
            a.save_document(&id, &[para("x", "eins")], T0 + MIN)
                .unwrap();
            id
        };
        let object = if person {
            SyncObject::Person(id.clone())
        } else {
            SyncObject::Document(id.clone())
        };
        let mut b = twin(&a, &d.0, "dev-b");
        let mut c = twin(&a, &d.0, "dev-c");
        if person {
            b.update_person(&id, &data("B"), T0 + 2 * MIN).unwrap();
            c.trash_person(&id, T0 + 3 * MIN).unwrap();
        } else {
            b.save_document(&id, &[para("x", "B")], T0 + 2 * MIN)
                .unwrap();
            c.trash(&id, T0 + 3 * MIN).unwrap();
        }
        pull(&c, &mut a);
        let known = a.version_vector().unwrap();
        let pkg = b.export_changes(&known, usize::MAX).unwrap();
        let report = a.import_changes(&pkg, T0 + 4 * MIN).unwrap();
        assert_eq!(report.restored_from_trash, std::slice::from_ref(&object));
        assert_eq!(a.restored_by(&object).unwrap().as_deref(), Some("dev-b"));
        // Wer gelöscht hat, holt es selbst zurück.
        pull(&a, &mut c);
        if person {
            c.trash_person(&id, T0 + 5 * MIN).unwrap();
            c.restore_person(&id, T0 + 6 * MIN).unwrap();
        } else {
            c.trash(&id, T0 + 5 * MIN).unwrap();
            c.restore(&id, T0 + 6 * MIN).unwrap();
        }
        pull(&c, &mut a);
        assert_eq!(a.restored_by(&object).unwrap().as_deref(), Some("dev-c"));
    }
}

/// Die Ansichten folgen der Notiz: erst der Titel, dann die Blöcke von oben nach unten, auch verschachtelte.
#[test]
fn conflict_views_follow_the_note() {
    let all = |s: &str, moved: bool| {
        let mut m = para("m", s);
        m.children = vec![para("b", s)];
        if moved {
            vec![para("a", s), m, para("z", s)]
        } else {
            vec![para("z", s), m, para("a", s)]
        }
    };
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &all("eins", false), T0 + MIN).unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    a.save_document(&id, &all("A", false), T0 + 2 * MIN)
        .unwrap();
    a.set_title(&id, "A", T0 + 2 * MIN).unwrap();
    b.save_document(&id, &all("B", false), T0 + 3 * MIN)
        .unwrap();
    b.set_title(&id, "B", T0 + 3 * MIN).unwrap();
    exchange(&mut a, &mut b);
    let order = |s: &Store| -> Vec<String> {
        let views = s.conflict_views(None).unwrap();
        views.into_iter().map(|v| v.conflict.target).collect()
    };
    assert_eq!(order(&a), ["title", "z", "m", "b", "a"]);
    let text = blocks(&a, &id)[0].clone();
    assert_eq!(text, para("z", "B"));
    a.save_document(&id, &all("B", true), T0 + 4 * MIN).unwrap();
    assert_eq!(order(&a), ["title", "a", "m", "b", "z"]);
}

/// Was die Historie nach „Block löschen“ noch zeigt: den geänderten Text an einem Punkt, ob die Änderung älter oder
/// jünger als die Löschung ist. Versprechen kann der Dialog es trotzdem nicht (`afterwards` in `src/lib/conflicts.ts`),
/// siehe `an_edit_before_a_deletion_can_miss_every_history_point`.
#[test]
fn history_after_confirming_a_deletion() {
    for (deleted, edited) in [(30, 10), (10, 30)] {
        let d = tmp();
        let mut a = store_a();
        let id = a.create_document(T0, TZ, None).unwrap().id;
        let y = para("y", "y");
        a.save_document(&id, &[para("x", "eins"), y.clone()], T0 + MIN)
            .unwrap();
        let mut b = twin(&a, &d.0, "dev-b");
        a.save_document(&id, std::slice::from_ref(&y), T0 + deleted * MIN)
            .unwrap();
        b.save_document(&id, &[para("x", "geändert"), y.clone()], T0 + edited * MIN)
            .unwrap();
        exchange(&mut a, &mut b);
        let v = view(&a);
        assert_eq!(v.conflict.kind, "deleted");
        let gone = v.sides.iter().position(|s| s.block.is_none()).unwrap();
        pick(&mut a, &v, gone, T0 + 60 * MIN).unwrap();
        arrives(&a, &mut b);
        for s in [&a, &b] {
            assert_eq!(blocks(s, &id), std::slice::from_ref(&y));
            let points = s.history(&id).unwrap();
            let found = points.iter().any(|p| {
                let then = s.document_at(&id, p.at).unwrap();
                then.contains(&para("x", "geändert"))
            });
            assert!(found, "gelöscht {deleted}, geändert {edited}");
        }
    }
}

/// Der jüngste Punkt der Historie.
fn newest(s: &Store, id: &str) -> Vec<Block> {
    let at = s.history(id).unwrap().last().unwrap().at;
    s.document_at(id, at).unwrap()
}

/// Haben beide getrennt etwas eingefügt, fehlt an keinem späteren Punkt der Absatz des einen, und jeder steht, wo er
/// stand: solange keine spätere Reihenfolge beide nennt, und danach.
#[test]
fn history_keeps_what_both_inserted_while_apart() {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[para("x", "x"), para("y", "y")], T0 + MIN)
        .unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    let own = [para("x", "x"), para("a", "von A"), para("y", "y")];
    a.save_document(&id, &own, T0 + 10 * MIN).unwrap();
    let own = [para("x", "x"), para("y", "y"), para("b", "von B")];
    b.save_document(&id, &own, T0 + 20 * MIN).unwrap();
    exchange(&mut a, &mut b);
    let both = blocks(&a, &id);
    let ids: Vec<&str> = both.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["x", "a", "y", "b"]);
    for s in [&a, &b] {
        assert_eq!(newest(s, &id), both);
    }
    // A schreibt nur um: Die Reihenfolge bleibt ungeschrieben.
    let mut rewritten = both.clone();
    rewritten[1] = para("a", "von A, länger");
    a.save_document(&id, &rewritten, T0 + 30 * MIN).unwrap();
    arrives(&a, &mut b);
    for s in [&a, &b] {
        assert_eq!(newest(s, &id), rewritten);
    }
    // A löscht einen Absatz: Er ist ab da weg, davor nicht.
    let left = [
        rewritten[0].clone(),
        rewritten[1].clone(),
        rewritten[3].clone(),
    ];
    a.save_document(&id, &left, T0 + 40 * MIN).unwrap();
    arrives(&a, &mut b);
    for s in [&a, &b] {
        assert_eq!(newest(s, &id), left);
        assert_eq!(s.document_at(&id, T0 + 35 * MIN).unwrap(), rewritten);
        assert_eq!(s.document_at(&id, T0 + 5 * MIN).unwrap().len(), 2);
    }
    let at = a.history(&id).unwrap().last().unwrap().at;
    a.restore_version(&id, at, T0 + 50 * MIN).unwrap();
    assert_eq!(blocks(&a, &id), left);
}

/// „Block behalten“, danach an drei Tagen weitergeschrieben: Der behaltene Absatz fehlt an keinem Punkt, und den
/// jüngsten wiederherzustellen nimmt nichts weg. Auch mit Unterblock, der an seinem Platz bleibt.
#[test]
fn history_keeps_a_kept_block() {
    for (deleted, edited) in [(30, 10), (10, 30)] {
        let d = tmp();
        let mut a = store_a();
        let id = a.create_document(T0, TZ, None).unwrap().id;
        let mut parent = para("m", "m");
        parent.children = vec![para("x", "eins")];
        let end = para("z", "z");
        a.save_document(
            &id,
            &[para("y", "y"), parent.clone(), end.clone()],
            T0 + MIN,
        )
        .unwrap();
        let mut b = twin(&a, &d.0, "dev-b");
        let without = [para("y", "y"), para("m", "m"), end.clone()];
        a.save_document(&id, &without, T0 + deleted * MIN).unwrap();
        parent.children = vec![para("x", "geändert")];
        b.save_document(&id, &[para("y", "y"), parent, end], T0 + edited * MIN)
            .unwrap();
        exchange(&mut a, &mut b);
        let v = view(&a);
        let kept = v.sides.iter().position(|s| s.block.is_some()).unwrap();
        pick(&mut a, &v, kept, T0 + 60 * MIN).unwrap();
        arrives(&a, &mut b);
        let mut all = blocks(&a, &id);
        assert_eq!(all[1].children, [para("x", "geändert")]);
        for day in 1..=3 {
            all[0] = para("y", &format!("Tag {day}"));
            a.save_document(&id, &all, T0 + day * DAY).unwrap();
            arrives(&a, &mut b);
            for s in [&a, &b] {
                assert_eq!(newest(s, &id), all, "gelöscht {deleted}, Tag {day}");
            }
        }
        let at = b.history(&id).unwrap().last().unwrap().at;
        b.restore_version(&id, at, T0 + 4 * DAY).unwrap();
        assert_eq!(blocks(&b, &id), all);
    }
}

/// Ging die Uhr dessen vor, der den Absatz zuletzt schrieb, bringt die Historie ihn nach dem Löschen nicht zurück.
#[test]
fn history_does_not_bring_back_a_block_from_a_fast_clock() {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[para("x", "eins"), para("y", "y")], T0 + MIN)
        .unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    b.save_document(&id, &[para("x", "geändert"), para("y", "y")], T0 + DAY)
        .unwrap();
    arrives(&b, &mut a);
    // Eine weitere Fassung dazwischen: Die Löschung nennt nur sie.
    a.save_document(&id, &[para("x", "von A"), para("y", "y")], T0 + 10 * MIN)
        .unwrap();
    a.save_document(&id, &[para("y", "y")], T0 + 20 * MIN)
        .unwrap();
    arrives(&a, &mut b);
    for s in [&a, &b] {
        assert_eq!(blocks(s, &id), [para("y", "y")]);
        assert_eq!(newest(s, &id), [para("y", "y")]);
    }
}

/// Schrieb das andere Gerät nach der Änderung am gelöschten Absatz ohne Pause anderswo weiter, endet seine
/// Bearbeitungsphase erst nach der Löschung: Dann zeigt kein Punkt den geänderten Text.
#[test]
fn an_edit_before_a_deletion_can_miss_every_history_point() {
    let d = tmp();
    let mut a = store_a();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.save_document(&id, &[para("x", "eins"), para("y", "y")], T0 + MIN)
        .unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    for n in 0..=12 {
        let x = if n < 3 { "eins" } else { "geändert" };
        let both = [para("x", x), para("y", &format!("y{n}"))];
        b.save_document(&id, &both, T0 + 10 * MIN + n * 10 * SEC)
            .unwrap();
    }
    a.save_document(&id, &[para("y", "y")], T0 + 11 * MIN)
        .unwrap();
    exchange(&mut a, &mut b);
    let v = view(&a);
    let gone = v.sides.iter().position(|s| s.block.is_none()).unwrap();
    pick(&mut a, &v, gone, T0 + 60 * MIN).unwrap();
    let points = a.history(&id).unwrap();
    let shown = |at| {
        let then = a.document_at(&id, at).unwrap();
        then.contains(&para("x", "geändert"))
    };
    assert!(!points.iter().any(|p| shown(p.at)));
}
