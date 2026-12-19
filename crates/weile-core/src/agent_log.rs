//! Zugriffsprotokoll für KI-Agenten (MCP): Welches Werkzeug wurde wann aufgerufen, mit welchen
//! Angaben, und welche Dokumente und Personen gingen dabei an den Agenten?
//!
//! Gespeichert werden nur IDs, keine Inhalte. Titel und Namen löst `agent_log` beim Lesen auf;
//! endgültig gelöschte Dokumente fallen dabei heraus, ihr Titel steht also nirgends mehr.
//! Begrenzt auf [`KEEP_DAYS`] Tage und [`KEEP_ENTRIES`] Einträge, damit die Tabelle nicht wächst.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::{Result, Store};

/// Einträge älter als so viele Tage werden beim Schreiben entfernt.
pub const KEEP_DAYS: i64 = 90;
/// Höchstens so viele Einträge bleiben stehen.
pub const KEEP_ENTRIES: i64 = 2000;
/// Länge der gespeicherten Angaben (`args`), danach wird gekürzt.
const MAX_ARGS: usize = 500;
/// Höchstens so viele IDs je Eintrag.
const MAX_REFS: usize = 200;
const DAY: i64 = 86_400_000;

/// Was ein Eintrag an den Agenten gegeben hat, für die Anzeige aufgelöst.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentLogRef {
    pub id: String,
    /// `note`, `topic` oder `person` (`documents.kind` hat eine CHECK-Bedingung).
    #[cfg_attr(feature = "ts", ts(type = "'note' | 'topic' | 'person'"))]
    pub kind: String,
    /// Titel bzw. Name, wie er jetzt heißt (leer bei Dokumenten ohne Titel).
    pub label: String,
    /// Ankerzeit (Dokumente), damit Notizen ohne Titel wie überall nach ihrem Zeitpunkt heißen.
    pub anchor_at: Option<i64>,
    /// Liegt im Papierkorb.
    pub deleted: bool,
    /// Trägt `#privat`/`#private`: Der Agent hat nur die ID gesehen (z. B. in einem Link aus
    /// einer anderen Notiz), weder Titel noch Inhalt.
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentLogEntry {
    pub id: i64,
    pub at: i64,
    pub tool: String,
    /// Angaben des Aufrufs (JSON, gekürzt).
    pub args: String,
    pub ok: bool,
    pub refs: Vec<AgentLogRef>,
}

/// Kürzt auf höchstens `max` Zeichen (an einer Zeichengrenze) und hängt „…“ an.
fn shorten(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// Alle UUIDs (8-4-4-4-12 Hexziffern) in einem Text, in der Reihenfolge ihres ersten Auftretens.
/// So findet das Protokoll heraus, welche Dokumente und Personen eine Werkzeug-Ausgabe enthielt,
/// ohne dass jedes Werkzeug sie eigens melden muss.
pub fn ids_in(text: &str) -> Vec<String> {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let b = text.as_bytes();
    let hex = |c: u8| c.is_ascii_hexdigit();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i + 36 <= b.len() {
        let boundary_before = i == 0 || !(hex(b[i - 1]) || b[i - 1] == b'-');
        let boundary_after = i + 36 == b.len() || !(hex(b[i + 36]) || b[i + 36] == b'-');
        let mut pos = i;
        let mut ok = boundary_before && boundary_after;
        for (g, len) in GROUPS.iter().enumerate() {
            if !ok {
                break;
            }
            ok = b[pos..pos + len].iter().all(|&c| hex(c));
            pos += len;
            if g < 4 {
                ok = ok && b[pos] == b'-';
                pos += 1;
            }
        }
        if ok {
            let id = text[i..i + 36].to_ascii_lowercase();
            if !out.contains(&id) {
                out.push(id);
            }
            i += 36;
        } else {
            i += 1;
        }
    }
    out
}

impl Store {
    /// Schreibt einen Eintrag und räumt alte Einträge weg.
    pub fn record_agent_call(
        &mut self,
        at: i64,
        tool: &str,
        args: &str,
        ok: bool,
        refs: &[String],
    ) -> Result<()> {
        let refs: Vec<&String> = refs.iter().take(MAX_REFS).collect();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO agent_log (at, tool, args, ok, refs) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                at,
                tool,
                shorten(args, MAX_ARGS),
                ok,
                serde_json::to_string(&refs)?
            ],
        )?;
        tx.execute(
            "DELETE FROM agent_log WHERE at < ?1 OR id NOT IN \
             (SELECT id FROM agent_log ORDER BY id DESC LIMIT ?2)",
            params![at - KEEP_DAYS * DAY, KEEP_ENTRIES],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Die neuesten Einträge zuerst, höchstens `limit`. IDs, die weder ein Dokument noch eine
    /// Person (mehr) sind, fallen weg.
    pub fn agent_log(&self, limit: usize) -> Result<Vec<AgentLogEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, at, tool, args, ok, refs FROM agent_log ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut doc = self.conn.prepare(
            // Privat-Tags wie in weile-mcp (`PRIVATE_TAGS`).
            "SELECT title, kind, deleted_at IS NOT NULL, anchor_at, \
             EXISTS (SELECT 1 FROM tags t WHERE t.document_id = d.id AND t.tag IN ('privat', 'private')) \
             FROM documents d WHERE id = ?1",
        )?;
        let mut person = self
            .conn
            .prepare("SELECT display_name, deleted_at IS NOT NULL FROM people WHERE id = ?1")?;
        let mut out = Vec::with_capacity(rows.len());
        for (id, at, tool, args, ok, refs) in rows {
            let ids: Vec<String> = serde_json::from_str(&refs).unwrap_or_default();
            let mut resolved = Vec::new();
            for rid in ids {
                let d = doc
                    .query_row(params![rid], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, bool>(2)?,
                            r.get::<_, i64>(3)?,
                            r.get::<_, bool>(4)?,
                        ))
                    })
                    .optional()?;
                if let Some((label, kind, deleted, anchor, private)) = d {
                    resolved.push(AgentLogRef {
                        id: rid,
                        kind,
                        label,
                        anchor_at: Some(anchor),
                        deleted,
                        private,
                    });
                    continue;
                }
                let p = person
                    .query_row(params![rid], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))
                    .optional()?;
                if let Some((label, deleted)) = p {
                    resolved.push(AgentLogRef {
                        id: rid,
                        kind: "person".into(),
                        label,
                        anchor_at: None,
                        deleted,
                        private: false,
                    });
                }
            }
            out.push(AgentLogEntry {
                id,
                at,
                tool,
                args,
                ok,
                refs: resolved,
            });
        }
        Ok(out)
    }

    /// Löscht das ganze Protokoll.
    pub fn clear_agent_log(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM agent_log", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_ids_once_in_order() {
        let a = "01a27ef3-e19e-7265-8f9b-2929ece9a9c1";
        let b = "01A27EF3-E1A1-7668-912B-62DDF545BB81";
        let text = format!("- **X** · id: `{a}`\n[[Y]](weile:{b}) and again {a}; not-{a}x");
        assert_eq!(ids_in(&text), vec![a.to_string(), b.to_ascii_lowercase()]);
        assert!(ids_in("01a27ef3-e19e-7265-8f9b-2929ece9a9c").is_empty());
        assert!(ids_in("").is_empty());
        assert_eq!(ids_in(&format!("ä{a}ö")), vec![a.to_string()]);
    }

    #[test]
    fn shortens_at_char_boundary() {
        assert_eq!(shorten("äöü", 2), "äö…");
        assert_eq!(shorten("abc", 3), "abc");
    }
}
