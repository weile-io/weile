//! Die Werkzeuge als einfache, synchrone Funktionen auf dem Store (ohne MCP), damit sie direkt
//! testbar sind. Ergebnis ist immer Text (Markdown), den ein Sprachmodell gut lesen kann.

use jiff::tz::TimeZone;
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use weile_core::{DocumentKind, DocumentMeta, Store};

use crate::{markdown, time};

/// Dokumente mit einem dieser Tags sind für Agenten unsichtbar (deutsch und englisch).
pub const PRIVATE_TAGS: [&str; 2] = ["privat", "private"];
/// Ausgabe eines Dokuments wird nach so vielen Zeichen abgeschnitten.
const MAX_DOC_CHARS: usize = 40_000;

pub type ToolResult = std::result::Result<String, String>;

pub(crate) fn err(e: weile_core::Error) -> String {
    e.to_string()
}

pub fn is_private(meta: &DocumentMeta) -> bool {
    meta.tags.iter().any(|t| PRIVATE_TAGS.contains(&t.as_str()))
}

/// Lädt die Metadaten und weist gelöschte oder private Dokumente ab (wie „nicht gefunden“).
pub(crate) fn visible_meta(store: &Store, id: &str) -> Result<DocumentMeta, String> {
    let meta = store.get_meta(id).map_err(err)?;
    if meta.deleted_at.is_some() || is_private(&meta) {
        return Err(format!("Not found: {id}"));
    }
    Ok(meta)
}

pub(crate) fn title(meta: &DocumentMeta) -> String {
    if meta.title.trim().is_empty() {
        "(untitled)".into()
    } else {
        meta.title.clone()
    }
}

/// Eine Zeile je Dokument in Listen.
pub(crate) fn line(meta: &DocumentMeta, extra: &str) -> String {
    let tags = if meta.tags.is_empty() {
        String::new()
    } else {
        format!(
            " · {}",
            meta.tags
                .iter()
                .map(|t| format!("#{t}"))
                .collect::<Vec<_>>()
                .join(" ")
        )
    };
    let snippet = if meta.snippet.is_empty() {
        String::new()
    } else {
        format!("\n  {}", meta.snippet)
    };
    format!(
        "- **{}** · {}{tags}{extra} · id: `{}`{snippet}",
        title(meta),
        when(meta),
        meta.id
    )
}

/// Zeitpunkt einer Notiz oder eines Canvas bzw. „topic“ (Themen haben keinen).
pub(crate) fn when(meta: &DocumentMeta) -> String {
    match meta.kind {
        DocumentKind::Topic => "topic".into(),
        DocumentKind::Note => time::format(meta.anchor_at, &meta.anchor_tz),
        DocumentKind::Canvas => {
            format!("{} · canvas", time::format(meta.anchor_at, &meta.anchor_tz))
        }
    }
}

pub(crate) fn list(metas: impl Iterator<Item = (DocumentMeta, String)>, empty: &str) -> String {
    let lines: Vec<String> = metas.map(|(m, extra)| line(&m, &extra)).collect();
    if lines.is_empty() {
        empty.into()
    } else {
        lines.join("\n")
    }
}

