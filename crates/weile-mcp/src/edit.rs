//! Bestehende Dokumente ändern: Aufgaben (Phase, Fälligkeit) und Text am Ende anhängen.
//!
//! Nur mit eigener Freigabe (`allow_edit`). Ein Dokument, das der Nutzer gerade in Weile offen
//! hat, bleibt unberührt: Der Editor hält den ganzen Stand und würde die Änderung des Agenten
//! beim nächsten Speichern überschreiben. Ob es offen ist, weiß nur die App (`is_open`).
//!
//! Alle Änderungen laufen über `Store::as_agent`: eigene Fassungen in der Historie (lassen sich
//! also zurücksetzen) und `agent_changed_at` am Dokument.

use jiff::tz::TimeZone;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use weile_core::blocks::TaskStatus;
use weile_core::{DocumentMeta, DueInput, Store};

use crate::tasks::task_line;
use crate::time;
use crate::tools::{err, import, title, visible_meta};

pub const OPEN_IN_APP: &str = "The user has this document open in Weile. While it is open, it \
cannot be changed by an agent (the editor would overwrite the change). Ask the user to close it, \
then try again.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NewPhase {
    Open,
    InProgress,
    /// Waiting for someone or something.
    Waiting,
    Done,
    Archived,
}

impl NewPhase {
    fn status(self) -> TaskStatus {
        match self {
            NewPhase::Open => TaskStatus::Open,
            NewPhase::InProgress => TaskStatus::InProgress,
            NewPhase::Waiting => TaskStatus::Pending,
            NewPhase::Done => TaskStatus::Closed,
            NewPhase::Archived => TaskStatus::Archived,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct UpdateTaskArgs {
    /// ID of the document that contains the task (`id` in `list_tasks`).
    pub document_id: String,
    /// ID of the task (`task` in `list_tasks`).
    pub task_id: String,
    /// New phase: `open`, `in_progress`, `waiting`, `done` or `archived`.
    pub phase: Option<NewPhase>,
    /// New due date, ISO 8601. A plain date (`2026-12-20`) means all day, a date with a time
    /// (`2026-12-20T09:00`) that time; without an offset, the local time zone applies.
    pub due: Option<String>,
    /// `true` removes the due date.
    pub clear_due: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct AppendArgs {
    /// ID of the note or topic.
    pub id: String,
    /// Text to append at the end, as simple Markdown (same format as in `create_note`;
    /// `- [ ] …` adds a task).
    pub text: String,
}

/// Sichtbar (nicht privat, nicht im Papierkorb) und nicht in der App geöffnet.
fn editable(
    store: &Store,
    id: &str,
    is_open: &dyn Fn(&str) -> bool,
) -> Result<DocumentMeta, String> {
    let meta = visible_meta(store, id)?;
    if is_open(id) {
        return Err(OPEN_IN_APP.into());
    }
    Ok(meta)
}

/// Fälligkeit aus ISO 8601; ein reines Datum ist ganztägig.
fn parse_due(s: &str, tz: &TimeZone) -> Result<DueInput, String> {
    let s = s.trim();
    let all_day = s.len() == 10 && !s.contains(['T', ' ']);
    Ok(DueInput {
        at: time::parse(s, tz, false)?,
        all_day,
        tz: tz.iana_name().unwrap_or("UTC").to_string(),
    })
}

pub fn update_task(
    store: &mut Store,
    a: UpdateTaskArgs,
    is_open: &dyn Fn(&str) -> bool,
    tz: &TimeZone,
    now: i64,
) -> Result<(String, String), String> {
    let clear = a.clear_due.unwrap_or(false);
    if a.phase.is_none() && a.due.is_none() && !clear {
        return Err("Give `phase`, `due` or `clear_due`.".into());
    }
    if clear && a.due.is_some() {
        return Err("Give either `due` or `clear_due`, not both.".into());
    }
    let due = a.due.as_deref().map(|s| parse_due(s, tz)).transpose()?;
    editable(store, &a.document_id, is_open)?;
    // Gibt es die Aufgabe? (Sonst wäre die Fehlermeldung aus dem Kern weniger klar.)
    store.get_task(&a.document_id, &a.task_id).map_err(|_| {
        format!(
            "Not found: task {} in document {}",
            a.task_id, a.document_id
        )
    })?;
    store
        .as_agent(|s| {
            if let Some(p) = a.phase {
                s.set_task_status(&a.document_id, &a.task_id, p.status(), now)?;
            }
            if let Some(d) = &due {
                s.set_task_due(&a.document_id, &a.task_id, Some(d), now)?;
            }
            if clear {
                s.set_task_due(&a.document_id, &a.task_id, None, now)?;
            }
            Ok(())
        })
        .map_err(err)?;
    let task = store.get_task(&a.document_id, &a.task_id).map_err(err)?;
    Ok((
        format!("Updated:\n{}", task_line(&task, now)),
        a.document_id,
    ))
}

pub fn append_to_note(
    store: &mut Store,
    a: AppendArgs,
    is_open: &dyn Fn(&str) -> bool,
    now: i64,
) -> Result<(String, String), String> {
    if a.text.trim().is_empty() {
        return Err("Give a text to append.".into());
    }
    let meta = editable(store, &a.id, is_open)?;
    let added = import(store, &a.text);
    if added.is_empty() {
        return Err("Nothing to append.".into());
    }
    let n = added.len();
    let mut doc = store.get_document(&a.id).map_err(err)?;
    doc.blocks.extend(added);
    store
        .as_agent(|s| s.save_document(&a.id, &doc.blocks, now))
        .map_err(err)?;
    Ok((
        format!(
            "Appended {n} block{} to **{}** · id: `{}`. The previous state stays in the history.",
            if n == 1 { "" } else { "s" },
            title(&meta),
            meta.id
        ),
        a.id,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use weile_core::Block;

    const T0: i64 = 1_796_823_000_000; // 2026-12-09 14:30 Europe/Berlin
    const S: i64 = 1_000;

    fn tz() -> TimeZone {
        TimeZone::get("Europe/Berlin").unwrap()
    }

    fn closed(_: &str) -> bool {
        false
    }

    fn task(id: &str, text: &str) -> Block {
        Block {
            id: id.into(),
            kind: "checkListItem".into(),
            props: json!({ "checked": false }),
            content: Some(json!([{ "type": "text", "text": text, "styles": {} }])),
            children: vec![],
        }
    }

    fn sample(tags: &[&str]) -> (Store, String) {
        let mut s = Store::open_in_memory().unwrap();
        let m = s.create_document(T0, "Europe/Berlin", Some(T0)).unwrap();
        s.set_title(&m.id, "Planung", T0).unwrap();
        let mut blocks = vec![task("t1", "Preise besorgen")];
        for t in tags {
            blocks.push(Block {
                id: format!("tag-{t}"),
                kind: "paragraph".into(),
                props: json!({}),
                content: Some(json!([{ "type": "tag", "props": { "name": t } }])),
                children: vec![],
            });
        }
        s.save_document(&m.id, &blocks, T0).unwrap();
        (s, m.id)
    }

    fn args(doc: &str, v: serde_json::Value) -> UpdateTaskArgs {
        let mut v = v;
        v["document_id"] = json!(doc);
        v["task_id"] = json!("t1");
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn sets_phase_and_due_date_as_agent() {
        let (mut s, doc) = sample(&[]);
        let (out, id) = update_task(
            &mut s,
            args(&doc, json!({ "phase": "waiting", "due": "2026-12-20" })),
            &closed,
            &tz(),
            T0 + S,
        )
        .unwrap();
        assert_eq!(id, doc);
        assert!(
            out.contains("Preise besorgen · waiting · due 2026-12-20 (Sun)"),
            "{out}"
        );
        let t = s.get_task(&doc, "t1").unwrap();
        assert_eq!(t.status, TaskStatus::Pending);
        assert!(t.due_all_day);
        assert_eq!(s.get_meta(&doc).unwrap().agent_changed_at, Some(T0 + S));
        assert!(
            s.block_history(&doc, "t1")
                .unwrap()
                .last()
                .unwrap()
                .by_agent
        );

        let (out, _) = update_task(
            &mut s,
            args(&doc, json!({ "phase": "done", "clear_due": true })),
            &closed,
            &tz(),
            T0 + 2 * S,
        )
        .unwrap();
        assert!(
            out.contains("- [x] Preise besorgen · done · in **Planung**"),
            "{out}"
        );
        let t = s.get_task(&doc, "t1").unwrap();
        assert!(t.checked);
        assert_eq!(t.due_at, None);
    }

    #[test]
    fn refuses_open_private_unknown_and_empty_requests() {
        let (mut s, doc) = sample(&[]);
        let open = |id: &str| id == doc;
        let r = update_task(
            &mut s,
            args(&doc, json!({ "phase": "done" })),
            &open,
            &tz(),
            T0,
        );
        assert_eq!(r.unwrap_err(), OPEN_IN_APP);
        let r = append_to_note(
            &mut s,
            AppendArgs {
                id: doc.clone(),
                text: "mehr".into(),
            },
            &open,
            T0,
        );
        assert_eq!(r.unwrap_err(), OPEN_IN_APP);
        assert_eq!(s.get_meta(&doc).unwrap().agent_changed_at, None);

        let r = update_task(&mut s, args(&doc, json!({})), &closed, &tz(), T0);
        assert!(r.unwrap_err().starts_with("Give `phase`"));
        let r = update_task(
            &mut s,
            args(&doc, json!({ "due": "2026-12-20", "clear_due": true })),
            &closed,
            &tz(),
            T0,
        );
        assert!(r.unwrap_err().contains("not both"));
        let mut a = args(&doc, json!({ "phase": "done" }));
        a.task_id = "nope".into();
        let r = update_task(&mut s, a, &closed, &tz(), T0);
        assert!(r.unwrap_err().starts_with("Not found: task nope"));

        let (mut s, doc) = sample(&["privat"]);
        let r = update_task(
            &mut s,
            args(&doc, json!({ "phase": "done" })),
            &closed,
            &tz(),
            T0,
        );
        assert_eq!(r.unwrap_err(), format!("Not found: {doc}"));
        assert!(!s.get_task(&doc, "t1").unwrap().checked);
    }

    #[test]
    fn appends_markdown_at_the_end() {
        let (mut s, doc) = sample(&[]);
        let (out, _) = append_to_note(
            &mut s,
            AppendArgs {
                id: doc.clone(),
                text: "## Nachtrag\n- [ ] Halle buchen #verein".into(),
            },
            &closed,
            T0 + S,
        )
        .unwrap();
        assert!(out.starts_with("Appended 2 blocks to **Planung**"), "{out}");
        let d = s.get_document(&doc).unwrap();
        let kinds: Vec<&str> = d.blocks.iter().map(|b| b.kind.as_str()).collect();
        assert_eq!(kinds, ["checkListItem", "heading", "checkListItem"]);
        assert_eq!(d.blocks[0].id, "t1");
        assert!(d.meta.tags.contains(&"verein".to_string()));
        assert_eq!(d.meta.agent_changed_at, Some(T0 + S));
        // Der Stand davor ist in der Historie.
        assert_eq!(s.document_at(&doc, T0).unwrap().len(), 1);
        assert!(append_to_note(
            &mut s,
            AppendArgs {
                id: doc,
                text: "  ".into()
            },
            &closed,
            T0
        )
        .is_err());
    }
}
