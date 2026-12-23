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