// ------------------------------------------------------------------------- Parameter

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct SearchArgs {
    /// Search words (matched as word prefixes; all must be in the same paragraph or in the
    /// title). `#tag` filters by tag.
    pub query: String,
    /// Maximum number of hits (default 20, at most 100).
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct ListArgs {
    /// Earliest anchor time, ISO 8601 (e.g. `2026-12-01` or `2026-12-01T09:00`).
    /// Without an offset, the local time zone applies.
    pub from: Option<String>,
    /// Latest anchor time, ISO 8601. A plain date counts until the end of that day.
    pub to: Option<String>,
    /// Only documents with this tag (without `#`).
    pub tag: Option<String>,
    /// Maximum number (default 30, at most 200). Newest anchor time first.
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct TopicsArgs {
    /// Only topics whose title or beginning contains this text (case-insensitive).
    pub query: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct ReadArgs {
    /// ID of the document.
    pub id: String,
    /// Optional: the state at this point in time (ISO 8601) instead of the current state.
    pub at: Option<String>,
    /// `true` starts every block with `{#ID}`: the block IDs that `edit_note` needs.
    #[serde(default)]
    pub block_ids: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct AroundArgs {
    /// Reference document. Give either `id` or `time`.
    pub id: Option<String>,
    /// Reference point in time, ISO 8601. Give either `id` or `time`.
    pub time: Option<String>,
    /// Window in hours before and after the reference (default 24, at most 744 = 31 days).
    pub window_hours: Option<f64>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct HistoryArgs {
    /// ID of the document.
    pub id: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct CreateArgs {
    /// Content as simple Markdown: paragraphs, `#` headings, lists (`-`, `1.`),
    /// tasks (`- [ ]`), quotes (`>`), code blocks, tables (`| A | B |` followed by a
    /// `| --- | --- |` row; `\|` for a `|` inside a cell). `#word` in the text becomes a tag,
    /// `[@Name](person:ID)` a mention of a person (ID from `search_people`),
    /// `[[Title]](weile:ID)` a link to a note or topic (ID from `search_notes` or `list_topics`).
    pub text: String,
    /// Optional title.
    pub title: Option<String>,
    /// Anchor time, ISO 8601 (default: now). The point in time the note refers to, e.g. the
    /// start of a meeting.
    pub anchor: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct CreateTopicArgs {
    /// Title of the topic, e.g. the name of a project. Required.
    pub title: String,
    /// Optional content as simple Markdown (same format as in `create_note`).
    pub text: Option<String>,
}

// ------------------------------------------------------------------------- Lesen

pub fn search(store: &Store, a: SearchArgs) -> ToolResult {
    let limit = a.limit.unwrap_or(20).clamp(1, 100);
    // Mehr holen: Private Dokumente und Treffer, die nur über den Titel eines verlinkten privaten
    // Dokuments zustande kamen, fallen danach heraus.
    let hits = store.search(&a.query, limit * 2).map_err(err)?;
    let mut out = Vec::new();
    for h in hits {
        if is_private(&h.meta) {
            continue;
        }
        // Agenten-sichtbarer Text (Titel privater verlinkter Dokumente entfernt). Trifft die
        // Anfrage ihn nicht mehr, kam der Treffer allein über einen solchen Titel zustande (den der
        // Suchindex enthält, der Nutzer-Oberfläche wegen) – verwerfen. Sonst daraus auch den Auszug
        // bilden, nicht den des Suchindex. Der eigene Titel des Dokuments steht ebenfalls im Index
        // (Migration 0015) und ist nie privat (sonst wäre das Dokument oben herausgefallen), gehört
        // also in den geprüften Text; in den Auszug nicht, den zeigt `line` schon aus `meta.title`.
        let text = crate::redact::full_text(store, &h.meta.id);
        let haystack = format!("{} {}", h.meta.title, text);
        if !store.text_matches_query(&a.query, &haystack).map_err(err)? {
            continue;
        }
        let mut meta = h.meta;
        meta.snippet = crate::redact::snippet_from(&text);
        out.push((meta, String::new()));
        if out.len() == limit {
            break;
        }
    }
    Ok(list(out.into_iter(), "No hits."))
}

pub fn list_notes(store: &Store, a: ListArgs, tz: &TimeZone) -> ToolResult {
    let from = a
        .from
        .as_deref()
        .map(|s| time::parse(s, tz, false))
        .transpose()?;
    let to =
        a.to.as_deref()
            .map(|s| time::parse(s, tz, true))
            .transpose()?;
    let limit = a.limit.unwrap_or(30).clamp(1, 200);
    let (visible, total) = store
        .list_documents_page(from, to, a.tag.as_deref(), &PRIVATE_TAGS, limit)
        .map_err(err)?;
    let mut out = list(
        visible
            .into_iter()
            .map(|m| (crate::redact::with_snippet(store, m), String::new())),
        "No documents in this time range.",
    );
    if total > limit {
        out.push_str(&format!(
            "\n\n({limit} of {total} shown; narrow the range with `from`/`to`.)"
        ));
    }
    Ok(out)
}

pub fn list_topics(store: &Store, a: TopicsArgs) -> ToolResult {
    let q = a
        .query
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_lowercase();
    let topics = store.list_topics().map_err(err)?;
    let out = topics
        .into_iter()
        .filter(|t| !is_private(&t.meta))
        .filter(|t| {
            q.is_empty()
                || t.meta.title.to_lowercase().contains(&q)
                || t.meta.snippet.to_lowercase().contains(&q)
        })
        .map(|t| {
            let extra = match (t.mentions, t.last_mention_at) {
                (0, _) | (_, None) => " · not linked from any note".to_string(),
                (n, Some(last)) => format!(
                    " · linked from {n} note{} (latest {})",
                    if n == 1 { "" } else { "s" },
                    time::format(last, &t.meta.anchor_tz)
                ),
            };
            (crate::redact::with_snippet(store, t.meta), extra)
        });
    Ok(list(out, "No topics."))
}

pub fn read_note(store: &Store, a: ReadArgs, tz: &TimeZone) -> ToolResult {
    let meta = visible_meta(store, &a.id)?;
    let (blocks, state) = match a.at.as_deref() {
        Some(at) => {
            let ms = time::parse(at, tz, false)?;
            if ms < meta.created_at {
                return Err("The document did not exist yet at that point in time.".into());
            }
            let blocks = store.document_at(&a.id, ms).map_err(err)?;
            (
                blocks,
                format!(
                    "\nState: {} (earlier version)",
                    time::format(ms, &meta.anchor_tz)
                ),
            )
        }
        None => (
            store.get_document(&a.id).map_err(err)?.blocks,
            String::new(),
        ),
    };
    let title_of = |id: &str| {
        store
            .get_meta(id)
            .ok()
            .filter(|m| m.deleted_at.is_none() && !is_private(m))
            .map(|m| title(&m))
    };
    let person_of = |id: &str| crate::people::visible_name(store, id);
    let names = markdown::Names {
        document: &title_of,
        person: &person_of,
    };
    let mut body = if a.block_ids.unwrap_or(false) {
        markdown::to_markdown_with_ids(&blocks, &names)
    } else {
        markdown::to_markdown(&blocks, &names)
    };
    if body.chars().count() > MAX_DOC_CHARS {
        body = weile_core::blocks::truncate(&body, MAX_DOC_CHARS);
        body.push_str("\n\n(truncated)");
    }
    let tags = if meta.tags.is_empty() {
        "–".to_string()
    } else {
        meta.tags
            .iter()
            .map(|t| format!("#{t}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let kind = match meta.kind {
        DocumentKind::Topic => {
            "Kind: topic (no anchor time; notes linking to it: `context_around`)".to_string()
        }
        DocumentKind::Note => format!(
            "Anchor time: {}",
            time::format(meta.anchor_at, &meta.anchor_tz)
        ),
        DocumentKind::Canvas => format!(
            "Kind: canvas (cards and arrows)\nAnchor time: {}",
            time::format(meta.anchor_at, &meta.anchor_tz)
        ),
    };
    Ok(format!(
        "# {}\nid: `{}`\n{kind}\nTags: {tags}\nLast changed: {}{state}\n\n---\n\n{}",
        title(&meta),
        meta.id,
        time::format(meta.updated_at, &meta.anchor_tz),
        if body.is_empty() {
            "(empty)".into()
        } else {
            body
        }
    ))
}

pub fn context_around(store: &Store, a: AroundArgs, tz: &TimeZone) -> ToolResult {
    let hours = a.window_hours.unwrap_or(24.0).clamp(0.1, 744.0);
    let window = (hours * 3_600_000.0) as i64;
    match (a.id.as_deref(), a.time.as_deref()) {
        (Some(id), _) => {
            let me = visible_meta(store, id)?;
            let near = store.near(id, window, 50).map_err(err)?;
            let near = list(
                near.into_iter().filter(|n| !is_private(&n.meta)).map(|n| {
                    let mut shared = String::new();
                    if !n.shared_tags.is_empty() {
                        shared.push_str(&format!(" · shared tags: {}", n.shared_tags.join(", ")));
                    }
                    if !n.shared_people.is_empty() {
                        shared
                            .push_str(&format!(" · shared people: {}", n.shared_people.join(", ")));
                    }
                    (
                        crate::redact::with_snippet(store, n.meta),
                        format!(" · {}{shared}", time::delta(n.delta_ms)),
                    )
                }),
                "None.",
            );
            let parallel = store.parallel(id, 5 * 60_000, 20).map_err(err)?;
            let parallel = list(
                parallel
                    .into_iter()
                    .filter(|p| !is_private(&p.meta))
                    .map(|p| {
                        let when = format!(
                            " · edited {} to {}",
                            time::format(p.from, &p.meta.anchor_tz),
                            time::format(p.to, &p.meta.anchor_tz)
                        );
                        (crate::redact::with_snippet(store, p.meta), when)
                    }),
                "None.",
            );
            let back = store.backlinks(id).map_err(err)?;
            let back = list(
                back.into_iter()
                    .filter(|m| !is_private(m))
                    .map(|m| (crate::redact::with_snippet(store, m), String::new())),
                "None.",
            );
            if me.kind == DocumentKind::Topic {
                return Ok(format!(
                    "Reference: **{}** · topic (no anchor time)\n\n\
                     ## Notes and topics linking to this topic (newest first)\n{back}\n\n\
                     ## Edited in parallel (changed in the same periods)\n{parallel}",
                    title(&me)
                ));
            }
            Ok(format!(
                "Reference: **{}** · {}\n\n## Close in time (±{hours} h, by distance)\n{near}\n\n\
                 ## Edited in parallel (changed in the same periods)\n{parallel}\n\n\
                 ## Linking to this document (backlinks)\n{back}",
                title(&me),
                when(&me)
            ))
        }
        (None, Some(t)) => {
            let at = time::parse(t, tz, false)?;
            let mut docs: Vec<DocumentMeta> = store
                .list_documents(Some(at - window), Some(at + window), None)
                .map_err(err)?
                .into_iter()
                .filter(|m| !is_private(m))
                .collect();
            docs.sort_by_key(|m| (m.anchor_at - at).abs());
            docs.truncate(50);
            let tz_name = tz.iana_name().unwrap_or("UTC").to_string();
            Ok(format!(
                "Reference: {} · ±{hours} h, by distance\n\n{}",
                time::format(at, &tz_name),
                list(
                    docs.into_iter().map(|m| {
                        let d = format!(" · {}", time::delta(m.anchor_at - at));
                        (m, d)
                    }),
                    "No documents in this time range."
                )
            ))
        }
        (None, None) => Err("Give either `id` or `time`.".into()),
    }
}

pub fn history(store: &Store, a: HistoryArgs) -> ToolResult {
    let meta = visible_meta(store, &a.id)?;
    let points = store.history(&a.id).map_err(err)?;
    if points.is_empty() {
        return Ok("No edits yet.".into());
    }
    let lines: Vec<String> = points
        .iter()
        .map(|p| format!("- {}", time::format(p.at, &meta.anchor_tz)))
        .collect();
    Ok(format!(
        "{} saved states of **{}** (oldest first). Read a state with `read_note` and `at`.\n{}",
        points.len(),
        title(&meta),
        lines.join("\n")
    ))
}

// ------------------------------------------------------------------------- Schreiben

/// Markdown eines Agenten → Blöcke. Links und Erwähnungen nur auf Sichtbares (sonst bleibt Text).
pub(crate) fn import(store: &Store, text: &str) -> Vec<weile_core::Block> {
    let document = |id: &str| visible_meta(store, id).is_ok();
    let person = |id: &str| crate::people::visible_name(store, id).is_some();
    markdown::from_markdown(
        text,
        &markdown::Known {
            document: &document,
            person: &person,
        },
    )
}

/// Legt ein neues Dokument an und gibt dessen ID zurück (zweiter Wert für Ereignisse).
pub fn create_note(
    store: &mut Store,
    a: CreateArgs,
    tz: &TimeZone,
    now: i64,
) -> Result<(String, String), String> {
    if a.text.trim().is_empty() && a.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return Err("Give a text or a title.".into());
    }
    let anchor = a
        .anchor
        .as_deref()
        .map(|s| time::parse(s, tz, false))
        .transpose()?;
    let tz_name = tz.iana_name().unwrap_or("UTC").to_string();
    let blocks = import(store, &a.text);
    let meta = store
        .as_agent(|s| {
            let meta = s.create_document(now, &tz_name, anchor)?;
            if let Some(t) = a.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                s.set_title(&meta.id, t, now)?;
            }
            if !blocks.is_empty() {
                s.save_document(&meta.id, &blocks, now)?;
            }
            s.get_meta(&meta.id)
        })
        .map_err(err)?;
    Ok((
        format!(
            "Created: **{}** · {} · id: `{}`",
            title(&meta),
            time::format(meta.anchor_at, &meta.anchor_tz),
            meta.id
        ),
        meta.id,
    ))
}

/// Legt ein neues Thema an. Gibt es schon ein sichtbares Thema mit diesem Titel, wird keins
/// angelegt (Agenten legen sonst leicht Dubletten an).
pub fn create_topic(
    store: &mut Store,
    a: CreateTopicArgs,
    tz_name: &str,
    now: i64,
) -> Result<(String, String), String> {
    let wanted = a.title.trim();
    if wanted.is_empty() {
        return Err("Give a title.".into());
    }
    let existing = store
        .list_topics()
        .map_err(err)?
        .into_iter()
        .map(|t| t.meta)
        .find(|m| !is_private(m) && m.title.trim().to_lowercase() == wanted.to_lowercase());
    if let Some(m) = existing {
        return Err(format!(
            "A topic with this title already exists: **{}** · id: `{}`. Nothing was created.",
            title(&m),
            m.id
        ));
    }
    let blocks = import(store, a.text.as_deref().unwrap_or(""));
    let meta = store
        .as_agent(|s| {
            let meta = s.create_topic(now, tz_name, wanted)?;
            if !blocks.is_empty() {
                s.save_document(&meta.id, &blocks, now)?;
            }
            s.get_meta(&meta.id)
        })
        .map_err(err)?;
    Ok((
        format!("Created topic: **{}** · id: `{}`", title(&meta), meta.id),
        meta.id,
    ))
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

    fn para(id: &str, content: serde_json::Value) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(content),
            children: vec![],
        }
    }

    fn doc(s: &mut Store, at: i64, title: &str, text: &str, tags: &[&str]) -> String {
        let m = s.create_document(at, "Europe/Berlin", Some(at)).unwrap();
        s.set_title(&m.id, title, at).unwrap();
        let mut content = vec![json!({ "type": "text", "text": text, "styles": {} })];
        content.extend(
            tags.iter()
                .map(|t| json!({ "type": "tag", "props": { "name": t } })),
        );
        s.save_document(&m.id, &[para("b1", json!(content))], at)
            .unwrap();
        m.id
    }

    fn sample() -> (Store, String, String, String) {
        let mut s = Store::open_in_memory().unwrap();
        let a = doc(
            &mut s,
            T0,
            "Planung Turnier",
            "Preise besorgen ",
            &["verein"],
        );
        let b = doc(
            &mut s,
            T0 + 2 * H,
            "Telefonat",
            "Tische zählen ",
            &["verein"],
        );
        let p = doc(&mut s, T0 + H, "Arzt", "Befund Turnier ", &["privat"]);
        (s, a, b, p)
    }

    #[test]
    fn search_hides_private_documents() {
        let (s, a, _, p) = sample();
        let out = search(
            &s,
            SearchArgs {
                query: "turnier".into(),
                limit: None,
            },
        )
        .unwrap();
        assert!(out.contains(&a), "{out}");
        assert!(!out.contains(&p), "{out}");
        assert!(
            out.contains("**Turnier**") || out.contains("Planung Turnier"),
            "{out}"
        );
    }

    #[test]
    fn english_private_tag_hides_too() {
        let (mut s, ..) = sample();
        let q = doc(&mut s, T0, "Diary", "Turnier ", &["private"]);
        let out = search(
            &s,
            SearchArgs {
                query: "turnier".into(),
                limit: None,
            },
        )
        .unwrap();
        assert!(!out.contains(&q), "{out}");
        assert!(read_note(
            &s,
            ReadArgs {
                id: q,
                at: None,
                block_ids: None
            },
            &tz()
        )
        .is_err());
    }

    /// Verlinkt eine sichtbare Notiz auf eine private, darf deren **Titel** nicht über den Auszug
    /// (snippet), die Suche, die Aufgaben oder den Kontext zu einem Agenten gelangen. `read_note`
    /// war schon sicher; der gespeicherte Auszug und der Suchindex waren es nicht.
    #[test]
    fn private_link_title_never_reaches_agents() {
        let mut s = Store::open_in_memory().unwrap();
        let secret = doc(&mut s, T0, "Scheidung Anwalt", "geheim ", &["privat"]);
        let link = json!({ "type": "docLink", "props": { "documentId": secret } });
        let m = s
            .create_document(T0 + H, "Europe/Berlin", Some(T0 + H))
            .unwrap();
        s.set_title(&m.id, "Woche", T0 + H).unwrap();
        s.save_document(
            &m.id,
            &[
                para(
                    "b1",
                    json!([{ "type": "text", "text": "siehe ", "styles": {} }, link]),
                ),
                Block {
                    id: "t1".into(),
                    kind: "checkListItem".into(),
                    props: json!({ "checked": false }),
                    content: Some(json!([
                        { "type": "text", "text": "anrufen ", "styles": {} }, link
                    ])),
                    children: vec![],
                },
            ],
            T0 + H,
        )
        .unwrap();
        let visible = m.id;
        let tz = tz();

        let list = list_notes(
            &s,
            ListArgs {
                from: None,
                to: None,
                tag: None,
                limit: None,
            },
            &tz,
        )
        .unwrap();
        assert!(list.contains(&visible), "{list}");
        assert!(!list.contains("Scheidung"), "list leaks: {list}");

        let find = |query: &str| {
            search(
                &s,
                SearchArgs {
                    query: query.into(),
                    limit: None,
                },
            )
            .unwrap()
        };
        // Ein Suchwort, das nur im (privaten) verlinkten Titel steht, darf den Treffer nicht
        // ergeben – weder den Titel zeigen noch die verlinkende Notiz überhaupt zurückgeben, sonst
        // verrät schon ihr Auftauchen, dass das Wort in einem privaten Titel vorkommt.
        for query in ["scheidung", "anwalt", "anwal"] {
            let out = find(query);
            assert!(!out.contains("Scheidung"), "search `{query}` leaks: {out}");
            assert!(
                !out.contains(&visible),
                "search `{query}` returns the linking note via a private title: {out}"
            );
        }
        // Mehrwort: steht ein Wort nur im privaten Titel, zählt der ganze Treffer nicht.
        assert!(
            !find("anrufen anwalt").contains(&visible),
            "a private-title word must not help a multi-word hit"
        );
        // Echte Treffer über den sichtbaren Text bleiben erhalten – auch über den eigenen Titel
        // der Notiz („Woche“), als Präfix und über mehrere Blöcke hinweg.
        for query in ["woche", "anrufen", "anruf", "siehe anrufen"] {
            assert!(
                find(query).contains(&visible),
                "legitimate hit `{query}` was dropped"
            );
        }

        let tasks =
            crate::tasks::list_tasks(&s, serde_json::from_value(json!({})).unwrap(), &tz, T0 + H)
                .unwrap();
        assert!(tasks.contains("anrufen"), "{tasks}");
        assert!(!tasks.contains("Scheidung"), "tasks leak: {tasks}");

        let context = context_around(
            &s,
            AroundArgs {
                id: Some(visible.clone()),
                time: None,
                window_hours: Some(3.0),
            },
            &tz,
        )
        .unwrap();
        assert!(!context.contains("Scheidung"), "context leaks: {context}");

        // read_note zeigt den Platzhalter statt des Titels, die private Notiz selbst bleibt zu.
        let read = read_note(
            &s,
            ReadArgs {
                id: visible,
                at: None,
                block_ids: None,
            },
            &tz,
        )
        .unwrap();
        assert!(!read.contains("Scheidung"), "read leaks: {read}");
        assert!(read_note(
            &s,
            ReadArgs {
                id: secret,
                at: None,
                block_ids: None
            },
            &tz
        )
        .is_err());
    }

    /// Begrenzt: die neuesten zuerst, und die Gesamtzahl zählt private Dokumente nicht mit.
    #[test]
    fn list_limit_counts_without_private_documents() {
        let (mut s, _, b, p) = sample();
        let trashed = doc(&mut s, T0 + 3 * H, "Weg", "x ", &[]);
        s.trash(&trashed, T0 + 3 * H).unwrap();
        let out = list_notes(
            &s,
            ListArgs {
                from: None,
                to: None,
                tag: None,
                limit: Some(1),
            },
            &tz(),
        )
        .unwrap();
        assert!(out.contains(&b), "{out}");
        assert!(!out.contains(&p) && !out.contains(&trashed), "{out}");
        assert!(out.contains("(1 of 2 shown;"), "{out}");
    }

    #[test]
    fn list_filters_by_time_and_tag() {
        let (s, a, b, p) = sample();
        let out = list_notes(
            &s,
            ListArgs {
                from: Some("2026-12-09T15:00".into()),
                to: None,
                tag: None,
                limit: None,
            },
            &tz(),
        )
        .unwrap();
        assert!(
            out.contains(&b) && !out.contains(&a) && !out.contains(&p),
            "{out}"
        );
        let out = list_notes(
            &s,
            ListArgs {
                from: None,
                to: None,
                tag: Some("verein".into()),
                limit: Some(1),
            },
            &tz(),
        )
        .unwrap();
        assert!(out.contains(&b), "{out}");
        assert!(out.contains("1 of 2 shown"), "{out}");
        assert!(list_notes(
            &s,
            ListArgs {
                from: Some("bald".into()),
                to: None,
                tag: None,
                limit: None
            },
            &tz()
        )
        .is_err());
    }

    #[test]
    fn read_shows_markdown_and_earlier_states() {
        let (mut s, a, _, p) = sample();
        s.save_document(
            &a,
            &[para(
                "b1",
                json!([{ "type": "text", "text": "Neu", "styles": {} }]),
            )],
            T0 + 3 * H,
        )
        .unwrap();
        let now = read_note(
            &s,
            ReadArgs {
                id: a.clone(),
                at: None,
                block_ids: None,
            },
            &tz(),
        )
        .unwrap();
        assert!(now.starts_with("# Planung Turnier\n"), "{now}");
        assert!(now.contains("2026-12-09 14:30"), "{now}");
        assert!(now.ends_with("Neu"), "{now}");
        let before = read_note(
            &s,
            ReadArgs {
                id: a.clone(),
                at: Some("2026-12-09T15:00".into()),
                block_ids: None,
            },
            &tz(),
        )
        .unwrap();
        assert!(before.contains("Preise besorgen #verein"), "{before}");
        assert!(before.contains("earlier version"), "{before}");
        assert!(read_note(
            &s,
            ReadArgs {
                id: p,
                at: None,
                block_ids: None
            },
            &tz()
        )
        .is_err());
        s.trash(&a, T0 + 4 * H).unwrap();
        assert!(read_note(
            &s,
            ReadArgs {
                id: a,
                at: None,
                block_ids: None
            },
            &tz()
        )
        .is_err());
    }

    #[test]
    fn context_around_document_and_time() {
        let (s, a, b, p) = sample();
        let out = context_around(
            &s,
            AroundArgs {
                id: Some(a.clone()),
                time: None,
                window_hours: Some(3.0),
            },
            &tz(),
        )
        .unwrap();
        assert!(out.contains(&b) && !out.contains(&p), "{out}");
        assert!(out.contains("+2 h 0 min"), "{out}");
        assert!(out.contains("shared tags: verein"), "{out}");
        let out = context_around(
            &s,
            AroundArgs {
                id: None,
                time: Some("2026-12-09T16:20".into()),
                window_hours: Some(1.0),
            },
            &tz(),
        )
        .unwrap();
        assert!(out.contains(&b) && !out.contains(&a), "{out}");
        assert!(context_around(
            &s,
            AroundArgs {
                id: None,
                time: None,
                window_hours: None
            },
            &tz()
        )
        .is_err());
        assert!(context_around(
            &s,
            AroundArgs {
                id: Some(p),
                time: None,
                window_hours: None
            },
            &tz()
        )
        .is_err());
    }

    #[test]
    fn history_lists_states() {
        let (s, a, _, _) = sample();
        let out = history(&s, HistoryArgs { id: a }).unwrap();
        assert!(out.starts_with("1 saved states"), "{out}");
    }

    #[test]
    fn create_note_stores_blocks_tags_and_anchor() {
        let (mut s, ..) = sample();
        let (msg, id) = create_note(
            &mut s,
            CreateArgs {
                text: "## Ergebnis\n- Preise bestellt #verein".into(),
                title: Some("Zusammenfassung".into()),
                anchor: Some("2026-12-09T14:30".into()),
            },
            &tz(),
            T0 + 5 * H,
        )
        .unwrap();
        assert!(msg.contains(&id));
        let m = s.get_meta(&id).unwrap();
        assert_eq!(m.anchor_at, T0);
        assert_eq!(m.anchor_tz, "Europe/Berlin");
        assert_eq!(m.title, "Zusammenfassung");
        assert_eq!(m.tags, vec!["verein".to_string()]);
        let doc = s.get_document(&id).unwrap();
        assert_eq!(doc.blocks.len(), 2);
        assert!(create_note(
            &mut s,
            CreateArgs {
                text: " ".into(),
                title: None,
                anchor: None
            },
            &tz(),
            T0
        )
        .is_err());
    }

    #[test]
    fn topics_are_listed_read_and_kept_out_of_the_timeline() {
        let (mut s, a, _, _) = sample();
        let topic = s
            .create_topic(T0, "Europe/Berlin", "Projekt Halle")
            .unwrap();
        s.save_document(
            &topic.id,
            &[para(
                "t1",
                json!([{ "type": "text", "text": "Ziel: Mai", "styles": {} }]),
            )],
            T0,
        )
        .unwrap();
        s.save_document(
            &a,
            &[para(
                "b1",
                json!([{ "type": "docLink", "props": { "documentId": topic.id } }]),
            )],
            T0 + H,
        )
        .unwrap();
        let private = s.create_topic(T0, "Europe/Berlin", "Geheim").unwrap();
        s.save_document(
            &private.id,
            &[para(
                "p1",
                json!([{ "type": "tag", "props": { "name": "privat" } }]),
            )],
            T0,
        )
        .unwrap();

        let out = list_topics(&s, TopicsArgs { query: None }).unwrap();
        assert!(out.contains("**Projekt Halle** · topic"), "{out}");
        assert!(out.contains("linked from 1 note"), "{out}");
        assert!(!out.contains("Geheim"), "{out}");
        assert_eq!(
            list_topics(
                &s,
                TopicsArgs {
                    query: Some("mai".into())
                }
            )
            .unwrap(),
            out
        );
        assert_eq!(
            list_topics(
                &s,
                TopicsArgs {
                    query: Some("nichts".into())
                }
            )
            .unwrap(),
            "No topics."
        );

        let listed = list_notes(
            &s,
            ListArgs {
                from: None,
                to: None,
                tag: None,
                limit: None,
            },
            &tz(),
        )
        .unwrap();
        // Das Thema selbst ist kein Eintrag; die Notiz, die es verlinkt, zeigt den Link als Text.
        assert!(!listed.contains("**Projekt Halle**"), "{listed}");
        assert!(listed.contains("  @Projekt Halle"), "{listed}");

        let read = read_note(
            &s,
            ReadArgs {
                id: topic.id.clone(),
                at: None,
                block_ids: None,
            },
            &tz(),
        )
        .unwrap();
        assert!(read.contains("Kind: topic"), "{read}");
        assert!(!read.contains("Anchor time"), "{read}");

        let ctx = context_around(
            &s,
            AroundArgs {
                id: Some(topic.id),
                time: None,
                window_hours: None,
            },
            &tz(),
        )
        .unwrap();
        assert!(ctx.contains("· topic (no anchor time)"), "{ctx}");
        assert!(ctx.contains("Planung Turnier"), "{ctx}");
    }
}
