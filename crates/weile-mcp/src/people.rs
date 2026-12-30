//! Werkzeuge für Personen (ARCHITECTURE.md 6.10), wie `tools` ohne MCP und direkt testbar.
//!
//! Name, Firma, Abteilung, Position und die Notizen mit einer Person sieht ein Agent immer, wenn
//! der Zugang an ist; die Namen stehen ohnehin im Text der Notizen. Kontaktdaten (E-Mail,
//! Telefon, Adresse, Web, Geburtstag, Notiz) sind Daten Dritter und nur mit eigener Freigabe
//! sichtbar (`details`). Ohne Freigabe sucht `search_people` auch nur in den sichtbaren Feldern,
//! damit sich Kontaktdaten nicht über Treffer erraten lassen.

use jiff::tz::TimeZone;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use weile_core::people::{display_name, fold};
use weile_core::{Person, PersonData, Store};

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
        _ => Err(format!("Not found: {id}")),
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

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct PeopleArgs {
    /// Search words (all must occur) in name, company, department and position; case and
    /// umlauts do not matter. Empty: all people.
    pub query: Option<String>,
    /// Only people at this company (exact name as in the output).
    pub company: Option<String>,
    /// Maximum number (default 50, at most 200), sorted by last name.
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct PersonArgs {
    /// ID of the person (from `search_people` or `[@Name](person:ID)` in a note).
    pub id: String,
    /// Optional: the state at this point in time (ISO 8601), e.g. the anchor time of a note, to
    /// see which company/department the person was in at the time.
    pub at: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct CreatePersonArgs {
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub company: Option<String>,
    pub department: Option<String>,
    /// Position or role.
    pub job_title: Option<String>,
    /// Email addresses.
    pub emails: Option<Vec<String>>,
    /// Phone numbers.
    pub phones: Option<Vec<String>>,
    /// Free-text note about the person.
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
            out.push_str(&format!("Companies: {}\n\n", list.join(", ")));
        }
    }
    if people.is_empty() {
        out.push_str("No people found.");
        return Ok(out);
    }
    let total = people.len();
    let lines: Vec<String> = people.iter().take(limit).map(person_line).collect();
    out.push_str(&lines.join("\n"));
    if total > limit {
        out.push_str(&format!(
            "\n\n({limit} of {total} shown; narrow down with `query` or `company`.)"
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
        out.push(format!("- Email: {}", labeled(&e.label, &e.value)));
    }
    for p in &d.phones {
        out.push(format!("- Phone: {}", labeled(&p.label, &p.value)));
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
        out.push(format!("- Address: {}", labeled(&a.label, &text)));
    }
    for u in &d.urls {
        out.push(format!("- Web: {}", labeled(&u.label, &u.value)));
    }
    if !d.birthday.is_empty() {
        let b = d.birthday.strip_prefix("--").unwrap_or(&d.birthday);
        out.push(format!("- Birthday: {b}"));
    }
    if !d.note.is_empty() {
        out.push(format!("- Note: {}", d.note.replace('\n', " / ")));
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
                Some(d) => (d, format!("\nState: {}", time::format(ms, &tz_name))),
                None => {
                    return Err("The person had not been added yet at that point in time.".into())
                }
            }
        }
        None => (p.data.clone(), String::new()),
    };
    let mut out = format!("# {}\nid: `{}`{state}\n", display_name(&data), p.id);
    let mut fields = Vec::new();
    for (label, value) in [
        ("Prefix/title", &data.prefix),
        ("Nickname", &data.nickname),
        ("Company", &data.company),
        ("Department", &data.department),
        ("Position", &data.job_title),
    ] {
        if !value.is_empty() {
            fields.push(format!("- {label}: {value}"));
        }
    }
    if details {
        fields.extend(contact_details(&data));
    } else if !contact_details(&data).is_empty() {
        fields.push("- Contact details: not shared with agents".into());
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
        "\n## Notes with {} ({})\n",
        p.display_name,
        notes.len()
    ));
    if notes.is_empty() {
        out.push_str("None.\n");
    } else {
        let lines: Vec<String> = notes
            .iter()
            .take(MAX_NOTES)
            .map(|m| line(&crate::redact::with_snippet(store, m.clone()), ""))
            .collect();
        out.push_str(&lines.join("\n"));
        out.push('\n');
        if notes.len() > MAX_NOTES {
            out.push_str(&format!(
                "({MAX_NOTES} of {} shown; search with `search_notes` and the name.)\n",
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
            let shown = if r.is_empty() { "(not given)" } else { &r };
            changes.push(format!(
                "- from {}: {shown}",
                time::format(v.valid_from, &tz_name)
            ));
            last = Some(r);
        }
    }
    if changes.len() > 1 {
        out.push_str("\n## Company/department/position over time (when recorded in Weile)\n");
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
            .map(|value| weile_core::LabeledValue {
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
        return Err("Give a first or last name.".into());
    }
    let result = store
        .as_agent(|s| s.import_people(&[data], now))
        .map_err(err)?;
    if let Some(p) = result.created.into_iter().next() {
        return Ok((
            format!("Created: **{}** · id: `{}`", p.display_name, p.id),
            p.id,
        ));
    }
    let reason = result
        .skipped
        .first()
        .map(|s| format!("{}: {}", s.name, s.reason))
        .unwrap_or_default();
    Err(format!(
        "Not created ({reason}). Find the existing person with `search_people`."
    ))
}

// ------------------------------------------------------------------------- Ändern

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct AddressInput {
    /// E.g. "Work" or "Home".
    pub label: Option<String>,
    pub street: Option<String>,
    pub postal_code: Option<String>,
    pub city: Option<String>,
    pub region: Option<String>,
    pub country: Option<String>,
}

/// Was nicht angegeben ist, bleibt; eine leere Zeichenkette leert ein Feld, eine Liste ersetzt die
/// ganze Liste.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct UpdatePersonArgs {
    /// ID of the person (from `search_people`).
    pub id: String,
    /// Title such as "Dr.".
    pub prefix: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub nickname: Option<String>,
    pub company: Option<String>,
    pub department: Option<String>,
    /// Position or role.
    pub job_title: Option<String>,
    /// Contact detail: replaces all email addresses.
    pub emails: Option<Vec<String>>,
    /// Contact detail: replaces all phone numbers.
    pub phones: Option<Vec<String>>,
    /// Contact detail: replaces all web addresses.
    pub urls: Option<Vec<String>>,
    /// Contact detail: replaces all postal addresses.
    pub addresses: Option<Vec<AddressInput>>,
    /// Contact detail: `YYYY-MM-DD`, `--MM-DD` (year unknown) or empty.
    pub birthday: Option<String>,
    /// Contact detail: free-text note about the person.
    pub note: Option<String>,
}

impl UpdatePersonArgs {
    fn touches_contact_details(&self) -> bool {
        self.emails.is_some()
            || self.phones.is_some()
            || self.urls.is_some()
            || self.addresses.is_some()
            || self.birthday.is_some()
            || self.note.is_some()
    }
}

/// Neue Werte; Bezeichnungen bleiben bei Werten, die es schon gab.
fn relabel(old: &[weile_core::LabeledValue], new: Vec<String>) -> Vec<weile_core::LabeledValue> {
    new.into_iter()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .map(|value| weile_core::LabeledValue {
            label: old
                .iter()
                .find(|o| o.value == value)
                .map(|o| o.label.clone())
                .unwrap_or_default(),
            value,
        })
        .collect()
}

pub fn update_person(
    store: &mut Store,
    a: UpdatePersonArgs,
    details: bool,
    is_open: &dyn Fn(&str) -> bool,
    now: i64,
) -> Result<(String, String), String> {
    if a.touches_contact_details() && !details {
        return Err(
            "Changing contact details (email, phone, address, web, birthday, note) \
                    needs the user's permission to read them in Weile (Settings → Access for \
                    AI agents)."
                .into(),
        );
    }
    let p = visible_person(store, &a.id)?;
    if is_open(&a.id) {
        return Err(
            "The user has this person open in Weile. While it is open, it cannot be \
                    changed by an agent. Ask the user to close it, then try again."
                .into(),
        );
    }
    let mut d = p.data.clone();
    let mut changed: Vec<&str> = Vec::new();
    let mut text = |field: &mut String, v: Option<String>, name: &'static str| {
        if let Some(v) = v {
            let v = v.trim().to_string();
            if *field != v {
                *field = v;
                changed.push(name);
            }
        }
    };
    text(&mut d.prefix, a.prefix, "prefix");
    text(&mut d.first_name, a.first_name, "first name");
    text(&mut d.last_name, a.last_name, "last name");
    text(&mut d.nickname, a.nickname, "nickname");
    text(&mut d.company, a.company, "company");
    text(&mut d.department, a.department, "department");
    text(&mut d.job_title, a.job_title, "position");
    text(&mut d.birthday, a.birthday, "birthday");
    text(&mut d.note, a.note, "note");
    if let Some(v) = a.emails {
        let v = relabel(&d.emails, v);
        if v != d.emails {
            d.emails = v;
            changed.push("emails");
        }
    }
    if let Some(v) = a.phones {
        let v = relabel(&d.phones, v);
        if v != d.phones {
            d.phones = v;
            changed.push("phones");
        }
    }
    if let Some(v) = a.urls {
        let v = relabel(&d.urls, v);
        if v != d.urls {
            d.urls = v;
            changed.push("web addresses");
        }
    }
    if let Some(v) = a.addresses {
        let s = |v: Option<String>| v.unwrap_or_default().trim().to_string();
        let v: Vec<weile_core::PostalAddress> = v
            .into_iter()
            .map(|x| weile_core::PostalAddress {
                label: s(x.label),
                street: s(x.street),
                postal_code: s(x.postal_code),
                city: s(x.city),
                region: s(x.region),
                country: s(x.country),
            })
            .collect();
        if v != d.addresses {
            d.addresses = v;
            changed.push("addresses");
        }
    }
    if changed.is_empty() {
        return Err("Nothing to change: give at least one field with a new value.".into());
    }
    if d.first_name.is_empty() && d.last_name.is_empty() {
        return Err("A person needs a first or last name.".into());
    }
    let after = store
        .as_agent(|s| s.update_person(&a.id, &d, now))
        .map_err(err)?;
    Ok((
        format!(
            "Updated **{}** · id: `{}`: {}. The previous state stays in the history.",
            after.display_name,
            after.id,
            changed.join(", ")
        ),
        a.id,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use weile_core::{Block, LabeledValue};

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
        assert!(hidden.contains("- Company: Brauerei Seewald"), "{hidden}");
        assert!(!hidden.contains("anna@seewald"), "{hidden}");
        assert!(hidden.contains("not shared"), "{hidden}");
        let shown = read_person(&s, args(&id), true, &tz()).unwrap();
        assert!(
            shown.contains("- Email: anna@seewald.example (Arbeit)"),
            "{shown}"
        );
        assert!(shown.contains("- Phone: 0171 555"), "{shown}");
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
        assert!(all.starts_with("Companies: Brauerei Seewald (1)"), "{all}");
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
        assert!(out.contains("## Notes with Anna Berger (1)"), "{out}");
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
        assert!(then.contains("- Department: Einkauf"), "{then}");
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

    fn upd(id: &str, v: serde_json::Value) -> UpdatePersonArgs {
        let mut v = v;
        v["id"] = json!(id);
        serde_json::from_value(v).unwrap()
    }

    fn closed(_: &str) -> bool {
        false
    }

    #[test]
    fn update_person_changes_given_fields_as_agent_and_keeps_history() {
        let (mut s, id) = sample();
        let (out, changed) = update_person(
            &mut s,
            upd(
                &id,
                json!({ "company": "Brauerei Bergblick", "job_title": "Leitung", "department": "" }),
            ),
            false,
            &closed,
            T0 + H,
        )
        .unwrap();
        assert_eq!(changed, id);
        assert!(
            out.contains("Updated **Anna Berger**")
                && out.contains("company, department, position"),
            "{out}"
        );
        let p = s.get_person(&id).unwrap();
        assert_eq!(p.data.company, "Brauerei Bergblick");
        assert_eq!(p.data.department, "");
        assert_eq!(p.data.job_title, "Leitung");
        // Kontaktdaten unverändert, alter Stand in der Historie.
        assert_eq!(p.data.emails, anna().emails);
        let at_start = s.person_at(&id, T0).unwrap().unwrap();
        assert_eq!(at_start.company, "Brauerei Seewald");
        assert!(s.person_history(&id).unwrap().len() >= 2);
    }

    #[test]
    fn contact_details_only_with_permission_and_labels_are_kept() {
        let (mut s, id) = sample();
        let e = update_person(
            &mut s,
            upd(&id, json!({ "phones": ["0171 999"] })),
            false,
            &closed,
            T0 + H,
        )
        .unwrap_err();
        assert!(e.starts_with("Changing contact details"), "{e}");
        assert_eq!(s.get_person(&id).unwrap().data.phones, anna().phones);

        update_person(
            &mut s,
            upd(
                &id,
                json!({
                    "emails": ["anna@seewald.example", "anna@privat.example"],
                    "birthday": "--07-14",
                    "addresses": [{ "label": "Arbeit", "city": "Seewald" }]
                }),
            ),
            true,
            &closed,
            T0 + H,
        )
        .unwrap();
        let d = s.get_person(&id).unwrap().data;
        assert_eq!(d.emails[0].label, "Arbeit");
        assert_eq!(d.emails[1].value, "anna@privat.example");
        assert_eq!(d.birthday, "--07-14");
        assert_eq!(d.addresses[0].city, "Seewald");
    }

    #[test]
    fn update_person_refuses_open_unknown_nameless_and_empty_changes() {
        let (mut s, id) = sample();
        let open = |x: &str| x == id;
        let e = update_person(
            &mut s,
            upd(&id, json!({ "company": "X" })),
            false,
            &open,
            T0,
        )
        .unwrap_err();
        assert!(e.contains("open in Weile"), "{e}");
        let e = update_person(
            &mut s,
            upd("fehlt", json!({ "company": "X" })),
            false,
            &closed,
            T0,
        )
        .unwrap_err();
        assert_eq!(e, "Not found: fehlt");
        let e = update_person(
            &mut s,
            upd(&id, json!({ "first_name": "", "last_name": " " })),
            false,
            &closed,
            T0,
        )
        .unwrap_err();
        assert_eq!(e, "A person needs a first or last name.");
        let e = update_person(
            &mut s,
            upd(&id, json!({ "company": "Brauerei Seewald" })),
            false,
            &closed,
            T0,
        )
        .unwrap_err();
        assert!(e.starts_with("Nothing to change"), "{e}");
        assert_eq!(s.get_person(&id).unwrap().data, anna());
    }
}
