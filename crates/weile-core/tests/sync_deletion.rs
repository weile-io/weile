//! Grabsteine und Löschabfragen (Sync-Etappe 2, Task 9, Regeln 4.6 und 4.7).

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::json;
use weile_core::backup::Reason;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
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
    let d = std::env::temp_dir().join(format!("weile-deletion-{}", uuid::Uuid::now_v7()));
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

fn person(first: &str, last: &str) -> PersonData {
    PersonData {
        first_name: first.into(),
        last_name: last.into(),
        ..PersonData::default()
    }
}

fn tombstones(s: &Store) -> Vec<String> {
    s.export_changes(&BTreeMap::new(), usize::MAX)
        .unwrap()
        .entries
        .into_iter()
        .filter(|e| e.kind == ChangeKind::Deletion)
        .map(|e| e.record["known"].to_string())
        .collect()
}

fn clean(s: &Store) {
    assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
}

/// Anzahl Protokolleinträge, die das Dokument betreffen (alle Geräte).
fn doc_entries(s: &Store, id: &str) -> usize {
    s.export_changes(&BTreeMap::new(), usize::MAX)
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.record.get("document_id").and_then(|v| v.as_str()) == Some(id))
        .count()
}

#[test]
fn purge_writes_tombstone() {
    let mut s = store_a();
    let id = filled(&mut s, &["eins"]);
    s.trash(&id, T0 + 2 * MIN).unwrap();
    let before = serde_json::to_value(s.version_vector().unwrap()).unwrap();
    s.purge(&id, T0 + 3 * MIN).unwrap();
    let t = tombstones(&s);
    assert_eq!(t.len(), 1);
    assert_eq!(t[0], before.to_string());
    clean(&s);

    let x = filled(&mut s, &["x"]);
    let y = filled(&mut s, &["y"]);
    s.trash(&x, T0 + 4 * MIN).unwrap();
    s.trash(&y, T0 + 4 * MIN).unwrap();
    assert_eq!(s.empty_trash(T0 + 5 * MIN).unwrap(), 2);
    assert_eq!(tombstones(&s).len(), 3);

    let p = s.create_person(&person("Erika", "Muster"), T0).unwrap();
    s.trash_person(&p.id, T0 + 6 * MIN).unwrap();
    s.purge_person(&p.id, T0 + 7 * MIN).unwrap();
    assert_eq!(tombstones(&s).len(), 4);

    // Leere, gehaltene Notiz: kein Grabstein.
    let empty = s.create_document(T0, TZ, None).unwrap().id;
    s.trash(&empty, T0 + 8 * MIN).unwrap();
    s.purge(&empty, T0 + 9 * MIN).unwrap();
    assert_eq!(tombstones(&s).len(), 4);
    clean(&s);
}

