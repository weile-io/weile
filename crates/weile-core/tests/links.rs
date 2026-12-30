//! Gespeicherte Links: Block `bookmark`, Ansicht „Links“, Suche, Abgleich mit älteren Bibliotheken.

use rusqlite::Connection;
use serde_json::json;
use weile_core::blocks::{LinkEdit, TaskEdit};
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const HOUR: i64 = 3_600_000;
const T0: i64 = 1_796_000_000_000;

fn link(id: &str, url: &str, title: &str) -> Block {
    Block {
        id: id.into(),
        kind: "bookmark".into(),
        props: json!({"url": url, "title": title, "description": ""}),
        content: None,
        children: vec![],
    }
}

fn text(id: &str, s: &str, children: Vec<Block>) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(json!([{"type": "text", "text": s, "styles": {}}])),
        children,
    }
}

fn ids(s: &Store) -> Vec<String> {
    let links = s.list_links().unwrap();
    links.into_iter().map(|l| l.block_id).collect()
}

#[test]
fn collects_links_from_all_documents_newest_first() {
    let mut s = Store::open_in_memory().unwrap();
    let note = s.create_document(T0, TZ, None).unwrap().id;
    let nested = text(
        "p",
        "Siehe",
        vec![link("a", "https://a.example/x", "Alpha")],
    );
    s.save_document(&note, std::slice::from_ref(&nested), T0)
        .unwrap();
    let topic = s.create_topic(T0, TZ, "Verein").unwrap().id;
    // Erst Absatz, später Link: Es zählt, seit wann es ein Link ist.
    s.save_document(&topic, &[text("b", "", vec![])], T0 - HOUR)
        .unwrap();
    s.save_document(&topic, &[link("b", "https://b.example", "")], T0 + HOUR)
        .unwrap();
    assert_eq!(ids(&s), ["b", "a"]);
    let all = s.list_links().unwrap();
    assert_eq!(
        (all[0].saved_at, all[0].document.id.as_str()),
        (T0 + HOUR, topic.as_str())
    );
    assert_eq!(
        (all[1].url.as_str(), all[1].title.as_str()),
        ("https://a.example/x", "Alpha")
    );
    // Bearbeiten ändert den Zeitpunkt nicht.
    let edit = TaskEdit::Link {
        link: LinkEdit {
            title: Some("Beta".into()),
            description: Some("Zweiter".into()),
            tags: None,
        },
    };
    s.edit_task(&topic, "b", &edit, T0 + 9 * HOUR).unwrap();
    let b = &s.list_links().unwrap()[0];
    assert_eq!(
        (b.title.as_str(), b.description.as_str(), b.saved_at),
        ("Beta", "Zweiter", T0 + HOUR)
    );
    assert!(s.edit_task(&note, "p", &edit, T0).is_err());
    s.trash(&topic, T0 + 10 * HOUR).unwrap();
    assert_eq!(ids(&s), ["a"]);
}

/// Tags am Link sind dieselben wie im Text: Sie gelten für die Suche und für das Dokument, also auch `#privat`.
#[test]
fn tags_count_for_the_link_and_its_document() {
    let mut s = Store::open_in_memory().unwrap();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    let blocks = [
        link("a", "https://a.example", "Alpha"),
        link("b", "https://b.example", "Beta"),
    ];
    s.save_document(&id, &blocks, T0).unwrap();
    let tags = |raw: &[&str]| TaskEdit::Link {
        link: LinkEdit {
            tags: Some(raw.iter().map(|t| t.to_string()).collect()),
            ..Default::default()
        },
    };
    s.edit_task(&id, "a", &tags(&["#Verein", "rezepte", "verein", " "]), T0)
        .unwrap();
    let links = s.list_links().unwrap();
    let of = |id: &str| links.iter().find(|l| l.block_id == id).unwrap();
    assert_eq!(of("a").tags, ["verein", "rezepte"]);
    assert_eq!(of("a").title, "Alpha");
    assert!(of("b").tags.is_empty());
    assert_eq!(s.get_meta(&id).unwrap().tags, ["rezepte", "verein"]);
    assert_eq!(s.search("#verein", 9).unwrap().len(), 1);
    s.edit_task(&id, "a", &tags(&[]), T0).unwrap();
    assert!(s.get_meta(&id).unwrap().tags.is_empty());
}

#[test]
fn is_found_by_title_description_and_address() {
    let mut s = Store::open_in_memory().unwrap();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    let mut b = link(
        "a",
        "https://www.heise.de/news/Tauri-3.html",
        "Neues von Tauri",
    );
    b.props["description"] = json!("Rahmenwerk für Desktop-Apps");
    s.save_document(&id, &[b], T0).unwrap();
    for query in ["heise.de", "rahmenwerk tauri", "www.heise"] {
        assert_eq!(s.search(query, 9).unwrap().len(), 1, "{query}");
    }
    assert!(s
        .get_meta(&id)
        .unwrap()
        .snippet
        .starts_with("Neues von Tauri"));
    // Nur ein Link ist auch Inhalt: Die Notiz wird nicht verworfen.
    assert!(!s.discard_if_empty(&id).unwrap());
}

#[test]
fn deleting_keeps_what_was_below_it() {
    let mut s = Store::open_in_memory().unwrap();
    let id = s.create_document(T0, TZ, None).unwrap().id;
    let mut b = link("a", "https://a.example", "");
    b.children = vec![text("kind", "bleibt", vec![])];
    s.save_document(&id, &[text("vor", "vorher", vec![]), b], T0)
        .unwrap();
    assert!(s.delete_link(&id, "vor", T0).is_err());
    s.delete_link(&id, "a", T0 + HOUR).unwrap();
    let left: Vec<String> = s
        .get_document(&id)
        .unwrap()
        .blocks
        .into_iter()
        .map(|b| b.id)
        .collect();
    assert_eq!(left, ["vor", "kind"]);
    assert_eq!(s.document_at(&id, T0 + 1).unwrap().len(), 2);
    assert!(ids(&s).is_empty());
}

#[test]
fn new_links_go_to_one_topic() {
    let mut s = Store::open_in_memory().unwrap();
    let topic = s.link_collection(T0, TZ, "Linksammlung").unwrap();
    assert_eq!(topic.kind, DocumentKind::Topic);
    // Umbenannt bleibt es dasselbe.
    s.set_title(&topic.id, "Lesezeichen", T0).unwrap();
    assert_eq!(
        s.link_collection(T0, TZ, "Linksammlung").unwrap().id,
        topic.id
    );
    // Im Papierkorb nicht; dann zählt eines, das schon so heißt.
    s.trash(&topic.id, T0).unwrap();
    let other = s.create_topic(T0, TZ, "Linksammlung").unwrap().id;
    assert_eq!(s.link_collection(T0, TZ, "Linksammlung").unwrap().id, other);
    s.set_kind(&other, DocumentKind::Note, T0).unwrap();
    let new = s.link_collection(T0, TZ, "Linksammlung").unwrap().id;
    assert!(new != other && new != topic.id);
}

#[test]
fn an_older_library_gets_the_index() {
    let mut c = Connection::open_in_memory().unwrap();
    db::migrate_to(&mut c, 20).unwrap();
    db::migrate_to(&mut c, 21).unwrap();
    let n: i64 = c
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'idx_blocks_bookmark'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}
