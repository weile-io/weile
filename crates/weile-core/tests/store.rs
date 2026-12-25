//! Verhaltenstests für `Store` gegen eine In-Memory-Datenbank.
#![allow(clippy::cloned_ref_to_slice_refs)] // `[id.clone()]` liest sich in Asserts klarer

use serde_json::{json, Value};
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
const T0: i64 = 1_796_000_000_000; // fester Startzeitpunkt

fn store() -> Store {
    Store::open_in_memory().unwrap()
}

fn text(s: &str) -> Value {
    json!([{"type": "text", "text": s, "styles": {}}])
}

fn p(id: &str, s: &str) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(text(s)),
        children: vec![],
    }
}

fn with_children(mut b: Block, children: Vec<Block>) -> Block {
    b.children = children;
    b
}

fn rich(id: &str, parts: Value) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(parts),
        children: vec![],
    }
}

fn doc_link(target: &str) -> Value {
    json!({"type": "docLink", "props": {"documentId": target}})
}

fn tag(name: &str) -> Value {
    json!({"type": "tag", "props": {"name": name}})
}

fn texts(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(bs: &[Block], out: &mut Vec<String>) {
        for b in bs {
            out.push(
                b.content
                    .as_ref()
                    .map(|c| c[0]["text"].as_str().unwrap_or("").to_string())
                    .unwrap_or_default(),
            );
            walk(&b.children, out);
        }
    }
    walk(blocks, &mut out);
    out
}

// ---------------------------------------------------------------- Anlegen & Laden

#[test]
fn create_document_defaults_to_now_and_is_empty() {
    let mut s = store();
    let m = s.create_document(T0, TZ, None).unwrap();
    assert_eq!(m.anchor_at, T0);
    assert_eq!(m.anchor_tz, TZ);
    assert_eq!(m.title, "");
    assert!(m.tags.is_empty());
    let d = s.get_document(&m.id).unwrap();
    assert!(d.blocks.is_empty());
}

#[test]
fn create_document_with_explicit_anchor_and_rejects_empty_tz() {
    let mut s = store();
    let m = s.create_document(T0, TZ, Some(T0 - 3 * 60 * MIN)).unwrap();
    assert_eq!(m.anchor_at, T0 - 3 * 60 * MIN);
    assert!(matches!(
        s.create_document(T0, " ", None),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn unknown_document_is_not_found() {
    let mut s = store();
    assert!(matches!(s.get_document("nope"), Err(Error::NotFound(_))));
    assert!(matches!(
        s.save_document("nope", &[], T0),
        Err(Error::NotFound(_))
    ));
    assert!(matches!(s.history("nope"), Err(Error::NotFound(_))));
    assert!(matches!(s.near("nope", MIN, 10), Err(Error::NotFound(_))));
}

#[test]
fn save_and_load_round_trip_with_nesting() {
    let mut s = store();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    let blocks = vec![
        with_children(p("a", "Eltern"), vec![p("a1", "Kind")]),
        p("b", "Zwei"),
    ];
    let r = s.save_document(&id, &blocks, T0 + MIN).unwrap();
    assert_eq!(r.created, ["a", "a1", "b"]);
    assert!(r.structure_changed);
    assert_eq!(s.get_document(&id).unwrap().blocks, blocks);
    assert_eq!(s.get_meta(&id).unwrap().snippet, "Eltern Kind Zwei");
}

#[test]
fn saving_same_state_changes_nothing() {
    let mut s = store();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[p("a", "x")], T0).unwrap();
    let before = s.get_meta(&id).unwrap().updated_at;
    let r = s.save_document(&id, &[p("a", "x")], T0 + 5 * MIN).unwrap();
    assert!(r.is_empty());
    assert_eq!(s.get_meta(&id).unwrap().updated_at, before);
}

#[test]
fn duplicate_block_ids_are_rejected() {
    let mut s = store();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    let err = s
        .save_document(&id, &[p("a", "1"), p("a", "2")], T0)
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)));
    assert!(
        s.get_document(&id).unwrap().blocks.is_empty(),
        "nichts darf gespeichert sein"
    );
}

#[test]
fn diff_reports_created_updated_deleted() {
    let mut s = store();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[p("a", "1"), p("b", "2"), p("c", "3")], T0)
        .unwrap();
    let r = s
        .save_document(&id, &[p("a", "1"), p("b", "zwei"), p("d", "4")], T0 + MIN)
        .unwrap();
    assert_eq!(r.created, ["d"]);
    assert_eq!(r.updated, ["b"]);
    assert_eq!(r.deleted, ["c"]);
}

#[test]
fn moving_a_block_changes_only_the_structure() {
    let mut s = store();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[p("a", "1"), p("b", "2")], T0)
        .unwrap();
    let r = s
        .save_document(&id, &[p("b", "2"), p("a", "1")], T0 + MIN)
        .unwrap();
    assert!(r.created.is_empty() && r.updated.is_empty() && r.deleted.is_empty());
    assert!(r.structure_changed);
}

#[test]
fn props_key_order_does_not_count_as_change() {
    let mut s = store();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    let mut b = p("a", "x");
    b.props = json!({"a": 1, "b": 2});
    s.save_document(&id, &[b.clone()], T0).unwrap();
    let reordered: Block = serde_json::from_value(json!({
        "id": "a", "type": "paragraph", "props": {"b": 2, "a": 1}, "content": text("x"), "children": []
    }))
    .unwrap();
    assert!(s
        .save_document(&id, &[reordered], T0 + MIN)
        .unwrap()
        .is_empty());
}

// ---------------------------------------------------------------- Historie

#[test]
fn history_reconstructs_each_state() {
    let mut s = store().with_coalesce_ms(0);
    let id = s.create_document(T0, TZ, None).unwrap().id;
    let states: Vec<(i64, Vec<Block>)> = vec![
        (T0 + MIN, vec![p("a", "Hallo")]),
        (T0 + 2 * MIN, vec![p("a", "Hallo Welt"), p("b", "Zwei")]),
        (
            T0 + 3 * MIN,
            vec![
                p("b", "Zwei"),
                with_children(p("c", "Neu"), vec![p("a", "Hallo Welt")]),
            ],
        ),
        (T0 + 4 * MIN, vec![p("c", "Neu")]),
        (T0 + 5 * MIN, vec![]),
    ];
    for (at, blocks) in &states {
        s.save_document(&id, blocks, *at).unwrap();
    }
    let points: Vec<i64> = s.history(&id).unwrap().into_iter().map(|h| h.at).collect();
    assert_eq!(points, states.iter().map(|(at, _)| *at).collect::<Vec<_>>());
    for (at, blocks) in &states {
        assert_eq!(&s.document_at(&id, *at).unwrap(), blocks, "Stand bei {at}");
        // Zwischen zwei Speicherungen gilt der frühere Stand.
        assert_eq!(&s.document_at(&id, at + MIN / 2).unwrap(), blocks);
    }
    assert!(
        s.document_at(&id, T0).unwrap().is_empty(),
        "vor der ersten Speicherung leer"
    );
}

#[test]
fn edits_within_the_window_are_coalesced() {
    let mut s = store(); // 30 s Fenster
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[p("a", "H")], T0).unwrap();
    s.save_document(&id, &[p("a", "Ha")], T0 + 10_000).unwrap();
    s.save_document(&id, &[p("a", "Hal")], T0 + 20_000).unwrap();
    s.save_document(&id, &[p("a", "Hallo")], T0 + 70_000)
        .unwrap(); // Pause > 30 s
    let points: Vec<i64> = s.history(&id).unwrap().into_iter().map(|h| h.at).collect();
    assert_eq!(points, [T0 + 20_000, T0 + 70_000]);
    assert_eq!(texts(&s.document_at(&id, T0 + 20_000).unwrap()), ["Hal"]);
    assert_eq!(texts(&s.document_at(&id, T0 + 70_000).unwrap()), ["Hallo"]);
}

#[test]
fn delete_then_undo_with_same_id_continues_history() {
    // Spike: BlockNote setzt nach Undo dieselbe ID fort.
    let mut s = store().with_coalesce_ms(0);
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[p("a", "1"), p("b", "2")], T0)
        .unwrap();
    s.save_document(&id, &[p("a", "1")], T0 + MIN).unwrap();
    let r = s
        .save_document(&id, &[p("a", "1"), p("b", "2")], T0 + 2 * MIN)
        .unwrap();
    assert_eq!(r.created, ["b"]);
    assert_eq!(texts(&s.document_at(&id, T0 + MIN).unwrap()), ["1"]);
    assert_eq!(
        texts(&s.document_at(&id, T0 + 2 * MIN).unwrap()),
        ["1", "2"]
    );
}

#[test]
fn delete_is_never_coalesced_into_an_update() {
    let mut s = store(); // 30 s Fenster
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[p("a", "1"), p("b", "2")], T0)
        .unwrap();
    s.save_document(&id, &[p("a", "1")], T0 + 5_000).unwrap();
    s.save_document(&id, &[p("a", "1"), p("b", "wieder")], T0 + 10_000)
        .unwrap();
    assert_eq!(texts(&s.get_document(&id).unwrap().blocks), ["1", "wieder"]);
    assert_eq!(
        texts(&s.document_at(&id, T0 + 10_000).unwrap()),
        ["1", "wieder"]
    );
}

#[test]
fn restore_version_creates_a_new_state() {
    let mut s = store().with_coalesce_ms(0);
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&id, &[p("a", "alt")], T0).unwrap();
    s.save_document(&id, &[p("a", "neu"), p("b", "dazu")], T0 + MIN)
        .unwrap();
    let r = s.restore_version(&id, T0, T0 + 2 * MIN).unwrap();
    assert_eq!(r.updated, ["a"]);
    assert_eq!(r.deleted, ["b"]);
    assert_eq!(texts(&s.get_document(&id).unwrap().blocks), ["alt"]);
    // Der zwischenzeitliche Stand bleibt abrufbar.
    assert_eq!(
        texts(&s.document_at(&id, T0 + MIN).unwrap()),
        ["neu", "dazu"]
    );
    assert_eq!(s.history(&id).unwrap().len(), 3);
}

