//! Schreiben durch KI-Agenten (`Store::as_agent`): Herkunft und eigene Fassungen in der Historie.

use serde_json::json;
use weile_core::{Block, PersonData, Store};

const T0: i64 = 1_796_823_000_000;
const S: i64 = 1_000;

fn para(id: &str, text: &str) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(json!([{ "type": "text", "text": text, "styles": {} }])),
        children: vec![],
    }
}

#[test]
fn agent_created_documents_and_people_are_marked() {
    let mut s = Store::open_in_memory().unwrap();
    let own = s.create_document(T0, "Europe/Berlin", None).unwrap();
    assert!(!own.agent_created);
    assert_eq!(own.agent_changed_at, None);

    let (doc, topic, person) = s
        .as_agent(|s| {
            let d = s.create_document(T0 + S, "Europe/Berlin", None)?;
            let t = s.create_topic(T0 + S, "Europe/Berlin", "Projekt")?;
            let p = s.create_person(
                &PersonData {
                    first_name: "Anna".into(),
                    ..Default::default()
                },
                T0 + S,
            )?;
            Ok((d, t, p))
        })
        .unwrap();
    assert!(doc.agent_created);
    assert_eq!(doc.agent_changed_at, Some(T0 + S));
    assert!(s.get_meta(&topic.id).unwrap().agent_created);
    assert!(s.get_person(&person.id).unwrap().agent_created);

    // Danach schreibt wieder der Nutzer.
    let later = s
        .create_document(T0 + 2 * S, "Europe/Berlin", None)
        .unwrap();
    assert!(!later.agent_created);
}

#[test]
fn agent_versions_stand_alone_in_the_history() {
    let mut s = Store::open_in_memory().unwrap(); // Zusammenfassen innerhalb von 30 s
    let doc = s.create_document(T0, "Europe/Berlin", None).unwrap();
    s.save_document(&doc.id, &[para("b", "eins")], T0).unwrap();
    s.save_document(&doc.id, &[para("b", "eins zwei")], T0 + S)
        .unwrap();
    s.as_agent(|s| s.save_document(&doc.id, &[para("b", "vom Agenten")], T0 + 2 * S))
        .unwrap();
    // Der Nutzer tippt gleich danach weiter: Das darf die Fassung des Agenten nicht übernehmen.
    s.save_document(&doc.id, &[para("b", "vom Agenten, ergänzt")], T0 + 3 * S)
        .unwrap();
    s.save_document(&doc.id, &[para("b", "vom Agenten, ergänzt!")], T0 + 4 * S)
        .unwrap();

    let versions = s.block_history(&doc.id, "b").unwrap();
    let summary: Vec<(i64, i64, bool)> = versions
        .iter()
        .map(|v| (v.at - T0, v.until - T0, v.by_agent))
        .collect();
    assert_eq!(
        summary,
        vec![(0, S, false), (2 * S, 2 * S, true), (3 * S, 4 * S, false)]
    );

    let meta = s.get_meta(&doc.id).unwrap();
    assert!(!meta.agent_created);
    assert_eq!(meta.agent_changed_at, Some(T0 + 2 * S));
    // Der frühere Stand mit dem Text des Agenten lässt sich lesen.
    let at = s.document_at(&doc.id, T0 + 2 * S).unwrap();
    assert_eq!(at[0].content.as_ref().unwrap()[0]["text"], "vom Agenten");
}

#[test]
fn agent_save_without_changes_leaves_no_trace() {
    let mut s = Store::open_in_memory().unwrap();
    let doc = s.create_document(T0, "Europe/Berlin", None).unwrap();
    s.save_document(&doc.id, &[para("b", "eins")], T0).unwrap();
    s.as_agent(|s| s.save_document(&doc.id, &[para("b", "eins")], T0 + S))
        .unwrap();
    assert_eq!(s.get_meta(&doc.id).unwrap().agent_changed_at, None);
    assert_eq!(s.block_history(&doc.id, "b").unwrap().len(), 1);
}
