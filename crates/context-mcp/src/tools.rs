//! Die Werkzeuge als einfache, synchrone Funktionen auf dem Store (ohne MCP), damit sie direkt
//! testbar sind. Ergebnis ist immer Text (Markdown), den ein Sprachmodell gut lesen kann.

use context_core::{DocumentMeta, Store};
use jiff::tz::TimeZone;
use rmcp::schemars::{self, JsonSchema};
use serde::Deserialize;

use crate::{markdown, time};

/// Dokumente mit diesem Tag sind für Agenten unsichtbar.
pub const PRIVATE_TAG: &str = "privat";
/// Ausgabe eines Dokuments wird nach so vielen Zeichen abgeschnitten.
const MAX_DOC_CHARS: usize = 40_000;

pub type ToolResult = std::result::Result<String, String>;

pub(crate) fn err(e: context_core::Error) -> String {
    e.to_string()
}

pub fn is_private(meta: &DocumentMeta) -> bool {
    meta.tags.iter().any(|t| t == PRIVATE_TAG)
}

/// Lädt die Metadaten und weist gelöschte oder private Dokumente ab (wie „nicht gefunden“).
fn visible_meta(store: &Store, id: &str) -> Result<DocumentMeta, String> {
    let meta = store.get_meta(id).map_err(err)?;
    if meta.deleted_at.is_some() || is_private(&meta) {
        return Err(format!("Nicht gefunden: {id}"));
    }
    Ok(meta)
}

