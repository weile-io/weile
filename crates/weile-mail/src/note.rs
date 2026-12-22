//! Aus einer Mail eine Notiz machen.

use std::path::Path;

use serde_json::json;
use weile_core::attachments::{block_kind, PreparedFile};
use weile_core::{tr, Block, DocumentMeta, Store};
use weile_mcp::markdown::{from_markdown, Known};

use crate::parse::Incoming;

/// Tag, den jede Notiz aus dem Mail-Eingang bekommt (Suche: `#mail`).
pub const TAG: &str = "mail";
/// Ein `Date` mehr als so weit in der Zukunft gilt als falsch (Uhr des Handys verstellt).
const FUTURE_SLACK_MS: i64 = 10 * 60 * 1000;
/// Ein `Date` vor 1990 gilt als falsch.
const EARLIEST_MS: i64 = 631_152_000_000;

/// Zeitpunkt der Notiz: `Date` der Mail, sonst Eingang beim Server, sonst jetzt.
pub fn anchor_time(date: Option<i64>, received: Option<i64>, now: i64) -> i64 {
    let plausible = |t: &i64| *t >= EARLIEST_MS && *t <= now + FUTURE_SLACK_MS;
    date.filter(plausible)
        .or(received.filter(plausible))
        .unwrap_or(now)
}

/// Text der Mail → Blöcke. Markdown wie bei Agenten (Listen, Checklisten, `#tag`), aber ohne
/// Verweise auf Dokumente oder Personen: Eine Mail darf nichts in der Bibliothek verlinken.
fn text_blocks(text: &str) -> Vec<Block> {
    let none = |_: &str| false;
    from_markdown(
        text,
        &Known {
            document: &none,
            person: &none,
        },
    )
}

/// Letzter Absatz: woher die Notiz stammt, kursiv, mit `#mail`. Steht am Ende, damit der
/// Textanfang in der Timeline der Inhalt der Mail ist.
fn origin_block(from: &str) -> Block {
    let label = tr!("Per Mail von {from} ", "By mail from {from} ");
    Block {
        id: uuid::Uuid::now_v7().to_string(),
        kind: "paragraph".into(),
        props: json!({ "textColor": "default", "backgroundColor": "default", "textAlignment": "left" }),
        content: Some(json!([
            { "type": "text", "text": label, "styles": { "italic": true } },
            { "type": "tag", "props": { "name": TAG } },
        ])),
        children: Vec::new(),
    }
}

/// Hasht und schreibt die Anhänge der Mail in den Ordner der Anhänge `dir`, ohne den `Store`: Das
/// dauert bei großen. Scheitert einer, bleibt keiner liegen.
pub fn write_files(dir: &Path, mail: &Incoming) -> weile_core::Result<Vec<PreparedFile>> {
    let write = |f: &crate::parse::Part| PreparedFile::write(dir, &f.name, &f.mime, &f.bytes);
    mail.files.iter().map(write).collect()
}