#[test]
fn purge_without_concurrent_edit_deletes_on_peer() {
    let (_d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    sync(&a, &mut b).unwrap();
    a.trash(&id, T0 + 2 * MIN).unwrap();
    a.purge(&id, T0 + 3 * MIN).unwrap();
    let r = sync(&a, &mut b).unwrap();
    assert_eq!(r.removed, vec![SyncObject::Document(id.clone())]);
    assert!(matches!(b.get_document(&id), Err(Error::NotFound(_))));
    assert!(b.purge_questions().unwrap().is_empty());
    assert_eq!(doc_entries(&b, &id), 0);
    clean(&b);
}

/// A löscht endgültig, B bearbeitet offline; danach beidseitig abgeglichen.
fn purge_vs_edit() -> (TempDir, Store, Store, String) {
    let (d, mut a, mut b) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    sync(&a, &mut b).unwrap();
    a.trash(&id, T0 + 2 * MIN).unwrap();
    a.purge(&id, T0 + 3 * MIN).unwrap();
    b.save_document(&id, &[para("b0", "eins"), para("b1", "neu")], T0 + 4 * MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    (d, a, b, id)
}

fn question(s: &Store) -> PurgeQuestion {
    let qs = s.purge_questions().unwrap();
    assert_eq!(qs.len(), 1, "{qs:?}");
    qs.into_iter().next().unwrap()
}

#[test]
fn purge_vs_edit_asks_on_both_devices() {
    let (_d, a, b, id) = purge_vs_edit();
    let (qa, qb) = (question(&a), question(&b));
    assert_eq!(qa.target, SyncObject::Document(id.clone()));
    assert_eq!(qb.target, qa.target);
    assert_eq!(qa.deletion_uid, qb.deletion_uid);
    assert_eq!(qa.deleted_by, "dev-a");
    assert_eq!(qa.edited_by, vec!["dev-b".to_string()]);
    assert_eq!(qb.edited_by, vec!["dev-b".to_string()]);
    assert!(qb.present_here);
    assert!(!qa.present_here);
    assert!(b.get_document(&id).is_ok());
    assert!(a.get_document(&id).is_err());
    clean(&a);
    clean(&b);
}

#[test]
fn answer_purge_deletes_everywhere() {
    let (_d, mut a, mut b, id) = purge_vs_edit();
    let q = question(&b);
    b.answer_purge_question(&q, false, T0 + 20 * MIN).unwrap();
    assert!(b.get_document(&id).is_err());
    let r = sync(&b, &mut a).unwrap();
    assert_eq!(r.removed, vec![SyncObject::Document(id.clone())]);
    sync(&a, &mut b).unwrap();
    for s in [&a, &b] {
        assert!(s.get_document(&id).is_err());
        assert!(s.purge_questions().unwrap().is_empty());
        assert_eq!(doc_entries(s, &id), 0);
        clean(s);
    }
    // Eine veraltete Frage lässt sich nicht mehr beantworten.
    assert!(matches!(
        a.answer_purge_question(&q, true, T0 + 30 * MIN),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn answer_keep_restores_with_full_history() {
    let (_d, mut a, mut b, id) = purge_vs_edit();
    let q = question(&a);
    a.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    assert!(b.purge_questions().unwrap().is_empty());
    assert!(a.purge_questions().unwrap().is_empty());
    let wanted = a.wanted_objects().unwrap();
    assert_eq!(wanted, vec![SyncObject::Document(id.clone())]);
    let pkg = b.export_objects(&wanted).unwrap();
    assert!(pkg.covers.is_empty());
    a.import_changes(&pkg, T0 + 30 * MIN).unwrap();
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    assert_eq!(a.history(&id).unwrap(), b.history(&id).unwrap());
    for block in ["b0", "b1"] {
        assert_eq!(
            a.block_history(&id, block).unwrap().len(),
            b.block_history(&id, block).unwrap().len()
        );
    }
    assert!(a.wanted_objects().unwrap().is_empty());
    clean(&a);
    clean(&b);
}

#[test]
fn first_answer_wins() {
    // Frühere Antwort „löschen“ (B) gegen spätere „behalten“ (A): auf beiden gilt „löschen“.
    let (_d, mut a, mut b, id) = purge_vs_edit();
    let (qa, qb) = (question(&a), question(&b));
    b.answer_purge_question(&qb, false, T0 + 20 * MIN).unwrap();
    a.answer_purge_question(&qa, true, T0 + 30 * MIN).unwrap();
    sync(&b, &mut a).unwrap();
    sync(&a, &mut b).unwrap();
    for s in [&a, &b] {
        assert!(s.get_document(&id).is_err());
        assert!(s.purge_questions().unwrap().is_empty());
        assert_eq!(doc_entries(s, &id), 0);
        clean(s);
    }
}

#[test]
fn edit_after_purge_answer_asks_again() {
    let (_d, mut a, mut b, id) = purge_vs_edit();
    let qa = question(&a);
    a.answer_purge_question(&qa, false, T0 + 20 * MIN).unwrap();
    // B bearbeitet weiter, bevor die Antwort ankommt.
    b.save_document(
        &id,
        &[para("b0", "eins"), para("b1", "noch neuer")],
        T0 + 25 * MIN,
    )
    .unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let answer = a
        .export_changes(&BTreeMap::new(), usize::MAX)
        .unwrap()
        .entries
        .into_iter()
        .find(|e| e.kind == ChangeKind::Deletion && !e.record["parent_uid"].is_null())
        .unwrap()
        .uid;
    let (qa2, qb2) = (question(&a), question(&b));
    assert_eq!(qa2.deletion_uid, answer);
    assert_eq!(qb2.deletion_uid, answer);
    assert!(qb2.present_here);
    let doc = b.get_document(&id).unwrap();
    assert_eq!(doc.blocks.len(), 2);
    assert_eq!(
        doc.blocks[1].content.as_ref().unwrap()[0]["text"],
        "noch neuer"
    );
    clean(&a);
    clean(&b);
}

#[test]
fn late_copy_of_purged_versions_is_dropped() {
    let d = tmp();
    let mut a = store_a();
    let id = filled(&mut a, &["eins", "zwei"]);
    let c = twin(&a, &d.0, "dev-c");
    a.trash(&id, T0 + 2 * MIN).unwrap();
    a.purge(&id, T0 + 3 * MIN).unwrap();
    let target = SyncObject::Document(id.clone());
    // Vollständige Kopie von C (wie ein Vollabgleich) und gezielt angeforderte Objekte.
    for pkg in [
        c.export_changes(&BTreeMap::new(), usize::MAX).unwrap(),
        c.export_objects(std::slice::from_ref(&target)).unwrap(),
    ] {
        assert!(pkg
            .entries
            .iter()
            .any(|e| a.deletion_covers(&target, &e.origin_device, e.seq).unwrap()));
        // Späte Kopien werden gar nicht erst gespeichert.
        let r = a.import_changes(&pkg, T0 + 10 * MIN).unwrap();
        assert_eq!(r.applied, 0);
        assert!(a.get_document(&id).is_err());
        assert!(a.purge_questions().unwrap().is_empty());
        assert_eq!(doc_entries(&a, &id), 0);
        assert!(a.wanted_objects().unwrap().is_empty());
        clean(&a);
    }
}

#[test]
fn person_purge_vs_edit_asks() {
    let (_d, mut a, mut b) = pair();
    let p = a
        .create_person(&person("Erika", "Muster"), T0 + MIN)
        .unwrap();
    sync(&a, &mut b).unwrap();
    a.trash_person(&p.id, T0 + 2 * MIN).unwrap();
    a.purge_person(&p.id, T0 + 3 * MIN).unwrap();
    let mut data = p.data.clone();
    data.note = "neu".into();
    b.update_person(&p.id, &data, T0 + 4 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let (qa, qb) = (question(&a), question(&b));
    assert_eq!(qa.target, SyncObject::Person(p.id.clone()));
    assert_eq!(qa.deletion_uid, qb.deletion_uid);
    assert_eq!(qb.title, "Erika Muster");
    assert_eq!(qa.title, "Erika Muster");
    assert!(qb.present_here && !qa.present_here);
    assert!(b.get_person(&p.id).is_ok());
    assert!(a.get_person(&p.id).is_err());
    // Löschen bestätigt: überall weg.
    b.answer_purge_question(&qb, false, T0 + 20 * MIN).unwrap();
    let r = sync(&b, &mut a).unwrap();
    assert_eq!(r.removed, vec![SyncObject::Person(p.id.clone())]);
    for s in [&a, &b] {
        assert!(s.get_person(&p.id).is_err());
        assert!(s.purge_questions().unwrap().is_empty());
        clean(s);
    }
}

#[test]
fn keep_first_then_purge_converges() {
    // B antwortet „behalten“ (früher), A „löschen“ (später) und löscht dabei alles bei sich.
    let (_d, mut a, mut b, id) = purge_vs_edit();
    let (qa, qb) = (question(&a), question(&b));
    b.answer_purge_question(&qb, true, T0 + 20 * MIN).unwrap();
    a.answer_purge_question(&qa, false, T0 + 30 * MIN).unwrap();
    assert_eq!(doc_entries(&a, &id), 0);
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    // Auf beiden gilt „behalten“; A hat keine Version mehr und fordert das Dokument an.
    let wanted = a.wanted_objects().unwrap();
    assert_eq!(wanted, vec![SyncObject::Document(id.clone())]);
    a.import_changes(&b.export_objects(&wanted).unwrap(), T0 + 40 * MIN)
        .unwrap();
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    assert_eq!(a.history(&id).unwrap(), b.history(&id).unwrap());
    assert_eq!(doc_entries(&a, &id), doc_entries(&b, &id));
    for block in ["b0", "b1"] {
        assert_eq!(
            a.block_history(&id, block).unwrap().len(),
            b.block_history(&id, block).unwrap().len()
        );
    }
    for s in [&a, &b] {
        assert!(s.purge_questions().unwrap().is_empty());
        assert!(s.wanted_objects().unwrap().is_empty());
        clean(s);
    }
}

#[test]
fn claimed_device_replaces_empty_key_in_known() {
    let mut s = Store::open_in_memory().unwrap();
    let gone = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&gone, &[para("b0", "weg")], T0 + MIN)
        .unwrap();
    s.trash(&gone, T0 + 2 * MIN).unwrap();
    s.purge(&gone, T0 + 3 * MIN).unwrap();
    let kept = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&kept, &[para("b0", "Papierkorb")], T0 + MIN)
        .unwrap();
    s.trash(&kept, T0 + 4 * MIN).unwrap();
    let p = s.create_person(&person("Erika", "Muster"), T0).unwrap();
    s.trash_person(&p.id, T0 + 5 * MIN).unwrap();

    let mut s = s.with_device("dev-a").unwrap();
    s.ensure_library_id().unwrap();
    let pkg = s.export_changes(&BTreeMap::new(), usize::MAX).unwrap();
    let vectors: Vec<&serde_json::Value> = pkg
        .entries
        .iter()
        .filter_map(|e| e.record.get("known"))
        .filter(|k| !k.is_null())
        .collect();
    // Grabstein, Papierkorb-Version des Dokuments und der Person.
    assert_eq!(vectors.len(), 3, "{vectors:?}");
    for k in &vectors {
        let k = k.as_object().unwrap();
        assert!(!k.contains_key(""), "{k:?}");
        assert!(k["dev-a"].as_i64().unwrap() > 0);
    }
    // Der Grabstein deckt nach der Zuordnung genau die Einträge davor.
    let tomb = pkg
        .entries
        .iter()
        .find(|e| e.kind == ChangeKind::Deletion)
        .unwrap();
    assert_eq!(
        tomb.record["known"]["dev-a"].as_i64().unwrap(),
        tomb.seq - 1
    );
    clean(&s);
}

#[test]
fn unservable_want_is_not_repeated() {
    // Wie `keep_first_then_purge_converges`, nur fragt A zuerst ein Gerät, das nichts liefern
    // kann (C entstand nach dem Löschen auf A, hat also keine Version des Dokuments).
    let (d, mut a, mut b, id) = purge_vs_edit();
    let (qa, qb) = (question(&a), question(&b));
    b.answer_purge_question(&qb, true, T0 + 20 * MIN).unwrap();
    a.answer_purge_question(&qa, false, T0 + 30 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let c = twin(&a, &d.0, "dev-c");
    let wanted = a.wanted_objects().unwrap();
    assert_eq!(wanted, vec![SyncObject::Document(id.clone())]);
    let r = a
        .import_changes(&c.export_objects(&wanted).unwrap(), T0 + 40 * MIN)
        .unwrap();
    assert_eq!(r.applied, 0);
    assert_eq!(
        a.wanted_objects().unwrap(),
        wanted,
        "C konnte nichts liefern"
    );

    // Gemerkt: nicht mehr gewünscht.
    a.mark_unservable(&wanted).unwrap();
    assert!(a.wanted_objects().unwrap().is_empty());
    clean(&a);

    // Austritt aus dem Verbund vergisst das Gemerkte.
    a.leave_sync().unwrap();
    assert_eq!(a.wanted_objects().unwrap(), wanted);
    a.mark_unservable(&wanted).unwrap();
    assert!(a.wanted_objects().unwrap().is_empty());

    // Eine neue Version des Ziels kommt an: wieder gewünscht.
    b.save_document(
        &id,
        &[para("b0", "eins"), para("b1", "neuer")],
        T0 + 50 * MIN,
    )
    .unwrap();
    sync(&b, &mut a).unwrap();
    let wanted = a.wanted_objects().unwrap();
    assert_eq!(wanted, vec![SyncObject::Document(id.clone())]);
    a.import_changes(&b.export_objects(&wanted).unwrap(), T0 + 60 * MIN)
        .unwrap();
    assert!(a.wanted_objects().unwrap().is_empty());
    assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    clean(&a);
    clean(&b);
}

/// Tauscht alles aus, auch, was sich die Geräte danach wünschen.
fn exchange_all(stores: &mut [&mut Store]) {
    for _ in 0..3 {
        for from in 0..stores.len() {
            for to in 0..stores.len() {
                if from == to {
                    continue;
                }
                let v = stores[to].version_vector().unwrap();
                let pkg = stores[from].export_changes(&v, usize::MAX).unwrap();
                stores[to].import_changes(&pkg, T0 + 10 * MIN).unwrap();
                let wanted = stores[to].wanted_objects().unwrap();
                let pkg = stores[from].export_objects(&wanted).unwrap();
                stores[to].import_changes(&pkg, T0 + 10 * MIN).unwrap();
            }
        }
    }
}

/// Eine offene Löschabfrage ist kein Unterschied: Solange sie nicht beantwortet ist, fehlen das Ziel
/// und was nur an ihm hängt in den Prüfwerten aller Geräte. Alles andere wird weiter verglichen, und
/// nach der Antwort auch das Ziel wieder.
#[test]
fn open_question_is_no_difference() {
    for keep in [false, true] {
        let (d, mut a, mut b) = pair();
        let mut c = twin(&a, &d.0, "dev-c");
        // Ein Ordner für alle: Fehlende Dateien sind hier nicht die Frage.
        for s in [&mut a, &mut b, &mut c] {
            let bare = std::mem::replace(s, Store::placeholder().unwrap());
            *s = bare.with_attachments_dir(d.0.join("att"));
            // Gekoppelt: Aufgeräumt wird erst nach dem vollständigen Abgleich.
            s.add_sync_peer(&SyncPeer {
                device_id: "dev-x".into(),
                name: "X".into(),
                fingerprint: "b".repeat(64),
                address: String::new(),
                acked: BTreeMap::new(),
                last_seen: None,
                last_sync: None,
                last_error: String::new(),
                app_version: String::new(),
                schema_version: 18,
                paired_at: 1,
                last_check: None,
            })
            .unwrap();
        }
        let added = a
            .add_attachment("Bild.png", "image/png", b"bild", T0)
            .unwrap();
        // Nur die gelöschte Fassung enthält das Bild; danach verweist bei A nichts mehr darauf.
        let image = Block {
            id: "img".into(),
            kind: "image".into(),
            props: json!({"url": added.url}),
            content: None,
            children: vec![],
        };
        let id = filled(&mut a, &["eins", "zwei"]);
        a.save_document(&id, &[para("b0", "eins"), image], T0 + MIN)
            .unwrap();
        let other = filled(&mut a, &["bleibt"]);
        let p = a.create_person(&person("Erika", "Muster"), T0).unwrap().id;
        exchange_all(&mut [&mut a, &mut b, &mut c]);
        a.trash(&id, T0 + 2 * MIN).unwrap();
        a.purge(&id, T0 + 3 * MIN).unwrap();
        a.trash_person(&p, T0 + 2 * MIN).unwrap();
        a.purge_person(&p, T0 + 3 * MIN).unwrap();
        b.save_document(&id, &[para("b0", "eins"), para("b1", "neu")], T0 + 4 * MIN)
            .unwrap();
        b.update_person(&p, &person("Erika", "Neu"), T0 + 4 * MIN)
            .unwrap();
        exchange_all(&mut [&mut a, &mut b, &mut c]);
        let roots = |stores: [&Store; 3]| stores.map(|s| s.sync_digest().unwrap().root);
        for s in [&a, &b, &c] {
            assert_eq!(s.purge_questions().unwrap().len(), 2);
            let keys = s.object_digests(None).unwrap();
            assert!(!keys.contains_key(&format!("doc:{id}")));
            assert!(!keys.contains_key(&format!("person:{p}")));
            assert!(keys.contains_key(&format!("doc:{other}")));
        }
        assert!(a.get_document(&id).is_err() && b.get_document(&id).is_ok());
        let [ra, rb, rc] = roots([&a, &b, &c]);
        assert_eq!((&ra, &rb), (&rb, &rc));

        for q in c.purge_questions().unwrap() {
            c.answer_purge_question(&q, keep, T0 + 20 * MIN).unwrap();
        }
        exchange_all(&mut [&mut a, &mut b, &mut c]);
        for s in [&a, &b, &c] {
            assert_eq!(
                s.object_digests(None).unwrap(),
                a.object_digests(None).unwrap(),
                "{}, keep={keep}",
                s.device_id()
            );
        }
        for s in [&a, &b, &c] {
            assert!(s.purge_questions().unwrap().is_empty());
            let keys = s.object_digests(None).unwrap();
            assert_eq!(keys.contains_key(&format!("doc:{id}")), keep);
            assert_eq!(keys.contains_key(&format!("person:{p}")), keep);
            clean(s);
        }
    }
}

/// `to` fragt `from` wie die Sitzung: jedes Ziel einzeln, danach gilt `from` als gefragt. Gibt die
/// Zahl der Anfragen zurück.
fn ask(from: &Store, to: &mut Store) -> usize {
    let requests = to.objects_to_request(from.device_id()).unwrap();
    for r in &requests {
        let pkg = from
            .export_objects(std::slice::from_ref(&r.object))
            .unwrap();
        to.import_repair(&pkg, T0 + 40 * MIN).unwrap();
        if let Some(gap) = &r.gap {
            to.mark_asked(&r.object, gap, from.device_id()).unwrap();
        }
    }
    requests.len()
}

/// Nach dem Paketstrom fragt jedes Gerät jedes andere. Danach haben alle denselben Stand, und
/// niemand fragt noch einmal.
fn wishes_converge(devs: &mut [&mut Store], id: &str) {
    for again in [false, true] {
        for i in 0..devs.len() {
            for j in (0..devs.len()).filter(|j| *j != i) {
                let (from, to) = if i < j {
                    let (l, r) = devs.split_at_mut(j);
                    (&*r[0], &mut *l[i])
                } else {
                    let (l, r) = devs.split_at_mut(i);
                    (&*l[j], &mut *r[0])
                };
                let n = ask(from, to);
                assert!(!again || n == 0, "noch einmal gefragt");
            }
        }
    }
    let root = devs[0].sync_digest().unwrap().root;
    for s in devs.iter() {
        clean(s);
        assert!(s.purge_questions().unwrap().is_empty());
        assert_eq!(doc_entries(s, id), doc_entries(devs[0], id));
        assert_eq!(
            s.sync_conflicts().unwrap(),
            devs[0].sync_conflicts().unwrap()
        );
        assert_eq!(s.sync_digest().unwrap().root, root);
    }
}

#[test]
fn keep_brings_back_versions_dropped_on_arrival() {
    // A kennt B's Bearbeitung und löscht endgültig; C hat nebenläufig bearbeitet. B's Bearbeitung
    // erreicht C erst nach dem Grabstein und wird dort verworfen. Keine Version auf C nennt sie als
    // Basis: Nach „Behalten“ ist ihr Fehlen nur an der Lücke im Protokoll zu sehen.
    let (d, mut a, _) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    b.save_document(
        &id,
        &[para("b0", "eins"), para("b1", "von B")],
        T0 + 4 * MIN,
    )
    .unwrap();
    c.save_document(
        &id,
        &[para("b0", "eins"), para("b1", "von C")],
        T0 + 5 * MIN,
    )
    .unwrap();
    sync(&b, &mut a).unwrap();
    a.trash(&id, T0 + 6 * MIN).unwrap();
    a.purge(&id, T0 + 7 * MIN).unwrap();
    sync(&a, &mut c).unwrap();
    sync(&b, &mut c).unwrap();
    sync(&c, &mut b).unwrap();
    assert!(doc_entries(&c, &id) < doc_entries(&b, &id));
    let q = question(&c);
    c.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    sync(&c, &mut a).unwrap();
    sync(&c, &mut b).unwrap();
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    wishes_converge(&mut [&mut a, &mut b, &mut c], &id);
}

#[test]
fn keep_brings_back_versions_missing_in_the_stream() {
    // B hat A's Papierkorb-Version noch bekommen, dann löscht A endgültig. C bekommt alles von A:
    // Der Paketstrom überspringt die dort gelöschte Version, C's Vektor deckt sie trotzdem.
    let (d, mut a, _) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    b.save_document(&id, &[para("b0", "eins"), para("b1", "neu")], T0 + 4 * MIN)
        .unwrap();
    a.trash(&id, T0 + 5 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    a.purge(&id, T0 + 6 * MIN).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut a).unwrap();
    let q = question(&a);
    a.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    sync(&a, &mut c).unwrap();
    sync(&a, &mut b).unwrap();
    sync(&b, &mut c).unwrap();
    assert!(doc_entries(&c, &id) < doc_entries(&b, &id));
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    wishes_converge(&mut [&mut a, &mut b, &mut c], &id);
}

/// Trägt auf jedem Gerät die anderen als gekoppelt ein.
fn know_each_other(devs: &mut [&mut Store]) {
    let ids: Vec<String> = devs.iter().map(|s| s.device_id().to_string()).collect();
    for (i, s) in devs.iter_mut().enumerate() {
        for (j, id) in ids.iter().enumerate().filter(|(j, _)| *j != i) {
            s.add_sync_peer(&SyncPeer {
                device_id: id.clone(),
                name: id.clone(),
                fingerprint: format!("{j:064}"),
                address: String::new(),
                acked: BTreeMap::new(),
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
    }
}

/// Paketstrom wie in der Sitzung: Reicht der Vektor des Absenders weiter als seine Einträge
/// (endgültig gelöscht), nennt `covers` auch diesen Rest.
fn stream(from: &Store, to: &mut Store) {
    let mut pkg = from
        .export_changes(&to.version_vector().unwrap(), usize::MAX)
        .unwrap();
    pkg.covers = from.version_vector().unwrap();
    to.import_changes(&pkg, T0 + 40 * MIN).unwrap();
}

/// B bearbeitet, A bekommt es und löscht endgültig; C hat nebenläufig bearbeitet und antwortet
/// „behalten“, während B nicht da ist. Nur B hat seine Bearbeitung noch.
fn kept_while_holder_is_away() -> (TempDir, Store, Store, Store, String) {
    let (d, mut a, _) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    b.save_document(
        &id,
        &[para("b0", "eins"), para("b1", "von B")],
        T0 + 4 * MIN,
    )
    .unwrap();
    c.save_document(
        &id,
        &[para("b0", "eins"), para("b1", "von C")],
        T0 + 5 * MIN,
    )
    .unwrap();
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    stream(&b, &mut a);
    a.trash(&id, T0 + 6 * MIN).unwrap();
    a.purge(&id, T0 + 7 * MIN).unwrap();
    stream(&a, &mut c);
    stream(&c, &mut a);
    let q = question(&c);
    c.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    stream(&c, &mut a);
    (d, a, b, c, id)
}

#[test]
fn second_purge_asks_about_an_edit_this_device_never_had() {
    for keep in [true, false] {
        let (_d, mut a, mut b, mut c, id) = kept_while_holder_is_away();
        let before = doc_entries(&b, &id);
        c.trash(&id, T0 + 25 * MIN).unwrap();
        c.purge(&id, T0 + 26 * MIN).unwrap();
        stream(&c, &mut a);
        stream(&c, &mut b);
        // Nichts verloren: B behält seine Bearbeitung, zeigt die Notiz und fragt.
        assert_eq!(doc_entries(&b, &id), before);
        assert!(question(&b).present_here);
        stream(&b, &mut a);
        stream(&b, &mut c);
        let q = question(&b);
        b.answer_purge_question(&q, keep, T0 + 30 * MIN).unwrap();
        stream(&b, &mut a);
        stream(&b, &mut c);
        wishes_converge(&mut [&mut a, &mut b, &mut c], &id);
        assert_eq!(b.get_document(&id).is_ok(), keep);
    }
}

/// Bringt die geschlossene Bibliothek auf Schema 18 zurück (sie enthält noch keine geteilten Einstellungen)
/// und legt darin eigene Adressen ab, wie sie eine ältere Version speicherte.
fn back_to_schema_18(path: &std::path::Path, emails: &str) {
    let conn = rusqlite::Connection::open(path).unwrap();
    let left: i64 = conn
        .query_row("SELECT COUNT(*) FROM sync_settings", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
    conn.execute_batch(
        "DROP TABLE sync_settings; DROP INDEX idx_blocks_bookmark; PRAGMA user_version = 18;",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('calendar.myEmails', ?1)",
        [emails],
    )
    .unwrap();
}

/// Wie oben, aber B stellt dazwischen auf Schema 19 um: Die übernommenen Einstellungen stehen mit
/// `hlc` 0 hinter seiner Bearbeitung im Protokoll und sagen nichts über die Lücke davor.
#[test]
fn second_purge_asks_about_an_edit_before_migrated_settings() {
    for keep in [true, false] {
        let (d, mut a, b, mut c, id) = kept_while_holder_is_away();
        let before = doc_entries(&b, &id);
        drop(b);
        let path = d.0.join("dev-b.db");
        back_to_schema_18(&path, r#"["ich@example.org"]"#);
        let mut b = Store::open(&path).unwrap().with_device("dev-b").unwrap();
        assert_eq!(b.my_emails().unwrap(), ["ich@example.org"]);
        assert_eq!(doc_entries(&b, &id), before);
        stream(&b, &mut c);
        assert_eq!(c.my_emails().unwrap(), ["ich@example.org"]);
        c.trash(&id, T0 + 25 * MIN).unwrap();
        c.purge(&id, T0 + 26 * MIN).unwrap();
        stream(&c, &mut a);
        stream(&c, &mut b);
        assert_eq!(doc_entries(&b, &id), before);
        assert!(question(&b).present_here);
        stream(&b, &mut a);
        stream(&b, &mut c);
        let q = question(&b);
        b.answer_purge_question(&q, keep, T0 + 30 * MIN).unwrap();
        stream(&b, &mut a);
        stream(&b, &mut c);
        wishes_converge(&mut [&mut a, &mut b, &mut c], &id);
        assert_eq!(b.get_document(&id).is_ok(), keep);
    }
}

/// B hatte vor dem Anlegen der Notiz eine leere begonnen und füllt sie nach seiner Bearbeitung: Ihre
/// Fassungen stehen dann mit altem `hlc` hinter der Bearbeitung im Protokoll (`sync_held`).
#[test]
fn second_purge_asks_about_an_edit_before_a_released_note() {
    let (d, mut a, _) = pair();
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    let early = b.create_document(T0 - MIN, TZ, None).unwrap().id;
    let id = filled(&mut a, &["eins", "zwei"]);
    stream(&a, &mut b);
    stream(&a, &mut c);
    for (s, text, at) in [(&mut b, "von B", 4), (&mut c, "von C", 5)] {
        s.save_document(&id, &[para("b0", "eins"), para("b1", text)], T0 + at * MIN)
            .unwrap();
    }
    b.save_document(&early, &[para("x", "doch noch")], T0 + 5 * MIN)
        .unwrap();
    stream(&b, &mut a);
    a.trash(&id, T0 + 6 * MIN).unwrap();
    a.purge(&id, T0 + 7 * MIN).unwrap();
    stream(&a, &mut c);
    let q = question(&c);
    c.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    let before = doc_entries(&b, &id);
    c.trash(&id, T0 + 25 * MIN).unwrap();
    c.purge(&id, T0 + 26 * MIN).unwrap();
    stream(&c, &mut b);
    assert_eq!(doc_entries(&b, &id), before);
    assert!(question(&b).present_here);
}

#[test]
fn kept_target_is_asked_from_every_peer_even_a_late_one() {
    let (_d, mut a, mut b, mut c, id) = kept_while_holder_is_away();
    assert_eq!((ask(&c, &mut a), ask(&a, &mut c)), (1, 1));
    assert_eq!((ask(&c, &mut a), ask(&a, &mut c)), (0, 0));
    assert!(a.requests_open().unwrap() && c.requests_open().unwrap());
    // Bearbeiten macht daraus keine neue Lücke.
    c.save_document(
        &id,
        &[para("b0", "weiter"), para("b1", "von C")],
        T0 + 30 * MIN,
    )
    .unwrap();
    stream(&c, &mut a);
    assert_eq!((ask(&c, &mut a), ask(&a, &mut c)), (0, 0));
    // B kommt zurück.
    stream(&c, &mut b);
    stream(&b, &mut a);
    stream(&b, &mut c);
    assert_eq!((ask(&b, &mut a), ask(&b, &mut c)), (1, 1));
    assert!(!a.requests_open().unwrap() && !c.requests_open().unwrap());
    wishes_converge(&mut [&mut a, &mut b, &mut c], &id);
}

#[test]
fn second_purge_needs_no_question_once_every_peer_was_asked() {
    let (_d, mut a, mut b, mut c, id) = kept_while_holder_is_away();
    stream(&c, &mut b);
    stream(&b, &mut a);
    stream(&b, &mut c);
    wishes_converge(&mut [&mut a, &mut b, &mut c], &id);
    c.trash(&id, T0 + 45 * MIN).unwrap();
    c.purge(&id, T0 + 46 * MIN).unwrap();
    for s in [&mut a, &mut b] {
        stream(&c, s);
        assert_eq!(doc_entries(s, &id), 0);
        assert!(s.purge_questions().unwrap().is_empty());
    }
}

fn remove(s: &mut Store, target: &SyncObject, now: i64) {
    match target {
        SyncObject::Document(id) => {
            s.trash(id, now).unwrap();
            s.purge(id, now + 1).unwrap();
        }
        SyncObject::Person(id) => {
            s.trash_person(id, now).unwrap();
            s.purge_person(id, now + 1).unwrap();
        }
    }
}

/// Einträge und größte Revision des Ziels.
fn target_entries(s: &Store, target: &SyncObject) -> (usize, i64) {
    let entries = s
        .export_objects(std::slice::from_ref(target))
        .unwrap()
        .entries;
    let versions = entries.iter().filter(|e| e.kind != ChangeKind::Deletion);
    let revs: Vec<i64> = versions.map(|e| e.rev).collect();
    (revs.len(), revs.into_iter().max().unwrap_or(0))
}

/// A legt an, B bearbeitet nach 10 s (seine Uhr geht um `lag` nach) und schreibt noch eine Notiz, A
/// bearbeitet nach 20 s: Die älteste Version wird fortgeschrieben und ihr `hlc` größer als der von
/// B's Bearbeitung. A löscht endgültig, C antwortet ohne B „behalten“ und löscht dann selbst.
/// `first_to_b`: B kennt da schon, was C hat. Ergebnis: `edited_by` der Frage bei B.
fn purge_after_coalesced_root(
    create: impl Fn(&mut Store, i64) -> SyncObject,
    edit: impl Fn(&mut Store, &SyncObject, &str, i64),
    lag: i64,
    first_to_b: bool,
) -> Vec<String> {
    const SEC: i64 = 1_000;
    let (d, mut a, _) = pair();
    let t = T0 + MIN;
    let target = create(&mut a, t);
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    edit(&mut b, &target, "von B", t + 10 * SEC - lag);
    let other = b.create_document(t + 15 * SEC - lag, TZ, None).unwrap().id;
    b.save_document(&other, &[para("x", "andere")], t + 16 * SEC - lag)
        .unwrap();
    edit(&mut a, &target, "von A", t + 20 * SEC);
    assert!(target_entries(&a, &target).1 >= 2, "fortgeschrieben");
    // Erst jetzt: Mit Gekoppelten wird die erste Version nicht mehr fortgeschrieben.
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    stream(&a, &mut c);
    edit(&mut c, &target, "von C", T0 + 5 * MIN);
    stream(&b, &mut a);
    remove(&mut a, &target, T0 + 6 * MIN);
    stream(&a, &mut c);
    let q = question(&c);
    c.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    stream(&c, &mut a);
    if first_to_b {
        stream(&c, &mut b);
    }
    let before = target_entries(&b, &target);
    remove(&mut c, &target, T0 + 25 * MIN);
    stream(&c, &mut b);
    assert_eq!(target_entries(&b, &target).0, before.0);
    // „dev-a“ darf mit dastehen: Wegen dessen fortgeschriebener Version fehlt auch dort eine Nummer.
    let edited_by = question(&b).edited_by;
    assert!(edited_by.contains(&"dev-b".to_string()));
    edited_by
}

fn person_edit_before_coalesced_root(lag: i64, first_to_b: bool) -> Vec<String> {
    purge_after_coalesced_root(
        |s, now| SyncObject::Person(s.create_person(&person("Ada", "neu"), now).unwrap().id),
        |s, target, text, now| {
            let SyncObject::Person(id) = target else {
                unreachable!()
            };
            s.update_person(id, &person(text, text), now).unwrap();
        },
        lag,
        first_to_b,
    )
}

/// C hat auf die Fassung von A aufgesetzt, und das ist hier bekannt: A hat nichts, was C beim Löschen nicht kannte.
#[test]
fn second_purge_does_not_name_a_device_whose_edit_it_continued() {
    assert_eq!(person_edit_before_coalesced_root(0, true), ["dev-b"]);
}

#[test]
fn second_purge_asks_about_a_person_edited_before_the_root_was_extended() {
    person_edit_before_coalesced_root(0, false);
}

/// B's Uhr geht nach: Seine Bearbeitung trägt dieselbe Millisekunde wie das Anlegen auf A,
/// dessen genauer `hlc` durch das Fortschreiben verloren ist.
#[test]
fn second_purge_asks_about_an_edit_from_a_slow_clock() {
    person_edit_before_coalesced_root(MIN, false);
}

#[test]
fn second_purge_asks_about_a_note_edited_before_the_root_was_extended() {
    purge_after_coalesced_root(
        |s, now| {
            let id = s.create_document(now, TZ, None).unwrap().id;
            s.set_title(&id, "neu", now).unwrap();
            SyncObject::Document(id)
        },
        |s, target, text, now| {
            let SyncObject::Document(id) = target else {
                unreachable!()
            };
            s.set_title(id, text, now).unwrap();
            s.save_document(id, &[para("b0", text)], now).unwrap();
        },
        0,
        false,
    );
}

/// Zusammengefasste eigene Eingaben hinterlassen im Protokoll immer Lücken. Dem löschenden Gerät
/// fehlt trotzdem nichts Eigenes: Es deckt alle eigenen Versionen und steht nicht als Bearbeiter da.
#[test]
fn second_purge_does_not_name_the_deleting_device_as_editor() {
    let (d, mut a, _) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    let save = |s: &mut Store, text: &str, at: i64| {
        s.save_document(&id, &[para("b0", "eins"), para("b1", text)], at)
            .unwrap();
    };
    save(&mut b, "von B", T0 + 4 * MIN);
    for (i, text) in ["von", "von C"].into_iter().enumerate() {
        save(&mut c, text, T0 + 5 * MIN + i as i64 * 1_000);
    }
    assert_eq!(
        target_entries(&c, &SyncObject::Document(id.clone())).1,
        2,
        "zusammengefasst"
    );
    stream(&c, &mut a);
    stream(&b, &mut a);
    a.trash(&id, T0 + 6 * MIN).unwrap();
    a.purge(&id, T0 + 7 * MIN).unwrap();
    save(&mut c, "wieder C", T0 + 8 * MIN);
    stream(&a, &mut c);
    let q = question(&c);
    c.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    // B kennt C's Versionen, C weiterhin nicht die von B.
    stream(&c, &mut b);
    c.trash(&id, T0 + 25 * MIN).unwrap();
    let own = c.version_vector().unwrap()["dev-c"];
    c.purge(&id, T0 + 26 * MIN).unwrap();
    let known: serde_json::Value = serde_json::from_str(tombstones(&c).last().unwrap()).unwrap();
    assert_eq!(known["dev-c"], own);
    stream(&c, &mut b);
    assert_eq!(question(&b).edited_by, ["dev-b"]);
}

/// B löscht `target` endgültig, C hat nebenläufig bearbeitet und antwortet „behalten“, ohne A gefragt zu
/// haben, und löscht dann selbst; A bekommt alles erst danach. Liefert die Zahl der Einträge auf A davor.
fn second_purge_reaches_the_creator(
    a: &mut Store,
    b: &mut Store,
    c: &mut Store,
    target: &SyncObject,
) -> usize {
    let SyncObject::Person(id) = target else {
        unreachable!()
    };
    c.update_person(id, &person("von", "C"), T0 + 5 * MIN)
        .unwrap();
    stream(a, b);
    remove(b, target, T0 + 6 * MIN);
    stream(b, c);
    let q = question(c);
    c.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    let before = target_entries(a, target).0;
    remove(c, target, T0 + 25 * MIN);
    stream(c, a);
    before
}

/// Die Uhr des Anlegenden wird zurückgestellt: Seine nächsten Bearbeitungen tragen weiter die
/// Millisekunde des Anlegens, nur der Zähler steigt.
#[test]
fn second_purge_asks_about_an_edit_after_the_creators_clock_was_set_back() {
    let (d, mut a, mut b) = pair();
    let t = T0 + 2 * MIN;
    let id = a.create_person(&person("Ada", "neu"), t).unwrap().id;
    let mut c = twin(&a, &d.0, "dev-c");
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    a.update_person(&id, &person("von", "A"), t - 35_000)
        .unwrap();
    filled_at(&mut a, "andere", t - 30_000);
    let target = SyncObject::Person(id);
    let before = second_purge_reaches_the_creator(&mut a, &mut b, &mut c, &target);
    assert_eq!(before, 2);
    // Dazu kommt nichts: C hat seine eigene Version selbst gelöscht.
    assert_eq!(target_entries(&a, &target).0, before);
    assert_eq!(question(&a).edited_by, ["dev-a"]);
}

/// Der Anlegende hatte gerade Änderungen eines vorgehenden Geräts bekommen: Sein `hlc` liegt vor
/// seiner Uhr. Lücken in seinem Protokoll von vor dem Anlegen führen trotzdem zu keiner Frage.
#[test]
fn second_purge_needs_no_question_for_gaps_before_a_creation_ahead_of_the_clock() {
    let (d, mut a, mut b) = pair();
    let t = T0 + MIN;
    filled_at(&mut b, "Uhr geht vor", t + MIN);
    stream(&b, &mut a);
    // Zusammengefasst: Im Protokoll von A fehlen Nummern.
    let other = filled_at(&mut a, "erst", t);
    a.save_document(&other, &[para("x", "dann")], t + 1_000)
        .unwrap();
    assert!(target_entries(&a, &SyncObject::Document(other)).1 >= 2);
    let id = a
        .create_person(&person("Ada", "neu"), t + 2_000)
        .unwrap()
        .id;
    let mut c = twin(&a, &d.0, "dev-c");
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    let target = SyncObject::Person(id);
    let before = second_purge_reaches_the_creator(&mut a, &mut b, &mut c, &target);
    assert_eq!(before, 1);
    assert_eq!(a.purge_questions().unwrap(), []);
    assert_eq!(target_entries(&a, &target).0, 0);
}

fn filled_at(s: &mut Store, text: &str, now: i64) -> String {
    let id = s.create_document(now, TZ, None).unwrap().id;
    s.save_document(&id, &[para("x", text)], now).unwrap();
    id
}

/// A schreibt an der Notiz und löscht sie dann endgültig; B hat A's Text noch bekommen. Das Paket von A an C ist
/// vor dem Grabstein abgeschnitten: C's Vektor deckt den Text, C hatte ihn aber nie und weiß nichts vom Löschen.
/// B schreibt weiter (C bekommt nur das) und antwortet dann „behalten“. Ohne davon zu wissen, löscht C.
#[test]
fn purge_asks_about_an_edit_the_stream_skipped() {
    let (d, mut a, _) = pair();
    let id = filled(&mut a, &["eins"]);
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    a.save_document(&id, &[para("b0", "von A")], T0 + 4 * MIN)
        .unwrap();
    stream(&a, &mut b);
    filled_at(&mut a, "andere Notiz", T0 + 5 * MIN);
    a.trash(&id, T0 + 6 * MIN).unwrap();
    a.purge(&id, T0 + 7 * MIN).unwrap();
    let known = c.version_vector().unwrap();
    let all = a.export_changes(&known, usize::MAX).unwrap().entries.len();
    let cut = a.export_changes(&known, all - 1).unwrap();
    assert!(cut.entries.iter().all(|e| e.kind != ChangeKind::Deletion));
    c.import_changes(&cut, T0 + 40 * MIN).unwrap();
    b.save_document(&id, &[para("b0", "von A und B")], T0 + 8 * MIN)
        .unwrap();
    stream(&b, &mut c);
    stream(&a, &mut b);
    let q = question(&b);
    b.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    c.trash(&id, T0 + 25 * MIN).unwrap();
    c.purge(&id, T0 + 26 * MIN).unwrap();

    let before = doc_entries(&b, &id);
    stream(&c, &mut b);
    assert_eq!(doc_entries(&b, &id), before);
    let q = question(&b);
    assert!(q.present_here);
    b.answer_purge_question(&q, true, T0 + 30 * MIN).unwrap();
    for (from, to) in [(&b, &mut a), (&b, &mut c)] {
        stream(from, to);
    }
    stream(&a, &mut c);
    stream(&c, &mut a);
    wishes_converge(&mut [&mut a, &mut b, &mut c], &id);
}

/// C kennt den Grabstein, aber nicht A's Text, den er deckt: Der Paketstrom übersprang ihn. Die Notiz steht bei C
/// noch da (B hatte sie bearbeitet, die Frage ist offen). B antwortet „behalten“; ohne davon zu wissen, löscht C.
#[test]
fn purge_beside_an_open_question_asks_about_an_edit_never_seen() {
    let (d, mut a, _) = pair();
    let id = filled(&mut a, &["eins", "zwei"]);
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    let save = |s: &mut Store, one: &str, two: &str, at: i64| {
        s.save_document(&id, &[para("b0", one), para("b1", two)], at)
            .unwrap();
    };
    save(&mut b, "eins", "von B", T0 + 4 * MIN);
    stream(&b, &mut c);
    save(&mut a, "von A", "zwei", T0 + 5 * MIN);
    stream(&a, &mut b);
    a.trash(&id, T0 + 6 * MIN).unwrap();
    a.purge(&id, T0 + 7 * MIN).unwrap();
    stream(&a, &mut c);
    assert!(question(&c).present_here);
    stream(&a, &mut b);
    let q = question(&b);
    b.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    c.trash(&id, T0 + 25 * MIN).unwrap();
    c.purge(&id, T0 + 26 * MIN).unwrap();

    let before = doc_entries(&b, &id);
    stream(&c, &mut b);
    assert_eq!(doc_entries(&b, &id), before);
    let q = question(&b);
    assert!(q.present_here);
    b.answer_purge_question(&q, true, T0 + 30 * MIN).unwrap();
    stream(&b, &mut a);
    stream(&b, &mut c);
    stream(&a, &mut c);
    stream(&c, &mut a);
    wishes_converge(&mut [&mut a, &mut b, &mut c], &id);
}

/// A ordnet die Notiz zu z, y, x um (B bekommt es) und löscht sie endgültig, B schreibt ohne davon zu wissen Titel
/// und Texte. A antwortet „behalten“, B ist weg, bevor die Historie zurückkommt: A kennt keine Reihenfolge und zeigt
/// x, y, z. Darin fügt A nach y etwas ein; mit `moved` schreibt A nach dem Zusammenfassen weiter und verschiebt.
fn written_in_a_made_up_order(moved: bool) -> (TempDir, Store, Store, String) {
    let (d, mut a, _) = pair();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    let save = |s: &mut Store, blocks: &[(&str, &str)], at: i64| {
        let blocks: Vec<Block> = blocks.iter().map(|(b, t)| para(b, t)).collect();
        s.save_document(&id, &blocks, at).unwrap();
    };
    save(&mut a, &[("x", "1"), ("y", "1"), ("z", "1")], T0 + MIN);
    save(&mut a, &[("z", "1"), ("y", "1"), ("x", "1")], T0 + 3 * MIN);
    let mut b = twin(&a, &d.0, "dev-b");
    know_each_other(&mut [&mut a, &mut b]);
    a.trash(&id, T0 + 6 * MIN).unwrap();
    a.purge(&id, T0 + 7 * MIN).unwrap();
    b.set_title(&id, "von B", T0 + 8 * MIN).unwrap();
    save(&mut b, &[("z", "2"), ("y", "2"), ("x", "2")], T0 + 9 * MIN);
    stream(&a, &mut b);
    stream(&b, &mut a);
    let q = question(&a);
    a.answer_purge_question(&q, true, T0 + 20 * MIN).unwrap();
    assert_eq!(order(&a, &id), ["x", "y", "z"]);
    let new = [("x", "2"), ("y", "2"), ("neu", "neu"), ("z", "2")];
    save(&mut a, &new, T0 + 21 * MIN);
    if moved {
        let more = [("neu", "neu"), ("mehr", "mehr"), ("y", "2"), ("x", "2")];
        save(
            &mut a,
            &[more[0], more[1], ("z", "2"), more[2], more[3]],
            T0 + 25 * MIN,
        );
    }
    (d, a, b, id)
}

fn order(s: &Store, id: &str) -> Vec<String> {
    let blocks = s.get_document(id).unwrap().blocks;
    blocks.into_iter().map(|b| b.id).collect()
}

#[test]
fn a_made_up_order_yields_to_the_arriving_history() {
    for (moved, want) in [
        (false, vec!["z", "y", "neu", "x"]),
        (true, vec!["neu", "mehr", "z", "y", "x"]),
    ] {
        let (_d, mut a, mut b, id) = written_in_a_made_up_order(moved);
        stream(&a, &mut b);
        assert_eq!(order(&b, &id), want);
        stream(&b, &mut a);
        wishes_converge(&mut [&mut a, &mut b], &id);
        assert_eq!(order(&a, &id), want);
        // Von hier an ist es eine gewöhnliche Reihenfolge, auch für ein weiteres Verschieben.
        let mut blocks = a.get_document(&id).unwrap().blocks;
        blocks.reverse();
        a.save_document(&id, &blocks, T0 + 50 * MIN).unwrap();
        stream(&a, &mut b);
        let reversed: Vec<&str> = want.into_iter().rev().collect();
        assert_eq!(order(&b, &id), reversed);
        wishes_converge(&mut [&mut a, &mut b], &id);
    }
}

/// B kommt nicht wieder: Die Reihenfolge, die A zeigt, gilt dann auf allen Geräten.
#[test]
fn a_made_up_order_holds_if_the_history_never_comes() {
    let (d, mut a, _b, id) = written_in_a_made_up_order(false);
    let mut c = twin(&a, &d.0, "dev-c");
    c.save_document(
        &id,
        &[
            para("x", "2"),
            para("y", "3"),
            para("neu", "neu"),
            para("z", "2"),
        ],
        T0 + 30 * MIN,
    )
    .unwrap();
    stream(&c, &mut a);
    stream(&a, &mut c);
    let wanted = a.wanted_objects().unwrap();
    a.mark_unservable(&wanted).unwrap();
    for s in [&a, &c] {
        assert_eq!(order(s, &id), ["x", "y", "neu", "z"]);
    }
    assert_eq!(a.sync_digest().unwrap().root, c.sync_digest().unwrap().root);
}

/// Eine Notiz nur mit Titel hat noch keine Reihenfolge: Dann beginnen zwei Geräte sie zu Recht getrennt. Verschiebt B
/// seine Blöcke, während A beide Anfänge schon zusammengeführt hat, gilt das wie jedes andere Verschieben.
#[test]
fn a_second_start_in_a_titled_note_can_still_be_reordered() {
    let (d, mut a, _) = pair();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.set_title(&id, "Thema", T0 + MIN).unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    know_each_other(&mut [&mut a, &mut b]);
    a.save_document(&id, &[para("a1", "1")], T0 + 2 * MIN)
        .unwrap();
    let (p, q) = (para("p", "1"), para("q", "1"));
    b.save_document(&id, &[p.clone(), q.clone()], T0 + 3 * MIN)
        .unwrap();
    stream(&b, &mut a);
    let mut blocks = a.get_document(&id).unwrap().blocks;
    blocks.push(para("a2", "1"));
    a.save_document(&id, &blocks, T0 + 20 * MIN).unwrap();
    b.save_document(&id, &[q, p], T0 + 30 * MIN).unwrap();
    stream(&a, &mut b);
    stream(&b, &mut a);
    wishes_converge(&mut [&mut a, &mut b], &id);
    let order = order(&a, &id);
    let at = |id: &str| order.iter().position(|b| b == id).unwrap();
    assert_eq!(order.len(), 4);
    assert!(at("q") < at("p"), "{order:?}");
}

/// Eine Notiz nur mit Titel, die A und B getrennt beginnen; C und D schreiben B's Anfang fort. Was die drei
/// untereinander zusammengeführt haben, bleibt so, wenn A's Anfang ankommt: Er kommt nur dazu.
#[test]
fn later_heads_of_one_start_keep_their_merged_order() {
    let (d, mut a, _) = pair();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    a.set_title(&id, "Thema", T0 + MIN).unwrap();
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    let mut e = twin(&a, &d.0, "dev-e");
    know_each_other(&mut [&mut a, &mut b, &mut c, &mut e]);
    let save = |s: &mut Store, ids: &[&str], at: i64| {
        let blocks: Vec<Block> = ids.iter().map(|i| para(i, "1")).collect();
        s.save_document(&id, &blocks, at).unwrap();
    };
    save(&mut a, &["a1"], T0 + 2 * MIN);
    save(&mut b, &["p", "q"], T0 + 3 * MIN);
    stream(&b, &mut c);
    stream(&b, &mut e);
    save(&mut c, &["r", "p", "q"], T0 + 20 * MIN);
    save(&mut b, &["q", "p"], T0 + 30 * MIN);
    stream(&c, &mut b);
    stream(&b, &mut c);
    // B hat „q“ nach vorn geholt, C „r“ davor gestellt.
    assert_eq!(order(&b, &id), ["r", "q", "p"]);
    let mut late = twin(&b, &d.0, "dev-late");
    stream(&a, &mut b);
    stream(&b, &mut c);
    stream(&b, &mut a);
    for s in [&a, &b, &c] {
        assert_eq!(order(s, &id), ["r", "q", "p", "a1"]);
    }

    // Ein dritter Kopf desselben Anfangs, ohne A's Anfang und mit ihm.
    save(&mut e, &["p", "q", "s"], T0 + 25 * MIN);
    stream(&e, &mut late);
    // „p“ und „q“ stehen inzwischen anders als bei E, also hat „s“ keinen Vorgänger, an dem es sich ausrichten kann.
    assert_eq!(order(&late, &id), ["s", "r", "q", "p"]);
    stream(&e, &mut b);
    stream(&b, &mut e);
    stream(&b, &mut a);
    stream(&b, &mut c);
    for s in [&a, &b, &c, &e] {
        assert_eq!(order(s, &id), ["s", "r", "q", "p", "a1"]);
    }
    stream(&a, &mut b);
    wishes_converge(&mut [&mut a, &mut b, &mut c, &mut e], &id);
}

/// B fügt kurz nach der letzten Umordnung einen Block an und fasst dabei in den Anfang der Reihenfolge zusammen, nachdem
/// A schon in der angenommenen geschrieben hat. Der Anfang bleibt trotzdem der frühere.
#[test]
fn a_coalesced_start_stays_the_first() {
    const SEC: i64 = 1000;
    let (d, mut a, _) = pair();
    let mut b = twin(&a, &d.0, "dev-b");
    let id = b.create_document(T0, TZ, None).unwrap().id;
    let save = |s: &mut Store, blocks: &[(&str, &str)], at: i64| {
        let blocks: Vec<Block> = blocks.iter().map(|(b, t)| para(b, t)).collect();
        s.save_document(&id, &blocks, at).unwrap();
    };
    know_each_other(&mut [&mut a, &mut b]);
    let t = T0 + MIN;
    save(&mut b, &[("z", "1"), ("y", "1"), ("x", "1")], t);
    stream(&b, &mut a);
    a.trash(&id, t + SEC).unwrap();
    a.purge(&id, t + 2 * SEC).unwrap();
    b.set_title(&id, "von B", t + 3 * SEC).unwrap();
    save(&mut b, &[("z", "2"), ("y", "2"), ("x", "2")], t + 3 * SEC);
    stream(&b, &mut a);
    let q = question(&a);
    a.answer_purge_question(&q, true, t + 5 * SEC).unwrap();
    assert_eq!(order(&a, &id), ["x", "y", "z"]);
    save(
        &mut a,
        &[("neu", "neu"), ("x", "2"), ("y", "2"), ("z", "2")],
        t + 10 * SEC,
    );
    save(
        &mut b,
        &[("z", "2"), ("y", "2"), ("x", "2"), ("w", "1")],
        t + 20 * SEC,
    );
    stream(&a, &mut b);
    stream(&b, &mut a);
    wishes_converge(&mut [&mut a, &mut b], &id);
    for s in [&a, &b] {
        assert_eq!(order(s, &id), ["neu", "z", "y", "x", "w"]);
    }
}

// ------------------------------------------------------------------ Beantworten, was man sah (review.rs)

fn question_view(s: &Store) -> QuestionView {
    let mut all = s.question_views().unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn answer(s: &mut Store, v: &QuestionView, keep: bool, now: i64) -> Result<()> {
    s.answer_shown_question(&v.question, &v.seen, keep, now)
}

#[track_caller]
fn is_settled(r: Result<()>, text: &str) {
    match r {
        Err(Error::Settled(t)) => assert!(t.starts_with(text), "{t}"),
        r => panic!("{r:?}"),
    }
}

/// Auf A gibt es nur noch B's Block, keinen Titel.
#[test]
fn a_question_can_have_no_title() {
    let (_d, a, b, _) = purge_vs_edit();
    let v = question_view(&a);
    assert_eq!(
        (v.question.title.as_str(), v.question.present_here),
        ("", false)
    );
    assert_eq!(v.question, question(&a));
    // Der Zeitpunkt der Löschung unterscheidet solche Fragen; er ist auf beiden derselbe.
    assert_eq!(v.deleted_at, T0 + 3 * MIN);
    assert_eq!(question_view(&b).deleted_at, v.deleted_at);
    assert!(question_view(&b).question.present_here);
}

#[test]
fn a_second_answer_is_settled() {
    for keep in [true, false] {
        let (_d, mut a, mut b, id) = purge_vs_edit();
        let (qa, qb) = (question_view(&a), question_view(&b));
        answer(&mut b, &qb, !keep, T0 + 20 * MIN).unwrap();
        sync(&b, &mut a).unwrap();
        is_settled(
            answer(&mut a, &qa, keep, T0 + 21 * MIN),
            "Das ist schon entschieden.",
        );
        assert_eq!(b.get_document(&id).is_ok(), !keep);
    }
}

/// Drüben behalten und dann noch einmal gelöscht: Die alte Antwort gilt nicht für die neue Frage.
#[test]
fn an_answer_is_for_the_deletion_it_was_shown_with() {
    let (d, mut a, _) = pair();
    let id = filled(&mut a, &["eins"]);
    let target = SyncObject::Document(id.clone());
    let mut b = twin(&a, &d.0, "dev-b");
    let mut c = twin(&a, &d.0, "dev-c");
    know_each_other(&mut [&mut a, &mut b, &mut c]);
    for s in [&mut b, &mut c] {
        s.save_document(&id, &[para("b0", "danach")], T0 + 5 * MIN)
            .unwrap();
    }
    remove(&mut a, &target, T0 + 6 * MIN);
    stream(&a, &mut b);
    stream(&a, &mut c);
    let shown = question_view(&b);
    let on_c = question_view(&c);
    answer(&mut c, &on_c, true, T0 + 20 * MIN).unwrap();
    remove(&mut c, &target, T0 + 21 * MIN);
    stream(&c, &mut b);
    assert_ne!(question(&b).deletion_uid, shown.question.deletion_uid);
    for keep in [true, false] {
        let r = answer(&mut b, &shown, keep, T0 + 24 * MIN);
        is_settled(r, "Das ist schon entschieden.");
    }
    assert!(b.get_document(&id).is_ok());
}

/// Nach dem Zeigen kam noch eine Bearbeitung: „Löschen“ galt ihr nicht, „Behalten“ schadet ihr nicht.
#[test]
fn only_what_was_shown_is_purged() {
    for keep in [true, false] {
        let (_d, mut a, mut b, id) = purge_vs_edit();
        let v = question_view(&a);
        b.save_document(
            &id,
            &[para("b0", "eins"), para("b1", "noch neuer")],
            T0 + 20 * MIN,
        )
        .unwrap();
        sync(&b, &mut a).unwrap();
        assert_eq!(question(&a), v.question);
        let r = answer(&mut a, &v, keep, T0 + 21 * MIN);
        if keep {
            r.unwrap();
        } else {
            is_settled(r, "Hier hat sich inzwischen etwas geändert.");
            let v = question_view(&a);
            answer(&mut a, &v, false, T0 + 22 * MIN).unwrap();
        }
        assert!(a.purge_questions().unwrap().is_empty());
    }
}
