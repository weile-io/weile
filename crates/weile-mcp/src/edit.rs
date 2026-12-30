//! Bestehende Dokumente ändern: Aufgaben (Phase, Fälligkeit), Text anhängen, einzelne Blöcke
//! ersetzen, einfügen oder löschen, Titel, Art (Notiz/Thema) und Ankerzeit; in den Papierkorb.
//!
//! Nur mit eigener Freigabe (`allow_edit`, für den Papierkorb `allow_trash`). Ein Dokument, das der Nutzer gerade in Weile offen
//! hat, bleibt unberührt: Der Editor hält den ganzen Stand und würde die Änderung des Agenten
//! beim nächsten Speichern überschreiben. Ob es offen ist, weiß nur die App (`is_open`).
//!
//! Alle Änderungen laufen über `Store::as_agent`: eigene Fassungen in der Historie (lassen sich
//! also zurücksetzen) und `agent_changed_at` am Dokument.

use jiff::tz::TimeZone;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use weile_core::blocks::TaskStatus;
use weile_core::{Block, DocumentKind, DocumentMeta, DueInput, Store};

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

pub(crate) const CANVAS: &str =
    "This document is a canvas (cards and arrows). Agents can read it and \
     change its title or anchor time, but not its cards, and it cannot become a note or topic.";

