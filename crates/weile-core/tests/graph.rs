use serde_json::json;
use weile_core::{Block, PersonData, Store};

const T0: i64 = 1_796_823_000_000;

fn para(id: &str, content: serde_json::Value) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(content),
        children: vec![],
    }
}

#[test]
fn graph_has_documents_people_and_their_connections() {
    let mut s = Store::open_in_memory().unwrap();
    let topic = s.create_topic(T0, "Europe/Berlin", "Verein").unwrap();
    let a = s.create_document(T0, "Europe/Berlin", None).unwrap();
    let b = s.create_document(T0 + 1, "Europe/Berlin", None).unwrap();
    let gone = s.create_document(T0 + 2, "Europe/Berlin", None).unwrap();
    let anna = s
        .create_person(
            &PersonData {
                first_name: "Anna".into(),
                ..Default::default()
            },
            T0,
        )
        .unwrap();
    let sepp = s
        .create_person(
            &PersonData {
                first_name: "Sepp".into(),
                ..Default::default()
            },
            T0,
        )
        .unwrap();
    let link = |id: &str| json!({ "type": "docLink", "props": { "documentId": id } });
    let tag = |t: &str| json!({ "type": "tag", "props": { "name": t } });
    let who = |id: &str| json!({ "type": "personMention", "props": { "personId": id } });
    s.save_document(
        &a.id,
        &[
            para("1", json!([link(&topic.id), tag("verein"), who(&anna.id)])),
            // Doppelt verlinkt, auf sich selbst und auf etwas im Papierkorb.
            para(
                "2",
                json!([link(&topic.id), link(&a.id), link(&gone.id), who(&sepp.id)]),
            ),
        ],
        T0,
    )
    .unwrap();
    s.save_document(&b.id, &[para("1", json!([tag("verein"), link(&a.id)]))], T0)
        .unwrap();
    s.trash(&gone.id, T0).unwrap();
    s.trash_person(&sepp.id, T0).unwrap();

    let g = s.graph().unwrap();
    let mut ids: Vec<&str> = g.documents.iter().map(|d| d.id.as_str()).collect();
    ids.sort();
    let mut want = vec![topic.id.as_str(), a.id.as_str(), b.id.as_str()];
    want.sort();
    assert_eq!(ids, want);
    assert_eq!(g.people.len(), 1);
    assert_eq!(g.people[0].display_name, "Anna");
    let mut links = g.links.clone();
    links.sort();
    let mut want_links = vec![
        (a.id.clone(), topic.id.clone()),
        (b.id.clone(), a.id.clone()),
    ];
    want_links.sort();
    assert_eq!(links, want_links);
    assert_eq!(g.tags.len(), 2);
    assert!(g.tags.iter().all(|(_, t)| t == "verein"));
    assert_eq!(g.mentions, vec![(a.id.clone(), anna.id.clone())]);
}
