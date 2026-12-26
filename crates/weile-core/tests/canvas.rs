//! Canvas: Dokument aus Karten und Pfeilen, in der Timeline und im Abgleich.

use std::path::PathBuf;

use rusqlite::Connection;
use serde_json::json;
use weile_core::backup::Reason;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
const T0: i64 = 1_796_000_000_000;

fn card(id: &str, text: &str, x: i64, y: i64) -> Block {
    Block {
        id: id.into(),
        kind: "canvasCard".into(),
        props: json!({"pos": {"x": x, "y": y}}),
        content: Some(json!([{"type": "text", "text": text, "styles": {}}])),
        children: vec![],
    }
}

fn edge(id: &str, from: &str, to: &str) -> Block {
    Block {
        id: id.into(),
        kind: "canvasEdge".into(),
        props: json!({"from": from, "to": to}),
        content: None,
        children: vec![],
    }
}

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp() -> TempDir {
    let d = std::env::temp_dir().join(format!("weile-canvas-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&d).unwrap();
    TempDir(d)
}

#[test]
fn stands_in_the_timeline_and_is_found() {
    let mut s = Store::open_in_memory().unwrap();
    let note = s.create_document(T0, TZ, None).unwrap().id;
    s.set_title(&note, "Anruf wegen Halle", T0).unwrap();
    let topic = s.create_topic(T0, TZ, "Verein").unwrap().id;
    let c = s.create_canvas(T0 + MIN, TZ, Some(T0 - MIN)).unwrap();
    assert_eq!((c.kind, c.anchor_at), (DocumentKind::Canvas, T0 - MIN));
    let link = |id: &str, doc: &str| Block {
        content: Some(json!([{"type": "docLink", "props": {"documentId": doc}}])),
        ..card(id, "", 0, 200)
    };
    let blocks = [
        card("a", "Sommerfest", 0, 0),
        link("n", &note),
        link("t", &topic),
        edge("e", "a", "n"),
    ];
    s.save_document(&c.id, &blocks, T0 + 2 * MIN).unwrap();

    let doc = s.get_document(&c.id).unwrap();
    assert_eq!(doc.blocks, blocks);
    assert_eq!(doc.meta.snippet, "Sommerfest @Anruf wegen Halle @Verein");
    let ids = |l: Vec<DocumentMeta>| l.into_iter().map(|m| m.id).collect::<Vec<_>>();
    assert_eq!(
        ids(s.list_documents(None, None, None).unwrap()),
        [note.clone(), c.id.clone()]
    );
    assert_eq!(s.search("sommerfest", 10).unwrap()[0].meta.id, c.id);
    assert_eq!(
        ids(s.backlinks(&note).unwrap()),
        std::slice::from_ref(&c.id)
    );
    assert_eq!(s.near(&note, MIN, 10).unwrap()[0].meta.id, c.id);
    assert_eq!(s.list_topics().unwrap()[0].mentions, 1);
}

#[test]
fn stays_a_canvas_and_takes_no_text() {
    let mut s = Store::open_in_memory().unwrap();
    let note = s.create_document(T0, TZ, None).unwrap().id;
    let canvas = s.create_canvas(T0, TZ, None).unwrap().id;
    for (id, kind) in [
        (&note, DocumentKind::Canvas),
        (&canvas, DocumentKind::Note),
        (&canvas, DocumentKind::Topic),
    ] {
        assert!(s.set_kind(id, kind, T0 + 1).is_err());
    }
    assert!(s
        .append_blocks(&canvas, &[card("a", "x", 0, 0)], T0)
        .is_err());
    assert_eq!(s.get_meta(&canvas).unwrap().kind, DocumentKind::Canvas);
}

/// Ohne ein getipptes Wort bleibt nichts zurück, wie bei einer Notiz.
#[test]
fn an_untouched_canvas_disappears() {
    let mut s = Store::open_in_memory().unwrap();
    let empty = s.create_canvas(T0, TZ, None).unwrap().id;
    let blank = Block {
        content: Some(json!([])),
        ..card("a", "", 5, 5)
    };
    s.save_document(&empty, &[blank], T0).unwrap();
    let full = s.create_canvas(T0, TZ, None).unwrap().id;
    s.save_document(&full, &[card("a", "x", 0, 0)], T0).unwrap();
    assert_eq!(s.discard_empty_documents().unwrap(), 1);
    assert!(s.get_meta(&empty).is_err());
    assert!(s.get_meta(&full).is_ok());
}

/// Beide Geräte gehen von denselben zwei Karten aus, ändern, und gleichen ab. Liefert den gemeinsamen Stand
/// und die Zahl der Konflikte.
fn both(left: &[Block], right: &[Block]) -> (Vec<Block>, usize) {
    let dir = tmp();
    let mut a = Store::open_in_memory()
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    a.ensure_library_id().unwrap();
    let id = a.create_canvas(T0, TZ, None).unwrap().id;
    a.save_document(&id, &start(), T0 + MIN).unwrap();
    let info = a.backup_now(&dir.0, Reason::Manual, T0).unwrap();
    let mut b = Store::open(&a.backup_dir(&dir.0).join(&info.file_name))
        .unwrap()
        .with_device("dev-b")
        .unwrap();

    a.save_document(&id, left, T0 + 3 * MIN).unwrap();
    b.save_document(&id, right, T0 + 4 * MIN).unwrap();
    let to_b = a
        .export_changes(&b.version_vector().unwrap(), usize::MAX)
        .unwrap();
    let to_a = b
        .export_changes(&a.version_vector().unwrap(), usize::MAX)
        .unwrap();
    b.import_changes(&to_b, T0 + 5 * MIN).unwrap();
    a.import_changes(&to_a, T0 + 5 * MIN).unwrap();
    let (da, db) = (a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    assert_eq!(da.blocks, db.blocks);
    assert_eq!(da.meta.kind, DocumentKind::Canvas);
    let n = a.sync_conflicts().unwrap().len();
    assert_eq!(n, b.sync_conflicts().unwrap().len());
    // Wer danach weitermacht, bekommt, was er eingibt.
    let mut next = da.blocks.clone();
    next[0].props = json!({"pos": {"x": 7, "y": 7}});
    a.save_document(&id, &next, T0 + 6 * MIN).unwrap();
    assert_eq!(a.get_document(&id).unwrap().blocks, next);
    (da.blocks, n)
}

fn start() -> [Block; 2] {
    [card("a", "Fest", 0, 0), card("b", "Halle", 300, 0)]
}

#[test]
fn different_cards_come_together() {
    let [a, b] = start();
    let (blocks, conflicts) = both(
        &[card("a", "Fest", 50, 60), b, card("c", "Essen", 0, 200)],
        &[a, card("b", "Halle buchen", 300, 0), edge("e", "a", "b")],
    );
    assert_eq!(conflicts, 0);
    assert_eq!(blocks.len(), 4);
    assert!(blocks.contains(&card("a", "Fest", 50, 60)));
    assert!(blocks.contains(&card("b", "Halle buchen", 300, 0)));
}

#[test]
fn moving_and_writing_the_same_card_come_together() {
    let [_, b] = start();
    let (blocks, conflicts) = both(
        &[card("a", "Fest", 50, 60), b.clone()],
        &[card("a", "Sommerfest", 0, 0), b],
    );
    assert_eq!(conflicts, 0);
    assert_eq!(blocks[0], card("a", "Sommerfest", 50, 60));
}

/// Der spätere Ort gilt ganz, ohne Frage.
#[test]
fn the_last_move_of_a_card_counts() {
    let [_, b] = start();
    let (blocks, conflicts) = both(
        &[card("a", "Fest", 50, 60), b.clone()],
        &[card("a", "Fest", 500, 0), b],
    );
    assert_eq!(conflicts, 0);
    assert_eq!(blocks[0], card("a", "Fest", 500, 0));
}

#[test]
fn two_texts_for_one_card_are_a_conflict() {
    let [_, b] = start();
    let (blocks, conflicts) = both(
        &[card("a", "Fest links", 50, 60), b.clone()],
        &[card("a", "Fest rechts", 500, 0), b],
    );
    assert_eq!(conflicts, 1);
    assert_eq!(blocks[0], card("a", "Fest rechts", 500, 0));
}

/// Migration 0020 an einer gefüllten Bibliothek: Alles bleibt, und Notizen, Themen und Canvas gehen danach.
#[test]
fn migration_keeps_every_document() {
    let dir = tmp();
    let path = dir.0.join("w.db");
    let mut c = Connection::open(&path).unwrap();
    c.pragma_update(None, "foreign_keys", "ON").unwrap();
    db::migrate_to(&mut c, 19).unwrap();
    c.execute_batch(
        "INSERT INTO documents (id, title, anchor_at, anchor_tz, snippet, created_at, updated_at, deleted_at, kind, agent_created) VALUES
           ('n', 'Notiz', 1, 'UTC', 'x', 2, 3, NULL, 'note', 1),
           ('t', 'Thema', 1, 'UTC', '', 2, 3, NULL, 'topic', 0),
           ('p', 'Weg', 1, 'UTC', '', 2, 3, 4, 'note', 0);
         INSERT INTO blocks (document_id, block_id, type, props, content, updated_at) VALUES ('n', 'a', 'paragraph', '{}', '[]', 3);
         INSERT INTO document_structure VALUES ('n', '[{\"id\":\"a\",\"children\":[]}]', 3);
         INSERT INTO document_versions (document_id, title, anchor_at, anchor_tz, valid_from, last_edit, kind) VALUES ('t', 'Thema', 1, 'UTC', 2, 3, 'topic');",
    )
    .unwrap();
    let all = |c: &Connection| -> Vec<String> {
        c.prepare("SELECT json_array(id, title, anchor_at, anchor_tz, snippet, created_at, updated_at, deleted_at, kind, agent_created, agent_changed_at) FROM documents ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let before = all(&c);
    db::migrate(&mut c).unwrap();
    assert_eq!(all(&c), before);
    let check: String = c
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    assert!(!c
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .exists([])
        .unwrap());
    drop(c);

    let mut s = Store::open(&path).unwrap();
    assert_eq!(s.get_document("n").unwrap().blocks.len(), 1);
    assert_eq!(s.list_topics().unwrap()[0].meta.id, "t");
    s.create_canvas(T0, TZ, None).unwrap();
    assert_eq!(s.list_documents(None, None, None).unwrap().len(), 2);
}