#[test]
fn block_history_lists_versions_of_one_block() {
    let mut s = store(); // 30 s Fenster
    let id = s.create_document(T0, TZ, None).unwrap().id;
    let h = |b: Block| {
        let mut b = b;
        b.kind = "heading".into();
        b.props = json!({"level": 2});
        b
    };
    s.save_document(&id, &[with_children(p("a", "H"), vec![p("k", "Kind")])], T0)
        .unwrap();
    s.save_document(
        &id,
        &[with_children(p("a", "Hallo"), vec![p("k", "Kind")])],
        T0 + 10_000,
    )
    .unwrap(); // zusammengefasst
    s.save_document(
        &id,
        &[h(with_children(
            p("a", "Hallo Welt"),
            vec![p("k", "Kind 2")],
        ))],
        T0 + MIN,
    )
    .unwrap();
    s.save_document(&id, &[p("b", "anderer")], T0 + 2 * MIN)
        .unwrap();
    let v = s.block_history(&id, "a").unwrap();
    assert_eq!(v.len(), 3);
    assert_eq!(
        (v[0].at, v[0].until, v[0].deleted),
        (T0, T0 + 10_000, false)
    );
    assert_eq!(texts(&[v[0].block.clone().unwrap()]), ["Hallo"]);
    let second = v[1].block.as_ref().unwrap();
    assert_eq!(
        (second.kind.as_str(), &second.props),
        ("heading", &json!({"level": 2}))
    );
    assert!(
        second.children.is_empty(),
        "Kinder haben ihre eigene Historie"
    );
    assert!(v[2].deleted && v[2].block.is_none());
    assert_eq!(v[2].at, T0 + 2 * MIN);
    assert!(s.block_history(&id, "fehlt").unwrap().is_empty());
    assert!(s.block_history("kein-dokument", "a").is_err());
}

#[test]
fn restore_block_keeps_children_and_every_version() {
    let mut s = store(); // 30 s Fenster: Zurücksetzen darf trotzdem nichts überschreiben
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(
        &id,
        &[
            with_children(p("a", "alt"), vec![p("k", "Kind")]),
            p("b", "B"),
        ],
        T0,
    )
    .unwrap();
    s.save_document(
        &id,
        &[
            with_children(p("a", "neu"), vec![p("k", "Kind neu")]),
            p("b", "B"),
        ],
        T0 + MIN,
    )
    .unwrap();
    let first = s.block_history(&id, "a").unwrap()[0].version_id;
    let r = s.restore_block(&id, first, T0 + MIN + 5_000).unwrap();
    assert_eq!(r.updated, ["a"]);
    let doc = s.get_document(&id).unwrap();
    assert_eq!(texts(&doc.blocks), ["alt", "Kind neu", "B"]);
    // „neu“ bleibt als eigene Fassung erhalten, das Zurücksetzen ist eine weitere.
    let v: Vec<Vec<String>> = s
        .block_history(&id, "a")
        .unwrap()
        .into_iter()
        .map(|v| texts(&[v.block.unwrap()]))
        .collect();
    assert_eq!(v, [["alt"], ["neu"], ["alt"]]);

    // Fremde, gelöschte oder unbekannte Fassungen.
    let other = s.create_document(T0, TZ, None).unwrap().id;
    assert!(matches!(
        s.restore_block(&other, first, T0 + 3 * MIN),
        Err(Error::NotFound(_))
    ));
    s.save_document(&id, &[p("b", "B")], T0 + 4 * MIN).unwrap();
    let del = s
        .block_history(&id, "a")
        .unwrap()
        .last()
        .unwrap()
        .version_id;
    assert!(matches!(
        s.restore_block(&id, del, T0 + 5 * MIN),
        Err(Error::Invalid(_))
    ));
    assert!(
        matches!(
            s.restore_block(&id, first, T0 + 5 * MIN),
            Err(Error::NotFound(_))
        ),
        "Block nicht mehr da"
    );
    s.trash(&id, T0 + 6 * MIN).unwrap();
    let b = s.block_history(&id, "b").unwrap()[0].version_id;
    assert!(
        s.restore_block(&id, b, T0 + 7 * MIN).is_err(),
        "Papierkorb ist schreibgeschützt"
    );
}

// ---------------------------------------------------------------- Titel & Ankerzeit

#[test]
fn title_and_anchor_updates() {
    let mut s = store();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    assert_eq!(
        s.set_title(&id, "Meeting", T0 + 1).unwrap().title,
        "Meeting"
    );
    let m = s
        .set_anchor(&id, T0 - 60 * MIN, "America/New_York", T0 + 2)
        .unwrap();
    assert_eq!(
        (m.anchor_at, m.anchor_tz.as_str()),
        (T0 - 60 * MIN, "America/New_York")
    );
    assert!(matches!(
        s.set_anchor(&id, T0, "", T0),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.set_title("nope", "x", T0),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn title_is_searchable_and_can_be_cleared() {
    let mut s = store();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.set_title(&id, "Vereinssitzung", T0).unwrap();
    assert_eq!(s.search("verein", 10).unwrap().len(), 1);
    s.set_title(&id, "", T0 + MIN).unwrap();
    assert!(s.search("verein", 10).unwrap().is_empty());
}

// ---------------------------------------------------------------- Timeline

#[test]
fn list_documents_sorted_and_filtered() {
    let mut s = store();
    let a = s.create_document(T0, TZ, Some(T0 - 120 * MIN)).unwrap().id;
    let b = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    let c = s.create_document(T0, TZ, Some(T0 - 60 * MIN)).unwrap().id;
    s.save_document(&c, &[rich("x", json!([tag("Projekt")]))], T0)
        .unwrap();
    let ids = |v: Vec<DocumentMeta>| v.into_iter().map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(
        ids(s.list_documents(None, None, None).unwrap()),
        [b.clone(), c.clone(), a.clone()]
    );
    assert_eq!(
        ids(s
            .list_documents(Some(T0 - 90 * MIN), Some(T0 - 30 * MIN), None)
            .unwrap()),
        [c.clone()]
    );
    assert_eq!(
        ids(s.list_documents(None, None, Some("#PROJEKT")).unwrap()),
        [c.clone()]
    );
    s.trash(&b, T0).unwrap();
    assert_eq!(ids(s.list_documents(None, None, None).unwrap()), [c, a]);
}

// ---------------------------------------------------------------- Kontext

#[test]
fn near_respects_window_order_and_shared_tags() {
    let mut s = store();
    let me = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    s.save_document(
        &me,
        &[rich("t", json!([tag("verein"), tag("projekt")]))],
        T0,
    )
    .unwrap();
    let far = s.create_document(T0, TZ, Some(T0 + 300 * MIN)).unwrap().id;
    let close = s.create_document(T0, TZ, Some(T0 - 30 * MIN)).unwrap().id;
    let mid = s.create_document(T0, TZ, Some(T0 + 90 * MIN)).unwrap().id;
    s.save_document(&mid, &[rich("t", json!([tag("Verein")]))], T0)
        .unwrap();
    let near = s.near(&me, 120 * MIN, 10).unwrap();
    assert_eq!(
        near.iter().map(|n| n.meta.id.as_str()).collect::<Vec<_>>(),
        [close.as_str(), mid.as_str()]
    );
    assert_eq!(near[0].delta_ms, -30 * MIN);
    assert_eq!(near[1].shared_tags, ["verein"]);
    assert!(!near.iter().any(|n| n.meta.id == far));
    assert_eq!(s.near(&me, 120 * MIN, 1).unwrap().len(), 1);
}

#[test]
fn parallel_finds_documents_edited_at_the_same_time() {
    let mut s = store().with_coalesce_ms(0);
    let me = s.create_document(T0, TZ, None).unwrap().id;
    let other = s.create_document(T0, TZ, None).unwrap().id;
    let later = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&me, &[p("a", "1")], T0 + 10 * MIN).unwrap();
    s.save_document(&me, &[p("a", "2")], T0 + 20 * MIN).unwrap();
    s.save_document(&other, &[p("o", "x")], T0 + 22 * MIN)
        .unwrap();
    s.save_document(&later, &[p("l", "x")], T0 + 300 * MIN)
        .unwrap();
    let par = s.parallel(&me, 5 * MIN, 10).unwrap();
    assert_eq!(par.len(), 1);
    assert_eq!(par[0].meta.id, other);
    assert_eq!((par[0].from, par[0].to), (T0 + 22 * MIN, T0 + 22 * MIN));
    assert!(s.parallel(&me, 0, 10).unwrap().is_empty());
}

/// Eine Fassung, die durch Zusammenfassen lange gedauert hat (hier 10 Stunden), überschneidet sich
/// mit einer Bearbeitung in ihrer Mitte, obwohl sie lange vorher begann. Schützt die Zeitgrenze,
/// mit der `parallel` den Zeitindex nutzt: Sie muss sich nach der längsten Fassung richten.
#[test]
fn parallel_finds_long_coalesced_versions() {
    let mut s = store().with_coalesce_ms(11 * 60 * MIN);
    let long = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&long, &[p("a", "1")], T0).unwrap();
    s.save_document(&long, &[p("a", "2")], T0 + 600 * MIN)
        .unwrap();
    let mut s = s.with_coalesce_ms(0);
    let me = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&me, &[p("m", "x")], T0 + 300 * MIN)
        .unwrap();
    let par = s.parallel(&me, 5 * MIN, 10).unwrap();
    assert_eq!(par.len(), 1, "{par:?}");
    assert_eq!(par[0].meta.id, long);
    assert_eq!((par[0].from, par[0].to), (T0, T0 + 600 * MIN));
    // Und umgekehrt: von der langen Fassung aus gesehen.
    let par = s.parallel(&long, 5 * MIN, 10).unwrap();
    assert_eq!(par.len(), 1);
    assert_eq!(par[0].meta.id, me);
}

