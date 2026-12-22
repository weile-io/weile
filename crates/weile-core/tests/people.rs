//! Verhaltenstests für Personen: Anlegen, Historie, Suche, Erwähnungen, Papierkorb, Import, Export.

use serde_json::{json, Value};
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
const T0: i64 = 1_796_000_000_000;

fn store() -> Store {
    Store::open_in_memory().unwrap()
}

fn person(first: &str, last: &str, company: &str, department: &str) -> PersonData {
    PersonData {
        first_name: first.into(),
        last_name: last.into(),
        company: company.into(),
        department: department.into(),
        ..Default::default()
    }
}

fn email(v: &str) -> LabeledValue {
    LabeledValue {
        label: "Arbeit".into(),
        value: v.into(),
    }
}

fn block(id: &str, parts: Value) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(parts),
        children: vec![],
    }
}

fn mention(id: &str) -> Value {
    json!({"type": "personMention", "props": {"personId": id}})
}

fn text(s: &str) -> Value {
    json!({"type": "text", "text": s, "styles": {}})
}

fn names(people: &[Person]) -> Vec<&str> {
    people.iter().map(|p| p.display_name.as_str()).collect()
}

#[test]
fn create_get_update_with_normalization() {
    let mut s = store();
    let mut d = person(" Anna ", "Müller", "ACME", "Einkauf");
    d.prefix = "Dr.".into();
    d.emails = vec![email(" anna@acme.de "), email("")];
    d.birthday = "--12-06".into();
    let p = s.create_person(&d, T0).unwrap();
    assert_eq!(p.display_name, "Dr. Anna Müller");
    assert_eq!(p.data.first_name, "Anna");
    assert_eq!(p.data.emails, vec![email("anna@acme.de")]);
    assert_eq!(p.created_at, T0);
    assert_eq!(s.get_person(&p.id).unwrap(), p);

    let mut d2 = p.data.clone();
    d2.job_title = "Leitung".into();
    let p2 = s.update_person(&p.id, &d2, T0 + MIN).unwrap();
    assert_eq!(p2.data.job_title, "Leitung");
    assert_eq!(p2.updated_at, T0 + MIN);

    // Unverändert: nichts geschrieben.
    let same = s.update_person(&p.id, &d2, T0 + 5 * MIN).unwrap();
    assert_eq!(same.updated_at, T0 + MIN);

    let bad = PersonData {
        birthday: "1980-02-30".into(),
        ..d2
    };
    assert!(matches!(
        s.update_person(&p.id, &bad, T0 + 6 * MIN),
        Err(Error::Invalid(_))
    ));
    assert!(matches!(
        s.get_person("gibtsnicht"),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn history_coalesces_and_reconstructs_by_edit_time() {
    let mut s = store();
    let p = s
        .create_person(&person("Anna", "Müller", "ACME", "Einkauf"), T0)
        .unwrap();
    // Innerhalb von 30 s zusammengefasst
    let mut d = p.data.clone();
    d.department = "Vertr".into();
    s.update_person(&p.id, &d, T0 + 40_000).unwrap();
    d.department = "Vertrieb".into();
    s.update_person(&p.id, &d, T0 + 50_000).unwrap();
    // Später: Firmenwechsel
    d.company = "Beta GmbH".into();
    s.update_person(&p.id, &d, T0 + 60 * MIN).unwrap();

    let h = s.person_history(&p.id).unwrap();
    assert_eq!(h.len(), 3);
    assert_eq!(
        (h[1].valid_from, h[1].last_edit),
        (T0 + 40_000, T0 + 50_000)
    );
    assert_eq!(h[1].data.department, "Vertrieb");

    assert_eq!(s.person_at(&p.id, T0 - 1).unwrap(), None);
    assert_eq!(
        s.person_at(&p.id, T0 + 10 * MIN).unwrap().unwrap().company,
        "ACME"
    );
    assert_eq!(
        s.person_at(&p.id, T0 + 61 * MIN).unwrap().unwrap().company,
        "Beta GmbH"
    );
}

#[test]
fn list_search_filter_and_suggestions() {
    let mut s = store();
    let mut anna = person("Anna", "Müller", "ACME", "Einkauf");
    anna.phones = vec![LabeledValue {
        label: "Mobil".into(),
        value: "+49 171 2345".into(),
    }];
    s.create_person(&anna, T0).unwrap();
    s.create_person(&person("Bernd", "Albers", "ACME", "Vertrieb"), T0)
        .unwrap();
    s.create_person(&person("Clara", "Zander", "Beta", "Einkauf"), T0)
        .unwrap();
    s.create_person(&person("Dora", "Öztürk", "", ""), T0)
        .unwrap();

    // Sortiert nach Nachname, Umlaute wie Grundbuchstaben.
    assert_eq!(
        names(&s.list_people(None, None).unwrap()),
        ["Bernd Albers", "Anna Müller", "Dora Öztürk", "Clara Zander"]
    );
    assert_eq!(
        names(&s.list_people(Some("muller"), None).unwrap()),
        ["Anna Müller"]
    );
    assert_eq!(
        names(&s.list_people(Some("einkauf"), None).unwrap()),
        ["Anna Müller", "Clara Zander"]
    );
    assert_eq!(
        names(&s.list_people(Some("einkauf acme"), None).unwrap()),
        ["Anna Müller"]
    );
    assert_eq!(
        names(&s.list_people(Some("1712345"), None).unwrap()),
        ["Anna Müller"]
    );
    assert_eq!(
        names(&s.list_people(Some("100%_"), None).unwrap()),
        Vec::<&str>::new()
    );
    assert_eq!(
        names(&s.list_people(None, Some("ACME")).unwrap()),
        ["Bernd Albers", "Anna Müller"]
    );
    assert_eq!(
        names(&s.list_people(None, Some("")).unwrap()),
        ["Dora Öztürk"]
    );

    assert_eq!(
        s.companies().unwrap(),
        vec![("ACME".to_string(), 2), ("Beta".to_string(), 1)]
    );
    assert_eq!(
        s.departments(None).unwrap(),
        vec![("Einkauf".to_string(), 2), ("Vertrieb".to_string(), 1)]
    );
    assert_eq!(
        s.departments(Some("Beta")).unwrap(),
        vec![("Einkauf".to_string(), 1)]
    );
}

#[test]
fn mentions_link_documents_and_people() {
    let mut s = store();
    let anna = s
        .create_person(&person("Anna", "Müller", "ACME", "Einkauf"), T0)
        .unwrap();
    let bernd = s
        .create_person(&person("Bernd", "Albers", "ACME", ""), T0)
        .unwrap();
    let meeting = s.create_document(T0, TZ, Some(T0 + 60 * MIN)).unwrap().id;
    let call = s.create_document(T0, TZ, Some(T0 + 90 * MIN)).unwrap().id;
    s.save_document(
        &meeting,
        &[block(
            "a",
            json!([
                text("Termin mit "),
                mention(&anna.id),
                text(" und "),
                mention(&bernd.id)
            ]),
        )],
        T0 + MIN,
    )
    .unwrap();
    s.save_document(
        &call,
        &[block("b", json!([text("Rückruf "), mention(&anna.id)]))],
        T0 + 2 * MIN,
    )
    .unwrap();

    // Name steht im Textanfang und ist durchsuchbar.
    assert_eq!(
        s.get_meta(&meeting).unwrap().snippet,
        "Termin mit @Anna Müller und @Bernd Albers"
    );
    assert_eq!(s.search("albers", 10).unwrap().len(), 1);

    let docs: Vec<String> = s
        .person_documents(&anna.id)
        .unwrap()
        .into_iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(docs, [call.clone(), meeting.clone()]);
    let mp = s.document_people(&meeting).unwrap();
    assert_eq!(
        mp.iter()
            .map(|m| m.person.display_name.as_str())
            .collect::<Vec<_>>(),
        ["Bernd Albers", "Anna Müller"]
    );
    assert_eq!(mp[1].then.as_ref().unwrap().company, "ACME");

    // Zeitlich nah: gemeinsam erwähnte Personen
    let near = s.near(&meeting, 60 * MIN, 10).unwrap();
    assert_eq!(near[0].meta.id, call);
    assert_eq!(near[0].shared_people, ["Anna Müller"]);

    // Umbenennen zieht Textanfang und Suche nach.
    let mut d = anna.data.clone();
    d.last_name = "Schmidt".into();
    s.update_person(&anna.id, &d, T0 + 10 * MIN).unwrap();
    assert_eq!(s.get_meta(&call).unwrap().snippet, "Rückruf @Anna Schmidt");
    assert!(s.search("müller", 10).unwrap().is_empty());
    assert_eq!(s.search("schmidt", 10).unwrap().len(), 2);

    // Erwähnung entfernen
    s.save_document(
        &call,
        &[block("b", json!([text("Rückruf")]))],
        T0 + 20 * MIN,
    )
    .unwrap();
    assert_eq!(s.person_documents(&anna.id).unwrap().len(), 1);

    // Dokument im Papierkorb zählt nicht.
    s.trash(&meeting, T0 + 21 * MIN).unwrap();
    assert!(s.person_documents(&anna.id).unwrap().is_empty());
}

#[test]
fn document_people_shows_state_at_anchor_time() {
    let mut s = store();
    let p = s
        .create_person(&person("Anna", "Müller", "ACME", "Einkauf"), T0)
        .unwrap();
    let old = s.create_document(T0, TZ, Some(T0 + MIN)).unwrap().id;
    let before = s.create_document(T0, TZ, Some(T0 - 60 * MIN)).unwrap().id;
    for doc in [&old, &before] {
        s.save_document(doc, &[block("a", json!([mention(&p.id)]))], T0 + 2 * MIN)
            .unwrap();
    }
    let mut d = p.data.clone();
    d.department = "Vertrieb".into();
    s.update_person(&p.id, &d, T0 + 60 * MIN).unwrap();

    let m = &s.document_people(&old).unwrap()[0];
    assert_eq!(m.person.data.department, "Vertrieb");
    assert_eq!(m.then.as_ref().unwrap().department, "Einkauf");
    // Ankerzeit vor dem Anlegen der Person: kein früherer Stand bekannt.
    assert_eq!(s.document_people(&before).unwrap()[0].then, None);
}

#[test]
fn trash_restore_and_purge_person() {
    let mut s = store();
    let p = s
        .create_person(&person("Anna", "Müller", "ACME", ""), T0)
        .unwrap();
    let doc = s.create_document(T0, TZ, None).unwrap().id;
    s.save_document(
        &doc,
        &[block("a", json!([text("Mit"), mention(&p.id)]))],
        T0 + MIN,
    )
    .unwrap();

    let t = s.trash_person(&p.id, T0 + 2 * MIN).unwrap();
    assert_eq!(t.deleted_at, Some(T0 + 2 * MIN));
    assert!(s.list_people(None, None).unwrap().is_empty());
    assert!(s.companies().unwrap().is_empty());
    assert_eq!(names(&s.list_trashed_people().unwrap()), ["Anna Müller"]);
    assert!(s.document_people(&doc).unwrap().is_empty());
    assert_eq!(s.get_meta(&doc).unwrap().snippet, "Mit");
    assert!(matches!(
        s.update_person(&p.id, &p.data, T0 + 3 * MIN),
        Err(Error::Invalid(_))
    ));

    s.restore_person(&p.id, T0 + 4 * MIN).unwrap();
    assert_eq!(s.get_meta(&doc).unwrap().snippet, "Mit @Anna Müller");
    assert!(matches!(s.purge_person(&p.id, T0), Err(Error::Invalid(_))));

    s.trash_person(&p.id, T0 + 5 * MIN).unwrap();
    s.purge_person(&p.id, T0).unwrap();
    assert!(matches!(s.get_person(&p.id), Err(Error::NotFound(_))));
    assert!(s.list_trashed_people().unwrap().is_empty());
    // Die Erwähnung bleibt im Dokument, der Name verschwindet aus dem Text.
    assert_eq!(s.get_meta(&doc).unwrap().snippet, "Mit");
    assert_eq!(
        s.get_document(&doc).unwrap().blocks[0]
            .content
            .as_ref()
            .unwrap()[1]["props"]["personId"],
        p.id
    );

    // Löschen des Dokuments entfernt dessen Erwähnungen.
    s.trash(&doc, T0 + 6 * MIN).unwrap();
    s.purge(&doc, T0).unwrap();
}

#[test]
fn import_skips_duplicates() {
    let mut s = store();
    let mut existing = person("Anna", "Müller", "ACME", "");
    existing.emails = vec![email("anna@acme.de")];
    s.create_person(&existing, T0).unwrap();

    let mut by_mail = person("A.", "M.", "", "");
    by_mail.emails = vec![email("ANNA@acme.de")];
    let list = vec![
        person("anna", "MULLER", "", ""), // Name schon vorhanden (gefaltet)
        by_mail,
        person("Bernd", "Albers", "ACME", "Vertrieb"),
        person("Bernd", "Albers", "", ""), // doppelt im Import
        PersonData {
            company: "Nur Firma".into(),
            ..Default::default()
        },
    ];
    let r = s.import_people(&list, T0 + MIN).unwrap();
    assert_eq!(names(&r.created), ["Bernd Albers", "Nur Firma"]);
    assert_eq!(
        r.skipped
            .iter()
            .map(|x| (x.name.as_str(), x.reason.as_str()))
            .collect::<Vec<_>>(),
        [
            ("anna MULLER", "gleicher Name schon vorhanden"),
            ("A. M.", "E-Mail anna@acme.de schon vorhanden"),
            ("Bernd Albers", "gleicher Name schon vorhanden"),
        ]
    );
    assert_eq!(s.list_people(None, None).unwrap().len(), 3);
    assert_eq!(s.person_history(&r.created[0].id).unwrap().len(), 1);

    // Ungültige Angaben: nichts wird importiert.
    let bad = vec![
        person("Neu", "Person", "", ""),
        PersonData {
            birthday: "x".into(),
            ..Default::default()
        },
    ];
    assert!(s.import_people(&bad, T0 + 2 * MIN).is_err());
    assert_eq!(s.list_people(None, None).unwrap().len(), 3);
}

#[test]
fn export_writes_people_json_and_vcard() {
    use weile_core::export::{write_export, write_file};
    let mut s = store();
    let p = s
        .create_person(&person("Anna", "Müller", "ACME", ""), T0)
        .unwrap();
    let gone = s
        .create_person(&person("Weg", "Damit", "", ""), T0)
        .unwrap();
    s.trash_person(&gone.id, T0 + MIN).unwrap();

    let base = std::env::temp_dir().join(format!("weile-people-{}", uuid_like()));
    let dir = write_export(
        &s,
        &base,
        "export",
        &[],
        Some("BEGIN:VCARD\r\nEND:VCARD\r\n"),
    )
    .unwrap();
    let json: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join(format!("json/personen/{}.json", p.id))).unwrap(),
    )
    .unwrap();
    assert_eq!(json["format"], 1);
    assert_eq!(json["displayName"], "Anna Müller");
    assert_eq!(json["company"], "ACME");
    assert_eq!(json["history"].as_array().unwrap().len(), 1);
    assert!(!dir.join(format!("json/personen/{}.json", gone.id)).exists());
    assert!(std::fs::read_to_string(dir.join("personen.vcf"))
        .unwrap()
        .starts_with("BEGIN:VCARD"));

    let f = write_file(&base, "kontakte.vcf", "x").unwrap();
    assert_eq!(f, base.join("kontakte.vcf"));
    assert_eq!(
        write_file(&base, "kontakte.vcf", "y").unwrap(),
        base.join("kontakte-2.vcf")
    );
    assert!(matches!(
        write_file(&base, "../a.vcf", ""),
        Err(Error::Invalid(_))
    ));
    std::fs::remove_dir_all(&base).unwrap();
}

fn uuid_like() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}

#[test]
fn migration_adds_people_to_existing_database() {
    // Öffnen einer Datenbank mit Dokumenten ist durch die Migrationen abgedeckt (db.rs);
    // hier nur: Personen und Dokumente leben nebeneinander in einer frischen Datenbank.
    let mut s = store();
    s.create_document(T0, TZ, None).unwrap();
    s.create_person(&PersonData::default(), T0).unwrap();
    assert_eq!(names(&s.list_people(None, None).unwrap()), ["Ohne Namen"]);
}
