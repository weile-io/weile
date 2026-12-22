use weile_core::{PersonData, Store};

const T0: i64 = 1_796_823_000_000;
const DAY: i64 = 86_400_000;

fn person(first: &str) -> PersonData {
    PersonData {
        first_name: first.into(),
        ..Default::default()
    }
}

#[test]
fn records_resolves_and_forgets_purged_documents() {
    let mut s = Store::open_in_memory().unwrap();
    let note = s.create_document(T0, "Europe/Berlin", None).unwrap();
    s.set_title(&note.id, "Besprechung", T0).unwrap();
    let topic = s.create_topic(T0, "Europe/Berlin", "Projekt").unwrap();
    let gone = s.create_document(T0, "Europe/Berlin", None).unwrap();
    s.set_title(&gone.id, "Geheim", T0).unwrap();
    let anna = s.create_person(&person("Anna"), T0).unwrap();
    let diary = s.create_document(T0, "Europe/Berlin", None).unwrap();
    s.set_title(&diary.id, "Tagebuch", T0).unwrap();
    let tag = serde_json::json!([{ "type": "tag", "props": { "name": "privat" } }]);
    let block = weile_core::Block {
        id: "b".into(),
        kind: "paragraph".into(),
        props: serde_json::json!({}),
        content: Some(tag),
        children: vec![],
    };
    s.save_document(&diary.id, &[block], T0).unwrap();
    let unknown = "00000000-0000-0000-0000-000000000000".to_string();

    let refs = vec![
        note.id.clone(),
        topic.id.clone(),
        gone.id.clone(),
        anna.id.clone(),
        unknown,
        diary.id.clone(),
    ];
    s.record_agent_call(T0, "search_notes", r#"{"query":"x"}"#, true, &refs)
        .unwrap();
    s.record_agent_call(T0 + 1, "read_note", r#"{"id":"nope"}"#, false, &[])
        .unwrap();
    s.trash(&note.id, T0 + 2).unwrap();
    s.trash(&gone.id, T0 + 2).unwrap();
    s.purge(&gone.id, T0).unwrap();

    let log = s.agent_log(10).unwrap();
    assert_eq!(log.len(), 2);
    assert_eq!((log[0].tool.as_str(), log[0].ok), ("read_note", false));
    let first = &log[1];
    assert_eq!(first.args, r#"{"query":"x"}"#);
    let got: Vec<(&str, &str, bool, bool)> = first
        .refs
        .iter()
        .map(|r| (r.kind.as_str(), r.label.as_str(), r.deleted, r.private))
        .collect();
    // Endgültig gelöschte Dokumente und unbekannte IDs fallen weg, der Titel steht nirgends mehr.
    assert_eq!(
        got,
        vec![
            ("note", "Besprechung", true, false),
            ("topic", "Projekt", false, false),
            ("person", "Anna", false, false),
            ("note", "Tagebuch", false, true),
        ]
    );

    s.clear_agent_log().unwrap();
    assert!(s.agent_log(10).unwrap().is_empty());
}

#[test]
fn keeps_at_most_90_days_and_shortens_args() {
    let mut s = Store::open_in_memory().unwrap();
    s.record_agent_call(T0, "list_notes", "{}", true, &[])
        .unwrap();
    s.record_agent_call(T0 + 89 * DAY, "list_tags", &"x".repeat(2000), true, &[])
        .unwrap();
    assert_eq!(s.agent_log(10).unwrap().len(), 2);
    s.record_agent_call(T0 + 91 * DAY, "list_tasks", "{}", true, &[])
        .unwrap();
    let log = s.agent_log(10).unwrap();
    assert_eq!(
        log.iter().map(|e| e.tool.as_str()).collect::<Vec<_>>(),
        vec!["list_tasks", "list_tags"]
    );
    assert_eq!(log[1].args.chars().count(), 501);
    assert!(log[1].args.ends_with('…'));
}