#[test]
fn backlinks_follow_doc_links_and_update_on_edit() {
    let mut s = store();
    let target = s.create_document(T0, TZ, None).unwrap().id;
    let src = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(
        &src,
        &[rich(
            "l",
            json!([{"type": "text", "text": "siehe ", "styles": {}}, doc_link(&target)]),
        )],
        T0,
    )
    .unwrap();
    assert_eq!(
        s.backlinks(&target)
            .unwrap()
            .iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>(),
        [src.clone()]
    );
    s.save_document(&src, &[p("l", "kein Link mehr")], T0 + MIN)
        .unwrap();
    assert!(s.backlinks(&target).unwrap().is_empty());
    s.save_document(&src, &[rich("l", json!([doc_link(&target)]))], T0 + 2 * MIN)
        .unwrap();
    s.trash(&src, T0 + 3 * MIN).unwrap();
    assert!(
        s.backlinks(&target).unwrap().is_empty(),
        "gelöschte Quellen zählen nicht"
    );
}

// ---------------------------------------------------------------- Tags & Suche

#[test]
fn tags_are_derived_per_document() {
    let mut s = store();
    let a = s.create_document(T0, TZ, None).unwrap().id;
    let b = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(
        &a,
        &[
            rich("1", json!([tag("Verein")])),
            rich("2", json!([tag("verein"), tag("idee")])),
        ],
        T0,
    )
    .unwrap();
    s.save_document(&b, &[rich("1", json!([tag("verein")]))], T0)
        .unwrap();
    assert_eq!(s.get_meta(&a).unwrap().tags, ["idee", "verein"]);
    assert_eq!(
        s.all_tags().unwrap(),
        [("verein".to_string(), 2), ("idee".to_string(), 1)]
    );
    s.save_document(&a, &[], T0 + MIN).unwrap();
    assert!(s.get_meta(&a).unwrap().tags.is_empty());
}

/// Mehr Treffer als `limit`: Themen zuerst, dann die neuesten Notizen; der Papierkorb und
/// Dokumente ohne alle gesuchten Tags fallen weg; der Auszug kommt aus dem passendsten Block.
#[test]
fn search_limit_keeps_order_filters_and_best_excerpt() {
    let mut s = store();
    let mut notes = Vec::new();
    for i in 0..30 {
        let id = s.create_document(T0, TZ, Some(T0 + i * MIN)).unwrap().id;
        let mut blocks = vec![p(
            "1",
            &format!("Kaffee Nummer {i} und ein langer Satz ohne Bezug"),
        )];
        if i % 2 == 0 {
            blocks.push(rich("2", json!([tag("verein")])));
        }
        s.save_document(&id, &blocks, T0).unwrap();
        notes.push(id);
    }
    let topic = s.create_topic(T0, TZ, "Kaffeeküche").unwrap().id;
    // Neueste Notiz im Papierkorb; die zweitneueste hat einen besser passenden zweiten Block.
    s.trash(&notes[29], T0).unwrap();
    s.save_document(
        &notes[28],
        &[
            p("1", "Kaffee Nummer 28 und ein langer Satz ohne Bezug"),
            p("3", "Kaffee Kaffee Kaffee"),
            rich("2", json!([tag("verein")])),
        ],
        T0 + MIN,
    )
    .unwrap();
    let ids = |v: &[SearchHit]| v.iter().map(|h| h.meta.id.clone()).collect::<Vec<_>>();

    let hits = s.search("kaffee", 4).unwrap();
    assert_eq!(
        ids(&hits),
        [
            topic.clone(),
            notes[28].clone(),
            notes[27].clone(),
            notes[26].clone()
        ]
    );
    assert!(
        hits[1]
            .excerpt
            .starts_with("\u{2}Kaffee\u{3} \u{2}Kaffee\u{3}"),
        "Auszug aus dem passendsten Block: {}",
        hits[1].excerpt
    );
    let hits = s.search("kaffee #verein", 3).unwrap();
    assert_eq!(
        ids(&hits),
        [notes[28].clone(), notes[26].clone(), notes[24].clone()]
    );
    assert_eq!(
        s.search("kaffee", 100).unwrap().len(),
        30,
        "29 Notizen + Thema"
    );
}

/// Die Wörter dürfen über Titel und Absätze verteilt sein. Steht alles in einem Absatz, kommt der
/// Auszug von dort, sonst aus dem mit den meisten gesuchten Wörtern.
#[test]
fn search_finds_words_spread_over_title_and_blocks() {
    let mut s = store();
    let id = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    s.set_title(&id, "Wattturnier", T0).unwrap();
    s.save_document(
        &id,
        &[
            p("1", "Besprechung Angebot Halle mit Drucker"),
            p("2", "Preis folgt nächste Woche, Drucker fragen"),
            p("3", "Drucker"),
        ],
        T0,
    )
    .unwrap();
    let other = s.create_document(T0, TZ, Some(T0 + MIN)).unwrap().id;
    s.save_document(&other, &[p("1", "Angebot ohne Zeitangabe")], T0)
        .unwrap();
    let find = |s: &Store, q: &str| {
        s.search(q, 10)
            .unwrap()
            .into_iter()
            .map(|h| (h.meta.id, h.excerpt))
            .collect::<Vec<_>>()
    };

    let hits = find(&s, "angebot woche");
    assert_eq!(hits.len(), 1, "nur die Notiz mit beiden Wörtern");
    assert_eq!(hits[0].0, id);
    assert_eq!(find(&s, "wattturnier angebot").len(), 1, "Titel und Text");
    assert_eq!(
        find(&s, "drucker woche")[0].1,
        "Preis folgt nächste \u{2}Woche\u{3}, \u{2}Drucker\u{3} fragen",
        "Auszug aus dem Absatz mit beiden Wörtern"
    );
    assert!(
        find(&s, "wattturnier halle drucker")[0]
            .1
            .starts_with("Besprechung"),
        "Auszug aus dem Absatz mit den meisten Wörtern"
    );
    assert!(find(&s, "angebot fehlt").is_empty());
    assert_eq!(
        find(&s, "angebot & woche").len(),
        1,
        "Zeichen ohne Buchstaben zählen nicht als Wort"
    );
    assert_eq!(find(&s, "angebot angebot").len(), 2, "doppeltes Wort");
    // Nach dem Kürzen einer Notiz trifft das entfernte Wort nicht mehr mit.
    s.save_document(&id, &[p("1", "Besprechung Angebot Halle")], T0 + MIN)
        .unwrap();
    assert!(find(&s, "angebot woche").is_empty());
}

/// Regression: Ein mit Namen angelegtes Thema ist über seinen Titel zu finden, auch ohne Inhalt
/// und ohne Umbenennen (vorher stand der Titel nicht im Suchindex).
#[test]
fn new_topic_is_found_by_its_title() {
    let mut s = store();
    let topic = s.create_topic(T0, TZ, "  Kaffeeküche ").unwrap().id;
    let hits = s.search("kaffeekuche", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].meta.id, topic);
    s.set_title(&topic, "Teeküche", T0 + MIN).unwrap();
    assert!(s.search("kaffeekuche", 10).unwrap().is_empty());
    assert_eq!(s.search("teekuche", 10).unwrap().len(), 1);
    assert!(s.create_topic(T0, TZ, "   ").is_ok());
}

#[test]
fn search_by_text_prefix_tag_and_combination() {
    let mut s = store();
    let a = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    let b = s.create_document(T0, TZ, Some(T0 + MIN)).unwrap().id;
    s.save_document(
        &a,
        &[
            p("1", "Wattturnier Planung"),
            rich("2", json!([tag("verein")])),
        ],
        T0,
    )
    .unwrap();
    s.save_document(
        &b,
        &[
            p("1", "Turnier im Frühling"),
            p("2", "Wattturnier Nachlese"),
        ],
        T0,
    )
    .unwrap();
    let ids = |v: Vec<SearchHit>| v.into_iter().map(|h| h.meta.id).collect::<Vec<_>>();
    assert_eq!(
        ids(s.search("watt", 10).unwrap()),
        [b.clone(), a.clone()],
        "Präfix, neueste zuerst, ein Treffer je Dokument"
    );
    assert_eq!(ids(s.search("watt #verein", 10).unwrap()), [a.clone()]);
    assert_eq!(ids(s.search("#verein", 10).unwrap()), [a.clone()]);
    assert_eq!(
        ids(s.search("fruhling", 10).unwrap()),
        [b.clone()],
        "ohne Umlaute"
    );
    let hit = &s.search("planung", 10).unwrap()[0];
    assert!(hit.excerpt.contains("\u{2}Planung\u{3}"), "{}", hit.excerpt);
    assert!(s.search("   ", 10).unwrap().is_empty());
    assert!(
        s.search("\"", 10).unwrap().is_empty(),
        "Anführungszeichen dürfen nicht crashen"
    );
    s.trash(&a, T0).unwrap();
    assert!(s.search("#verein", 10).unwrap().is_empty());
}