/// Sichtbar (nicht privat, nicht im Papierkorb) und nicht in der App geöffnet.
pub(crate) fn editable(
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

/// Wie [`editable`], für Änderungen am Text. Karten und Pfeile eines Canvas sind keine Absätze: Dort
/// ändert ein Agent nur Titel und Zeitpunkt.
pub(crate) fn text_editable(
    store: &Store,
    id: &str,
    is_open: &dyn Fn(&str) -> bool,
) -> Result<DocumentMeta, String> {
    let meta = editable(store, id, is_open)?;
    if meta.kind == DocumentKind::Canvas {
        return Err(CANVAS.into());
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
        format!("Updated:\n{}", task_line(store, &task, now)),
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
    let meta = text_editable(store, &a.id, is_open)?;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NewKind {
    /// A note, pinned to a point in time.
    Note,
    /// A topic, without a point in time.
    Topic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BlockAction {
    /// Replace the block (with its nested blocks) by `text`.
    Replace,
    /// Insert `text` after the block (without `block_id`: at the end).
    InsertAfter,
    /// Insert `text` before the block (without `block_id`: at the start).
    InsertBefore,
    /// Remove the block with its nested blocks.
    Delete,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct BlockChange {
    /// `replace`, `insert_after`, `insert_before` or `delete`.
    pub action: BlockAction,
    /// ID of the block, from `read_note` with `block_ids: true` (the `{#ID}` at the start of a
    /// line). Optional only for `insert_after` (end) and `insert_before` (start).
    pub block_id: Option<String>,
    /// For `replace` and the inserts: simple Markdown as in `create_note`; may become several
    /// blocks.
    pub text: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct EditNoteArgs {
    /// ID of the note or topic.
    pub id: String,
    /// New title.
    pub title: Option<String>,
    /// `note` (with a point in time) or `topic` (without). Converting keeps the anchor time.
    pub kind: Option<NewKind>,
    /// New anchor time of a note, ISO 8601; without an offset, the local time zone applies.
    pub anchor_time: Option<String>,
    /// Changes to blocks, applied in this order and saved as one new version.
    pub changes: Option<Vec<BlockChange>>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct TrashArgs {
    /// ID of the note or topic.
    pub id: String,
}

/// Indizes vom Wurzel- bis zum gesuchten Block.
pub(crate) fn path_of(blocks: &[Block], id: &str) -> Option<Vec<usize>> {
    for (i, b) in blocks.iter().enumerate() {
        if b.id == id {
            return Some(vec![i]);
        }
        if let Some(mut rest) = path_of(&b.children, id) {
            rest.insert(0, i);
            return Some(rest);
        }
    }
    None
}

/// Die Liste, in der der Block mit dem Pfad `path` steht.
pub(crate) fn siblings<'a>(blocks: &'a mut Vec<Block>, path: &[usize]) -> &'a mut Vec<Block> {
    let mut list = blocks;
    for &i in &path[..path.len() - 1] {
        list = &mut list[i].children;
    }
    list
}

/// Wendet die Änderungen auf `blocks` an; zählt ersetzte, eingefügte und gelöschte Blöcke.
fn apply_changes(
    store: &Store,
    blocks: &mut Vec<Block>,
    changes: &[BlockChange],
) -> Result<(usize, usize, usize), String> {
    let (mut replaced, mut inserted, mut deleted) = (0, 0, 0);
    for (n, c) in changes.iter().enumerate() {
        let step = n + 1;
        let new_blocks = match c.action {
            BlockAction::Delete => {
                if c.text.is_some() {
                    return Err(format!("Change {step}: `delete` takes no `text`."));
                }
                Vec::new()
            }
            _ => {
                let text = c.text.as_deref().unwrap_or("");
                let added = import(store, text);
                if added.is_empty() {
                    return Err(format!(
                        "Change {step}: give a non-empty `text` (to remove a block, use `delete`)."
                    ));
                }
                added
            }
        };
        let count = new_blocks.len();
        let Some(id) = c.block_id.as_deref() else {
            match c.action {
                BlockAction::InsertAfter => blocks.extend(new_blocks),
                BlockAction::InsertBefore => {
                    blocks.splice(0..0, new_blocks);
                }
                _ => return Err(format!("Change {step}: `block_id` is missing.")),
            }
            inserted += count;
            continue;
        };
        let path = path_of(blocks, id).ok_or_else(|| {
            format!(
                "Change {step}: no block `{id}` in this document. Read it again with \
                 `read_note` and `block_ids: true`."
            )
        })?;
        let i = *path.last().expect("Pfad");
        let list = siblings(blocks, &path);
        match c.action {
            BlockAction::Replace => {
                list.splice(i..=i, new_blocks);
                replaced += 1;
            }
            BlockAction::InsertAfter => {
                list.splice(i + 1..i + 1, new_blocks);
                inserted += count;
            }
            BlockAction::InsertBefore => {
                list.splice(i..i, new_blocks);
                inserted += count;
            }
            BlockAction::Delete => {
                list.remove(i);
                deleted += 1;
            }
        }
    }
    Ok((replaced, inserted, deleted))
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

pub fn edit_note(
    store: &mut Store,
    a: EditNoteArgs,
    is_open: &dyn Fn(&str) -> bool,
    tz: &TimeZone,
    now: i64,
) -> Result<(String, String), String> {
    let changes = a.changes.unwrap_or_default();
    if a.title.is_none() && a.kind.is_none() && a.anchor_time.is_none() && changes.is_empty() {
        return Err("Give `title`, `kind`, `anchor_time` or `changes`.".into());
    }
    let title_new = a.title.as_deref().map(str::trim);
    if title_new == Some("") {
        return Err("The title must not be empty.".into());
    }
    let meta = if changes.is_empty() && a.kind.is_none() {
        editable(store, &a.id, is_open)?
    } else {
        text_editable(store, &a.id, is_open)?
    };
    let kind = a.kind.map(|k| match k {
        NewKind::Note => DocumentKind::Note,
        NewKind::Topic => DocumentKind::Topic,
    });
    let anchor = a
        .anchor_time
        .as_deref()
        .map(|s| time::parse(s, tz, false))
        .transpose()?;
    if anchor.is_some() && kind.unwrap_or(meta.kind) == DocumentKind::Topic {
        return Err("Topics have no anchor time. Convert it with `kind: \"note\"` first.".into());
    }
    // Erst alles im Speicher prüfen, dann schreiben.
    let mut blocks = store.get_document(&a.id).map_err(err)?.blocks;
    let counts = apply_changes(store, &mut blocks, &changes)?;
    let tz_name = tz.iana_name().unwrap_or("UTC").to_string();
    store
        .as_agent(|s| {
            if !changes.is_empty() {
                s.save_document(&a.id, &blocks, now)?;
            }
            if let Some(t) = title_new {
                s.set_title(&a.id, t, now)?;
            }
            if let Some(k) = kind {
                s.set_kind(&a.id, k, now)?;
            }
            if let Some(at) = anchor {
                s.set_anchor(&a.id, at, &tz_name, now)?;
            }
            Ok(())
        })
        .map_err(err)?;
    let after = store.get_meta(&a.id).map_err(err)?;
    let mut done = Vec::new();
    let (replaced, inserted, deleted) = counts;
    if replaced > 0 {
        done.push(format!("replaced {}", plural(replaced, "block")));
    }
    if inserted > 0 {
        done.push(format!("inserted {}", plural(inserted, "block")));
    }
    if deleted > 0 {
        done.push(format!("deleted {}", plural(deleted, "block")));
    }
    if title_new.is_some() {
        done.push("title".into());
    }
    if kind.is_some() {
        done.push(match after.kind {
            DocumentKind::Topic => "now a topic".into(),
            DocumentKind::Note | DocumentKind::Canvas => "now a note".into(),
        });
    }
    if anchor.is_some() {
        done.push(format!(
            "anchor time {}",
            time::format(after.anchor_at, &after.anchor_tz)
        ));
    }
    Ok((
        format!(
            "Changed **{}** · id: `{}`: {}. The previous state stays in the history.",
            title(&after),
            after.id,
            done.join(", ")
        ),
        a.id,
    ))
}

pub fn move_to_trash(
    store: &mut Store,
    a: TrashArgs,
    is_open: &dyn Fn(&str) -> bool,
    now: i64,
) -> Result<(String, String), String> {
    let meta = editable(store, &a.id, is_open)?;
    store.as_agent(|s| s.trash(&a.id, now)).map_err(err)?;
    Ok((
        format!(
            "Moved **{}** · id: `{}` to the trash. The user can restore it in Weile; agents \
             cannot see it any more.",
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
    fn a_canvas_takes_a_title_but_no_text() {
        let mut s = Store::open_in_memory().unwrap();
        let id = s.create_canvas(T0, "Europe/Berlin", None).unwrap().id;
        let mut edit = |v: serde_json::Value| {
            let mut v = v;
            v["id"] = json!(id);
            let a = serde_json::from_value(v).unwrap();
            edit_note(&mut s, a, &closed, &tz(), T0 + S).map(|_| ())
        };
        edit(json!({ "title": "Sommerfest" })).unwrap();
        let text = json!({ "changes": [{ "action": "insert_after", "text": "x" }] });
        for refused in [text, json!({ "title": "Weg", "kind": "note" })] {
            assert_eq!(edit(refused).unwrap_err(), CANVAS);
        }
        let append = AppendArgs {
            id: id.clone(),
            text: "x".into(),
        };
        assert_eq!(
            append_to_note(&mut s, append, &closed, T0 + S).unwrap_err(),
            CANVAS
        );
        let doc = s.get_document(&id).unwrap();
        assert_eq!(
            (doc.meta.title.as_str(), doc.blocks.len()),
            ("Sommerfest", 0)
        );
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

    fn para(id: &str, text: &str, children: Vec<Block>) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(json!([{ "type": "text", "text": text, "styles": {} }])),
            children,
        }
    }

    fn text_of(b: &Block) -> String {
        b.content.as_ref().unwrap()[0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string()
    }

    /// Dokument mit „Planung“: a, b (mit Kind b1), c.
    fn tree() -> (Store, String) {
        let mut s = Store::open_in_memory().unwrap();
        let m = s.create_document(T0, "Europe/Berlin", Some(T0)).unwrap();
        s.set_title(&m.id, "Planung", T0).unwrap();
        let blocks = vec![
            para("a", "Erstens", vec![]),
            para("b", "Zweitens", vec![para("b1", "Unterpunkt", vec![])]),
            para("c", "Drittens", vec![]),
        ];
        s.save_document(&m.id, &blocks, T0).unwrap();
        (s, m.id)
    }

    fn change(action: &str, block: Option<&str>, text: Option<&str>) -> BlockChange {
        serde_json::from_value(json!({ "action": action, "block_id": block, "text": text }))
            .unwrap()
    }

    fn edit(id: &str, v: serde_json::Value) -> EditNoteArgs {
        let mut v = v;
        v["id"] = json!(id);
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn edit_note_replaces_inserts_and_deletes_blocks_as_one_agent_version() {
        let (mut s, doc) = tree();
        let a = EditNoteArgs {
            id: doc.clone(),
            title: None,
            kind: None,
            anchor_time: None,
            changes: Some(vec![
                change("replace", Some("a"), Some("Erstens, neu #verein")),
                change("delete", Some("b1"), None),
                change("insert_after", Some("b"), Some("- [ ] Halle buchen")),
                change("insert_before", None, Some("# Oben")),
                change("insert_after", None, Some("Ende")),
                change("delete", Some("c"), None),
            ]),
        };
        let (out, id) = edit_note(&mut s, a, &closed, &tz(), T0 + S).unwrap();
        assert_eq!(id, doc);
        assert!(
            out.contains("replaced 1 block, inserted 3 blocks, deleted 2 blocks"),
            "{out}"
        );
        let d = s.get_document(&doc).unwrap();
        let kinds: Vec<(&str, String)> = d
            .blocks
            .iter()
            .map(|b| (b.kind.as_str(), text_of(b)))
            .collect();
        assert_eq!(kinds.len(), 5, "{kinds:?}");
        assert_eq!(kinds[0].0, "heading");
        assert_eq!(kinds[1].1, "Erstens, neu ");
        assert_eq!((kinds[2].0, kinds[2].1.as_str()), ("paragraph", "Zweitens"));
        assert!(d.blocks[2].children.is_empty());
        assert_eq!(kinds[3].0, "checkListItem");
        assert_eq!(kinds[4].1, "Ende");
        // Unveränderte Blöcke behalten ihre ID (Historie je Block).
        assert_eq!(d.blocks[2].id, "b");
        assert!(d.meta.tags.contains(&"verein".to_string()));
        assert_eq!(d.meta.agent_changed_at, Some(T0 + S));
        // Der alte Stand ist in der Historie.
        let before = s.document_at(&doc, T0).unwrap();
        assert_eq!(before.len(), 3);
        assert_eq!(before[1].children[0].id, "b1");
    }

    #[test]
    fn edit_note_writes_markdown_tables_as_table_blocks() {
        let (mut s, doc) = tree();
        let md = "| Wer | Was |\n| --- | --- |\n| Anna | Halle #verein |";
        let a = EditNoteArgs {
            id: doc.clone(),
            title: None,
            kind: None,
            anchor_time: None,
            changes: Some(vec![change("replace", Some("a"), Some(md))]),
        };
        edit_note(&mut s, a, &closed, &tz(), T0 + S).unwrap();
        let d = s.get_document(&doc).unwrap();
        assert_eq!(d.blocks[0].kind, "table");
        // Tags in Zellen zählen wie überall sonst, und die Suche findet Zelltext.
        assert!(d.meta.tags.contains(&"verein".to_string()));
        assert!(!s.search("Halle", 10).unwrap().is_empty());
        // Beim Lesen erscheint die Tabelle wieder als Markdown-Tabelle.
        let names = crate::markdown::Names {
            document: &|_| None,
            person: &|_| None,
        };
        assert!(crate::markdown::to_markdown(&d.blocks, &names).starts_with(md));
    }

    #[test]
    fn edit_note_checks_everything_before_writing() {
        let (mut s, doc) = tree();
        let a = EditNoteArgs {
            id: doc.clone(),
            title: Some("Neu".into()),
            kind: None,
            anchor_time: None,
            changes: Some(vec![
                change("delete", Some("a"), None),
                change("replace", Some("fehlt"), Some("x")),
            ]),
        };
        let e = edit_note(&mut s, a, &closed, &tz(), T0 + S).unwrap_err();
        assert!(e.starts_with("Change 2: no block `fehlt`"), "{e}");
        let d = s.get_document(&doc).unwrap();
        assert_eq!(d.blocks.len(), 3);
        assert_eq!(d.meta.title, "Planung");
        for (v, want) in [
            (json!({}), "Give `title`"),
            (json!({ "title": "  " }), "The title must not be empty"),
            (
                json!({ "changes": [{ "action": "replace", "block_id": "a", "text": " " }] }),
                "Change 1: give a non-empty `text`",
            ),
            (
                json!({ "changes": [{ "action": "replace" , "text": "x"}] }),
                "Change 1: `block_id` is missing",
            ),
            (
                json!({ "changes": [{ "action": "delete", "block_id": "a", "text": "x" }] }),
                "Change 1: `delete` takes no `text`",
            ),
            (
                json!({ "kind": "topic", "anchor_time": "2026-12-01T10:00" }),
                "Topics have no anchor time",
            ),
        ] {
            let e = edit_note(&mut s, edit(&doc, v), &closed, &tz(), T0 + S).unwrap_err();
            assert!(e.starts_with(want), "{e}");
        }
        let open = |id: &str| id == doc;
        let e = edit_note(
            &mut s,
            edit(&doc, json!({ "title": "X" })),
            &open,
            &tz(),
            T0,
        )
        .unwrap_err();
        assert_eq!(e, OPEN_IN_APP);
    }

    #[test]
    fn edit_note_sets_title_kind_and_anchor_time() {
        let (mut s, doc) = tree();
        let (out, _) = edit_note(
            &mut s,
            edit(
                &doc,
                json!({ "title": " Planung 2027 ", "anchor_time": "2026-12-01T10:00" }),
            ),
            &closed,
            &tz(),
            T0 + S,
        )
        .unwrap();
        assert!(out.contains("title, anchor time 2026-12-01 10:00"), "{out}");
        let m = s.get_meta(&doc).unwrap();
        assert_eq!(m.title, "Planung 2027");
        assert_eq!(m.anchor_tz, "Europe/Berlin");
        assert_eq!(m.agent_changed_at, Some(T0 + S));
        let (out, _) = edit_note(
            &mut s,
            edit(&doc, json!({ "kind": "topic" })),
            &closed,
            &tz(),
            T0 + 2 * S,
        )
        .unwrap();
        assert!(out.contains("now a topic"), "{out}");
        assert_eq!(s.get_meta(&doc).unwrap().kind, DocumentKind::Topic);
        // Zurück zur Notiz und gleich eine Zeit: geht in einem Aufruf.
        edit_note(
            &mut s,
            edit(
                &doc,
                json!({ "kind": "note", "anchor_time": "2026-12-02T09:00" }),
            ),
            &closed,
            &tz(),
            T0 + 3 * S,
        )
        .unwrap();
        assert_eq!(s.get_meta(&doc).unwrap().kind, DocumentKind::Note);
    }

    #[test]
    fn move_to_trash_hides_the_document_and_is_reversible() {
        let (mut s, doc) = tree();
        let open = |id: &str| id == doc;
        assert_eq!(
            move_to_trash(&mut s, TrashArgs { id: doc.clone() }, &open, T0).unwrap_err(),
            OPEN_IN_APP
        );
        let (out, _) =
            move_to_trash(&mut s, TrashArgs { id: doc.clone() }, &closed, T0 + S).unwrap();
        assert!(out.starts_with("Moved **Planung**"), "{out}");
        let m = s.get_meta(&doc).unwrap();
        assert_eq!(m.deleted_at, Some(T0 + S));
        assert_eq!(m.agent_changed_at, Some(T0 + S));
        // Im Papierkorb ist es für Agenten nicht mehr da.
        assert_eq!(
            move_to_trash(&mut s, TrashArgs { id: doc.clone() }, &closed, T0 + 2 * S).unwrap_err(),
            format!("Not found: {doc}")
        );
        s.restore(&doc, T0 + 3 * S).unwrap();
        assert_eq!(s.get_document(&doc).unwrap().blocks.len(), 3);
    }
}
