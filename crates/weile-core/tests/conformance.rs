//! Spielt die gemeinsamen Szenarien aus `testdata/conformance.json` gegen den Kern durch. Dieselben
//! Szenarien laufen in `src/api/conformance.test.ts` gegen den In-Memory-Mock der Oberfläche:
//! So fällt auf, wenn der Mock anders sucht, sortiert oder filtert als die App.
//!
//! Die Schritte rufen den `Store` so auf wie die Tauri-Befehle in `src-tauri/src/lib.rs`.

use serde_json::{json, Value};
use std::collections::HashMap;
use weile_core::blocks::TaskEdit;
use weile_core::{Block, DocumentMeta, Store, TaskStatus};

const TZ: &str = "Europe/Berlin";
const START: i64 = 1_000_000_000_000;
/// Wie `DONE_TASKS_LIMIT` in `src-tauri`.
const DONE_LIMIT: usize = 500;

struct Run {
    store: Store,
    now: i64,
    ids: HashMap<String, String>,
    names: HashMap<String, String>,
}

impl Run {
    fn id(&self, step: &Value, key: &str) -> String {
        let name = step[key].as_str().unwrap();
        self.ids
            .get(name)
            .unwrap_or_else(|| panic!("unbekannter Name {name}"))
            .clone()
    }

    fn name(&self, id: &str) -> Value {
        json!(self.names.get(id).map_or(id, String::as_str))
    }

    fn names(&self, metas: &[DocumentMeta]) -> Value {
        Value::Array(metas.iter().map(|m| self.name(&m.id)).collect())
    }

    fn remember(&mut self, step: &Value, id: &str) {
        let name = step["as"].as_str().unwrap().to_string();
        self.ids.insert(name.clone(), id.to_string());
        self.names.insert(id.to_string(), name);
    }

    /// `"$name"` in Blöcken durch die ID ersetzen.
    fn resolve(&self, v: &Value) -> Value {
        match v {
            Value::String(s) if s.starts_with('$') => json!(self.ids[&s[1..]]),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.resolve(x)).collect()),
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, x)| (k.clone(), self.resolve(x)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    /// Führt einen Schritt aus; liefert das Ergebnis bei abfragenden Schritten.
    fn step(&mut self, step: &Value) -> Option<Value> {
        let s = &mut self.store;
        let now = self.now;
        let str_of = |k: &str| step[k].as_str().unwrap().to_string();
        match step["op"].as_str().unwrap() {
            "createDocument" => {
                let m = s
                    .create_document(now, TZ, step["anchorAt"].as_i64())
                    .unwrap();
                self.remember(step, &m.id);
            }
            "createTopic" => {
                let m = s.create_topic(now, TZ, &str_of("title")).unwrap();
                self.remember(step, &m.id);
            }
            "createCanvas" => {
                let m = s.create_canvas(now, TZ, None).unwrap();
                self.remember(step, &m.id);
            }
            "setTitle" => {
                let id = self.id(step, "doc");
                self.store.set_title(&id, &str_of("title"), now).unwrap();
            }
            "saveDocument" => {
                let id = self.id(step, "doc");
                let blocks: Vec<Block> =
                    serde_json::from_value(self.resolve(&step["blocks"])).unwrap();
                self.store.save_document(&id, &blocks, now).unwrap();
            }
            "trash" => {
                let id = self.id(step, "doc");
                self.store.trash(&id, now).unwrap();
            }
            "restore" => {
                let id = self.id(step, "doc");
                self.store.restore(&id, now).unwrap();
            }
            "setTaskStatus" => {
                let id = self.id(step, "doc");
                let status: TaskStatus = serde_json::from_value(step["status"].clone()).unwrap();
                self.store
                    .set_task_status(&id, &str_of("block"), status, now)
                    .unwrap();
            }
            "search" => {
                let hits = s.search(&str_of("query"), 100).unwrap();
                let metas: Vec<_> = hits.into_iter().map(|h| h.meta).collect();
                return Some(self.names(&metas));
            }
            "listDocuments" => {
                let docs = s
                    .list_documents(
                        step["from"].as_i64(),
                        step["to"].as_i64(),
                        step["tag"].as_str(),
                    )
                    .unwrap();
                return Some(self.names(&docs));
            }
            "allTags" => return Some(json!(s.all_tags().unwrap())),
            "listTasks" => {
                let include_done = step["includeDone"].as_bool().unwrap();
                let tasks = s.list_tasks(include_done, DONE_LIMIT).unwrap();
                let out = tasks.iter().map(|t| {
                    json!({"doc": self.name(&t.document_id), "block": t.block_id, "text": t.text,
                        "checked": t.checked, "status": t.status})
                });
                return Some(Value::Array(out.collect()));
            }
            "listTopics" => {
                let topics = s.list_topics().unwrap();
                let out = topics.iter().map(|t| {
                    json!({"doc": self.name(&t.meta.id), "mentions": t.mentions,
                        "lastMentionAt": t.last_mention_at})
                });
                return Some(Value::Array(out.collect()));
            }
            "listLinks" => {
                let links = s.list_links().unwrap();
                let out = links.iter().map(|l| {
                    json!({"doc": self.name(&l.document_id), "block": l.block_id, "url": l.url, "title": l.title,
                        "description": l.description, "tags": l.tags, "savedAt": l.saved_at})
                });
                return Some(Value::Array(out.collect()));
            }
            "linkCollection" => {
                let title = step["title"].as_str().unwrap();
                let topic = self.store.link_collection(now, TZ, title).unwrap();
                return Some(json!(self.name(&topic.id)));
            }
            "editLink" => {
                let edit = TaskEdit::Link {
                    link: serde_json::from_value(step["link"].clone()).unwrap(),
                };
                let (id, block) = (self.id(step, "doc"), step["block"].as_str().unwrap());
                self.store.edit_task(&id, block, &edit, now).unwrap();
            }
            "deleteLink" => {
                let (id, block) = (self.id(step, "doc"), step["block"].as_str().unwrap());
                self.store.delete_link(&id, block, now).unwrap();
            }
            "backlinks" => {
                let id = self.id(step, "doc");
                let docs = self.store.backlinks(&id).unwrap();
                return Some(self.names(&docs));
            }
            op => panic!("unbekannter Schritt {op}"),
        }
        None
    }
}

/// Werte in eine feste Reihenfolge bringen, für `expectSet`.
fn sorted(v: &Value) -> Vec<String> {
    let mut items: Vec<String> = v.as_array().unwrap().iter().map(Value::to_string).collect();
    items.sort();
    items
}

#[test]
fn shared_scenarios_match_the_core() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/conformance.json"
    );
    let file: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut failures = Vec::new();
    for scenario in file["scenarios"].as_array().unwrap() {
        let mut run = Run {
            store: Store::open_in_memory().unwrap(),
            now: START,
            ids: HashMap::new(),
            names: HashMap::new(),
        };
        for (i, step) in scenario["steps"].as_array().unwrap().iter().enumerate() {
            run.now += 1000;
            let Some(actual) = run.step(step) else {
                continue;
            };
            let ok = if let Some(expected) = step.get("expect") {
                &actual == expected
            } else if let Some(expected) = step.get("expectSet") {
                sorted(&actual) == sorted(expected)
            } else {
                panic!("Schritt ohne Erwartung: {step}");
            };
            if !ok {
                failures.push(format!(
                    "{} – Schritt {} ({}):\n  erwartet {}\n  erhalten {actual}",
                    scenario["name"].as_str().unwrap(),
                    i + 1,
                    step["op"],
                    step.get("expect").or(step.get("expectSet")).unwrap()
                ));
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}
