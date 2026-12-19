//! Synthetische Bibliothek für Leistungsmessungen, gemeinsam genutzt vom Test
//! `tests/large_library.rs` (klein, mit groben Grenzwerten) und vom Example
//! `examples/bench_library.rs` (groß, mit Tabelle).
//!
//! Deterministisch: derselbe Aufruf erzeugt dieselbe Bibliothek. Notizen über fünf Jahre bis
//! Dezember 2026, je 6–20 Blöcke, Tags, Links auf ältere Dokumente, Erwähnungen von Personen,
//! Aufgaben (60 % erledigt, ein Teil mit Fälligkeit) und 2–4 spätere Bearbeitungen je Notiz.
//! Auf 100 Notizen kommt ein Thema.

use serde_json::{json, Value};
use std::time::{Duration, Instant};
use weile_core::{Block, DocumentKind, PersonData, Store};
use weile_mcp::tools::ToolResult;

/// Ende der erzeugten Zeitspanne (Dezember 2026), auch „jetzt“ für `list_tasks`.
pub const END: i64 = 1_797_000_000_000;
const DAY: i64 = 86_400_000;
const TZ: &str = "Europe/Berlin";

/// xorshift64: reicht für Testdaten und braucht keine zusätzliche Abhängigkeit.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn chance(&mut self, p: f64) -> bool {
        (self.below(10_000) as f64) < p * 10_000.0
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const WORDS: &[&str] = &[
    "Projekt",
    "Termin",
    "Kunde",
    "Angebot",
    "Budget",
    "Planung",
    "Rückmeldung",
    "Entwurf",
    "Besprechung",
    "Ergebnis",
    "nächste",
    "Schritte",
    "klären",
    "offen",
    "Team",
    "Abstimmung",
    "Vertrag",
    "Rechnung",
    "Lieferung",
    "Prototyp",
    "Test",
    "Fehler",
    "Release",
    "Design",
    "Konzept",
    "Workshop",
    "Ziel",
    "Quartal",
    "Bericht",
    "Zahlen",
    "Risiko",
    "Idee",
    "und",
    "mit",
    "für",
    "die",
    "der",
    "das",
    "noch",
    "bis",
    "Freitag",
    "Montag",
    "später",
    "wichtig",
    "dringend",
    "Server",
    "Datenbank",
    "Migration",
    "Kosten",
    "Zeitplan",
    "Freigabe",
    "Notiz",
];

fn sentence(r: &mut Rng, words: usize) -> String {
    (0..words)
        .map(|_| *r.pick(WORDS))
        .collect::<Vec<_>>()
        .join(" ")
}

fn text(t: String) -> Value {
    json!({"type": "text", "text": t, "styles": {}})
}

/// Füllt eine leere Bibliothek mit `notes` Notizen, `notes / 100` Themen und `people` Personen.
/// `progress` wird alle 1 000 Notizen mit der Zahl der fertigen Notizen aufgerufen.
pub fn generate(store: &mut Store, notes: usize, people: usize, mut progress: impl FnMut(usize)) {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let span = 5 * 365 * DAY;
    let start = END - span;
    let tags: Vec<String> = (0..150).map(|i| format!("tag{i}")).collect();

    let people: Vec<String> = (0..people)
        .map(|i| {
            let d = PersonData {
                first_name: format!("Vorname{i}"),
                last_name: format!("Nachname{i}"),
                company: format!("Firma{}", i % 80),
                department: format!("Abteilung{}", i % 12),
                job_title: "Leitung".into(),
                ..Default::default()
            };
            store.create_person(&d, start).unwrap().id
        })
        .collect();

    let mut ids: Vec<String> = Vec::with_capacity(notes + notes / 100);
    for i in 0..notes / 100 {
        let title = format!("Thema {i} {}", sentence(&mut r, 2));
        ids.push(store.create_topic(start, TZ, &title).unwrap().id);
    }

    let mut next_block = 0u64;
    for i in 0..notes {
        let anchor = start + span / notes as i64 * i as i64 + r.below(3_600_000) as i64;
        let id = store.create_document(anchor, TZ, Some(anchor)).unwrap().id;
        store.set_title(&id, &sentence(&mut r, 3), anchor).unwrap();

        let mut block = |kind: &str, props: Value, content: Vec<Value>| {
            next_block += 1;
            Block {
                id: format!("b{next_block}"),
                kind: kind.into(),
                props,
                content: Some(Value::Array(content)),
                children: vec![],
            }
        };
        let mut blocks = vec![block(
            "heading",
            json!({"level": 2}),
            vec![text(sentence(&mut r, 3))],
        )];
        for _ in 0..6 + r.below(14) {
            let roll = r.below(100);
            let words = 8 + r.below(40);
            let mut c = vec![text(sentence(&mut r, words))];
            if r.chance(0.15) {
                c.push(json!({"type": "tag", "props": {"name": r.pick(&tags)}}));
            }
            if r.chance(0.08) && !ids.is_empty() {
                c.push(json!({"type": "docLink", "props": {"documentId": r.pick(&ids)}}));
            }
            if r.chance(0.06) && !people.is_empty() {
                c.push(json!({"type": "personMention", "props": {"personId": r.pick(&people)}}));
            }
            if roll < 15 {
                if r.chance(0.3) {
                    let at = anchor + r.below(30) as i64 * DAY;
                    c.push(json!({"type": "due", "props": {"at": at, "allDay": true, "tz": TZ}}));
                }
                let checked = r.chance(0.6);
                blocks.push(block("checkListItem", json!({"checked": checked}), c));
            } else if roll < 35 {
                blocks.push(block("bulletListItem", json!({}), c));
            } else {
                blocks.push(block("paragraph", json!({}), c));
            }
        }
        let tag = json!({"type": "tag", "props": {"name": r.pick(&tags)}});
        blocks.push(block("paragraph", json!({}), vec![tag]));

        let mut t = anchor + 60_000;
        store.save_document(&id, &blocks, t).unwrap();
        // Spätere Bearbeitungen, jeweils außerhalb des Fensters, in dem Fassungen zusammengefasst
        // werden: so entsteht eine Versionsgeschichte.
        for _ in 0..2 + r.below(3) {
            t += 3_600_000 + r.below(5 * DAY as usize) as i64;
            let k = 1 + r.below(blocks.len() - 1);
            blocks[k].content = Some(Value::Array(vec![text(sentence(&mut r, 20))]));
            store.save_document(&id, &blocks, t).unwrap();
        }
        ids.push(id);
        if (i + 1) % 1000 == 0 {
            progress(i + 1);
        }
    }
}

