//! Reine Funktionen auf Blöcken: Abflachen, Zusammensetzen, Text/Links/Tags extrahieren.

use std::collections::{BTreeSet, HashMap};

use serde_json::Value;

use crate::model::{Block, FlatBlock, StructureNode};

/// Kanonisches JSON: `serde_json` (ohne `preserve_order`) sortiert Objektschlüssel,
/// gleiche Werte ergeben also denselben String.
pub fn canonical(value: &Value) -> String {
    serde_json::to_string(value).expect("JSON-Wert ist immer serialisierbar")
}

/// Zerlegt den Block-Baum in Inhalte (ohne Kinder) und eine reine ID-Struktur.
pub fn flatten(blocks: &[Block]) -> (Vec<FlatBlock>, Vec<StructureNode>) {
    let mut flat = Vec::new();
    let structure = flatten_into(blocks, &mut flat);
    (flat, structure)
}

fn flatten_into(blocks: &[Block], flat: &mut Vec<FlatBlock>) -> Vec<StructureNode> {
    blocks
        .iter()
        .map(|b| {
            flat.push(FlatBlock {
                id: b.id.clone(),
                kind: b.kind.clone(),
                props: canonical(&b.props),
                content: b.content.as_ref().map(canonical),
            });
            StructureNode {
                id: b.id.clone(),
                children: flatten_into(&b.children, flat),
            }
        })
        .collect()
}

/// Setzt aus Struktur und Inhalten wieder einen Block-Baum zusammen.
/// IDs ohne Inhalt werden samt ihrer Kinder übersprungen, die Kinder rücken eine Ebene hoch.
pub fn assemble(structure: &[StructureNode], contents: &HashMap<String, FlatBlock>) -> Vec<Block> {
    let mut out = Vec::new();
    for node in structure {
        let children = assemble(&node.children, contents);
        match contents.get(&node.id) {
            Some(fb) => out.push(Block {
                id: fb.id.clone(),
                kind: fb.kind.clone(),
                props: serde_json::from_str(&fb.props).unwrap_or(Value::Null),
                content: fb
                    .content
                    .as_deref()
                    .and_then(|c| serde_json::from_str(c).ok()),
                children,
            }),
            None => out.extend(children),
        }
    }
    out
}

/// Was aus dem Inhalt eines Blocks abgeleitet wird.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Extracted {
    pub text: String,
    pub links: BTreeSet<String>,
    pub tags: BTreeSet<String>,
    /// IDs erwähnter Personen (`personMention`).
    pub people: BTreeSet<String>,
    /// Früheste Fälligkeit (`due`-Inline-Element) im Block.
    pub due: Option<Due>,
    /// Erster gültiger Status-Chip (`status`-Inline-Element) im Block.
    pub status: Option<StatusChip>,
}

/// Wert eines `status`-Inline-Elements (`props: { value }`). Zusammen mit `props.checked` des
/// Checklisten-Blocks ergibt er die Phase der Aufgabe, siehe [`task_status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusChip {
    InProgress,
    Pending,
    Archived,
}

impl StatusChip {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "inProgress" => Some(Self::InProgress),
            "pending" => Some(Self::Pending),
            "archived" => Some(Self::Archived),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::InProgress => "inProgress",
            Self::Pending => "pending",
            Self::Archived => "archived",
        }
    }
}

/// Phase einer Aufgabe auf dem Board. Gespeichert wird sie nicht, sondern aus Haken und Chip abgeleitet:
/// offen = kein Haken, kein Chip; in Arbeit / wartet = kein Haken + Chip; erledigt = Haken;
/// archiviert = Haken + Chip „archiviert“. Ein Chip, der nicht zum Haken passt (z. B. „in Arbeit“ an
/// einer abgehakten Aufgabe), zählt nicht: der Haken im Editor bleibt maßgeblich.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskStatus {
    Open,
    InProgress,
    Pending,
    Closed,
    Archived,
}