#[test]
fn suggest_documents_by_title_and_time() {
    let mut s = store();
    let a = s.create_document(T0, TZ, Some(T0 - 600 * MIN)).unwrap().id;
    let b = s.create_document(T0, TZ, Some(T0 - 10 * MIN)).unwrap().id;
    let c = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    s.set_title(&a, "Verein Planung", T0).unwrap();
    s.set_title(&b, "Vereinsabend", T0).unwrap();
    s.set_title(&c, "100% sicher", T0).unwrap();
    let ids = |v: Vec<DocumentMeta>| v.into_iter().map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(
        ids(s.suggest_documents("verein", T0, None, 10).unwrap()),
        [b.clone(), a.clone()]
    );
    assert_eq!(
        ids(s.suggest_documents("verein", T0, Some(&b), 10).unwrap()),
        [a.clone()]
    );
    assert_eq!(
        ids(s.suggest_documents("%", T0, None, 10).unwrap()),
        [c.clone()],
        "% wird wörtlich gesucht"
    );
    assert_eq!(s.suggest_documents("", T0, None, 2).unwrap().len(), 2);
}

// ---------------------------------------------------------------- Papierkorb

#[test]
fn trash_restore_and_purge() {
    let mut s = store();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(
        &id,
        &[rich(
            "1",
            json!([{"type": "text", "text": "geheim", "styles": {}}, tag("x")]),
        )],
        T0,
    )
    .unwrap();
    assert!(
        matches!(s.purge(&id, T0), Err(Error::Invalid(_))),
        "nur aus dem Papierkorb"
    );
    s.trash(&id, T0 + 1).unwrap();
    assert_eq!(s.list_trash().unwrap().len(), 1);
    assert!(matches!(
        s.save_document(&id, &[], T0 + 2),
        Err(Error::Invalid(_))
    ));
    s.restore(&id, T0 + 3).unwrap();
    assert!(s.list_trash().unwrap().is_empty());
    s.trash(&id, T0 + 4).unwrap();
    s.purge(&id, T0).unwrap();
    assert!(matches!(s.get_document(&id), Err(Error::NotFound(_))));
    assert!(s.search("geheim", 10).unwrap().is_empty());
    assert!(s.all_tags().unwrap().is_empty());
}

#[test]
fn empty_trash_purges_all_deleted() {
    let mut s = store();
    let a = s.create_document(T0, TZ, None).unwrap().id;
    let b = s.create_document(T0, TZ, None).unwrap().id;
    let keep = s.create_document(T0, TZ, None).unwrap().id;
    s.trash(&a, T0).unwrap();
    s.trash(&b, T0).unwrap();
    assert_eq!(s.empty_trash(T0).unwrap(), 2);
    assert!(s.get_meta(&keep).is_ok());
    assert_eq!(s.empty_trash(T0).unwrap(), 0);
}

