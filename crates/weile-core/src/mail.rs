//! Mail-Eingang (F11): Buchführung, welche Mails schon importiert sind.
//!
//! Abholen, Auswerten und das Anlegen der Notiz macht `weile-mail`; hier liegt nur die Tabelle
//! `mail_imports`, die Dubletten verhindert (Migration 0012).

use rusqlite::{params, OptionalExtension};
use serde_json::json;

use crate::sync::log::ChangeKind;
use crate::sync::sets;
use crate::{Result, Store};

impl Store {
    /// Wurde die Mail mit diesem Schlüssel (siehe Migration 0012) schon importiert? Gibt die Notiz
    /// zurück, falls sie noch existiert (`Some(None)`: importiert, die Notiz ist aber endgültig
    /// gelöscht oder von einem anderen Gerät noch nicht angekommen).
    pub fn mail_import(&self, message_key: &str) -> Result<Option<Option<String>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT d.id FROM mail_imports m LEFT JOIN documents d ON d.id = m.document_id \
                 WHERE m.message_key = ?1",
                params![message_key],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?)
    }

    /// Merkt sich, dass die Mail importiert wurde. Ist sie schon vermerkt (auch von einem anderen
    /// Gerät), bleibt es beim vorhandenen Eintrag: Mengen sind unveränderlich (`sync::sets`).
    pub fn record_mail_import(
        &mut self,
        message_key: &str,
        document_id: &str,
        now: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        let rec = json!({
            "message_key": message_key, "document_id": document_id, "imported_at": now,
        });
        sets::insert_local(&tx, &mut self.stamper, ChangeKind::MailImport, rec, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Anzahl importierter Mails (für die Einstellungen).
    pub fn mail_import_count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM mail_imports", [], |r| r.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_finds_imports() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.mail_import("<a@b>").unwrap(), None);
        let doc = s.create_document(1_000, "Europe/Berlin", None).unwrap();
        s.record_mail_import("<a@b>", &doc.id, 2_000).unwrap();
        assert_eq!(s.mail_import("<a@b>").unwrap(), Some(Some(doc.id.clone())));
        assert_eq!(s.mail_import_count().unwrap(), 1);
        // Ein zweites Mal ist kein Fehler (etwa nach einem gescheiterten Verschieben).
        s.record_mail_import("<a@b>", &doc.id, 3_000).unwrap();
        assert_eq!(s.mail_import_count().unwrap(), 1);
    }

    #[test]
    fn purged_note_keeps_the_record() {
        let mut s = Store::open_in_memory().unwrap();
        let doc = s.create_document(1_000, "Europe/Berlin", None).unwrap();
        s.record_mail_import("<a@b>", &doc.id, 2_000).unwrap();
        s.trash(&doc.id, 3_000).unwrap();
        s.purge(&doc.id, 4_000).unwrap();
        // Die Mail kommt nicht wieder, auch wenn die Notiz weg ist.
        assert_eq!(s.mail_import("<a@b>").unwrap(), Some(None));
    }
}
