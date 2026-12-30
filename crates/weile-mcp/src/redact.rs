//! Privat-sichere Textauszüge für Agenten.
//!
//! Der in der Datenbank gespeicherte Auszug (`documents.snippet`) und der Suchindex
//! (`blocks_fts`) lösen Links auf andere Dokumente mit deren **Titel** auf (`@Titel`), ohne auf
//! `#privat` zu achten: `weile_core` baut sie für die eigene Oberfläche des Nutzers, der alles
//! sehen darf. Gäbe der MCP-Server sie unverändert aus, läse ein Agent den Titel einer privaten
//! Notiz, sobald eine sichtbare Notiz darauf verlinkt (der Inhalt bleibt verborgen, der Titel
//! nicht).
//!
//! Deshalb bildet der Server den Auszug für Agenten hier **neu**, aus dem aktuellen Stand des
//! Dokuments und mit einem Namensauflöser, der Titel von privaten und gelöschten Dokumenten
//! weglässt (wie `read_note` es über `markdown` schon tut). Weil der Auszug bei jedem Aufruf frisch
//! entsteht, wirkt ein später gesetztes `#privat` sofort; der gespeicherte Auszug bleibt
//! unberührt, die Oberfläche des Nutzers ändert sich nicht.

use weile_core::blocks::{bookmark_text, extract_with, join_inline, truncate, Ref, BOOKMARK_TYPE};
use weile_core::{attachments, Block, Store};

use crate::people::visible_name;
use crate::tools::{is_private, title};

/// So lang wie der gespeicherte Auszug in `weile_core` (`SNIPPET_CHARS`).
const SNIPPET_CHARS: usize = 200;

/// Löst Verweise im Text auf, aber nie auf den Titel eines privaten oder gelöschten Dokuments.
fn name_of(store: &Store, r: Ref) -> Option<String> {
    match r {
        Ref::Document(id) => store
            .get_meta(id)
            .ok()
            .filter(|m| m.deleted_at.is_none() && !is_private(m))
            .map(|m| title(&m)),
        // Personen sind nie privat (ARCHITECTURE.md 6.9); der Papierkorb zählt wie überall.
        Ref::Person(id) => visible_name(store, id),
    }
}

/// Lesbarer Text eines einzelnen Blocks, Verweise privat-sicher aufgelöst. Bookmark- und
/// Dateiblöcke tragen ihren Text in den Eigenschaften, nicht im Inhalt (wie `extract_block` in
/// `weile_core`).
fn block_text(store: &Store, b: &Block) -> String {
    let resolve = |r: Ref| name_of(store, r);
    let mut text = extract_with(b.content.as_ref(), &resolve).text;
    if b.kind == BOOKMARK_TYPE {
        text = join_inline(&bookmark_text(&b.props));
    } else if b
        .props
        .get("url")
        .and_then(|u| u.as_str())
        .is_some_and(|u| u.starts_with(attachments::URL_PREFIX))
    {
        let words: Vec<String> = ["name", "caption"]
            .iter()
            .filter_map(|k| b.props.get(*k).and_then(|v| v.as_str()))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !words.is_empty() {
            text = join_inline(
                &std::iter::once(text)
                    .chain(words)
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>(),
            );
        }
    }
    text
}

fn walk(store: &Store, blocks: &[Block], out: &mut Vec<String>) {
    for b in blocks {
        let t = block_text(store, b);
        if !t.is_empty() {
            out.push(t);
        }
        walk(store, &b.children, out);
    }
}

/// Ganzer privat-sicherer Text eines Dokuments (ungekürzt), Verweise auf private oder gelöschte
/// Ziele weggelassen. Grundlage für den Auszug und für die Treffer-Nachprüfung im Agentenpfad
/// (`search`). Leerer String, wenn das Dokument nicht lesbar ist.
pub(crate) fn full_text(store: &Store, id: &str) -> String {
    let Ok(doc) = store.get_document(id) else {
        return String::new();
    };
    let mut out = Vec::new();
    walk(store, &doc.blocks, &mut out);
    out.join(" ")
}

/// Kürzt einen agenten-sichtbaren Text auf die Länge des gespeicherten Auszugs.
pub(crate) fn snippet_from(text: &str) -> String {
    truncate(text, SNIPPET_CHARS)
}

/// Privat-sicherer Textauszug eines Dokuments (ersetzt `meta.snippet` für Agenten). Leerer String,
/// wenn das Dokument nicht lesbar ist.
pub(crate) fn snippet(store: &Store, id: &str) -> String {
    snippet_from(&full_text(store, id))
}

/// Setzt `meta.snippet` auf den privat-sicheren Auszug und gibt die Metadaten zurück.
pub(crate) fn with_snippet(
    store: &Store,
    mut meta: weile_core::DocumentMeta,
) -> weile_core::DocumentMeta {
    meta.snippet = snippet(store, &meta.id);
    meta
}

/// Privat-sicherer Text eines einzelnen Blocks (für den Aufgabentext). Leerer String, wenn
/// Dokument oder Block fehlen.
pub(crate) fn task_text(store: &Store, document_id: &str, block_id: &str) -> String {
    let Ok(doc) = store.get_document(document_id) else {
        return String::new();
    };
    fn find<'a>(blocks: &'a [Block], id: &str) -> Option<&'a Block> {
        for b in blocks {
            if b.id == id {
                return Some(b);
            }
            if let Some(found) = find(&b.children, id) {
                return Some(found);
            }
        }
        None
    }
    find(&doc.blocks, block_id)
        .map(|b| block_text(store, b))
        .unwrap_or_default()
}
