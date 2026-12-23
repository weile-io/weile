//! Konflikte lesen und auflösen (abgeleitete Daten in `sync_conflicts`).

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::edit::Object;
use super::log::ChangeKind;
use super::materialize::{
    fields_of_person, materialize_document, materialize_person, meta_fields, resolved_block,
};
use crate::people::{load_person, write_person_drafts};
use crate::store::{load_meta, settle_block, write_block_drafts, write_meta_drafts};
use crate::{tr, Error, Result, Store};

/// Ein offener Konflikt, wie er in `sync_conflicts` steht.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

impl Store {
    /// Alle offenen Konflikte, sortiert nach `(object_kind, object_id, target)`.
    pub fn sync_conflicts(&self) -> Result<Vec<SyncConflict>> {
        let mut stmt = self.conn.prepare(
            "SELECT object_kind, object_id, target, kind, winner_uid, other_uids \
             FROM sync_conflicts ORDER BY object_kind, object_id, target",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(
                |(object_kind, object_id, target, kind, winner_uid, others)| {
                    Ok(SyncConflict {
                        object_kind,
                        object_id,
                        target,
                        kind,
                        winner_uid,
                        other_uids: serde_json::from_str(&others)?,
                    })
                },
            )
            .collect()
    }

    /// Löst einen Konflikt, indem die Fassung `pick_uid` gewählt wird. Entschieden wird nur, was die Zeile nennt:
    /// - **Titel, Personenfeld:** Jeder Kopf mit einem anderen Wert bekommt eine Fassung mit dem gewählten,
    ///   alle übrigen Felder bleiben, wie sie in ihm stehen (`edit::Object::choose`).
    /// - **Block:** Die Zeile steht für den ganzen Block. Eine neue Fassung löst alle Köpfe ab; aus der
    ///   gewählten kommen nur die strittigen Felder, alles andere bleibt wie zusammengeführt (Spec 4.1).
    /// - **Gelöscht gegen bearbeitet:** Die Wahl der Löschung löscht. „Behalten“ löst nur die Löschung ab, wenn
    ///   mehrere Fassungen strittig sind (`edit::Object::keep`): Danach steht deren Konflikt zur Wahl.
    ///
    /// Nie zusammengefasst.
    pub fn resolve_conflict(&mut self, c: &SyncConflict, pick_uid: &str, now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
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
                let kept = match &block {
                    Some(b) if kind == "deleted" => object.keep()?.map(|drafts| (b, drafts)),
                    _ => None,
                };
                if let Some((b, drafts)) = kept {
                    write_block_drafts(&tx, stamper, doc, "update", b, &drafts, now, false)?;
                } else {
                    settle_block(&tx, stamper, doc, &c.target, block.as_ref(), now, false)?;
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