pub(crate) fn title(meta: &DocumentMeta) -> String {
    if meta.title.trim().is_empty() {
        "(ohne Titel)".into()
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
        time::format(meta.anchor_at, &meta.anchor_tz),
        meta.id
    )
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

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// Suchwörter (als Wortanfang gesucht, alle müssen im selben Absatz oder im Titel stehen).
    /// `#tag` filtert nach Tag.
    pub query: String,
    /// Höchstzahl der Treffer (Standard 20, höchstens 100).
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListArgs {
    /// Frühester Ankerzeitpunkt, ISO 8601 (z. B. `2026-12-01` oder `2026-12-01T09:00`).
    /// Ohne Offset gilt die lokale Zeitzone.
    pub from: Option<String>,
    /// Spätester Ankerzeitpunkt, ISO 8601. Ein reines Datum zählt bis Tagesende.
    pub to: Option<String>,
    /// Nur Dokumente mit diesem Tag (ohne `#`).
    pub tag: Option<String>,
    /// Höchstzahl (Standard 30, höchstens 200). Neueste Ankerzeit zuerst.
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadArgs {
    /// ID des Dokuments.
    pub id: String,
    /// Optional: Stand zu diesem Zeitpunkt (ISO 8601) statt des aktuellen Stands.
    pub at: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AroundArgs {
    /// Bezugsdokument. Entweder `id` oder `time` angeben.
    pub id: Option<String>,
    /// Bezugszeitpunkt, ISO 8601. Entweder `id` oder `time` angeben.
    pub time: Option<String>,
    /// Fenster in Stunden vor und nach dem Bezugspunkt (Standard 24, höchstens 744 = 31 Tage).
    pub window_hours: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct HistoryArgs {
    /// ID des Dokuments.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateArgs {
    /// Inhalt als einfaches Markdown: Absätze, `#`-Überschriften, Listen (`-`, `1.`),
    /// Aufgaben (`- [ ]`), Zitate (`>`), Codeblöcke. `#wort` im Text wird zum Tag,
    /// `[@Name](person:ID)` zur Erwähnung einer Person (ID aus `search_people`).
    pub text: String,
    /// Optionaler Titel.
    pub title: Option<String>,
    /// Ankerzeitpunkt, ISO 8601 (Standard: jetzt). Der Zeitpunkt, auf den sich die Notiz bezieht,
    /// z. B. der Beginn eines Termins.
    pub anchor: Option<String>,
}

// ------------------------------------------------------------------------- Lesen

pub fn search(store: &Store, a: SearchArgs) -> ToolResult {
    let limit = a.limit.unwrap_or(20).clamp(1, 100);
    // Mehr holen, weil private Treffer danach herausfallen.
    let hits = store.search(&a.query, limit * 2).map_err(err)?;
    let out = hits
        .into_iter()
        .filter(|h| !is_private(&h.meta))
        .take(limit)
        .map(|h| {
            let excerpt = h
                .excerpt
                .replace([context_core::HIT_START, context_core::HIT_END], "**");
            let mut m = h.meta;
            m.snippet = excerpt;
            (m, String::new())
        });
    Ok(list(out, "Keine Treffer."))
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
    let docs = store
        .list_documents(from, to, a.tag.as_deref())
        .map_err(err)?;
    let visible: Vec<DocumentMeta> = docs.into_iter().filter(|m| !is_private(m)).collect();
    let total = visible.len();
    let mut out = list(
        visible.into_iter().take(limit).map(|m| (m, String::new())),
        "Keine Dokumente in diesem Zeitraum.",
    );
    if total > limit {
        out.push_str(&format!(
            "\n\n({limit} von {total} angezeigt; Zeitraum mit `from`/`to` eingrenzen.)"
        ));
    }
    Ok(out)
}

pub fn read_note(store: &Store, a: ReadArgs, tz: &TimeZone) -> ToolResult {
    let meta = visible_meta(store, &a.id)?;
    let (blocks, state) = match a.at.as_deref() {
        Some(at) => {
            let ms = time::parse(at, tz, false)?;
            if ms < meta.created_at {
                return Err("Zu diesem Zeitpunkt gab es das Dokument noch nicht.".into());
            }
            let blocks = store.document_at(&a.id, ms).map_err(err)?;
            (
                blocks,
                format!(
                    "\nStand: {} (frühere Fassung)",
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
    let mut body = markdown::to_markdown(&blocks, &names);
    if body.chars().count() > MAX_DOC_CHARS {
        body = context_core::blocks::truncate(&body, MAX_DOC_CHARS);
        body.push_str("\n\n(gekürzt)");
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
    Ok(format!(
        "# {}\nid: `{}`\nAnkerzeit: {}\nTags: {tags}\nZuletzt geändert: {}{state}\n\n---\n\n{}",
        title(&meta),
        meta.id,
        time::format(meta.anchor_at, &meta.anchor_tz),
        time::format(meta.updated_at, &meta.anchor_tz),
        if body.is_empty() {
            "(leer)".into()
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
                        shared
                            .push_str(&format!(" · gemeinsame Tags: {}", n.shared_tags.join(", ")));
                    }
                    if !n.shared_people.is_empty() {
                        shared.push_str(&format!(
                            " · gemeinsame Personen: {}",
                            n.shared_people.join(", ")
                        ));
                    }
                    (n.meta, format!(" · {}{shared}", time::delta(n.delta_ms)))
                }),
                "Keine.",
            );
            let parallel = store.parallel(id, 5 * 60_000, 20).map_err(err)?;
            let parallel = list(
                parallel
                    .into_iter()
                    .filter(|p| !is_private(&p.meta))
                    .map(|p| {
                        let when = format!(
                            " · bearbeitet {} bis {}",
                            time::format(p.from, &p.meta.anchor_tz),
                            time::format(p.to, &p.meta.anchor_tz)
                        );
                        (p.meta, when)
                    }),
                "Keine.",
            );
            let back = store.backlinks(id).map_err(err)?;
            let back = list(
                back.into_iter()
                    .filter(|m| !is_private(m))
                    .map(|m| (m, String::new())),
                "Keine.",
            );
            Ok(format!(
                "Bezug: **{}** · {}\n\n## Zeitlich nah (±{hours} h, nach Abstand)\n{near}\n\n\
                 ## Parallel bearbeitet (in denselben Zeiträumen geändert)\n{parallel}\n\n\
                 ## Verweisen auf dieses Dokument (Backlinks)\n{back}",
                title(&me),
                time::format(me.anchor_at, &me.anchor_tz)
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
                "Bezug: {} · ±{hours} h, nach Abstand\n\n{}",
                time::format(at, &tz_name),
                list(
                    docs.into_iter().map(|m| {
                        let d = format!(" · {}", time::delta(m.anchor_at - at));
                        (m, d)
                    }),
                    "Keine Dokumente in diesem Zeitraum."
                )
            ))
        }
        (None, None) => Err("Entweder `id` oder `time` angeben.".into()),
    }
}

pub fn history(store: &Store, a: HistoryArgs) -> ToolResult {
    let meta = visible_meta(store, &a.id)?;
    let points = store.history(&a.id).map_err(err)?;
    if points.is_empty() {
        return Ok("Noch keine Bearbeitungen.".into());
    }
    let lines: Vec<String> = points
        .iter()
        .map(|p| format!("- {}", time::format(p.at, &meta.anchor_tz)))
        .collect();
    Ok(format!(
        "{} Bearbeitungsstände von **{}** (älteste zuerst). Einen Stand mit `read_note` und `at` lesen.\n{}",
        points.len(),
        title(&meta),
        lines.join("\n")
    ))
}

// ------------------------------------------------------------------------- Schreiben

/// Legt ein neues Dokument an und gibt dessen ID zurück (zweiter Wert für Ereignisse).
pub fn create_note(
    store: &mut Store,
    a: CreateArgs,
    tz: &TimeZone,
    now: i64,
) -> Result<(String, String), String> {
    if a.text.trim().is_empty() && a.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return Err("Text oder Titel angeben.".into());
    }
    let anchor = a
        .anchor
        .as_deref()
        .map(|s| time::parse(s, tz, false))
        .transpose()?;
    let tz_name = tz.iana_name().unwrap_or("UTC").to_string();
    let meta = store.create_document(now, &tz_name, anchor).map_err(err)?;
    if let Some(t) = a.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        store.set_title(&meta.id, t, now).map_err(err)?;
    }
    let blocks = markdown::from_markdown(&a.text, &|id| {
        crate::people::visible_name(store, id).is_some()
    });
    if !blocks.is_empty() {
        store.save_document(&meta.id, &blocks, now).map_err(err)?;
    }
    let meta = store.get_meta(&meta.id).map_err(err)?;
    Ok((
        format!(
            "Angelegt: **{}** · {} · id: `{}`",
            title(&meta),
            time::format(meta.anchor_at, &meta.anchor_tz),
            meta.id
        ),
        meta.id,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use context_core::Block;
    use serde_json::json;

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
        assert!(out.contains("1 von 2 angezeigt"), "{out}");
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
            },
            &tz(),
        )
        .unwrap();
        assert!(before.contains("Preise besorgen #verein"), "{before}");
        assert!(before.contains("frühere Fassung"), "{before}");
        assert!(read_note(&s, ReadArgs { id: p, at: None }, &tz()).is_err());
        s.trash(&a, T0 + 4 * H).unwrap();
        assert!(read_note(&s, ReadArgs { id: a, at: None }, &tz()).is_err());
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
        assert!(out.contains("gemeinsame Tags: verein"), "{out}");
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
        assert!(out.starts_with("1 Bearbeitungsstände"), "{out}");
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
}
