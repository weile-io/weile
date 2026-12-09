//! Werkzeuge für Personen (ARCHITECTURE.md 6.10), wie `tools` ohne MCP und direkt testbar.
//!
//! Name, Firma, Abteilung, Position und die Notizen mit einer Person sieht ein Agent immer, wenn
//! der Zugang an ist; die Namen stehen ohnehin im Text der Notizen. Kontaktdaten (E-Mail,
//! Telefon, Adresse, Web, Geburtstag, Notiz) sind Daten Dritter und nur mit eigener Freigabe
//! sichtbar (`details`). Ohne Freigabe sucht `search_people` auch nur in den sichtbaren Feldern,
//! damit sich Kontaktdaten nicht über Treffer erraten lassen.

use context_core::people::{display_name, fold};
use context_core::{Person, PersonData, Store};
use jiff::tz::TimeZone;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;

use crate::time;
use crate::tools::{err, is_private, line, ToolResult};

/// Höchstzahl der Notizen, die `read_person` zu einer Person auflistet.
const MAX_NOTES: usize = 50;

/// Anzeigename einer Person außerhalb des Papierkorbs (für Erwähnungen im Text).
pub fn visible_name(store: &Store, id: &str) -> Option<String> {
    store
        .get_person(id)
        .ok()
        .filter(|p| p.deleted_at.is_none())
        .map(|p| p.display_name)
}

fn visible_person(store: &Store, id: &str) -> Result<Person, String> {
    match store.get_person(id) {
        Ok(p) if p.deleted_at.is_none() => Ok(p),
        _ => Err(format!("Nicht gefunden: {id}")),
    }
}