/// Datei und WAL einer Bibliothek, kleingeschrieben (der Suchindex speichert Wörter klein).
fn file_bytes_lower(path: &std::path::Path) -> Vec<u8> {
    let mut bytes = std::fs::read(path).unwrap();
    if let Ok(wal) = std::fs::read(path.with_extension("db-wal")) {
        bytes.extend(wal);
    }
    bytes.to_ascii_lowercase()
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

/// Endgültig Gelöschtes ist auch aus der Datei verschwunden – als Text und als Wort im
/// Volltextindex (FTS5 behält gelöschte Wörter sonst in seinen Segmenten, auch nach `VACUUM`).
#[test]
fn purged_data_is_gone_from_the_file() {
    let dir = std::env::temp_dir().join(format!("weile-purge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.db");
    let secret = "Streng-Geheimes-Zauberwortqx-4711";
    {
        let mut s = Store::open(&path).unwrap();
        // Anderer Inhalt, damit der Index mehrere Segmente hat.
        for i in 0..20 {
            let other = s.create_document(T0, TZ, None).unwrap().id;
            s.save_document(&other, &[p("1", &format!("Kaffee {i}"))], T0)
                .unwrap();
        }
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.set_title(&id, "Titelwortqy", T0).unwrap();
        s.save_document(&id, &[p("1", secret)], T0).unwrap();
        s.trash(&id, T0).unwrap();
        s.purge(&id, T0).unwrap();
    }
    let bytes = file_bytes_lower(&path);
    assert!(
        !contains(&bytes, &secret.to_ascii_lowercase()),
        "Klartext noch in Datei/WAL"
    );
    assert!(!contains(&bytes, "zauberwortqx"), "Wort noch im Suchindex");
    assert!(!contains(&bytes, "titelwortqy"), "Titel noch im Suchindex");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Wie oben für „Papierkorb leeren“.
#[test]
fn emptied_trash_is_gone_from_the_file() {
    let dir = std::env::temp_dir().join(format!("weile-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.db");
    {
        let mut s = Store::open(&path).unwrap();
        let keep = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&keep, &[p("1", "Kaffee bleibt")], T0)
            .unwrap();
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[p("1", "Muellwortqz")], T0).unwrap();
        s.trash(&id, T0).unwrap();
        assert_eq!(s.empty_trash(T0).unwrap(), 1);
        assert_eq!(s.search("kaffee", 10).unwrap().len(), 1);
    }
    assert!(!contains(&file_bytes_lower(&path), "muellwortqz"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Eine endgültig gelöschte Person verschwindet auch aus dem Suchindex der Notizen, die sie
/// erwähnten (dort stand ihr Name als `@Name` im Text).
#[test]
fn purged_person_is_gone_from_the_file() {
    let dir = std::env::temp_dir().join(format!("weile-purge-person-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("p.db");
    {
        let mut s = Store::open(&path).unwrap();
        let person = s
            .create_person(
                &PersonData {
                    first_name: "Vornamexq".into(),
                    last_name: "Nachnamexq".into(),
                    ..Default::default()
                },
                T0,
            )
            .unwrap()
            .id;
        let doc = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(
            &doc,
            &[rich(
                "1",
                json!([{"type": "text", "text": "Treffen mit ", "styles": {}},
                       {"type": "personMention", "props": {"personId": person}}]),
            )],
            T0,
        )
        .unwrap();
        assert_eq!(s.search("nachnamexq", 10).unwrap().len(), 1);
        s.trash_person(&person, T0).unwrap();
        s.purge_person(&person, T0).unwrap();
        assert!(s.search("nachnamexq", 10).unwrap().is_empty());
    }
    let bytes = file_bytes_lower(&path);
    assert!(!contains(&bytes, "vornamexq"), "Name noch in Datei/WAL");
    assert!(!contains(&bytes, "nachnamexq"), "Name noch in Datei/WAL");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reopening_rebuilds_outdated_snippets_once() {
    let dir = std::env::temp_dir().join(format!("weile-derived-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("d.db");
    let id = {
        let mut s = Store::open(&path).unwrap();
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(
            &id,
            &[rich(
                "1",
                json!([text("Weiter in "), tag("verein"), text(".")]),
            )],
            T0,
        )
        .unwrap();
        assert_eq!(s.get_meta(&id).unwrap().snippet, "Weiter in #verein.");
        id
    };
    // Stand vor der Korrektur nachstellen: alter Textanfang, keine Versionsmarke.
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute("UPDATE documents SET snippet = 'alt'", [])
            .unwrap();
        c.execute("DELETE FROM settings WHERE key = 'derived_version'", [])
            .unwrap();
    }
    let s = Store::open(&path).unwrap();
    assert_eq!(s.get_meta(&id).unwrap().snippet, "Weiter in #verein.");
    assert_eq!(s.get_setting("derived_version").unwrap(), Some(json!(3)));
    drop(s);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn database_with_people_schema_gets_tasks_on_open() {
    // Stand von main vor den Aufgaben: Schema-Version 2 (Personen), Checkliste schon im Dokument.
    let dir = std::env::temp_dir().join(format!("weile-v2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("v2.db");
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(include_str!("../migrations/0001_init.sql"))
            .unwrap();
        c.execute_batch(include_str!("../migrations/0002_people.sql"))
            .unwrap();
        c.pragma_update(None, "user_version", 2).unwrap();
        c.execute_batch(
            "INSERT INTO documents (id, title, anchor_at, anchor_tz, created_at, updated_at) \
               VALUES ('d1', 'Einkauf', 1000, 'Europe/Berlin', 1000, 1000);
             INSERT INTO document_structure (document_id, structure, updated_at) \
               VALUES ('d1', '[{\"id\":\"a\",\"children\":[]},{\"id\":\"b\",\"children\":[]}]', 1000);
             INSERT INTO blocks (document_id, block_id, type, props, content, updated_at) VALUES \
               ('d1', 'a', 'checkListItem', '{\"checked\":true}', '[{\"type\":\"text\",\"text\":\"Kaffee\",\"styles\":{}}]', 4000), \
               ('d1', 'b', 'checkListItem', '{\"checked\":false}', '[{\"type\":\"text\",\"text\":\"Karten\",\"styles\":{}}]', 5000);
             INSERT INTO blocks_fts (document_id, block_id, text) VALUES ('d1', 'a', 'Kaffee'), ('d1', 'b', 'Karten');",
        )
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    let mut tasks = s.list_tasks(true, 10).unwrap();
    tasks.sort_by(|x, y| x.block_id.cmp(&y.block_id));
    let got: Vec<_> = tasks
        .iter()
        .map(|t| {
            (
                t.block_id.as_str(),
                t.text.as_str(),
                t.checked,
                t.checked_at,
            )
        })
        .collect();
    // Abgehakt seit der letzten Änderung des Blocks; das Neuindizieren beim Öffnen ändert das nicht.
    assert_eq!(
        got,
        [
            ("a", "Kaffee", true, Some(4000)),
            ("b", "Karten", false, None)
        ]
    );
    assert_eq!(s.get_meta("d1").unwrap().open_tasks, 1);
    drop(s);
    let c = rusqlite::Connection::open(&path).unwrap();
    let v: i64 = c
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(v, db::SCHEMA_VERSION);
    // Unter Windows lässt sich eine offene Datenbank nicht löschen.
    drop(c);
    std::fs::remove_dir_all(dir).unwrap();
}

// ---------------------------------------------------------------- Einstellungen

#[test]
fn settings_round_trip() {
    let mut s = store();
    assert_eq!(s.get_setting("contextWindow").unwrap(), None);
    s.set_setting("contextWindow", &json!({"hours": 12}))
        .unwrap();
    s.set_setting("contextWindow", &json!({"hours": 3}))
        .unwrap();
    assert_eq!(
        s.get_setting("contextWindow").unwrap(),
        Some(json!({"hours": 3}))
    );
}

// ------------------------------------------------------------------ Export

#[test]
fn export_document_contains_current_state_and_full_history() {
    let mut s = store();
    let id = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    s.set_title(&id, "Plan", T0).unwrap();
    s.save_document(&id, &[p("1", "eins")], T0 + MIN).unwrap();
    s.save_document(&id, &[p("1", "zwei"), p("2", "neu")], T0 + 5 * MIN)
        .unwrap();
    let e = s.export_document(&id).unwrap();
    let v = serde_json::to_value(&e).unwrap();
    assert_eq!(v["format"], 1);
    assert_eq!(v["title"], "Plan");
    assert_eq!(v["blocks"][0]["content"][0]["text"], "zwei");
    let bv = &v["history"]["blockVersions"];
    assert_eq!(bv.as_array().unwrap().len(), 3);
    assert_eq!(bv[0]["content"][0]["text"], "eins");
    assert_eq!(bv[0]["op"], "create");
    assert!(!v["history"]["structureVersions"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!v["history"]["documentVersions"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn file_names_are_validated() {
    use weile_core::export::is_safe_name;
    for ok in ["2026-12-06_1432_Plan", "Über & mehr (1)", "a.b"] {
        assert!(is_safe_name(ok), "{ok}");
    }
    let long = "x".repeat(201);
    for bad in [
        "",
        ".",
        "..",
        "a/b",
        "a\\b",
        "C:x",
        "a?",
        "a\u{0}",
        "x.",
        "x ",
        long.as_str(),
    ] {
        assert!(!is_safe_name(bad), "{bad:?}");
    }
}

#[test]
fn write_export_writes_json_for_live_documents_and_given_markdown() {
    use weile_core::export::write_export;
    let base = std::env::temp_dir().join(format!("weile-export-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut s = store();
    let a = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    s.save_document(&a, &[p("1", "Inhalt A")], T0).unwrap();
    let b = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    let gone = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    s.trash(&gone, T0).unwrap();
    let files = vec![ExportFile {
        id: a.clone(),
        name: "2026-12-06_1432_A".into(),
        markdown: "Inhalt A\n".into(),
    }];

    let dir = write_export(&s, &base, "export", &files, None).unwrap();
    assert_eq!(dir, base.join("export"));
    let json = std::fs::read_to_string(dir.join("json/2026-12-06_1432_A.json")).unwrap();
    assert!(json.contains("Inhalt A"));
    assert!(
        dir.join(format!("json/{b}.json")).exists(),
        "ohne Namen: ID"
    );
    assert!(
        !dir.join(format!("json/{gone}.json")).exists(),
        "Papierkorb nicht exportiert"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("markdown/2026-12-06_1432_A.md")).unwrap(),
        "Inhalt A\n"
    );

    // Zweiter Export überschreibt nichts.
    let again = write_export(&s, &base, "export", &files, None).unwrap();
    assert_eq!(again, base.join("export-2"));

    // Ungültige oder doppelte Namen werden abgelehnt, bevor etwas geschrieben wird.
    let bad = |name: &str| ExportFile {
        id: a.clone(),
        name: name.into(),
        markdown: String::new(),
    };
    assert!(matches!(
        write_export(&s, &base, "../x", &[], None),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        write_export(&s, &base, "y", &[bad("../a")], None),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        write_export(&s, &base, "y", &[bad("A"), bad("a")], None),
        Err(Error::Invalid(_))
    ));
    assert!(!base.join("y").exists());
    std::fs::remove_dir_all(&base).unwrap();
}

// ---------------------------------------------------------------------- Aufgaben

fn task(id: &str, s: &str, checked: bool) -> Block {
    Block {
        id: id.into(),
        kind: "checkListItem".into(),
        props: json!({"checked": checked, "textColor": "default"}),
        content: Some(text(s)),
        children: vec![],
    }
}

fn task_ids(tasks: &[Task]) -> Vec<String> {
    tasks
        .iter()
        .map(|t| format!("{}:{}", t.document_id, t.block_id))
        .collect()
}

#[test]
fn tasks_are_derived_from_checklist_blocks() {
    let mut s = store();
    let d = s.create_document(T0, TZ, None).unwrap();
    s.save_document(
        &d.id,
        &[
            p("p", "Notiz"),
            task("a", "Preise besorgen", false),
            task("b", "Halle buchen", true),
        ],
        T0,
    )
    .unwrap();
    let tasks = s.list_tasks(true, 10).unwrap();
    assert_eq!(
        task_ids(&tasks),
        [format!("{}:a", d.id), format!("{}:b", d.id)]
    );
    assert_eq!(tasks[0].text, "Preise besorgen");
    assert!(!tasks[0].checked);
    assert_eq!(tasks[0].checked_at, None);
    assert!(tasks[1].checked);
    assert_eq!(tasks[1].checked_at, Some(T0));
    assert_eq!(tasks[1].document.id, d.id);

    // Ohne erledigte nur die offene.
    assert_eq!(s.list_tasks(false, 10).unwrap().len(), 1);

    // Block wird zum Absatz: keine Aufgabe mehr. Block gelöscht: ebenso.
    s.save_document(
        &d.id,
        &[p("p", "Notiz"), p("a", "Preise besorgen")],
        T0 + 10 * MIN,
    )
    .unwrap();
    assert!(s.list_tasks(true, 10).unwrap().is_empty());
}

#[test]
fn checked_at_survives_text_edits_and_resets_when_reopened() {
    let mut s = store();
    let d = s.create_document(T0, TZ, None).unwrap();
    s.save_document(&d.id, &[task("a", "Kaffee", false)], T0)
        .unwrap();
    s.save_document(&d.id, &[task("a", "Kaffee", true)], T0 + MIN)
        .unwrap();
    s.save_document(&d.id, &[task("a", "Kaffee kaufen", true)], T0 + 5 * MIN)
        .unwrap();
    let t = &s.list_tasks(true, 10).unwrap()[0];
    assert_eq!(
        (t.text.as_str(), t.checked_at),
        ("Kaffee kaufen", Some(T0 + MIN))
    );

    s.save_document(&d.id, &[task("a", "Kaffee kaufen", false)], T0 + 6 * MIN)
        .unwrap();
    s.save_document(&d.id, &[task("a", "Kaffee kaufen", true)], T0 + 9 * MIN)
        .unwrap();
    assert_eq!(
        s.list_tasks(true, 10).unwrap()[0].checked_at,
        Some(T0 + 9 * MIN)
    );
}

#[test]
fn task_list_orders_open_by_document_then_position_and_done_by_time() {
    let mut s = store();
    let old = s.create_document(T0, TZ, Some(T0 - 60 * MIN)).unwrap();
    let new = s.create_document(T0, TZ, Some(T0)).unwrap();
    // Verschachtelt: Kind-Aufgabe steht zwischen Eltern- und Folgeaufgabe.
    s.save_document(
        &old.id,
        &[
            with_children(task("x", "Eltern", false), vec![task("y", "Kind", false)]),
            task("z", "Danach", false),
        ],
        T0,
    )
    .unwrap();
    s.save_document(
        &new.id,
        &[task("n", "Neu", false), task("m", "Fertig", true)],
        T0,
    )
    .unwrap();
    s.save_document(
        &old.id,
        &[
            with_children(task("x", "Eltern", false), vec![task("y", "Kind", false)]),
            task("z", "Danach", true),
        ],
        T0 + 2 * MIN,
    )
    .unwrap();

    let ids = task_ids(&s.list_tasks(true, 10).unwrap());
    assert_eq!(
        ids,
        [
            format!("{}:n", new.id),
            format!("{}:x", old.id),
            format!("{}:y", old.id),
            format!("{}:z", old.id), // zuletzt abgehakt
            format!("{}:m", new.id),
        ]
    );
    assert_eq!(
        s.list_tasks(true, 1).unwrap().len(),
        4,
        "Grenze nur für erledigte"
    );

    // Papierkorb blendet die Aufgaben aus, endgültiges Löschen entfernt sie.
    s.trash(&old.id, T0 + 3 * MIN).unwrap();
    assert_eq!(s.list_tasks(true, 10).unwrap().len(), 2);
    s.purge(&old.id, T0).unwrap();
    s.restore(&new.id, T0 + 4 * MIN).unwrap();
    assert_eq!(s.list_tasks(true, 10).unwrap().len(), 2);
}

#[test]
fn set_task_checked_goes_through_history() {
    let mut s = store().with_coalesce_ms(0);
    let d = s.create_document(T0, TZ, None).unwrap();
    s.save_document(
        &d.id,
        &[with_children(
            p("p", "Liste"),
            vec![task("a", "Tische zählen", false)],
        )],
        T0,
    )
    .unwrap();

    let r = s.set_task_checked(&d.id, "a", true, T0 + MIN).unwrap();
    assert_eq!(r.updated, ["a".to_string()]);
    let doc = s.get_document(&d.id).unwrap();
    let block = &doc.blocks[0].children[0];
    assert_eq!(block.props["checked"], json!(true));
    assert_eq!(
        block.props["textColor"],
        json!("default"),
        "andere props bleiben"
    );
    assert_eq!(
        s.list_tasks(true, 10).unwrap()[0].checked_at,
        Some(T0 + MIN)
    );

    // Der frühere Stand ist rekonstruierbar.
    let before = s.document_at(&d.id, T0).unwrap();
    assert_eq!(before[0].children[0].props["checked"], json!(false));

    // Gleicher Zustand nochmal: keine neue Version.
    assert!(s
        .set_task_checked(&d.id, "a", true, T0 + 2 * MIN)
        .unwrap()
        .is_empty());

    assert!(matches!(
        s.set_task_checked(&d.id, "p", true, T0),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.set_task_checked(&d.id, "fehlt", true, T0),
        Err(Error::NotFound(_))
    ));
    s.trash(&d.id, T0 + 3 * MIN).unwrap();
    assert!(matches!(
        s.set_task_checked(&d.id, "a", false, T0 + 4 * MIN),
        Err(Error::Invalid(_))
    ));
}

// ---------------------------------------------------------------------- Fälligkeit

fn due(at: i64, all_day: bool) -> Value {
    json!({"type": "due", "props": {"at": at, "allDay": all_day, "tz": TZ}})
}

fn task_with(id: &str, parts: Value) -> Block {
    Block {
        id: id.into(),
        kind: "checkListItem".into(),
        props: json!({"checked": false}),
        content: Some(parts),
        children: vec![],
    }
}

#[test]
fn due_is_derived_from_inline_element_earliest_wins() {
    let mut s = store();
    let d = s.create_document(T0, TZ, None).unwrap();
    let day = T0 + 24 * 60 * MIN;
    s.save_document(
        &d.id,
        &[
            task_with(
                "a",
                json!([{"type": "text", "text": "Preise ", "styles": {}}, due(day, true), due(day - 60 * MIN, false)]),
            ),
            task("b", "ohne", false),
            // In einem Absatz zählt die Fälligkeit nicht als Aufgabe.
            rich("p", json!([due(day, true)])),
        ],
        T0,
    )
    .unwrap();
    let tasks = s.list_tasks(false, 10).unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(
        (tasks[0].due_at, tasks[0].due_all_day),
        (Some(day - 60 * MIN), false)
    );
    assert_eq!(tasks[0].text, "Preise", "Fälligkeit gehört nicht zum Text");
    assert_eq!((tasks[1].due_at, tasks[1].due_all_day), (None, false));
}

#[test]
fn set_task_due_replaces_and_removes_the_element() {
    let mut s = store().with_coalesce_ms(0);
    let d = s.create_document(T0, TZ, None).unwrap();
    s.save_document(
        &d.id,
        &[task_with(
            "a",
            json!([{"type": "text", "text": "Halle", "styles": {}}, tag("verein"), due(T0, true)]),
        )],
        T0,
    )
    .unwrap();

    let input = DueInput {
        at: T0 + 90 * MIN,
        all_day: false,
        tz: TZ.into(),
    };
    s.set_task_due(&d.id, "a", Some(&input), T0 + MIN).unwrap();
    let content = s.get_document(&d.id).unwrap().blocks[0]
        .content
        .clone()
        .unwrap();
    assert_eq!(
        content,
        json!([
            {"type": "text", "text": "Halle", "styles": {}},
            tag("verein"),
            {"type": "text", "text": " ", "styles": {}},
            {"type": "due", "props": {"at": T0 + 90 * MIN, "allDay": false, "tz": TZ}},
        ])
    );
    let t = &s.list_tasks(false, 10).unwrap()[0];
    assert_eq!((t.due_at, t.due_all_day), (Some(T0 + 90 * MIN), false));

    s.set_task_due(&d.id, "a", None, T0 + 2 * MIN).unwrap();
    let content = s.get_document(&d.id).unwrap().blocks[0]
        .content
        .clone()
        .unwrap();
    assert_eq!(
        content,
        json!([{"type": "text", "text": "Halle", "styles": {}}, tag("verein")])
    );
    assert_eq!(s.list_tasks(false, 10).unwrap()[0].due_at, None);
    // Der alte Stand mit Fälligkeit bleibt in der Historie.
    assert_eq!(
        s.document_at(&d.id, T0 + MIN).unwrap()[0]
            .content
            .as_ref()
            .unwrap()[3]["type"],
        "due"
    );

    // Leere Aufgabe: nur das Element, ohne führendes Leerzeichen.
    s.save_document(&d.id, &[task_with("e", json!([]))], T0 + 3 * MIN)
        .unwrap();
    s.set_task_due(&d.id, "e", Some(&input), T0 + 4 * MIN)
        .unwrap();
    assert_eq!(
        s.get_document(&d.id).unwrap().blocks[0]
            .content
            .clone()
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let bad = DueInput {
        at: 0,
        all_day: true,
        tz: TZ.into(),
    };
    assert!(matches!(
        s.set_task_due(&d.id, "e", Some(&bad), T0),
        Err(Error::Invalid(_))
    ));
    s.save_document(&d.id, &[p("x", "kein Task")], T0 + 5 * MIN)
        .unwrap();
    assert!(matches!(
        s.set_task_due(&d.id, "x", None, T0),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.set_task_due(&d.id, "fehlt", None, T0),
        Err(Error::NotFound(_))
    ));
}

// ---------------------------------------------------------------------- Erinnerungen

const NINE_H: i64 = 9 * 60 * MIN;

#[test]
fn reminders_fire_once_per_due_date() {
    let mut s = store();
    let d = s.create_document(T0, TZ, None).unwrap();
    let day = T0; // Tagesbeginn einer ganztägigen Fälligkeit
    s.save_document(
        &d.id,
        &[
            task_with("a", json!([{"type": "text", "text": "Termin", "styles": {}}, due(day + 14 * 60 * MIN, false)])),
            task_with("b", json!([{"type": "text", "text": "Ganzer Tag", "styles": {}}, due(day, true)])),
            task("c", "ohne", false),
        ],
        T0,
    )
    .unwrap();

    let ids = |v: Vec<Task>| v.into_iter().map(|t| t.block_id).collect::<Vec<_>>();
    assert!(s
        .pending_reminders(day + NINE_H - 1, NINE_H)
        .unwrap()
        .is_empty());
    assert_eq!(
        ids(s.pending_reminders(day + NINE_H, NINE_H).unwrap()),
        ["b"]
    );
    let both = s.pending_reminders(day + 14 * 60 * MIN, NINE_H).unwrap();
    assert_eq!(ids(both.clone()), ["b", "a"], "früheste zuerst");

    s.mark_reminded(&both).unwrap();
    assert!(s
        .pending_reminders(day + 20 * 60 * MIN, NINE_H)
        .unwrap()
        .is_empty());

    // Neue Fälligkeit: wieder erinnern.
    let later = DueInput {
        at: day + 16 * 60 * MIN,
        all_day: false,
        tz: TZ.into(),
    };
    s.set_task_due(&d.id, "a", Some(&later), day + 15 * 60 * MIN)
        .unwrap();
    assert!(s
        .pending_reminders(day + 15 * 60 * MIN, NINE_H)
        .unwrap()
        .is_empty());
    assert_eq!(
        ids(s.pending_reminders(day + 16 * 60 * MIN, NINE_H).unwrap()),
        ["a"]
    );

    // Abgehakt oder im Papierkorb: keine Erinnerung.
    s.set_task_checked(&d.id, "a", true, day + 16 * 60 * MIN)
        .unwrap();
    assert!(s
        .pending_reminders(day + 17 * 60 * MIN, NINE_H)
        .unwrap()
        .is_empty());
    s.set_task_checked(&d.id, "a", false, day + 17 * 60 * MIN)
        .unwrap();
    assert_eq!(
        s.pending_reminders(day + 17 * 60 * MIN, NINE_H)
            .unwrap()
            .len(),
        1
    );
    s.trash(&d.id, day + 18 * 60 * MIN).unwrap();
    assert!(s
        .pending_reminders(day + 18 * 60 * MIN, NINE_H)
        .unwrap()
        .is_empty());
    s.purge(&d.id, T0).unwrap();
}

#[test]
fn document_meta_counts_open_tasks_and_next_due() {
    let mut s = store();
    let d = s.create_document(T0, TZ, None).unwrap();
    let other = s.create_document(T0, TZ, Some(T0 + MIN)).unwrap();
    assert_eq!((d.open_tasks, d.next_due_at), (0, None));
    s.save_document(
        &d.id,
        &[
            task_with("a", json!([due(T0 + 90 * MIN, false)])),
            task_with("b", json!([due(T0, true)])),
            task("c", "ohne", false),
            task("x", "fertig", true),
        ],
        T0,
    )
    .unwrap();
    let m = s.get_meta(&d.id).unwrap();
    assert_eq!(
        (m.open_tasks, m.next_due_at, m.next_due_all_day),
        (3, Some(T0), true)
    );

    // Auch in Listen und im Kontext (parallel liest Spalten hinter META_COLS).
    let listed = s.list_documents(None, None, None).unwrap();
    assert_eq!(listed.iter().find(|x| x.id == d.id).unwrap().open_tasks, 3);
    s.save_document(&other.id, &[p("o", "parallel")], T0)
        .unwrap();
    let par = s.parallel(&other.id, 5 * MIN, 10).unwrap();
    assert_eq!(par[0].meta.open_tasks, 3);
    assert_eq!((par[0].from, par[0].to), (T0, T0));

    s.set_task_checked(&d.id, "b", true, T0 + MIN).unwrap();
    let m = s.get_meta(&d.id).unwrap();
    assert_eq!(
        (m.open_tasks, m.next_due_at, m.next_due_all_day),
        (2, Some(T0 + 90 * MIN), false)
    );
}

// ---------------------------------------------------------------- Leere Notizen verwerfen

fn empty_paragraph(id: &str) -> Block {
    rich(id, json!([]))
}

#[test]
fn untouched_new_documents_are_discarded() {
    let mut s = store();
    // Nur angelegt.
    let a = s.create_document(T0, TZ, None).unwrap().id;
    assert!(s.discard_if_empty(&a).unwrap());
    assert!(s.get_meta(&a).is_err());
    // Mit leerem Absatz gespeichert (so speichert der Editor ein leeres Dokument) und umdatiert.
    let b = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&b, &[empty_paragraph("p")], T0).unwrap();
    s.set_anchor(&b, T0 - 3_600_000, TZ, T0).unwrap();
    assert!(s.discard_if_empty(&b).unwrap());
    assert!(s.history(&b).is_err() || s.history(&b).unwrap().is_empty());
}

#[test]
fn documents_that_ever_had_content_stay() {
    let mut s = store();
    // Text, dann alles gelöscht: bleibt (hat eine Historie).
    let a = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&a, &[p("1", "Hallo")], T0).unwrap();
    s.save_document(&a, &[empty_paragraph("1")], T0 + 60_000)
        .unwrap();
    assert!(!s.discard_if_empty(&a).unwrap());
    // Nur ein Titel, der wieder entfernt wurde: bleibt.
    let b = s.create_document(T0, TZ, None).unwrap().id;
    s.set_title(&b, "Plan", T0).unwrap();
    s.set_title(&b, "", T0 + 60_000).unwrap();
    assert!(!s.discard_if_empty(&b).unwrap());
    // Nur ein Tag: Inhalt.
    let c = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&c, &[rich("1", json!([tag("idee")]))], T0)
        .unwrap();
    assert!(!s.discard_if_empty(&c).unwrap());
    // Im Papierkorb: nie verwerfen.
    let d = s.create_document(T0, TZ, None).unwrap().id;
    s.trash(&d, T0).unwrap();
    assert!(!s.discard_if_empty(&d).unwrap());
    // Unbekannt: nichts.
    assert!(!s.discard_if_empty("gibt-es-nicht").unwrap());
}

/// Eine eingebettete Datei ist nur eine Adresse, kein Anhang. Auch sie ist Inhalt.
#[test]
fn an_embedded_file_is_content() {
    let mut s = store();
    for kind in ["image", "video", "audio", "file"] {
        let mut b = p("f", "");
        (b.kind, b.content) = (kind.into(), None);
        // Noch ohne Datei: leer.
        b.props = json!({ "url": "" });
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[b.clone()], T0).unwrap();
        assert!(s.discard_if_empty(&id).unwrap(), "{kind}");
        b.props = json!({ "url": "https://example.org/a" });
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[b], T0).unwrap();
        assert_eq!(s.discard_empty_documents().unwrap(), 0, "{kind}");
        assert!(!s.discard_if_empty(&id).unwrap(), "{kind}");
        s.trash(&id, T0).unwrap();
        s.purge(&id, T0).unwrap();
    }
}

#[test]
fn startup_sweep_removes_only_never_filled_documents() {
    let mut s = store();
    let keep = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&keep, &[p("1", "bleibt")], T0).unwrap();
    s.create_document(T0, TZ, None).unwrap();
    let e2 = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(&e2, &[empty_paragraph("p")], T0).unwrap();
    assert_eq!(s.discard_empty_documents().unwrap(), 2);
    let left: Vec<_> = s
        .list_documents(None, None, None)
        .unwrap()
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(left, [keep]);
}

// ---------------------------------------------------------------------- Phase (Board)

fn status_chip(value: &str) -> Value {
    json!({"type": "status", "props": {"value": value}})
}

#[test]
fn status_is_derived_from_check_and_chip() {
    let mut s = store();
    let d = s.create_document(T0, TZ, None).unwrap();
    let mut archived = task_with(
        "e",
        json!([{"type": "text", "text": "Alt", "styles": {}}, status_chip("archived")]),
    );
    archived.props = json!({"checked": true});
    let mut done_in_progress = task_with(
        "d",
        json!([{"type": "text", "text": "Fertig", "styles": {}}, status_chip("inProgress")]),
    );
    done_in_progress.props = json!({"checked": true});
    s.save_document(
        &d.id,
        &[
            task("a", "Neu", false),
            task_with(
                "b",
                json!([{"type": "text", "text": "Dran ", "styles": {}}, status_chip("inProgress")]),
            ),
            task_with(
                "c",
                json!([{"type": "text", "text": "Warte", "styles": {}}, status_chip("pending")]),
            ),
            done_in_progress,
            archived,
        ],
        T0,
    )
    .unwrap();
    let tasks = s.list_tasks(true, 10).unwrap();
    let got: Vec<(&str, TaskStatus, &str)> = tasks
        .iter()
        .map(|t| (t.block_id.as_str(), t.status, t.text.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("a", TaskStatus::Open, "Neu"),
            ("b", TaskStatus::InProgress, "Dran"),
            ("c", TaskStatus::Pending, "Warte"),
            ("d", TaskStatus::Closed, "Fertig"),
        ],
        "archivierte fehlen, der Chip gehört nicht zum Text"
    );
    let archived = s.list_archived_tasks(10).unwrap();
    assert_eq!(archived.len(), 1);
    assert_eq!(
        (archived[0].block_id.as_str(), archived[0].status),
        ("e", TaskStatus::Archived)
    );
    // Archivierte zählen nicht als offen.
    assert_eq!(s.get_document(&d.id).unwrap().meta.open_tasks, 3);
}

#[test]
fn set_task_status_moves_through_phases_with_history() {
    let mut s = store().with_coalesce_ms(0);
    let d = s.create_document(T0, TZ, None).unwrap();
    s.save_document(
        &d.id,
        &[task_with(
            "a",
            json!([{"type": "text", "text": "Bericht ", "styles": {}}, due(T0 + 60 * MIN, false)]),
        )],
        T0,
    )
    .unwrap();
    let status_of = |s: &Store| {
        let all = [
            s.list_tasks(true, 10).unwrap(),
            s.list_archived_tasks(10).unwrap(),
        ]
        .concat();
        all[0].status
    };
    let mut at = T0;
    for status in [
        TaskStatus::InProgress,
        TaskStatus::Pending,
        TaskStatus::Closed,
        TaskStatus::Archived,
        TaskStatus::Open,
    ] {
        at += MIN;
        s.set_task_status(&d.id, "a", status, at).unwrap();
        assert_eq!(status_of(&s), status);
        let block = &s.get_document(&d.id).unwrap().blocks[0];
        assert_eq!(block.props["checked"], json!(status.checked()));
        let items = block.content.as_ref().unwrap().as_array().unwrap();
        let chips: Vec<&Value> = items.iter().filter(|i| i["type"] == "status").collect();
        assert_eq!(chips.len(), usize::from(status.chip().is_some()));
        assert_eq!(
            items.iter().filter(|i| i["type"] == "due").count(),
            1,
            "Fälligkeit bleibt"
        );
    }
    // Jede Phase ist eine Version.
    let pending = s.document_at(&d.id, T0 + 2 * MIN).unwrap();
    let chip = pending[0]
        .content
        .as_ref()
        .unwrap()
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(chip, status_chip("pending"));

    // Abhaken aus der Liste nimmt den Chip mit.
    s.set_task_status(&d.id, "a", TaskStatus::Pending, at + MIN)
        .unwrap();
    s.set_task_checked(&d.id, "a", true, at + 2 * MIN).unwrap();
    assert_eq!(status_of(&s), TaskStatus::Closed);
    let block = &s.get_document(&d.id).unwrap().blocks[0];
    assert!(!block
        .content
        .as_ref()
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["type"] == "status"));
}

#[test]
fn archive_closed_tasks_archives_only_closed_ones() {
    let mut s = store().with_coalesce_ms(0);
    let d1 = s.create_document(T0, TZ, None).unwrap();
    let d2 = s.create_document(T0 + MIN, TZ, None).unwrap();
    let trashed = s.create_document(T0 + 2 * MIN, TZ, None).unwrap();
    s.save_document(
        &d1.id,
        &[task("a", "offen", false), task("b", "fertig", true)],
        T0,
    )
    .unwrap();
    s.save_document(
        &d2.id,
        &[task("c", "fertig", true), task("d", "auch", true)],
        T0,
    )
    .unwrap();
    s.save_document(&trashed.id, &[task("e", "weg", true)], T0)
        .unwrap();
    s.trash(&trashed.id, T0 + MIN).unwrap();

    assert_eq!(s.archive_closed_tasks(T0 + 2 * MIN).unwrap(), 3);
    let ids = |ts: Vec<Task>| ts.into_iter().map(|t| t.block_id).collect::<Vec<_>>();
    assert_eq!(ids(s.list_tasks(true, 10).unwrap()), ["a"]);
    let mut archived = ids(s.list_archived_tasks(10).unwrap());
    archived.sort();
    assert_eq!(archived, ["b", "c", "d"]);
    assert_eq!(s.archive_closed_tasks(T0 + 3 * MIN).unwrap(), 0);
}

// ---------------------------------------------------------------------- Themen

#[test]
fn topics_stay_out_of_the_timeline_but_not_out_of_search() {
    let mut s = store().with_coalesce_ms(0);
    let topic = s.create_topic(T0, TZ, "  Projekt Halle ").unwrap();
    assert_eq!(topic.kind, DocumentKind::Topic);
    assert_eq!(topic.title, "Projekt Halle");
    s.save_document(&topic.id, &[p("a", "Ziel: neue Halle bis Mai")], T0)
        .unwrap();
    let note = s.create_document(T0 + MIN, TZ, None).unwrap();
    s.save_document(
        &note.id,
        &[rich(
            "b",
            json!([{"type": "text", "text": "Halle besprochen mit ", "styles": {}}, doc_link(&topic.id)]),
        )],
        T0 + MIN,
    )
    .unwrap();

    let timeline: Vec<String> = s
        .list_documents(None, None, None)
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(timeline, [note.id.clone()]);
    assert_eq!(s.list_all_documents().unwrap().len(), 2);

    // Suche und @-Vorschläge: das Thema zuerst.
    let hits = s.search("halle", 10).unwrap();
    assert_eq!(hits[0].meta.id, topic.id);
    assert_eq!(hits.len(), 2);
    let suggested = s.suggest_documents("halle", T0 + MIN, None, 10).unwrap();
    assert_eq!(suggested[0].id, topic.id);

    // Zeitlich nah: Themen weder als Bezug noch als Treffer.
    assert!(s.near(&topic.id, 60 * MIN, 10).unwrap().is_empty());
    assert!(s.near(&note.id, 60 * MIN, 10).unwrap().is_empty());

    // Backlinks: die Notiz verweist auf das Thema.
    let back = s.backlinks(&topic.id).unwrap();
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].id, note.id);
}

#[test]
fn list_topics_counts_mentions_and_sorts_by_activity() {
    let mut s = store().with_coalesce_ms(0);
    let old = s.create_topic(T0, TZ, "Alt").unwrap();
    let busy = s.create_topic(T0 + MIN, TZ, "Verein").unwrap();
    let quiet = s.create_topic(T0 + 2 * MIN, TZ, "Ruhig").unwrap();
    for (i, at) in [T0 + 60 * MIN, T0 + 120 * MIN].into_iter().enumerate() {
        let n = s.create_document(at, TZ, Some(at)).unwrap();
        s.save_document(
            &n.id,
            &[rich(
                &format!("b{i}"),
                json!([doc_link(&busy.id), doc_link(&busy.id)]),
            )],
            at,
        )
        .unwrap();
    }
    // Ein Verweis aus einem anderen Thema zählt nicht als Erwähnung in einer Notiz.
    s.save_document(
        &old.id,
        &[rich("x", json!([doc_link(&quiet.id)]))],
        T0 + 3 * MIN,
    )
    .unwrap();
    // Ein Verweis aus dem Papierkorb auch nicht.
    let gone = s.create_document(T0, TZ, None).unwrap();
    s.save_document(&gone.id, &[rich("g", json!([doc_link(&quiet.id)]))], T0)
        .unwrap();
    s.trash(&gone.id, T0 + MIN).unwrap();

    let topics = s.list_topics().unwrap();
    let got: Vec<(&str, i64, Option<i64>)> = topics
        .iter()
        .map(|t| (t.meta.title.as_str(), t.mentions, t.last_mention_at))
        .collect();
    assert_eq!(
        got,
        [
            ("Verein", 2, Some(T0 + 120 * MIN)),
            ("Alt", 0, None),
            ("Ruhig", 0, None),
        ]
    );
}

#[test]
fn set_kind_converts_and_keeps_anchor_with_history() {
    let mut s = store().with_coalesce_ms(0);
    let d = s.create_document(T0, TZ, Some(T0 - 60 * MIN)).unwrap();
    s.save_document(&d.id, &[p("a", "Allgemeines zum Projekt")], T0)
        .unwrap();
    let topic = s.set_kind(&d.id, DocumentKind::Topic, T0 + MIN).unwrap();
    assert_eq!(topic.kind, DocumentKind::Topic);
    assert_eq!(topic.anchor_at, T0 - 60 * MIN);
    assert!(s.list_documents(None, None, None).unwrap().is_empty());
    assert_eq!(s.list_topics().unwrap().len(), 1);
    // Gleiche Art nochmal: nichts passiert.
    assert_eq!(
        s.set_kind(&d.id, DocumentKind::Topic, T0 + 2 * MIN)
            .unwrap()
            .updated_at,
        T0 + MIN
    );

    let note = s.set_kind(&d.id, DocumentKind::Note, T0 + 3 * MIN).unwrap();
    assert_eq!(note.kind, DocumentKind::Note);
    assert_eq!(s.list_documents(None, None, None).unwrap().len(), 1);

    let export = s.export_document(&d.id).unwrap();
    let kinds: Vec<&str> = export
        .history
        .document_versions
        .iter()
        .map(|v| v["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["note", "topic", "note"]);
    let json = serde_json::to_value(&export.document).unwrap();
    assert_eq!(json["kind"], "note");

    s.trash(&d.id, T0 + 4 * MIN).unwrap();
    assert!(matches!(
        s.set_kind(&d.id, DocumentKind::Topic, T0 + 5 * MIN),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn empty_topic_is_discarded_but_a_named_one_stays() {
    let mut s = store();
    let empty = s.create_topic(T0, TZ, "").unwrap();
    let named = s.create_topic(T0, TZ, "Projekt").unwrap();
    assert!(s.discard_if_empty(&empty.id).unwrap());
    assert!(!s.discard_if_empty(&named.id).unwrap());
    let kinds: Vec<DocumentKind> = s
        .list_topics()
        .unwrap()
        .iter()
        .map(|t| t.meta.kind)
        .collect();
    assert_eq!(kinds, [DocumentKind::Topic]);
}

#[test]
fn linked_document_titles_appear_in_task_text_snippet_and_search() {
    let mut s = store();
    let target = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    s.set_title(&target, "Vereinsheim", T0).unwrap();
    let doc = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    let mut task = rich(
        "t",
        json!([{"type": "text", "text": "Schlüssel", "styles": {}}, doc_link(&target), {"type": "text", "text": "holen", "styles": {}}]),
    );
    task.kind = "checkListItem".into();
    task.props = json!({"checked": false});
    s.save_document(&doc, &[task], T0 + MIN).unwrap();
    let text = |s: &Store| {
        s.list_tasks(false, 0)
            .unwrap()
            .into_iter()
            .find(|t| t.document_id == doc)
            .unwrap()
            .text
    };
    assert_eq!(text(&s), "Schlüssel @Vereinsheim holen");
    assert_eq!(
        s.get_meta(&doc).unwrap().snippet,
        "Schlüssel @Vereinsheim holen"
    );
    assert!(s
        .search("Vereinsheim", 10)
        .unwrap()
        .iter()
        .any(|h| h.meta.id == doc));

    // Umbenennen des Ziels schreibt den Text der verlinkenden Dokumente neu.
    s.set_title(&target, "Clubhaus", T0 + 2 * MIN).unwrap();
    assert_eq!(text(&s), "Schlüssel @Clubhaus holen");
    // Im Papierkorb (oder ohne Titel) fällt der Name weg, der Link bleibt.
    s.trash(&target, T0 + 3 * MIN).unwrap();
    assert_eq!(text(&s), "Schlüssel holen");
    s.restore(&target, T0 + 4 * MIN).unwrap();
    assert_eq!(text(&s), "Schlüssel @Clubhaus holen");
}

#[test]
fn links_to_untitled_notes_show_their_time_and_follow_changes() {
    let mut s = store();
    // 2026-12-16 18:40 UTC = 19:40 in Berlin.
    let at = 1_797_379_200_000 + 18 * 3_600_000 + 40 * MIN;
    let target = s.create_document(T0, TZ, Some(at)).unwrap().id;
    let topic = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    s.set_kind(&topic, DocumentKind::Topic, T0).unwrap();
    let doc = s.create_document(T0, TZ, Some(T0)).unwrap().id;
    let mut task = rich(
        "t",
        json!([{"type": "text", "text": "Nachbereiten", "styles": {}}, doc_link(&target), doc_link(&topic)]),
    );
    task.kind = "checkListItem".into();
    task.props = json!({"checked": false});
    s.save_document(&doc, &[task], T0 + MIN).unwrap();
    let text = |s: &Store| {
        s.list_tasks(false, 0)
            .unwrap()
            .into_iter()
            .find(|t| t.document_id == doc)
            .unwrap()
            .text
    };
    // Thema ohne Namen: kein Text.
    assert_eq!(text(&s), "Nachbereiten @2026-12-16 19:40");
    s.set_anchor(&target, at + 60 * MIN, "UTC", T0 + 2 * MIN)
        .unwrap();
    assert_eq!(text(&s), "Nachbereiten @2026-12-16 19:40");
    s.set_anchor(&target, at + 60 * MIN, TZ, T0 + 3 * MIN)
        .unwrap();
    assert_eq!(text(&s), "Nachbereiten @2026-12-16 20:40");
    s.set_kind(&target, DocumentKind::Topic, T0 + 4 * MIN)
        .unwrap();
    assert_eq!(text(&s), "Nachbereiten");
    s.set_title(&topic, "Verein", T0 + 5 * MIN).unwrap();
    assert_eq!(text(&s), "Nachbereiten @Verein");
}

#[test]
fn append_blocks_adds_at_the_end_with_history() {
    let mut s = Store::open_in_memory().unwrap();
    let doc = s.create_document(1_000, "UTC", None).unwrap();
    s.save_document(&doc.id, &[p("a", "Erst")], 2_000).unwrap();
    let task = Block {
        id: "t".into(),
        kind: "checkListItem".into(),
        props: serde_json::json!({ "checked": false }),
        content: Some(serde_json::json!([{ "type": "text", "text": "Neu", "styles": {} }])),
        children: vec![],
    };
    s.append_blocks(&doc.id, &[task], 100_000).unwrap();
    let blocks = s.get_document(&doc.id).unwrap().blocks;
    assert_eq!(
        blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
        ["a", "t"]
    );
    assert_eq!(s.list_tasks(false, 0).unwrap().len(), 1);
    assert_eq!(s.history(&doc.id).unwrap().len(), 2);
    s.trash(&doc.id, 200_000).unwrap();
    assert!(s.append_blocks(&doc.id, &[p("b", "x")], 300_000).is_err());
}

#[test]
fn placeholder_refuses_writes() {
    let mut s = Store::placeholder().unwrap();
    assert!(s.list_documents(None, None, None).unwrap().is_empty());
    assert!(s
        .create_document(1_796_000_000_000, "Europe/Berlin", None)
        .is_err());
    assert!(s.set_setting("x", &serde_json::json!(1)).is_err());
}
