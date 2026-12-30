//! Umwandlung zwischen BlockNote-Blöcken und Markdown – nur für Agenten.
//!
//! Lesen: Blöcke → Markdown, weil das für Sprachmodelle deutlich kompakter und lesbarer ist als
//! das Block-JSON. Verlustbehaftet (Farben, Ausrichtung u. ä. fallen weg).
//!
//! Schreiben: einfaches Markdown → Blöcke, nur Zeilenformate (Überschriften, Listen, Aufgaben,
//! Zitat, Code), `#tag`, Links auf Dokumente und Erwähnungen von Personen im Text. Mehr braucht ein
//! Agent für eine neue Notiz nicht; alles andere bleibt als Text erhalten.

use serde_json::{json, Map, Value};
use weile_core::Block;

// ------------------------------------------------------------------------- Blöcke → Markdown

/// Namen für Verweise im Text. `None` heißt: gelöscht, im Papierkorb oder für Agenten verborgen.
pub struct Names<'a> {
    /// Titel eines verlinkten Dokuments.
    pub document: &'a dyn Fn(&str) -> Option<String>,
    /// Anzeigename einer erwähnten Person.
    pub person: &'a dyn Fn(&str) -> Option<String>,
}

/// Rendert Blöcke als Markdown. Links: `[[Titel]](weile:ID)`, Personen: `[@Name](person:ID)`,
/// Anhänge: `[Image: Name](attachment:HASH)`.
pub fn to_markdown(blocks: &[Block], names: &Names) -> String {
    let mut out = Vec::new();
    render_blocks(blocks, 0, names, false, &mut out);
    out.join("\n")
}

/// Wie [`to_markdown`], aber jede Zeile eines Blocks beginnt mit `{#ID} `, damit ein Agent
/// einzelne Blöcke ändern kann (`edit_note`).
pub fn to_markdown_with_ids(blocks: &[Block], names: &Names) -> String {
    let mut out = Vec::new();
    render_blocks(blocks, 0, names, true, &mut out);
    out.join("\n")
}

fn render_blocks(blocks: &[Block], depth: usize, names: &Names, ids: bool, out: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    let mut number = 0;
    for b in blocks {
        if b.kind == "canvasEdge" {
            continue; // unten, nach allen Karten
        }
        number = if b.kind == "numberedListItem" {
            number + 1
        } else {
            0
        };
        let text = inline(b.content.as_ref(), names);
        let prop = |k: &str| b.props.get(k);
        let line = match b.kind.as_str() {
            "heading" => {
                let level = prop("level")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 6);
                format!("{} {text}", "#".repeat(level as usize))
            }
            "bulletListItem" | "toggleListItem" => format!("- {text}"),
            "numberedListItem" => format!("{number}. {text}"),
            "checkListItem" => {
                let done = prop("checked").and_then(Value::as_bool).unwrap_or(false);
                format!("- [{}] {text}", if done { "x" } else { " " })
            }
            "quote" => format!("> {text}"),
            "codeBlock" => {
                let lang = prop("language").and_then(Value::as_str).unwrap_or("");
                let lang = if lang == "text" { "" } else { lang };
                let body = code_text(b.content.as_ref());
                let body = body
                    .lines()
                    .map(|l| format!("{indent}{l}"))
                    .collect::<Vec<_>>()
                    .join("\n");
                format!("```{lang}\n{body}\n{indent}```")
            }
            "table" => table(b.content.as_ref(), &indent, names),
            "image" | "file" | "video" | "audio" | "pdf" | "textFile" => {
                let url = prop("url").and_then(Value::as_str).unwrap_or("");
                let name = ["caption", "name"]
                    .iter()
                    .find_map(|k| prop(k).and_then(Value::as_str).filter(|s| !s.is_empty()))
                    .unwrap_or(url);
                match weile_core::attachments::hash_of_url(url) {
                    Some(hash) => format!("[{}: {name}](attachment:{hash})", media_label(&b.kind)),
                    None => format!("[{}: {name}]", media_label(&b.kind)),
                }
            }
            "bookmark" => {
                let of = |key: &str| prop(key).and_then(Value::as_str).unwrap_or("").trim();
                let url = of("url");
                let title = Some(of("title")).filter(|t| !t.is_empty()).unwrap_or(url);
                let about = match of("description") {
                    "" => String::new(),
                    about => format!(" – {about}"),
                };
                let tags = weile_core::blocks::bookmark_tags(&b.props);
                let tags: String = tags.iter().map(|t| format!(" #{t}")).collect();
                format!("[{title}]({url}){about}{tags}")
            }
            "divider" => "---".into(),
            "canvasCard" => format!("- {}", text.replace('\n', "\n  ")),
            _ => text,
        };
        if ids {
            out.push(format!("{indent}{{#{}}} {line}", b.id));
        } else {
            out.push(format!("{indent}{line}"));
        }
        render_blocks(&b.children, depth + 1, names, ids, out);
    }
    let arrows = arrows(blocks, names);
    if !arrows.is_empty() {
        out.push("\nArrows:".into());
        out.extend(arrows);
    }
}