/// „Position · Abteilung, Firma“ (leere Teile fallen weg).
fn role(d: &PersonData) -> String {
    let org = [d.department.as_str(), d.company.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    [d.job_title.as_str(), org.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Text, in dem ohne Freigabe der Kontaktdaten gesucht wird.
fn public_text(p: &Person) -> String {
    fold(&format!(
        "{} {} {} {} {} {}",
        p.display_name,
        p.data.nickname,
        p.data.company,
        p.data.department,
        p.data.job_title,
        p.data.prefix
    ))
}

fn person_line(p: &Person) -> String {
    let r = role(&p.data);
    let r = if r.is_empty() {
        String::new()
    } else {
        format!(" · {r}")
    };
    format!("- **{}**{r} · id: `{}`", p.display_name, p.id)
}

// ------------------------------------------------------------------------- Parameter

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PeopleArgs {
    /// Suchwörter (alle müssen vorkommen) in Name, Firma, Abteilung und Position; Groß-/
    /// Kleinschreibung und Umlaute egal. Leer: alle Personen.
    pub query: Option<String>,
    /// Nur Personen dieser Firma (genauer Name wie in der Ausgabe).
    pub company: Option<String>,
    /// Höchstzahl (Standard 50, höchstens 200), nach Nachname sortiert.
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PersonArgs {
    /// ID der Person (aus `search_people` oder `[@Name](person:ID)` in einer Notiz).
    pub id: String,
    /// Optional: Stand zu diesem Zeitpunkt (ISO 8601), z. B. die Ankerzeit einer Notiz, um zu
    /// sehen, in welcher Firma/Abteilung die Person damals war.
    pub at: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreatePersonArgs {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub company: Option<String>,
    pub department: Option<String>,
    /// Position bzw. Funktion.
    pub job_title: Option<String>,
    /// E-Mail-Adressen.
    pub emails: Option<Vec<String>>,
    /// Telefonnummern.
    pub phones: Option<Vec<String>>,
    /// Freitext-Notiz zur Person.
    pub note: Option<String>,
}

// ------------------------------------------------------------------------- Lesen

pub fn search_people(store: &Store, a: PeopleArgs, details: bool) -> ToolResult {
    let limit = a.limit.unwrap_or(50).clamp(1, 200);
    let query = a.query.as_deref().map(str::trim).filter(|q| !q.is_empty());
    let company = a
        .company
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty());
    let mut people = store.list_people(query, company).map_err(err)?;
    if let (Some(q), false) = (query, details) {
        let terms: Vec<String> = q.split_whitespace().map(fold).collect();
        people.retain(|p| {
            let text = public_text(p);
            terms.iter().all(|t| text.contains(t.as_str()))
        });
    }
    let mut out = String::new();
    if query.is_none() && company.is_none() {
        let companies = store.companies().map_err(err)?;
        if !companies.is_empty() {
            let list: Vec<String> = companies
                .iter()
                .map(|(c, n)| format!("{c} ({n})"))
                .collect();
            out.push_str(&format!("Firmen: {}\n\n", list.join(", ")));
        }
    }
    if people.is_empty() {
        out.push_str("Keine Personen gefunden.");
        return Ok(out);
    }
    let total = people.len();
    let lines: Vec<String> = people.iter().take(limit).map(person_line).collect();
    out.push_str(&lines.join("\n"));
    if total > limit {
        out.push_str(&format!(
            "\n\n({limit} von {total} angezeigt; mit `query` oder `company` eingrenzen.)"
        ));
    }
    Ok(out)
}

fn contact_details(d: &PersonData) -> Vec<String> {
    let labeled = |l: &str, v: &str| {
        if l.is_empty() {
            v.to_string()
        } else {
            format!("{v} ({l})")
        }
    };
    let mut out = Vec::new();
    for e in &d.emails {
        out.push(format!("- E-Mail: {}", labeled(&e.label, &e.value)));
    }
    for p in &d.phones {
        out.push(format!("- Telefon: {}", labeled(&p.label, &p.value)));
    }
    for a in &d.addresses {
        let place = [a.postal_code.as_str(), a.city.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let text = [
            a.street.as_str(),
            place.as_str(),
            a.region.as_str(),
            a.country.as_str(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
        out.push(format!("- Adresse: {}", labeled(&a.label, &text)));
    }
    for u in &d.urls {
        out.push(format!("- Web: {}", labeled(&u.label, &u.value)));
    }
    if !d.birthday.is_empty() {
        let b = d.birthday.strip_prefix("--").unwrap_or(&d.birthday);
        out.push(format!("- Geburtstag: {b}"));
    }
    if !d.note.is_empty() {
        out.push(format!("- Notiz: {}", d.note.replace('\n', " / ")));
    }
    out
}

pub fn read_person(store: &Store, a: PersonArgs, details: bool, tz: &TimeZone) -> ToolResult {
    let p = visible_person(store, &a.id)?;
    let tz_name = tz.iana_name().unwrap_or("UTC").to_string();
    let (data, state) = match a.at.as_deref() {
        Some(at) => {
            let ms = time::parse(at, tz, false)?;
            match store.person_at(&p.id, ms).map_err(err)? {
                Some(d) => (d, format!("\nStand: {}", time::format(ms, &tz_name))),
                None => return Err("Zu diesem Zeitpunkt war die Person noch nicht erfasst.".into()),
            }
        }
        None => (p.data.clone(), String::new()),
    };
    let mut out = format!("# {}\nid: `{}`{state}\n", display_name(&data), p.id);
    let mut fields = Vec::new();
    for (label, value) in [
        ("Anrede/Titel", &data.prefix),
        ("Spitzname", &data.nickname),
        ("Firma", &data.company),
        ("Abteilung", &data.department),
        ("Position", &data.job_title),
    ] {
        if !value.is_empty() {
            fields.push(format!("- {label}: {value}"));
        }
    }
    if details {
        fields.extend(contact_details(&data));
    } else if !contact_details(&data).is_empty() {
        fields.push("- Kontaktdaten: für Agenten nicht freigegeben".into());
    }
    if !fields.is_empty() {
        out.push('\n');
        out.push_str(&fields.join("\n"));
        out.push('\n');
    }

    let notes: Vec<_> = store
        .person_documents(&p.id)
        .map_err(err)?
        .into_iter()
        .filter(|m| !is_private(m))
        .collect();
    out.push_str(&format!(
        "\n## Notizen mit {} ({})\n",
        p.display_name,
        notes.len()
    ));
    if notes.is_empty() {
        out.push_str("Keine.\n");
    } else {
        let lines: Vec<String> = notes.iter().take(MAX_NOTES).map(|m| line(m, "")).collect();
        out.push_str(&lines.join("\n"));
        out.push('\n');
        if notes.len() > MAX_NOTES {
            out.push_str(&format!(
                "({MAX_NOTES} von {} angezeigt; mit `search_notes` und dem Namen gezielt suchen.)\n",
                notes.len()
            ));
        }
    }

    // Verlauf nur der Angaben, die ein Agent immer sieht: Wechsel von Firma/Abteilung/Position.
    let history = store.person_history(&p.id).map_err(err)?;
    let mut changes = Vec::new();
    let mut last: Option<String> = None;
    for v in &history {
        let r = role(&v.data);
        if last.as_deref() != Some(r.as_str()) {
            let shown = if r.is_empty() { "(keine Angabe)" } else { &r };
            changes.push(format!(
                "- ab {}: {shown}",
                time::format(v.valid_from, &tz_name)
            ));
            last = Some(r);
        }
    }
    if changes.len() > 1 {
        out.push_str(
            "\n## Firma/Abteilung/Position im Verlauf (Zeitpunkt der Erfassung in context)\n",
        );
        out.push_str(&changes.join("\n"));
        out.push('\n');
    }
    Ok(out.trim_end().to_string())
}

// ------------------------------------------------------------------------- Schreiben

/// Legt eine Person an (zweiter Wert: ihre ID). Gibt es schon eine Person mit gleichem Namen oder
/// gleicher E-Mail, wird nichts angelegt (dieselbe Prüfung wie beim vCard-Import).
pub fn create_person(
    store: &mut Store,
    a: CreatePersonArgs,
    now: i64,
) -> Result<(String, String), String> {
    let s = |v: Option<String>| v.unwrap_or_default().trim().to_string();
    let values = |v: Option<Vec<String>>| {
        v.unwrap_or_default()
            .into_iter()
            .map(|value| context_core::LabeledValue {
                label: String::new(),
                value,
            })
            .collect()
    };
    let data = PersonData {
        first_name: s(a.first_name),
        last_name: s(a.last_name),
        company: s(a.company),
        department: s(a.department),
        job_title: s(a.job_title),
        emails: values(a.emails),
        phones: values(a.phones),
        note: s(a.note),
        ..Default::default()
    };
    if data.first_name.is_empty() && data.last_name.is_empty() {
        return Err("Vor- oder Nachname angeben.".into());
    }
    let result = store.import_people(&[data], now).map_err(err)?;
    if let Some(p) = result.created.into_iter().next() {
        return Ok((
            format!("Angelegt: **{}** · id: `{}`", p.display_name, p.id),
            p.id,
        ));
    }
    let reason = result
        .skipped
        .first()
        .map(|s| format!("{}: {}", s.name, s.reason))
        .unwrap_or_default();
    Err(format!(
        "Nicht angelegt ({reason}). Mit `search_people` die vorhandene Person suchen."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use context_core::{Block, LabeledValue};
    use serde_json::json;

    const H: i64 = 3_600_000;
    const T0: i64 = 1_796_823_000_000; // 2026-12-09 14:30 Europe/Berlin

    fn tz() -> TimeZone {
        TimeZone::get("Europe/Berlin").unwrap()
    }

    fn anna() -> PersonData {
        PersonData {
            first_name: "Anna".into(),
            last_name: "Berger".into(),
            company: "Brauerei Seewald".into(),
            department: "Einkauf".into(),
            emails: vec![LabeledValue {
                label: "Arbeit".into(),
                value: "anna@seewald.example".into(),
            }],
            phones: vec![LabeledValue {
                label: String::new(),
                value: "0171 555".into(),
            }],
            ..Default::default()
        }
    }

    fn note(s: &mut Store, at: i64, title: &str, person: &str, tags: &[&str]) -> String {
        let m = s.create_document(at, "Europe/Berlin", Some(at)).unwrap();
        s.set_title(&m.id, title, at).unwrap();
        let mut content = vec![
            json!({ "type": "text", "text": "Mit ", "styles": {} }),
            json!({ "type": "personMention", "props": { "personId": person } }),
        ];
        content.extend(
            tags.iter()
                .map(|t| json!({ "type": "tag", "props": { "name": t } })),
        );
        let b = Block {
            id: "b1".into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(json!(content)),
            children: vec![],
        };
        s.save_document(&m.id, &[b], at).unwrap();
        m.id
    }

    fn sample() -> (Store, String) {
        let mut s = Store::open_in_memory().unwrap();
        let p = s.create_person(&anna(), T0).unwrap();
        (s, p.id)
    }

    fn args(id: &str) -> PersonArgs {
        PersonArgs {
            id: id.into(),
            at: None,
        }
    }

    #[test]
    fn contact_details_need_their_own_permission() {
        let (s, id) = sample();
        let hidden = read_person(&s, args(&id), false, &tz()).unwrap();
        assert!(hidden.starts_with("# Anna Berger\n"), "{hidden}");
        assert!(hidden.contains("- Firma: Brauerei Seewald"), "{hidden}");
        assert!(!hidden.contains("anna@seewald"), "{hidden}");
        assert!(hidden.contains("nicht freigegeben"), "{hidden}");
        let shown = read_person(&s, args(&id), true, &tz()).unwrap();
        assert!(
            shown.contains("- E-Mail: anna@seewald.example (Arbeit)"),
            "{shown}"
        );
        assert!(shown.contains("- Telefon: 0171 555"), "{shown}");
    }

    #[test]
    fn search_does_not_reveal_contact_details() {
        let (s, id) = sample();
        let q = |query: &str, details: bool| {
            search_people(
                &s,
                PeopleArgs {
                    query: Some(query.into()),
                    company: None,
                    limit: None,
                },
                details,
            )
            .unwrap()
        };
        assert!(q("seewald einkauf", false).contains(&id));
        assert!(q("berger", false).contains("Einkauf, Brauerei Seewald"));
        assert!(!q("0171", false).contains(&id));
        assert!(q("0171", true).contains(&id));
        let all = search_people(
            &s,
            PeopleArgs {
                query: None,
                company: None,
                limit: None,
            },
            false,
        )
        .unwrap();
        assert!(all.starts_with("Firmen: Brauerei Seewald (1)"), "{all}");
    }

    #[test]
    fn read_person_lists_notes_history_and_earlier_state() {
        let (mut s, id) = sample();
        let visible = note(&mut s, T0 + H, "Einkaufsrunde", &id, &[]);
        let private = note(&mut s, T0 + 2 * H, "Vertraulich", &id, &["privat"]);
        let mut moved = anna();
        moved.department = "Vertrieb".into();
        s.update_person(&id, &moved, T0 + 24 * H).unwrap();

        let out = read_person(&s, args(&id), false, &tz()).unwrap();
        assert!(out.contains("## Notizen mit Anna Berger (1)"), "{out}");
        assert!(out.contains(&visible) && !out.contains(&private), "{out}");
        assert!(out.contains("Einkauf, Brauerei Seewald"), "{out}");
        assert!(out.contains("Vertrieb, Brauerei Seewald"), "{out}");

        let then = read_person(
            &s,
            PersonArgs {
                id: id.clone(),
                at: Some("2026-12-09T16:00".into()),
            },
            false,
            &tz(),
        )
        .unwrap();
        assert!(then.contains("- Abteilung: Einkauf"), "{then}");
        let before = read_person(
            &s,
            PersonArgs {
                id: id.clone(),
                at: Some("2026-12-01".into()),
            },
            false,
            &tz(),
        );
        assert!(before.is_err());

        s.trash_person(&id, T0 + 30 * H).unwrap();
        assert!(read_person(&s, args(&id), true, &tz()).is_err());
        assert_eq!(visible_name(&s, &id), None);
    }

    #[test]
    fn create_person_refuses_duplicates() {
        let (mut s, id) = sample();
        let (msg, new_id) = create_person(
            &mut s,
            CreatePersonArgs {
                first_name: Some(" Sepp ".into()),
                last_name: Some("Huber".into()),
                company: None,
                department: None,
                job_title: Some("Schriftführer".into()),
                emails: Some(vec!["sepp@example.org".into()]),
                phones: None,
                note: None,
            },
            T0,
        )
        .unwrap();
        assert!(msg.contains("Sepp Huber") && msg.contains(&new_id), "{msg}");
        let p = s.get_person(&new_id).unwrap();
        assert_eq!(p.data.first_name, "Sepp");
        assert_eq!(p.data.emails[0].value, "sepp@example.org");

        let dup = create_person(
            &mut s,
            CreatePersonArgs {
                first_name: Some("anna".into()),
                last_name: Some("BERGER".into()),
                company: None,
                department: None,
                job_title: None,
                emails: None,
                phones: None,
                note: None,
            },
            T0,
        )
        .unwrap_err();
        assert!(dup.contains("search_people"), "{dup}");
        assert_eq!(s.list_people(None, None).unwrap().len(), 2);
        let _ = id;
    }
}