impl TaskStatus {
    pub const ALL: [TaskStatus; 5] = [
        Self::Open,
        Self::InProgress,
        Self::Pending,
        Self::Closed,
        Self::Archived,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::InProgress => "inProgress",
            Self::Pending => "pending",
            Self::Closed => "closed",
            Self::Archived => "archived",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == value)
    }

    /// Ob die Aufgabe in dieser Phase abgehakt ist.
    pub fn checked(self) -> bool {
        matches!(self, Self::Closed | Self::Archived)
    }

    /// Chip, der diese Phase (zusammen mit [`checked`](Self::checked)) im Block ausdrückt.
    pub fn chip(self) -> Option<StatusChip> {
        match self {
            Self::Open | Self::Closed => None,
            Self::InProgress => Some(StatusChip::InProgress),
            Self::Pending => Some(StatusChip::Pending),
            Self::Archived => Some(StatusChip::Archived),
        }
    }
}

/// Phase einer Aufgabe aus Haken und Status-Chip.
pub fn task_status(checked: bool, chip: Option<StatusChip>) -> TaskStatus {
    match (checked, chip) {
        (true, Some(StatusChip::Archived)) => TaskStatus::Archived,
        (true, _) => TaskStatus::Closed,
        (false, Some(StatusChip::InProgress)) => TaskStatus::InProgress,
        (false, Some(StatusChip::Pending)) => TaskStatus::Pending,
        (false, _) => TaskStatus::Open,
    }
}

/// Fälligkeit aus einem `due`-Inline-Element (`props: { at, allDay, tz }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Due {
    /// ms UTC; bei ganztägig der Beginn des lokalen Tags.
    pub at: i64,
    pub all_day: bool,
}

