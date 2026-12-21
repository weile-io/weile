//! Konflikte lesen und auflösen (abgeleitete Daten in `sync_conflicts`).

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::materialize::{materialize_document, materialize_person};
use crate::model::{FlatBlock, PersonData};
use crate::people::{load_person, write_row, write_version};
use crate::store::{load_meta, write_block_version, write_document_version, Window};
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

/// `op`, `type`, `props`, `content` einer Blockversion.
type PickedBlock = (String, Option<String>, Option<String>, Option<String>);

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

    /// Löst einen Konflikt, indem die Fassung `pick_uid` gewählt wird. Schreibt eine neue,
    /// nie zusammengefasste Version, die alle Köpfe des Objekts als Basis nennt.
    pub fn resolve_conflict(&mut self, c: &SyncConflict, pick_uid: &str, now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        let row: Option<(String, String)> = tx
            .query_row(
                "SELECT winner_uid, other_uids FROM sync_conflicts \
                 WHERE object_kind = ?1 AND object_id = ?2 AND target = ?3",
                params![c.object_kind, c.object_id, c.target],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((winner, others)) = row else {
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
        // Nie zusammenfassen: Das Fenster ist so negativ, dass keine Fassung hineinfällt.
        let fresh = Window {
            ms: i64::MIN,
            agent: false,
        };
        match c.object_kind.as_str() {
            "block" => {
                let picked: Option<PickedBlock> = tx
                    .query_row(
                        "SELECT op, type, props, content FROM block_versions \
                         WHERE document_id = ?1 AND block_id = ?2 AND uid = ?3",
                        params![doc, c.target, pick_uid],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                let Some((op, kind, props, content)) = picked else {
                    return Err(Error::Invalid(tr!(
                        "Fassung {pick_uid} fehlt",
                        "Version {pick_uid} is missing"
                    )));
                };
                if op == "delete" {
                    write_block_version(
                        &tx,
                        &mut self.stamper,
                        doc,
                        &c.target,
                        "delete",
                        None,
                        now,
                        fresh,
                    )?;
                } else {
                    let fb = FlatBlock {
                        id: c.target.clone(),
                        kind: kind.unwrap_or_default(),
                        props: props.unwrap_or_else(|| "{}".into()),
                        content,
                    };
                    write_block_version(
                        &tx,
                        &mut self.stamper,
                        doc,
                        &c.target,
                        "update",
                        Some(&fb),
                        now,
                        fresh,
                    )?;
                }
            }
            "document" if c.target == "title" => {
                let title: Option<String> = tx
                    .query_row(
                        "SELECT title FROM document_versions WHERE document_id = ?1 AND uid = ?2",
                        params![doc, pick_uid],
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(title) = title else {
                    return Err(Error::Invalid(tr!(
                        "Fassung {pick_uid} fehlt",
                        "Version {pick_uid} is missing"
                    )));
                };
                // Übrige Metadaten wie zusammengeführt (Zeile in `documents`).
                let mut meta = load_meta(&tx, doc)?;
                meta.title = title;
                write_document_version(&tx, &mut self.stamper, &meta, now, i64::MIN)?;
            }
            "person" => {
                let data: Option<String> = tx
                    .query_row(
                        "SELECT data FROM person_versions WHERE person_id = ?1 AND uid = ?2",
                        params![doc, pick_uid],
                        |r| r.get(0),
                    )
                    .optional()?;
                let Some(data) = data else {
                    return Err(Error::Invalid(tr!(
                        "Fassung {pick_uid} fehlt",
                        "Version {pick_uid} is missing"
                    )));
                };
                let picked: serde_json::Value = serde_json::from_str(&data)?;
                // Übrige Felder wie zusammengeführt (Zeile in `people`), nur das Feld der Wahl.
                let mut p = load_person(&tx, doc)?;
                let mut now_data = serde_json::to_value(&p.data)?;
                if let (Some(obj), Some(src)) = (now_data.as_object_mut(), picked.as_object()) {
                    match src.get(&c.target) {
                        Some(v) => obj.insert(c.target.clone(), v.clone()),
                        None => obj.remove(&c.target),
                    };
                }
                p.data = serde_json::from_value::<PersonData>(now_data)?;
                write_row(&tx, doc, &p.data, now)?;
                write_version(&tx, &mut self.stamper, &p, now, i64::MIN)?;
            }
            _ => {
                return Err(Error::Invalid(tr!(
                    "Konflikte vom Typ {0} lassen sich nicht auflösen",
                    "Conflicts of kind {0} cannot be resolved",
                    c.object_kind
                )))
            }
        }
        // Alle Köpfe sind jetzt Basis der neuen Version; neu berechnen.
        if c.object_kind == "person" {
            materialize_person(&tx, doc)?;
        } else {
            materialize_document(&tx, doc)?;
        }
        tx.commit()?;
        Ok(())
    }
}
