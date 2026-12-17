//! Aufgaben und Tags für Agenten (nur lesen).
//!
//! Aufgaben stehen als Checklisten-Punkte in Notizen und Themen; Phase (Kanban) und Fälligkeit
//! kommen aus `weile-core`. Private (`#privat`) und gelöschte Dokumente bleiben unsichtbar, wie
//! überall im MCP-Server.

use std::collections::BTreeMap;

use jiff::tz::TimeZone;
use jiff::Timestamp;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use weile_core::blocks::TaskStatus;
use weile_core::{Store, Task};

use crate::time;
use crate::tools::{err, is_private, title, when, ToolResult, PRIVATE_TAGS};

/// So viele erledigte bzw. archivierte Aufgaben werden höchstens geladen.
const DONE_LOAD: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Everything not done yet: open, in progress and waiting (default).
    #[default]
    Active,
    Open,
    InProgress,
    /// Waiting for someone or something.
    Waiting,
    Done,
    Archived,
}

impl Phase {
    fn matches(self, s: TaskStatus) -> bool {
        match self {
            Phase::Active => matches!(
                s,
                TaskStatus::Open | TaskStatus::InProgress | TaskStatus::Pending
            ),
            Phase::Open => s == TaskStatus::Open,
            Phase::InProgress => s == TaskStatus::InProgress,
            Phase::Waiting => s == TaskStatus::Pending,
            Phase::Done => s == TaskStatus::Closed,
            Phase::Archived => s == TaskStatus::Archived,
        }
    }
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct TasksArgs {
    /// Which tasks: `active` (default: open, in progress and waiting), `open`, `in_progress`,
    /// `waiting`, `done` or `archived`.
    pub phase: Option<Phase>,
    /// Only tasks due before this point in time, ISO 8601 (a plain date counts until the end of
    /// that day). Includes overdue tasks; tasks without a due date are left out.
    pub due_before: Option<String>,
    /// Only tasks whose text or document title contains this text (case-insensitive).
    pub query: Option<String>,
    /// Maximum number (default 50, at most 200).
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct TagsArgs {}

fn phase_name(s: TaskStatus) -> &'static str {
    match s {
        TaskStatus::Open => "open",
        TaskStatus::InProgress => "in progress",
        TaskStatus::Pending => "waiting",
        TaskStatus::Closed => "done",
        TaskStatus::Archived => "archived",
    }
}

/// Fälligkeit lesbar; ganztägig nur das Datum.
fn due_text(t: &Task, now: i64) -> String {
    let Some(at) = t.due_at else {
        return String::new();
    };
    let tz_name = &t.document.anchor_tz;
    let shown = if t.due_all_day {
        let tz = TimeZone::get(tz_name).unwrap_or_else(|_| time::local_tz());
        Timestamp::from_millisecond(at)
            .map(|ts| {
                ts.to_zoned_datetime(tz)
                    .strftime("%Y-%m-%d (%a)")
                    .to_string()
            })
            .unwrap_or_else(|_| at.to_string())
    } else {
        time::format(at, tz_name)
    };
    // Ganztägig ist eine Aufgabe erst am Folgetag überfällig.
    let end = if t.due_all_day { at + 86_400_000 } else { at };
    let overdue = !t.checked && end <= now;
    format!(
        " · due {shown}{}",
        if overdue { " **overdue**" } else { "" }
    )
}

pub(crate) fn task_line(t: &Task, now: i64) -> String {
    let check = if t.checked { "x" } else { " " };
    let text = if t.text.trim().is_empty() {
        "(empty)"
    } else {
        t.text.trim()
    };
    format!(
        "- [{check}] {text} · {}{} · in **{}** ({}) · id: `{}` · task: `{}`",
        phase_name(t.status),
        due_text(t, now),
        title(&t.document),
        when(&t.document),
        t.document_id,
        t.block_id
    )
}

pub fn list_tasks(store: &Store, a: TasksArgs, tz: &TimeZone, now: i64) -> ToolResult {
    let phase = a.phase.unwrap_or_default();
    let due_before = a
        .due_before
        .as_deref()
        .map(|s| time::parse(s, tz, true))
        .transpose()?;
    let q = a
        .query
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_lowercase();
    let limit = a.limit.unwrap_or(50).clamp(1, 200);

    let mut tasks = match phase {
        Phase::Archived => store.list_archived_tasks(DONE_LOAD),
        Phase::Done => store.list_tasks(true, DONE_LOAD),
        _ => store.list_tasks(false, 0),
    }
    .map_err(err)?;
    tasks.retain(|t| {
        phase.matches(t.status)
            && !is_private(&t.document)
            && due_before.is_none_or(|b| t.due_at.is_some_and(|d| d <= b))
            && (q.is_empty()
                || t.text.to_lowercase().contains(&q)
                || t.document.title.to_lowercase().contains(&q))
    });
    // Mit Fälligkeit zuerst (früheste oben), sonst in der Reihenfolge aus dem Store
    // (offene: nach Dokument und Position; erledigte: zuletzt abgehakt zuerst).
    if !matches!(phase, Phase::Done | Phase::Archived) {
        tasks.sort_by_key(|t| t.due_at.map_or((1, 0), |d| (0, d)));
    }
    let total = tasks.len();
    if total == 0 {
        return Ok("No matching tasks.".into());
    }
    let mut out: Vec<String> = tasks
        .iter()
        .take(limit)
        .map(|t| task_line(t, now))
        .collect();
    if total > limit {
        out.push(format!(
            "\n({limit} of {total} shown; narrow with `phase`, `due_before` or `query`.)"
        ));
    }
    Ok(out.join("\n"))
}

pub fn list_tags(store: &Store, _a: TagsArgs) -> ToolResult {
    let docs = store.list_all_documents().map_err(err)?;
    let mut counts: BTreeMap<String, (usize, i64)> = BTreeMap::new();
    for m in docs.iter().filter(|m| !is_private(m)) {
        for t in &m.tags {
            let e = counts.entry(t.clone()).or_insert((0, 0));
            e.0 += 1;
            e.1 = e.1.max(m.updated_at);
        }
    }
    // Die Privat-Tags selbst nicht nennen; Dokumente mit ihnen sind oben schon herausgefallen.
    for p in PRIVATE_TAGS {
        counts.remove(p);
    }
    if counts.is_empty() {
        return Ok("No tags.".into());
    }
    let mut list: Vec<(String, usize)> = counts.into_iter().map(|(t, (n, _))| (t, n)).collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Ok(list
        .into_iter()
        .map(|(t, n)| format!("- #{t} · {n} document{}", if n == 1 { "" } else { "s" }))
        .collect::<Vec<_>>()
        .join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use weile_core::Block;

    const H: i64 = 3_600_000;
    const T0: i64 = 1_796_823_000_000; // 2026-12-09 14:30 Europe/Berlin

    fn tz() -> TimeZone {
        TimeZone::get("Europe/Berlin").unwrap()
    }

    fn task(id: &str, text: &str, checked: bool, extra: Vec<serde_json::Value>) -> Block {
        let mut content = vec![json!({ "type": "text", "text": text, "styles": {} })];
        content.extend(extra);
        Block {
            id: id.into(),
            kind: "checkListItem".into(),
            props: json!({ "checked": checked }),
            content: Some(json!(content)),
            children: vec![],
        }
    }

    fn due(at: i64, all_day: bool) -> serde_json::Value {
        json!({ "type": "due", "props": { "at": at, "allDay": all_day, "tz": "Europe/Berlin" } })
    }

    fn status(s: &str) -> serde_json::Value {
        json!({ "type": "status", "props": { "value": s } })
    }

    fn tag(t: &str) -> serde_json::Value {
        json!({ "type": "tag", "props": { "name": t } })
    }

    fn doc(s: &mut Store, at: i64, title: &str, blocks: Vec<Block>) -> String {
        let m = s.create_document(at, "Europe/Berlin", Some(at)).unwrap();
        s.set_title(&m.id, title, at).unwrap();
        s.save_document(&m.id, &blocks, at).unwrap();
        m.id
    }

    fn sample() -> (Store, String) {
        let mut s = Store::open_in_memory().unwrap();
        let plan = doc(
            &mut s,
            T0,
            "Planung",
            vec![
                task("a", "Preise besorgen", false, vec![due(T0 - 24 * H, true)]),
                task("b", "Hallen anfragen", false, vec![status("inProgress")]),
                task(
                    "c",
                    "Rückmeldung Brauerei",
                    false,
                    vec![status("pending"), due(T0 + 48 * H, false)],
                ),
                task("d", "Plakat drucken", true, vec![tag("verein")]),
            ],
        );
        doc(
            &mut s,
            T0 + H,
            "Arzt",
            vec![task("p", "Befund abholen", false, vec![tag("privat")])],
        );
        (s, plan)
    }

    fn run(s: &Store, a: serde_json::Value) -> String {
        list_tasks(s, serde_json::from_value(a).unwrap(), &tz(), T0).unwrap()
    }

    #[test]
    fn active_tasks_with_phase_and_due_date_sorted_by_due() {
        let (s, plan) = sample();
        let out = run(&s, json!({}));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 3, "{out}");
        assert!(
            lines[0].starts_with("- [ ] Preise besorgen · open · due 2026-12-08 (Tue) **overdue**"),
            "{out}"
        );
        assert!(
            lines[1].contains("Rückmeldung Brauerei · waiting · due 2026-12-11 14:30"),
            "{out}"
        );
        assert!(!lines[1].contains("overdue"));
        assert!(
            lines[2].starts_with("- [ ] Hallen anfragen · in progress · in **Planung**"),
            "{out}"
        );
        assert!(lines[2].ends_with(&format!("id: `{plan}` · task: `b`")));
        assert!(!out.contains("Befund"), "private task leaked: {out}");
        assert!(!out.contains("Plakat"));
    }

    #[test]
    fn filters_by_phase_due_date_and_text() {
        let (s, _) = sample();
        assert!(run(&s, json!({ "phase": "waiting" })).contains("Rückmeldung"));
        assert_eq!(run(&s, json!({ "phase": "waiting" })).lines().count(), 1);
        let done = run(&s, json!({ "phase": "done" }));
        assert!(
            done.starts_with("- [x] Plakat drucken #verein · done"),
            "{done}"
        );
        assert_eq!(
            run(&s, json!({ "phase": "archived" })),
            "No matching tasks."
        );
        let due = run(&s, json!({ "due_before": "2026-12-10" }));
        assert_eq!(due.lines().count(), 1, "{due}");
        assert!(due.contains("Preise"));
        assert_eq!(run(&s, json!({ "query": "BRAUEREI" })).lines().count(), 1);
        assert_eq!(run(&s, json!({ "query": "planung" })).lines().count(), 3);
        assert!(run(&s, json!({ "limit": 1 })).contains("(1 of 3 shown"));
        let bad = list_tasks(
            &s,
            serde_json::from_value(json!({ "due_before": "soon" })).unwrap(),
            &tz(),
            T0,
        );
        assert!(bad.unwrap_err().starts_with("Time “soon” not understood"));
        assert!(serde_json::from_value::<TasksArgs>(json!({ "phase": "someday" })).is_err());
    }

    #[test]
    fn tags_are_counted_without_private_documents() {
        let (mut s, _) = sample();
        doc(
            &mut s,
            T0 + 2 * H,
            "Notiz",
            vec![task("x", "y", false, vec![tag("verein"), tag("idee")])],
        );
        let out = list_tags(&s, TagsArgs {}).unwrap();
        assert_eq!(out, "- #verein · 2 documents\n- #idee · 1 document");
        assert_eq!(
            list_tags(&Store::open_in_memory().unwrap(), TagsArgs {}).unwrap(),
            "No tags."
        );
    }
}