/// Liest ein `due`-Inline-Element; `None`, wenn kein gültiger Zeitpunkt gesetzt ist.
pub fn parse_due(item: &Value) -> Option<Due> {
    let props = item.get("props")?;
    let at = props
        .get("at")
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))?;
    (at > 0).then(|| Due {
        at,
        all_day: props
            .get("allDay")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// Normalisiert einen Tag: ohne führendes `#`, getrimmt, klein geschrieben.
pub fn normalize_tag(raw: &str) -> String {
    raw.trim().trim_start_matches('#').trim().to_lowercase()
}

/// Liest Text, Dokument-Links (`docLink`), Tags (`tag`), Personen (`personMention`) und Fälligkeit
/// (`due`) aus dem Inhalt eines Blocks. Läuft generisch durch das JSON, damit auch Tabellen und verschachtelte
/// Inhalte erfasst werden. Erwähnte Personen erscheinen im Text nicht (nur die ID ist gespeichert).
pub fn extract(content: Option<&Value>) -> Extracted {
    extract_with(content, &|_| None)
}

/// Worauf ein Inline-Element verweist, dessen Anzeigename [`extract_with`] nachschlägt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ref<'a> {
    /// Erwähnte Person (`personMention`).
    Person(&'a str),
    /// Verlinktes Dokument oder Thema (`docLink`).
    Document(&'a str),
}

/// Wie [`extract`], setzt aber für erwähnte Personen und verlinkte Dokumente `@Name` in den Text,
/// sofern `name` ihn kennt (wie der Chip im Editor).
pub fn extract_with(content: Option<&Value>, name: &dyn Fn(Ref) -> Option<String>) -> Extracted {
    let mut ex = Extracted::default();
    let mut parts: Vec<String> = Vec::new();
    if let Some(c) = content {
        walk(c, &mut ex, &mut parts, name);
    }
    ex.text = join_inline(&parts);
    ex
}

/// Fügt Textstücke zusammen. Ein Leerzeichen kommt nur dazwischen, wo keines steht und das
/// folgende Stück nicht mit einem Satzzeichen beginnt (z. B. „@Anna Berger.“ statt
/// „@Anna Berger .“); nach öffnenden Klammern und Anführungszeichen ebenfalls keines.
/// Mehrfache Leerzeichen werden zusammengefasst.
pub fn join_inline(parts: &[String]) -> String {
    let mut out = String::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        let prev = out.chars().last();
        let next = part.chars().next();
        let glue = matches!(prev, Some(c) if c.is_whitespace() || "([{„‚\"'".contains(c))
            || matches!(next, Some(c) if c.is_whitespace() || ".,:;!?)]}“‘\"'…".contains(c));
        if !out.is_empty() && !glue {
            out.push(' ');
        }
        out.push_str(part);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn walk(
    v: &Value,
    ex: &mut Extracted,
    parts: &mut Vec<String>,
    name: &dyn Fn(Ref) -> Option<String>,
) {
    match v {
        Value::Array(items) => items.iter().for_each(|i| walk(i, ex, parts, name)),
        Value::Object(map) => match map.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = map.get("text").and_then(Value::as_str) {
                    parts.push(t.to_string());
                }
            }
            Some("docLink") => {
                if let Some(id) = map
                    .get("props")
                    .and_then(|p| p.get("documentId"))
                    .and_then(Value::as_str)
                {
                    if !id.is_empty() {
                        if let Some(n) = name(Ref::Document(id)).filter(|n| !n.trim().is_empty()) {
                            parts.push(format!("@{}", n.trim()));
                        }
                        ex.links.insert(id.to_string());
                    }
                }
            }
            Some("tag") => {
                if let Some(name) = map
                    .get("props")
                    .and_then(|p| p.get("name"))
                    .and_then(Value::as_str)
                {
                    let tag = normalize_tag(name);
                    if !tag.is_empty() {
                        parts.push(format!("#{tag}"));
                        ex.tags.insert(tag);
                    }
                }
            }
            Some("due") => {
                if let Some(d) = parse_due(v) {
                    if ex.due.is_none_or(|old| d.at < old.at) {
                        ex.due = Some(d);
                    }
                }
            }
            Some("status") => {
                let chip = map
                    .get("props")
                    .and_then(|p| p.get("value"))
                    .and_then(Value::as_str)
                    .and_then(StatusChip::parse);
                if ex.status.is_none() {
                    ex.status = chip;
                }
            }
            Some("personMention") => {
                if let Some(id) = map
                    .get("props")
                    .and_then(|p| p.get("personId"))
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
                {
                    if let Some(n) = name(Ref::Person(id)).filter(|n| !n.trim().is_empty()) {
                        parts.push(format!("@{n}"));
                    }
                    ex.people.insert(id.to_string());
                }
            }
            _ => map.values().for_each(|i| walk(i, ex, parts, name)),
        },
        _ => {}
    }
}

/// Block-Typ von BlockNote für Checklisten-Einträge; jeder davon ist eine Aufgabe.
pub const TASK_TYPE: &str = "checkListItem";

/// Ob ein Checklisten-Block abgehakt ist (`props.checked`).
pub fn is_checked(props: &Value) -> bool {
    props
        .get("checked")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// IDs aller Blöcke einer Struktur in Dokument-Reihenfolge (Tiefensuche).
pub fn order(structure: &[StructureNode]) -> Vec<String> {
    fn walk(nodes: &[StructureNode], out: &mut Vec<String>) {
        for n in nodes {
            out.push(n.id.clone());
            walk(&n.children, out);
        }
    }
    let mut out = Vec::new();
    walk(structure, &mut out);
    out
}

/// Ersetzt alle `due`-Elemente im Inhalt eines Blocks durch `due` (am Ende) bzw. entfernt sie.
pub fn replace_due(content: Option<Value>, due: Option<Value>) -> Value {
    replace_inline(content, "due", due)
}

/// Ersetzt alle `status`-Elemente im Inhalt eines Blocks durch einen Chip (am Ende) bzw. entfernt sie.
pub fn replace_status(content: Option<Value>, chip: Option<StatusChip>) -> Value {
    let element =
        chip.map(|c| serde_json::json!({ "type": "status", "props": { "value": c.as_str() } }));
    replace_inline(content, "status", element)
}

/// Entfernt alle Inline-Elemente vom Typ `kind` und hängt `element` (falls gegeben) hinten an.
fn replace_inline(content: Option<Value>, kind: &str, element: Option<Value>) -> Value {
    let mut items: Vec<Value> = match content {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    items.retain(|i| i.get("type").and_then(Value::as_str) != Some(kind));
    // Leerzeichen vor dem Element wieder entfernen.
    while let Some(last) = items.last_mut() {
        let Some(text) = last.get("text").and_then(Value::as_str) else {
            break;
        };
        let trimmed = text.trim_end().to_string();
        if trimmed.is_empty() {
            items.pop();
        } else {
            last["text"] = Value::String(trimmed);
            break;
        }
    }
    if let Some(element) = element {
        if !items.is_empty() {
            items.push(serde_json::json!({ "type": "text", "text": " ", "styles": {} }));
        }
        items.push(element);
    }
    Value::Array(items)
}

/// Sucht einen Block im Baum und gibt ihn veränderbar zurück.
pub fn find_mut<'a>(blocks: &'a mut [Block], id: &str) -> Option<&'a mut Block> {
    for b in blocks {
        if b.id == id {
            return Some(b);
        }
        if let Some(found) = find_mut(&mut b.children, id) {
            return Some(found);
        }
    }
    None
}

/// Kürzt Text auf höchstens `max` Zeichen (an Zeichengrenzen) und hängt `…` an.
pub fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut s: String = text.chars().take(max).collect();
    s.push('…');
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn block(id: &str, text: &str, children: Vec<Block>) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: json!({"textColor": "default", "backgroundColor": "default"}),
            content: Some(json!([{"type": "text", "text": text, "styles": {}}])),
            children,
        }
    }

    #[test]
    fn canonical_sorts_keys() {
        assert_eq!(
            canonical(&json!({"b": 1, "a": 2})),
            canonical(&json!({"a": 2, "b": 1}))
        );
    }

    #[test]
    fn flatten_and_assemble_round_trip() {
        let doc = vec![
            block("a", "A", vec![block("a1", "A1", vec![])]),
            block("b", "B", vec![]),
        ];
        let (flat, structure) = flatten(&doc);
        assert_eq!(
            flat.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
            ["a", "a1", "b"]
        );
        assert_eq!(structure.len(), 2);
        assert_eq!(structure[0].children[0].id, "a1");
        let map: HashMap<_, _> = flat.into_iter().map(|f| (f.id.clone(), f)).collect();
        assert_eq!(assemble(&structure, &map), doc);
    }

    #[test]
    fn assemble_lifts_children_of_missing_blocks() {
        let structure = vec![StructureNode {
            id: "gone".into(),
            children: vec![StructureNode {
                id: "kid".into(),
                children: vec![],
            }],
        }];
        let (flat, _) = flatten(&[block("kid", "K", vec![])]);
        let map: HashMap<_, _> = flat.into_iter().map(|f| (f.id.clone(), f)).collect();
        let out = assemble(&structure, &map);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "kid");
    }

    #[test]
    fn block_without_content_round_trips() {
        let img = Block {
            id: "i".into(),
            kind: "image".into(),
            props: json!({"url": "x"}),
            content: None,
            children: vec![],
        };
        let (flat, structure) = flatten(std::slice::from_ref(&img));
        assert_eq!(flat[0].content, None);
        let map: HashMap<_, _> = flat.into_iter().map(|f| (f.id.clone(), f)).collect();
        assert_eq!(assemble(&structure, &map), vec![img]);
    }

    #[test]
    fn extract_text_links_and_tags() {
        let content = json!([
            {"type": "text", "text": "Siehe ", "styles": {}},
            {"type": "docLink", "props": {"documentId": "doc-2"}, "content": []},
            {"type": "link", "href": "https://example.org", "content": [{"type": "text", "text": "Web", "styles": {}}]},
            {"type": "tag", "props": {"name": "#Projekt "}},
            {"type": "tag", "props": {"name": ""}},
            {"type": "docLink", "props": {"documentId": ""}}
        ]);
        let ex = extract(Some(&content));
        assert_eq!(ex.text, "Siehe Web #projekt");
        assert_eq!(ex.links.into_iter().collect::<Vec<_>>(), ["doc-2"]);
        assert_eq!(ex.tags.into_iter().collect::<Vec<_>>(), ["projekt"]);
        let named = extract_with(Some(&content), &|r| match r {
            Ref::Document("doc-2") => Some("Vereinsheim".to_string()),
            _ => None,
        });
        assert_eq!(named.text, "Siehe @Vereinsheim Web #projekt");
    }

    #[test]
    fn extract_people_with_and_without_names() {
        let content = json!([
            {"type": "text", "text": "Mit", "styles": {}},
            {"type": "personMention", "props": {"personId": "p1"}},
            {"type": "personMention", "props": {"personId": "p2"}},
            {"type": "personMention", "props": {"personId": ""}}
        ]);
        let ex = extract(Some(&content));
        assert_eq!(ex.text, "Mit");
        assert_eq!(ex.people.iter().collect::<Vec<_>>(), ["p1", "p2"]);
        let named = extract_with(Some(&content), &|r| {
            (r == Ref::Person("p1")).then(|| "Anna Müller".to_string())
        });
        assert_eq!(named.text, "Mit @Anna Müller");
        assert_eq!(named.people.len(), 2);
    }

    #[test]
    fn extract_glues_punctuation_after_mentions_and_styles() {
        let content = json!([
            {"type": "text", "text": "Mit ", "styles": {}},
            {"type": "personMention", "props": {"personId": "p1"}},
            {"type": "text", "text": ": Termin mit ", "styles": {}},
            {"type": "text", "text": "Anna", "styles": {"bold": true}},
            {"type": "text", "text": ", danach (", "styles": {}},
            {"type": "tag", "props": {"name": "verein"}},
            {"type": "text", "text": ").", "styles": {}}
        ]);
        let ex = extract_with(Some(&content), &|_| Some("Sepp Huber".to_string()));
        assert_eq!(
            ex.text,
            "Mit @Sepp Huber: Termin mit Anna, danach (#verein)."
        );
    }

    #[test]
    fn extract_reads_table_cells() {
        let content = json!({"type": "tableContent", "rows": [{"cells": [
            [{"type": "text", "text": "Zelle", "styles": {}}],
            {"type": "tableCell", "content": [{"type": "text", "text": "Zwei", "styles": {}}]}
        ]}]});
        assert_eq!(extract(Some(&content)).text, "Zelle Zwei");
        assert_eq!(extract(None), Extracted::default());
    }

    #[test]
    fn extract_reads_first_valid_status_chip() {
        let content = json!([
            { "type": "text", "text": "Bericht", "styles": {} },
            { "type": "status", "props": { "value": "quatsch" } },
            { "type": "status", "props": { "value": "pending" } },
            { "type": "status", "props": { "value": "inProgress" } }
        ]);
        let ex = extract(Some(&content));
        assert_eq!(ex.text, "Bericht");
        assert_eq!(ex.status, Some(StatusChip::Pending));
    }

    #[test]
    fn task_status_combines_check_and_chip() {
        use StatusChip::*;
        assert_eq!(task_status(false, None), TaskStatus::Open);
        assert_eq!(task_status(false, Some(InProgress)), TaskStatus::InProgress);
        assert_eq!(task_status(false, Some(Pending)), TaskStatus::Pending);
        assert_eq!(task_status(false, Some(Archived)), TaskStatus::Open);
        assert_eq!(task_status(true, None), TaskStatus::Closed);
        assert_eq!(task_status(true, Some(InProgress)), TaskStatus::Closed);
        assert_eq!(task_status(true, Some(Archived)), TaskStatus::Archived);
        for s in TaskStatus::ALL {
            assert_eq!(TaskStatus::parse(s.as_str()), Some(s));
            assert_eq!(task_status(s.checked(), s.chip()), s);
        }
    }

    #[test]
    fn replace_status_keeps_due_and_text() {
        let content = json!([
            { "type": "text", "text": "Bericht ", "styles": {} },
            { "type": "status", "props": { "value": "pending" } },
            { "type": "text", "text": " ", "styles": {} },
            { "type": "due", "props": { "at": 5, "allDay": true, "tz": "UTC" } }
        ]);
        let next = replace_status(Some(content), Some(StatusChip::InProgress));
        let types: Vec<_> = next
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["text", "text", "due", "text", "status"]);
        assert_eq!(next[4]["props"]["value"], "inProgress");
        let cleared = replace_status(Some(next), None);
        assert_eq!(cleared.as_array().unwrap().len(), 3);
        assert_eq!(cleared[2]["type"], "due");
    }

    #[test]
    fn truncate_respects_char_boundaries() {
        assert_eq!(truncate("äöü", 5), "äöü");
        assert_eq!(truncate("äöüß", 2), "äö…");
    }
}
