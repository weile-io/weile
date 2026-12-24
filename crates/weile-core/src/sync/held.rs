//! Leere neue Notizen zurückhalten (Regel 4.9): Ein frisch angelegtes Dokument steht in
//! `sync_held`, bis es Inhalt hat. Erst dann werden seine Versionen neu protokolliert und damit
//! für den Abgleich sichtbar.

use rusqlite::{params, Transaction};

use super::log::{log_change, ChangeKind};
use super::stamp::Stamper;
use crate::store::never_had_content;
use crate::Result;

/// Hält das Dokument zurück, bis es Inhalt hat.
pub(crate) fn hold(tx: &Transaction, doc: &str) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO sync_held (document_id) VALUES (?1)",
        [doc],
    )?;
    Ok(())
}

/// Gibt ein gehaltenes Dokument frei, sobald es Inhalt hat: Alle seine Versionen werden mit
/// unverändertem `rev`/`hlc` neu protokolliert (neue, höhere `seq`), damit der nächste Abgleich
/// sie vollständig und nie leer überträgt. Reihenfolge: `(hlc, Art, version_id)`.
pub(crate) fn release_if_content(tx: &Transaction, stamper: &Stamper, doc: &str) -> Result<()> {
    let held: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_held WHERE document_id = ?1)",
        [doc],
        |r| r.get(0),
    )?;
    if !held || never_had_content(tx, doc)? {
        return Ok(());
    }
    tx.execute("DELETE FROM sync_held WHERE document_id = ?1", [doc])?;
    let mut all: Vec<(i64, ChangeKind, i64, String, i64)> = Vec::new();
    for kind in [
        ChangeKind::Block,
        ChangeKind::Structure,
        ChangeKind::Document,
    ] {
        let mut stmt = tx.prepare(&format!(
            "SELECT hlc, version_id, uid, rev FROM {} WHERE document_id = ?1 AND uid IS NOT NULL",
            kind.table()
        ))?;
        let rows = stmt
            .query_map(params![doc], |r| {
                Ok((r.get(0)?, kind, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        all.extend(rows);
    }
    all.sort_by(|a, b| (a.0, a.1.as_str(), a.2).cmp(&(b.0, b.1.as_str(), b.2)));
    for (hlc, kind, _, uid, rev) in all {
        log_change(tx, stamper.device(), kind, &uid, rev, hlc)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{Block, Store};
    use serde_json::json;

    const TZ: &str = "Europe/Berlin";
    const T0: i64 = 1_796_000_000_000;

    fn para(id: &str, t: &str) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: if t.is_empty() {
                Some(json!([]))
            } else {
                Some(json!([{"type": "text", "text": t, "styles": {}}]))
            },
            children: vec![],
        }
    }

    fn store() -> Store {
        Store::open_in_memory()
            .unwrap()
            .with_device("dev-a")
            .unwrap()
    }

    fn is_held(s: &Store, id: &str) -> bool {
        s.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_held WHERE document_id = ?1)",
                [id],
                |r| r.get(0),
            )
            .unwrap()
    }

    fn max_seq(s: &Store) -> i64 {
        s.conn
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM sync_changes", [], |r| {
                r.get(0)
            })
            .unwrap()
    }

    #[test]
    fn new_empty_document_is_held_until_content() {
        let mut s = store();
        let id = s.create_document(T0, TZ, None).unwrap().id;
        assert!(is_held(&s, &id));
        s.save_document(&id, &[para("a", "")], T0 + 1_000).unwrap();
        assert!(is_held(&s, &id), "leerer Absatz ist kein Inhalt");
        let before = max_seq(&s);
        s.save_document(&id, &[para("a", "Text")], T0 + 2_000)
            .unwrap();
        assert!(!is_held(&s, &id));
        let uids: Vec<(String, i64)> = s
            .conn
            .prepare(
                "SELECT c.uid, c.seq FROM sync_changes c WHERE c.uid IN ( \
                   SELECT uid FROM block_versions WHERE document_id = ?1 \
                   UNION SELECT uid FROM structure_versions WHERE document_id = ?1 \
                   UNION SELECT uid FROM document_versions WHERE document_id = ?1)",
            )
            .unwrap()
            .query_map([&id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        assert!(uids.len() >= 3, "Block, Struktur und Dokument");
        for (uid, seq) in uids {
            assert!(seq > before, "{uid} neu protokolliert");
        }
        assert!(s.sync_invariant_violations().unwrap().is_empty());
    }

    /// Auch eine Adresse ohne Anhang (eingebettetes Bild) geht an die anderen Geräte.
    #[test]
    fn an_embedded_file_releases_the_document() {
        let mut s = store();
        let id = s.create_document(T0, TZ, None).unwrap().id;
        let image = |url: &str| Block {
            kind: "image".into(),
            props: json!({ "url": url }),
            content: None,
            ..para("a", "")
        };
        s.save_document(&id, &[image("")], T0 + 1_000).unwrap();
        assert!(is_held(&s, &id), "noch kein Bild gewählt");
        s.save_document(&id, &[image("https://example.org/a.png")], T0 + 2_000)
            .unwrap();
        assert!(!is_held(&s, &id));
    }

    #[test]
    fn title_releases_document() {
        let mut s = store();
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.set_title(&id, "Titel", T0 + 1_000).unwrap();
        assert!(!is_held(&s, &id));
    }

    #[test]
    fn topic_with_title_is_not_held() {
        let mut s = store();
        let t = s.create_topic(T0, TZ, "Thema").unwrap();
        assert!(!is_held(&s, &t.id));
        let e = s.create_topic(T0, TZ, "").unwrap();
        assert!(is_held(&s, &e.id));
    }

    #[test]
    fn discard_if_empty_clears_held_row() {
        let mut s = store();
        let id = s.create_document(T0, TZ, None).unwrap().id;
        assert!(s.discard_if_empty(&id).unwrap());
        assert!(!is_held(&s, &id));
    }

    #[test]
    fn save_stays_fast_with_long_history() {
        let mut s = store().with_coalesce_ms(0);
        let id = s.create_document(T0, TZ, None).unwrap().id;
        let mut t = T0;
        let mut step = || {
            t += 1_000;
            t
        };
        s.save_document(&id, &[para("a", "Anfang")], step())
            .unwrap();
        for i in 0..2_000 {
            let blocks = if i % 2 == 0 {
                vec![para("a", "Anfang"), para("b", "zwei")]
            } else {
                vec![para("a", "Anfang")]
            };
            s.save_document(&id, &blocks, step()).unwrap();
        }
        let started = std::time::Instant::now();
        for i in 0..100 {
            s.save_document(&id, &[para("a", &format!("Text {i}"))], step())
                .unwrap();
        }
        assert!(
            started.elapsed().as_secs() < 5,
            "zu langsam: {:?}",
            started.elapsed()
        );
    }
}