/// Legt die Notiz an: Betreff als Titel, Text, Anhänge, Herkunft. `files` sind die geschriebenen
/// Anhänge von `mail` ([`write_files`]). Gibt die Notiz zurück.
pub fn create_note(
    store: &mut Store,
    mail: &Incoming,
    files: Vec<PreparedFile>,
    received: Option<i64>,
    tz: &str,
    now: i64,
) -> weile_core::Result<DocumentMeta> {
    let mut blocks = text_blocks(&mail.text);
    // Erst alle Dateien speichern; scheitert eine, entsteht keine halbe Notiz.
    let mut file_blocks = Vec::new();
    for (f, file) in mail.files.iter().zip(files) {
        let added = store.add_prepared(file, now)?;
        file_blocks.push(Block {
            id: uuid::Uuid::now_v7().to_string(),
            kind: block_kind(&added.attachment.mime, &f.name).into(),
            props: json!({ "url": added.url, "name": f.name, "caption": "" }),
            content: None,
            children: Vec::new(),
        });
    }
    blocks.extend(file_blocks);
    let from = if mail.head.from_display.is_empty() {
        tr!("unbekannt", "unknown")
    } else {
        mail.head.from_display.clone()
    };
    blocks.push(origin_block(&from));
    let anchor = anchor_time(mail.head.date, received, now);
    let meta = store.create_document(now, tz, Some(anchor))?;
    if !mail.subject.is_empty() {
        store.set_title(&meta.id, &mail.subject, now)?;
    }
    store.save_document(&meta.id, &blocks, now)?;
    store.record_mail_import(&mail.head.key, &meta.id, now)?;
    store.get_meta(&meta.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{incoming, Head, Part};

    pub(crate) struct Dir(pub std::path::PathBuf);
    impl Dir {
        pub fn new(name: &str) -> Self {
            let p = std::env::temp_dir().join(format!(
                "weile-mail-{name}-{}-{}",
                std::process::id(),
                uuid::Uuid::now_v7()
            ));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn mail(text: &str, files: Vec<Part>) -> Incoming {
        Incoming {
            head: Head {
                from: vec!["me@example.org".into()],
                from_display: "Me <me@example.org>".into(),
                key: "k1".into(),
                date: Some(1_000_000_000_000),
                dmarc_fail: false,
            },
            subject: "Betreff".into(),
            text: text.into(),
            files,
        }
    }

    #[test]
    fn anchor_prefers_plausible_date() {
        let now = 2_000_000_000_000;
        assert_eq!(
            anchor_time(Some(1_900_000_000_000), Some(5), now),
            1_900_000_000_000
        );
        // Zukunft (Uhr verstellt) → Eingang beim Server.
        assert_eq!(
            anchor_time(Some(now + 3_600_000), Some(1_950_000_000_000), now),
            1_950_000_000_000
        );
        assert_eq!(anchor_time(Some(0), None, now), now);
    }

    #[test]
    fn creates_note_with_title_text_tags_files_and_origin() {
        let dir = Dir::new("note");
        let mut s = Store::open_in_memory()
            .unwrap()
            .with_attachments_dir(dir.0.clone());
        let png = Part {
            name: "bild.png".into(),
            mime: "image/png".into(),
            bytes: b"\x89PNG\r\n\x1a\n".to_vec(),
        };
        let m = mail("- [ ] Milch #einkauf\nBrot", vec![png]);
        let files = write_files(&dir.0, &m).unwrap();
        let meta =
            create_note(&mut s, &m, files, None, "Europe/Berlin", 2_000_000_000_000).unwrap();
        assert_eq!(meta.title, "Betreff");
        assert_eq!(meta.anchor_at, 1_000_000_000_000);
        assert_eq!(meta.anchor_tz, "Europe/Berlin");
        assert!(!meta.agent_created, "keine KI-Markierung");
        let mut tags = meta.tags.clone();
        tags.sort();
        assert_eq!(tags, ["einkauf", "mail"]);
        let doc = s.get_document(&meta.id).unwrap();
        let kinds: Vec<&str> = doc.blocks.iter().map(|b| b.kind.as_str()).collect();
        assert_eq!(kinds, ["checkListItem", "paragraph", "image", "paragraph"]);
        let url = doc.blocks[2].props["url"].as_str().unwrap();
        assert!(url.starts_with("attachment:"), "{url}");
        let origin = doc.blocks[3].content.as_ref().unwrap().to_string();
        assert!(origin.contains("me@example.org"), "{origin}");
        assert_eq!(s.mail_import("k1").unwrap(), Some(Some(meta.id.clone())));
        assert_eq!(meta.open_tasks, 1);
    }

    #[test]
    fn mail_text_cannot_link_into_the_library() {
        let mut s = Store::open_in_memory().unwrap();
        let other = s.create_document(1, "UTC", None).unwrap();
        let text = format!("Siehe [[Geheim]](weile:{})", other.id);
        let meta = create_note(&mut s, &mail(&text, vec![]), vec![], None, "UTC", 5).unwrap();
        assert!(s.backlinks(&other.id).unwrap().is_empty());
        assert!(!s.get_document(&meta.id).unwrap().blocks.iter().any(|b| b
            .content
            .as_ref()
            .is_some_and(|c| c.to_string().contains("docLink"))));
    }

    #[test]
    fn empty_mail_still_becomes_a_note() {
        let mut s = Store::open_in_memory().unwrap();
        let mut m = mail("", vec![]);
        m.subject.clear();
        let meta = create_note(&mut s, &m, vec![], None, "UTC", 5).unwrap();
        assert_eq!(meta.tags, ["mail"]);
    }

    #[test]
    fn real_mail_end_to_end() {
        let raw = "From: me@example.org\r\nSubject: Hi\r\nMessage-ID: <x@y>\r\n\r\nText\r\n";
        let m = incoming(raw.as_bytes()).unwrap();
        let mut s = Store::open_in_memory().unwrap();
        let meta = create_note(&mut s, &m, vec![], Some(42_000_000_000_000), "UTC", 5).unwrap();
        assert!(meta.snippet.starts_with("Text"), "{}", meta.snippet);
    }
}