/// Pfeile eines Canvas, je Pfeil die erste Zeile beider Karten. Ein Pfeil, dessen Karte fehlt, ist auch in der App
/// nicht zu sehen.
fn arrows(blocks: &[Block], names: &Names) -> Vec<String> {
    let label = |e: &Block, end: &str| -> Option<String> {
        let id = e.props.get(end)?.as_str()?;
        let card = blocks
            .iter()
            .find(|b| b.id == id && b.kind == "canvasCard")?;
        let text = inline(card.content.as_ref(), names);
        let first = text.lines().next().unwrap_or("").trim().to_string();
        Some(if first.is_empty() {
            "(empty card)".into()
        } else {
            first
        })
    };
    blocks
        .iter()
        .filter(|b| b.kind == "canvasEdge")
        .filter_map(|e| Some(format!("- {} → {}", label(e, "from")?, label(e, "to")?)))
        .collect()
}

fn media_label(kind: &str) -> &'static str {
    match kind {
        "image" => "Image",
        "video" => "Video",
        "audio" => "Audio",
        "pdf" => "PDF",
        "textFile" => "Text file",
        _ => "File",
    }
}

/// Inline-Inhalt (Text, Links, `docLink`, `personMention`, `tag`) als Markdown.
fn inline(content: Option<&Value>, names: &Names) -> String {
    let Some(Value::Array(items)) = content else {
        return String::new();
    };
    let mut s = String::new();
    for item in items {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
        let props = item.get("props");
        match kind {
            "text" => s.push_str(&styled(item)),
            "link" => {
                let label = inline(item.get("content"), names);
                let href = item.get("href").and_then(Value::as_str).unwrap_or("");
                s.push_str(&format!("[{label}]({href})"));
            }
            "docLink" => {
                let id = props
                    .and_then(|p| p.get("documentId"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let title = (names.document)(id).unwrap_or_else(|| "(document)".into());
                s.push_str(&format!("[[{title}]](weile:{id})"));
            }
            "personMention" => {
                let id = props
                    .and_then(|p| p.get("personId"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                match (names.person)(id) {
                    Some(name) => s.push_str(&format!("[@{name}](person:{id})")),
                    None => s.push_str("@(deleted person)"),
                }
            }
            "tag" => {
                let name = props
                    .and_then(|p| p.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                s.push('#');
                s.push_str(&weile_core::blocks::normalize_tag(name));
            }
            _ => {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    s.push_str(t);
                }
            }
        }
    }
    s
}

fn styled(item: &Value) -> String {
    let text = item.get("text").and_then(Value::as_str).unwrap_or("");
    if text.trim().is_empty() {
        return text.to_string();
    }
    let on = |k: &str| {
        item.get("styles")
            .and_then(|s| s.get(k))
            .is_some_and(|v| v.as_bool().unwrap_or(false))
    };
    let mut t = text.to_string();
    if on("code") {
        t = format!("`{t}`");
    }
    if on("bold") {
        t = format!("**{t}**");
    }
    if on("italic") {
        t = format!("*{t}*");
    }
    if on("strike") {
        t = format!("~~{t}~~");
    }
    t
}

fn code_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|i| i.get("text").and_then(Value::as_str))
            .collect(),
        _ => String::new(),
    }
}

/// BlockNote-Tabelle (`tableContent` mit `rows[].cells[]`) als Markdown-Tabelle.
fn table(content: Option<&Value>, indent: &str, names: &Names) -> String {
    let rows: Vec<Vec<String>> = content
        .and_then(|c| c.get("rows"))
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|r| {
                    r.get("cells")
                        .and_then(Value::as_array)
                        .map(|cells| {
                            cells
                                .iter()
                                .map(|c| {
                                    // Zelle ist entweder direkt Inline-Inhalt oder ein `tableCell`.
                                    let inner = if c.is_array() {
                                        Some(c)
                                    } else {
                                        c.get("content")
                                    };
                                    inline(inner, names).replace('|', "\\|")
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    if rows.is_empty() {
        return "[Table]".into();
    }
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0).max(1);
    let line = |cells: &[String]| {
        let mut v: Vec<String> = cells.to_vec();
        v.resize(cols, String::new());
        format!("| {} |", v.join(" | "))
    };
    let mut lines = vec![line(&rows[0]), line(&vec!["---".to_string(); cols])];
    lines.extend(rows[1..].iter().map(|r| line(r)));
    lines.join(&format!("\n{indent}"))
}

// ------------------------------------------------------------------------- Markdown → Blöcke

/// Welche Verweise ein Agent setzen darf: nur auf Dokumente und Personen, die er sehen kann.
pub struct Known<'a> {
    /// Dokument existiert, ist nicht im Papierkorb und nicht privat.
    pub document: &'a dyn Fn(&str) -> bool,
    /// Person existiert und ist nicht im Papierkorb.
    pub person: &'a dyn Fn(&str) -> bool,
}

/// Wandelt einfaches Markdown in BlockNote-Blöcke mit neuen IDs um. Jede nicht leere Zeile wird
/// ein Block; Einrückung (2 Leerzeichen oder Tab) bei Listen ergibt Kindblöcke.
/// `[@Name](person:ID)` wird zur Erwähnung, wenn die Person bekannt ist, sonst zu `@Name`;
/// `[[Titel]](weile:ID)` wird zum Link, wenn das Dokument bekannt ist, sonst zu `Titel`.
pub fn from_markdown(text: &str, known: &Known) -> Vec<Block> {
    let mut roots: Vec<Block> = Vec::new();
    // Pfad der zuletzt angelegten Blöcke je Einrückungsebene, für Kindblöcke.
    let mut lines = text.lines().peekable();
    while let Some(raw) = lines.next() {
        if raw.trim().is_empty() {
            continue;
        }
        let depth = indent_level(raw);
        let line = raw.trim();
        if let Some(lang) = line.strip_prefix("```") {
            let mut body = Vec::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with("```") {
                    break;
                }
                body.push(l);
            }
            let mut props = default_props();
            props.insert(
                "language".into(),
                json!(if lang.trim().is_empty() {
                    "text"
                } else {
                    lang.trim()
                }),
            );
            let content = json!([{ "type": "text", "text": body.join("\n"), "styles": {} }]);
            push(&mut roots, 0, block("codeBlock", props, Some(content)));
            continue;
        }
        if line.starts_with('|') {
            if let Some(aligns) = lines.peek().and_then(|l| delimiter_row(l.trim())) {
                let header = split_row(line);
                if header.len() == aligns.len() {
                    lines.next();
                    let mut rows = vec![header];
                    while let Some(l) = lines.peek().map(|l| l.trim()) {
                        if !l.starts_with('|') {
                            break;
                        }
                        rows.push(split_row(l));
                        lines.next();
                    }
                    push(&mut roots, 0, table_block(&rows, &aligns, known));
                    continue;
                }
            }
        }
        let (kind, mut props, rest) = classify(line);
        if kind == "divider" {
            continue; // Trennlinien gibt es im Standardschema nicht.
        }
        let content = Some(Value::Array(inline_from_text(rest, known)));
        props.extend(default_props());
        let list = matches!(
            kind,
            "bulletListItem" | "numberedListItem" | "checkListItem"
        );
        push(
            &mut roots,
            if list { depth } else { 0 },
            block(kind, props, content),
        );
    }
    roots
}

/// Trennzeile einer GFM-Tabelle (`| --- | :-: |`): Ausrichtung je Spalte, sonst `None`.
fn delimiter_row(line: &str) -> Option<Vec<&'static str>> {
    if !line.starts_with('|') {
        return None;
    }
    split_row(line)
        .iter()
        .map(|c| {
            let dashes = c.trim_start_matches(':').trim_end_matches(':');
            if dashes.is_empty() || !dashes.chars().all(|ch| ch == '-') {
                return None;
            }
            Some(match (c.starts_with(':'), c.ends_with(':')) {
                (true, true) => "center",
                (false, true) => "right",
                _ => "left",
            })
        })
        .collect()
}

/// Zerlegt eine Tabellenzeile an nicht maskierten `|`; `\|` wird zu `|`.
fn split_row(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '|' => cells.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    // Ohne abschließendes `|` zählt der Rest als letzte Zelle.
    if !cur.trim().is_empty() {
        cells.push(cur);
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

/// Baut einen BlockNote-Tabellenblock so, wie der Editor ihn normalisiert (0.57): ohne
/// `headerRows`, wie eine im Editor neu angelegte Tabelle; die Kopfzeile der Markdown-Tabelle
/// wird also eine normale erste Zeile (und beim Lesen wieder die Kopfzeile).
fn table_block(rows: &[Vec<String>], aligns: &[&str], known: &Known) -> Block {
    let cols = aligns.len();
    let rows: Vec<Value> = rows
        .iter()
        .map(|r| {
            let cells: Vec<Value> = (0..cols)
                .map(|i| {
                    let text = r.get(i).map(String::as_str).unwrap_or("");
                    json!({
                        "type": "tableCell",
                        "content": inline_from_text(text, known),
                        "props": {
                            "colspan": 1,
                            "rowspan": 1,
                            "backgroundColor": "default",
                            "textColor": "default",
                            "textAlignment": aligns[i],
                        },
                    })
                })
                .collect();
            json!({ "cells": cells })
        })
        .collect();
    let mut props = Map::new();
    props.insert("textColor".into(), json!("default"));
    let content = json!({
        "type": "tableContent",
        "columnWidths": vec![Value::Null; cols],
        "rows": rows,
    });
    block("table", props, Some(content))
}

fn indent_level(line: &str) -> usize {
    let mut spaces = 0;
    for c in line.chars() {
        match c {
            ' ' => spaces += 1,
            '\t' => spaces += 2,
            _ => break,
        }
    }
    spaces / 2
}

/// Hängt `b` auf Ebene `depth` an: als Kind des letzten Blocks der Ebene darüber, soweit es den
/// gibt (zu tiefe Einrückung wird auf die nächste mögliche Ebene gekürzt).
fn push(roots: &mut Vec<Block>, depth: usize, b: Block) {
    let mut list = roots;
    for _ in 0..depth {
        if list.is_empty() {
            break;
        }
        list = &mut list.last_mut().expect("nicht leer").children;
    }
    list.push(b);
}

fn classify(line: &str) -> (&'static str, Map<String, Value>, &str) {
    let mut props = Map::new();
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        // BlockNote kennt (Standardschema, 0.57) die Ebenen 1–6.
        props.insert("level".into(), json!(hashes));
        return ("heading", props, line[hashes..].trim());
    }
    for (prefix, checked) in [
        ("- [ ] ", false),
        ("- [x] ", true),
        ("- [X] ", true),
        ("* [ ] ", false),
        ("* [x] ", true),
    ] {
        if let Some(rest) = line.strip_prefix(prefix) {
            props.insert("checked".into(), json!(checked));
            return ("checkListItem", props, rest.trim());
        }
    }
    if let Some(rest) = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))
    {
        return ("bulletListItem", props, rest.trim());
    }
    if let Some(rest) = line.strip_prefix("> ") {
        return ("quote", props, rest.trim());
    }
    if matches!(line, "---" | "***" | "___") {
        return ("divider", props, "");
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with(". ") {
        return ("numberedListItem", props, line[digits + 2..].trim());
    }
    ("paragraph", props, line)
}

/// Text mit `#tag`, `[[Titel]](weile:ID)` und `[@Name](person:ID)` → Inline-Inhalt. Ein Tag
/// beginnt am Zeilenanfang oder nach Leerraum.
fn inline_from_text(text: &str, known: &Known) -> Vec<Value> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if let Some((title, id, len)) = doc_link(&chars[i..]) {
            if (known.document)(&id) {
                if !buf.is_empty() {
                    out.push(text_node(&std::mem::take(&mut buf)));
                }
                out.push(json!({ "type": "docLink", "props": { "documentId": id } }));
            } else {
                buf.push_str(&title);
            }
            i += len;
            continue;
        }
        if let Some((name, id, len)) = person_link(&chars[i..]) {
            if (known.person)(&id) {
                if !buf.is_empty() {
                    out.push(text_node(&std::mem::take(&mut buf)));
                }
                out.push(json!({ "type": "personMention", "props": { "personId": id } }));
            } else {
                buf.push('@');
                buf.push_str(&name);
            }
            i += len;
            continue;
        }
        let at_word_start = i == 0 || chars[i - 1].is_whitespace();
        if chars[i] == '#' && at_word_start {
            let len = chars[i + 1..]
                .iter()
                .take_while(|c| c.is_alphanumeric() || **c == '-' || **c == '_')
                .count();
            if len > 0 {
                if !buf.is_empty() {
                    out.push(text_node(&std::mem::take(&mut buf)));
                }
                let name: String = chars[i + 1..i + 1 + len].iter().collect();
                out.push(json!({ "type": "tag", "props": { "name": weile_core::blocks::normalize_tag(&name) } }));
                i += 1 + len;
                continue;
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    if !buf.is_empty() {
        out.push(text_node(&buf));
    }
    out
}

/// Erkennt `[@Name](person:ID)` am Anfang von `chars`: (Name, ID, Länge in Zeichen).
fn person_link(chars: &[char]) -> Option<(String, String, usize)> {
    if chars.len() < 2 || chars[0] != '[' || chars[1] != '@' {
        return None;
    }
    let close = chars.iter().position(|c| *c == ']')?;
    target(chars, 2, close, close + 1, "(person:")
}

/// Erkennt `[[Titel]](weile:ID)` am Anfang von `chars`: (Titel, ID, Länge in Zeichen).
fn doc_link(chars: &[char]) -> Option<(String, String, usize)> {
    if chars.len() < 2 || chars[0] != '[' || chars[1] != '[' {
        return None;
    }
    let close = chars.windows(2).position(|w| w == [']', ']'])?;
    target(chars, 2, close, close + 2, "(weile:")
}

/// Gemeinsamer Teil: Beschriftung `chars[from..to]`, danach ab `after` `prefix`, ID und `)`.
fn target(
    chars: &[char],
    from: usize,
    to: usize,
    after: usize,
    prefix: &str,
) -> Option<(String, String, usize)> {
    let name: String = chars[from..to].iter().collect();
    let rest: String = chars[after..].iter().take(prefix.chars().count()).collect();
    if rest != prefix || name.trim().is_empty() {
        return None;
    }
    let start = after + prefix.chars().count();
    let end = start + chars[start..].iter().position(|c| *c == ')')?;
    let id: String = chars[start..end].iter().collect();
    if id.is_empty() || id.chars().any(char::is_whitespace) {
        return None;
    }
    Some((name.trim().to_string(), id, end + 1))
}

fn text_node(t: &str) -> Value {
    json!({ "type": "text", "text": t, "styles": {} })
}

/// Standard-Props von BlockNote, damit das erste Öffnen im Editor keine Änderung erzeugt.
fn default_props() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("backgroundColor".into(), json!("default"));
    m.insert("textColor".into(), json!("default"));
    m.insert("textAlignment".into(), json!("left"));
    m
}

fn block(kind: &str, props: Map<String, Value>, content: Option<Value>) -> Block {
    Block {
        id: uuid::Uuid::now_v7().to_string(),
        kind: kind.into(),
        props: Value::Object(props),
        content,
        children: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(id: &str) -> Option<String> {
        (id == "d1").then(|| "Planung".to_string())
    }

    fn people(id: &str) -> Option<String> {
        (id == "p1").then(|| "Anna Berger".to_string())
    }

    const NAMES: Names = Names {
        document: &titles,
        person: &people,
    };

    fn known_person(id: &str) -> bool {
        id == "p1"
    }

    fn known_document(id: &str) -> bool {
        id == "d1"
    }

    const KNOWN: Known = Known {
        document: &known_document,
        person: &known_person,
    };

    fn b(kind: &str, props: Value, content: Value, children: Vec<Block>) -> Block {
        Block {
            id: "x".into(),
            kind: kind.into(),
            props,
            content: Some(content),
            children,
        }
    }

    #[test]
    fn renders_blocks_as_markdown() {
        let text = |t: &str| json!({ "type": "text", "text": t, "styles": {} });
        let blocks = vec![
            b(
                "heading",
                json!({ "level": 2 }),
                json!([text("Ziel")]),
                vec![],
            ),
            b(
                "paragraph",
                json!({}),
                json!([
                    text("Siehe "),
                    { "type": "docLink", "props": { "documentId": "d1" } },
                    text(" "),
                    { "type": "tag", "props": { "name": "Projekt" } },
                    { "type": "text", "text": "wichtig", "styles": { "bold": true } }
                ]),
                vec![],
            ),
            b(
                "bulletListItem",
                json!({}),
                json!([text("oben")]),
                vec![b(
                    "checkListItem",
                    json!({ "checked": true }),
                    json!([text("erledigt")]),
                    vec![],
                )],
            ),
            b("numberedListItem", json!({}), json!([text("eins")]), vec![]),
            b("numberedListItem", json!({}), json!([text("zwei")]), vec![]),
            b(
                "codeBlock",
                json!({ "language": "rust" }),
                json!([text("fn main() {}")]),
                vec![],
            ),
        ];
        assert_eq!(
            to_markdown(&blocks, &NAMES),
            "## Ziel\nSiehe [[Planung]](weile:d1) #projekt**wichtig**\n- oben\n  - [x] erledigt\n1. eins\n2. zwei\n```rust\nfn main() {}\n```"
        );
    }

    #[test]
    fn renders_saved_links_with_description_and_tags() {
        let link = |props: Value| b("bookmark", props, Value::Null, vec![]);
        let blocks = [
            link(
                json!({"url": "https://a.example", "title": "Alpha", "description": "Erster", "tags": "verein,rust"}),
            ),
            link(json!({"url": "https://b.example", "title": "", "description": ""})),
        ];
        let out = to_markdown(&blocks, &NAMES);
        assert!(
            out.contains("[Alpha](https://a.example) – Erster #verein #rust"),
            "{out}"
        );
        assert!(
            out.contains("[https://b.example](https://b.example)"),
            "{out}"
        );
    }

    #[test]
    fn renders_a_canvas_as_cards_and_arrows() {
        let block = |id: &str, kind: &str, props: Value, content: Value| Block {
            id: id.into(),
            kind: kind.into(),
            props,
            content: Some(content),
            children: vec![],
        };
        let text = |s: &str| json!([{ "type": "text", "text": s, "styles": {} }]);
        let blocks = [
            block("a", "canvasCard", json!({}), text("Fest\nim Juni")),
            block(
                "e",
                "canvasEdge",
                json!({"from": "a", "to": "b"}),
                Value::Null,
            ),
            block(
                "x",
                "canvasEdge",
                json!({"from": "a", "to": "weg"}),
                Value::Null,
            ),
            block(
                "b",
                "canvasCard",
                json!({}),
                json!([{ "type": "docLink", "props": { "documentId": "d1" } }]),
            ),
        ];
        let names = Names {
            document: &|_| Some("Halle".into()),
            person: &|_| None,
        };
        assert_eq!(
            to_markdown(&blocks, &names),
            "- Fest\n  im Juni\n- [[Halle]](weile:d1)\n\nArrows:\n- Fest → [[Halle]](weile:d1)"
        );
    }

    #[test]
    fn renders_tables() {
        let cell = |t: &str| json!([{ "type": "text", "text": t, "styles": {} }]);
        let blocks = vec![b(
            "table",
            json!({}),
            json!({ "type": "tableContent", "rows": [
                { "cells": [cell("A"), cell("B")] },
                { "cells": [{ "type": "tableCell", "content": cell("1|2") }, cell("3")] }
            ]}),
            vec![],
        )];
        assert_eq!(
            to_markdown(&blocks, &NAMES),
            "| A | B |\n| --- | --- |\n| 1\\|2 | 3 |"
        );
    }

    #[test]
    fn parses_gfm_tables_into_table_blocks() {
        let md = "Vorher\n| Datum | Wer \\| Was | Ort |\n| :--- | :-: | ---: |\n| 1.3. | [@Anna Berg](person:p1) | #verein |\n| 2.3. |\n| x | y | z | zu viel |\nNachher";
        let blocks = from_markdown(md, &KNOWN);
        let kinds: Vec<&str> = blocks.iter().map(|b| b.kind.as_str()).collect();
        assert_eq!(kinds, ["paragraph", "table", "paragraph"]);
        let t = &blocks[1];
        assert_eq!(t.props, json!({ "textColor": "default" }));
        let c = t.content.as_ref().unwrap();
        assert_eq!(c["type"], "tableContent");
        assert_eq!(c["columnWidths"], json!([null, null, null]));
        assert!(c.get("headerRows").is_none());
        let rows = c["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 4);
        assert!(rows
            .iter()
            .all(|r| r["cells"].as_array().unwrap().len() == 3));
        let head = &rows[0]["cells"];
        assert_eq!(head[1]["content"][0]["text"], "Wer | Was");
        assert_eq!(head[0]["props"]["textAlignment"], "left");
        assert_eq!(head[1]["props"]["textAlignment"], "center");
        assert_eq!(head[2]["props"]["textAlignment"], "right");
        assert_eq!(head[0]["props"]["colspan"], 1);
        assert_eq!(rows[1]["cells"][1]["content"][0]["type"], "personMention");
        assert_eq!(
            rows[1]["cells"][2]["content"][0],
            json!({ "type": "tag", "props": { "name": "verein" } })
        );
        // Fehlende Zellen werden leer aufgefüllt, überzählige fallen weg.
        assert_eq!(rows[2]["cells"][1]["content"], json!([]));
        assert_eq!(rows[3]["cells"][2]["content"][0]["text"], "z");
    }

    #[test]
    fn pipe_lines_without_delimiter_row_stay_paragraphs() {
        for md in [
            "| nur eine Zeile |",
            "| a | b |\n| c | d |",
            "| a | b |\n| --- |",
        ] {
            let blocks = from_markdown(md, &KNOWN);
            assert!(blocks.iter().all(|b| b.kind == "paragraph"), "{md}");
        }
    }

    #[test]
    fn tables_round_trip() {
        let md = "| A | B |\n| --- | --- |\n| 1\\|2 | [[Planung]](weile:d1) |\n|  | x |";
        assert_eq!(to_markdown(&from_markdown(md, &KNOWN), &NAMES), md);
    }

    #[test]
    fn parses_markdown_into_blocks() {
        let blocks = from_markdown(
            "# Titel\n\nText mit #Idee und C# bleibt\n- eins\n  - [x] zwei\n3. drei\n> zitat\n```js\nlet a = 1;\n```",
            &KNOWN,
        );
        let kinds: Vec<&str> = blocks.iter().map(|b| b.kind.as_str()).collect();
        assert_eq!(
            kinds,
            [
                "heading",
                "paragraph",
                "bulletListItem",
                "numberedListItem",
                "quote",
                "codeBlock"
            ]
        );
        assert_eq!(blocks[0].props["level"], 1);
        let para = blocks[1].content.as_ref().unwrap();
        assert_eq!(
            para[1],
            json!({ "type": "tag", "props": { "name": "idee" } })
        );
        assert_eq!(para[2]["text"], " und C# bleibt");
        assert_eq!(blocks[2].children.len(), 1);
        assert_eq!(blocks[2].children[0].kind, "checkListItem");
        assert_eq!(blocks[2].children[0].props["checked"], true);
        assert_eq!(blocks[5].props["language"], "js");
        assert_eq!(blocks[5].content.as_ref().unwrap()[0]["text"], "let a = 1;");
        // Alle IDs eindeutig.
        let (flat, _) = weile_core::blocks::flatten(&blocks);
        let ids: std::collections::HashSet<_> = flat.iter().map(|f| f.id.clone()).collect();
        assert_eq!(ids.len(), flat.len());
    }

    #[test]
    fn round_trip_keeps_text_and_tags() {
        let md = "## Plan\n- Preise #verein\n  - Spielplan\n- [ ] drucken";
        assert_eq!(to_markdown(&from_markdown(md, &KNOWN), &NAMES), md);
    }

    #[test]
    fn person_mentions_round_trip() {
        let md = "Mit [@Anna Berger](person:p1) gesprochen #verein";
        let blocks = from_markdown(md, &KNOWN);
        let content = blocks[0].content.as_ref().unwrap();
        assert_eq!(
            content[1],
            json!({ "type": "personMention", "props": { "personId": "p1" } })
        );
        assert_eq!(to_markdown(&blocks, &NAMES), md);
    }

    #[test]
    fn unknown_or_malformed_person_links_stay_text() {
        let blocks = from_markdown(
            "[@Max](person:p9) und [@Eva](person: x) und [@](person:p1) und [@Anna](person:p1",
            &KNOWN,
        );
        let content = blocks[0].content.as_ref().unwrap().as_array().unwrap();
        assert!(content.iter().all(|c| c["type"] == "text"), "{content:?}");
        let text: String = content.iter().filter_map(|c| c["text"].as_str()).collect();
        assert_eq!(
            text,
            "@Max und [@Eva](person: x) und [@](person:p1) und [@Anna](person:p1"
        );
    }

    #[test]
    fn document_links_round_trip_and_unknown_ones_become_text() {
        let md = "Siehe [[Planung]](weile:d1) und [[Arzt]](weile:d9) und [[x]](weile: d1)";
        let blocks = from_markdown(md, &KNOWN);
        let content = blocks[0].content.as_ref().unwrap().as_array().unwrap();
        assert_eq!(
            content[1],
            json!({ "type": "docLink", "props": { "documentId": "d1" } })
        );
        assert_eq!(content[2]["text"], " und Arzt und [[x]](weile: d1)");
        assert_eq!(content.len(), 3);
        assert_eq!(
            to_markdown(
                &from_markdown("Siehe [[Planung]](weile:d1)", &KNOWN),
                &NAMES
            ),
            "Siehe [[Planung]](weile:d1)"
        );
    }

    #[test]
    fn deleted_person_is_not_named() {
        let blocks = vec![b(
            "paragraph",
            json!({}),
            json!([{ "type": "personMention", "props": { "personId": "p2" } }]),
            vec![],
        )];
        assert_eq!(to_markdown(&blocks, &NAMES), "@(deleted person)");
    }
}
