//! Konflikte lesen und auflösen (abgeleitete Daten in `sync_conflicts`).

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::edit::Object;
use super::log::ChangeKind;
use super::materialize::{
    fields_of_person, materialize_document, materialize_person, meta_fields, resolved_block,
};
use super::review::check_conflict;
use crate::people::{load_person, write_person_drafts};
use crate::store::{load_meta, settle_block, write_block_drafts, write_meta_drafts};
use crate::{tr, Error, Result, Store};

/// Ein offener Konflikt, wie er in `sync_conflicts` steht.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SyncConflict {
    /// `block`, `document` oder `person`.
    pub object_kind: String,
    /// Dokument-ID.
    pub object_id: String,
    /// Block-ID oder Feldname (`title`; bei Personen der Name des Datenfelds).
    pub target: String,
    /// `edit` oder `deleted`.
    pub kind: String,
    pub winner_uid: String,
    pub other_uids: Vec<String>,
}

/// Bedingung an `sync_conflicts`: Das Objekt liegt nicht im Papierkorb.
pub(super) const SHOWN: &str = "NOT EXISTS (SELECT 1 FROM documents d WHERE d.id = object_id \
     AND d.deleted_at IS NOT NULL AND object_kind <> 'person') \
     AND NOT EXISTS (SELECT 1 FROM people p WHERE p.id = object_id \
     AND p.deleted_at IS NOT NULL AND object_kind = 'person')";

/// Konflikte, für die die SQL-Bedingung `filter` gilt, alle oder nur die von `object_id`.
pub(super) fn load(
    conn: &Connection,
    object_id: Option<&str>,
    filter: &str,
) -> Result<Vec<SyncConflict>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT object_kind, object_id, target, kind, winner_uid, other_uids \
         FROM sync_conflicts WHERE (?1 IS NULL OR object_id = ?1) AND {filter} \
         ORDER BY object_kind, object_id, target"
    ))?;
    let rows = stmt
        .query_map([object_id], |r| {
            Ok((
                SyncConflict {
                    object_kind: r.get(0)?,
                    object_id: r.get(1)?,
                    target: r.get(2)?,
                    kind: r.get(3)?,
                    winner_uid: r.get(4)?,
                    other_uids: Vec::new(),
                },
                r.get::<_, String>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(c, others)| {
            Ok(SyncConflict {
                other_uids: serde_json::from_str(&others)?,
                ..c
            })
        })
        .collect()
}

impl Store {
    /// Alle offenen Konflikte, auch die im Papierkorb, sortiert nach `(object_kind, object_id, target)`.
    pub fn sync_conflicts(&self) -> Result<Vec<SyncConflict>> {
        load(&self.conn, None, "1")
    }

    /// Löst einen Konflikt, indem die Fassung `pick_uid` gewählt wird. Entschieden wird nur, was die Zeile nennt:
    /// - **Titel, Personenfeld:** Jeder Kopf mit einem anderen Wert, auch ein nicht genannter, bekommt eine
    ///   Fassung mit dem gewählten; alle übrigen Felder bleiben, wie sie in ihm stehen (`edit::Object::choose`).
    /// - **Block:** Die Zeile steht für den ganzen Block. Eine neue Fassung löst alle Köpfe ab; aus der
    ///   gewählten kommen nur die strittigen Felder, alles andere bleibt wie zusammengeführt (Spec 4.1).
    /// - **Gelöscht gegen bearbeitet:** Die Wahl der Löschung löscht. „Behalten“ löst nur die Löschung ab
    ///   (`edit::Object::keep`): Sind mehrere Fassungen strittig, steht danach deren Konflikt zur Wahl.
    ///
    /// Nie zusammengefasst.
    pub fn resolve_conflict(&mut self, c: &SyncConflict, pick_uid: &str, now: i64) -> Result<()> {
        self.resolve(c, pick_uid, None, now)
    }

    /// `seen`: Fingerabdruck dessen, was der Nutzer sah (`review`).
    pub(super) fn resolve(
        &mut self,
        c: &SyncConflict,
        pick_uid: &str,
        seen: Option<&str>,
        now: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        if let Some(seen) = seen {
            check_conflict(&tx, c, seen)?;
        }
        let row: Option<(String, String, String)> = tx
            .query_row(
                "SELECT kind, winner_uid, other_uids FROM sync_conflicts \
                 WHERE object_kind = ?1 AND object_id = ?2 AND target = ?3",
                params![c.object_kind, c.object_id, c.target],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((kind, winner, others)) = row else {
            return Err(Error::Invalid(tr!(
                "Der Konflikt besteht nicht mehr",
                "The conflict no longer exists"
            )));
        };
        let others: Vec<String> = serde_json::from_str(&others)?;
        if pick_uid != winner && !others.iter().any(|o| o == pick_uid) {
            return Err(Error::Invalid(tr!(
                "Fassung {pick_uid} gehört nicht zu diesem Konflikt",
                "Version {pick_uid} is not part of this conflict"
            )));
        }
        let doc = c.object_id.as_str();
        let stamper = &mut self.stamper;
        // Neu zusammengeführt wird unten in jedem Fall.
        match c.object_kind.as_str() {
            "block" => {
                let block = resolved_block(&tx, doc, &c.target, pick_uid)?;
                let object = Object::load(&tx, ChangeKind::Block, doc, Some(&c.target))?;
                match &block {
                    Some(b) if kind == "deleted" => {
                        let drafts = object.keep()?;
                        write_block_drafts(&tx, stamper, doc, "update", b, &drafts, now, false)?;
                    }
                    b => {
                        settle_block(&tx, stamper, doc, &c.target, b.as_ref(), now, false)?;
                    }
                }
            }
            "document" if c.target == "title" => {
                let meta = load_meta(&tx, doc)?;
                let object = Object::load(&tx, ChangeKind::Document, doc, None)?;
                let drafts = object.choose(&c.target, pick_uid, &meta_fields(&meta))?;
                write_meta_drafts(&tx, stamper, &meta, &object, &drafts, now)?;
            }
            "person" => {
                let p = load_person(&tx, doc)?;
                let object = Object::load(&tx, ChangeKind::Person, doc, None)?;
                let drafts = object.choose(&c.target, pick_uid, &fields_of_person(&p)?)?;
                write_person_drafts(&tx, stamper, &p, &object, &drafts, now)?;
            }
            _ => {
                return Err(Error::Invalid(tr!(
                    "Konflikte vom Typ {0} lassen sich nicht auflösen",
                    "Conflicts of kind {0} cannot be resolved",
                    c.object_kind
                )))
            }
        }
        if c.object_kind == "person" {
            materialize_person(&tx, doc)?;
        } else {
            materialize_document(&tx, doc, &self.parsed)?;
        }
        tx.commit()?;
        Ok(())
    }
}