/// Lesende Werkzeugaufrufe, wie ein Agent sie macht, mit Argumenten aus der Bibliothek.
pub fn read_cases(store: &Store) -> Vec<(&'static str, Value)> {
    let all = store.list_all_documents().unwrap();
    let notes: Vec<_> = all
        .iter()
        .filter(|m| m.kind == DocumentKind::Note)
        .collect();
    let doc = notes[notes.len() / 2].id.clone();
    let person = store.list_people(None, None).unwrap()[3].id.clone();
    vec![
        ("search_notes", json!({"query": "Projekt"})),
        (
            "search_notes",
            json!({"query": "Migration Freigabe Server"}),
        ),
        ("search_notes", json!({"query": "#tag5"})),
        ("list_notes", json!({})),
        (
            "list_notes",
            json!({"from": "2026-12-01", "to": "2026-12-31"}),
        ),
        ("list_notes", json!({"tag": "tag5"})),
        ("list_topics", json!({})),
        ("list_tasks", json!({})),
        ("list_tasks", json!({"phase": "done"})),
        ("list_tasks", json!({"query": "Server"})),
        ("list_tags", json!({})),
        ("read_note", json!({"id": doc})),
        ("read_note", json!({"id": doc, "block_ids": true})),
        ("note_history", json!({"id": doc})),
        ("context_around", json!({"id": doc})),
        ("context_around", json!({"id": doc, "window_hours": 744})),
        (
            "context_around",
            json!({"time": "2025-06-01 12:00", "window_hours": 744}),
        ),
        ("search_people", json!({})),
        ("search_people", json!({"query": "Firma3"})),
        ("read_person", json!({"id": person})),
    ]
}

/// Ruft ein lesendes Werkzeug direkt auf (ohne HTTP), so wie der Server es unter der Sperre tut.
pub fn call(store: &Store, name: &str, args: Value) -> ToolResult {
    use weile_mcp::{people, tasks, tools};
    let tz = jiff::tz::TimeZone::get(TZ).unwrap();
    let a = args;
    match name {
        "search_notes" => tools::search(store, serde_json::from_value(a).unwrap()),
        "list_notes" => tools::list_notes(store, serde_json::from_value(a).unwrap(), &tz),
        "list_topics" => tools::list_topics(store, serde_json::from_value(a).unwrap()),
        "list_tasks" => tasks::list_tasks(store, serde_json::from_value(a).unwrap(), &tz, END),
        "list_tags" => tasks::list_tags(store, serde_json::from_value(a).unwrap()),
        "read_note" => tools::read_note(store, serde_json::from_value(a).unwrap(), &tz),
        "note_history" => tools::history(store, serde_json::from_value(a).unwrap()),
        "context_around" => tools::context_around(store, serde_json::from_value(a).unwrap(), &tz),
        "search_people" => people::search_people(store, serde_json::from_value(a).unwrap(), true),
        "read_person" => people::read_person(store, serde_json::from_value(a).unwrap(), true, &tz),
        _ => panic!("unbekanntes Werkzeug {name}"),
    }
}

/// Median und Maximum von `reps` Läufen.
pub fn time(reps: usize, mut f: impl FnMut()) -> (Duration, Duration) {
    let mut v: Vec<Duration> = (0..reps.max(1))
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    v.sort();
    (v[v.len() / 2], v[v.len() - 1])
}

/// Argumente gekürzt für eine Tabellenzeile.
pub fn short(args: &Value) -> String {
    let a = args.to_string();
    match a.char_indices().nth(57) {
        Some((i, _)) if a.chars().count() > 60 => format!("{}…", &a[..i]),
        _ => a,
    }
}
