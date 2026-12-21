//! Gekoppelte Gegenstellen (Sync-Etappe 3a, Aufgabe 6), Schnappschuss zum Beitreten und
//! Austritt aus dem Verbund.
//!
//! `sync_peers` wird nicht übertragen: Jedes Gerät kennt nur seine eigenen Kopplungen.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::tr;
use crate::{Error, Result, Store};

/// Eine gekoppelte Gegenstelle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPeer {
    pub device_id: String,
    pub name: String,
    /// SHA-256 über das DER von SubjectPublicKeyInfo, hex klein (64 Zeichen).
    pub fingerprint: String,
    pub address: String,
    /// Versionsvektor, den die Gegenstelle zuletzt bestätigt hat.
    pub acked: BTreeMap<String, i64>,
    pub last_seen: Option<i64>,
    pub last_sync: Option<i64>,
    pub last_error: String,
    pub app_version: String,
    pub schema_version: i64,
    pub paired_at: i64,
    /// Letzte gründliche Prüfung mit dieser Gegenstelle (ms seit 1970).
    #[serde(default)]
    pub last_check: Option<i64>,
}

const COLS: &str = "device_id, name, fingerprint, address, acked, last_seen, last_sync, \
                    last_error, app_version, schema_version, paired_at, last_check";

fn from_row(r: &Row) -> rusqlite::Result<(SyncPeer, String)> {
    let acked: String = r.get(4)?;
    Ok((
        SyncPeer {
            device_id: r.get(0)?,
            name: r.get(1)?,
            fingerprint: r.get(2)?,
            address: r.get(3)?,
            acked: BTreeMap::new(),
            last_seen: r.get(5)?,
            last_sync: r.get(6)?,
            last_error: r.get(7)?,
            app_version: r.get(8)?,
            schema_version: r.get(9)?,
            paired_at: r.get(10)?,
            last_check: r.get(11)?,
        },
        acked,
    ))
}

fn finish((mut p, acked): (SyncPeer, String)) -> Result<SyncPeer> {
    p.acked = serde_json::from_str(&acked)?;
    Ok(p)
}

impl Store {
    /// Alle Gegenstellen, nach Kopplungszeit.
    pub fn sync_peers(&self) -> Result<Vec<SyncPeer>> {
        let sql = format!("SELECT {COLS} FROM sync_peers ORDER BY paired_at, device_id");
        let mut st = self.conn.prepare(&sql)?;
        let rows = st
            .query_map([], from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(finish).collect()
    }

    /// Legt eine Gegenstelle an. Kennung oder Fingerabdruck dürfen noch nicht vergeben sein.
    pub fn add_sync_peer(&mut self, p: &SyncPeer) -> Result<()> {
        let sql = format!(
            "INSERT INTO sync_peers ({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)"
        );
        self.conn
            .execute(
                &sql,
                params![
                    p.device_id,
                    p.name,
                    p.fingerprint,
                    p.address,
                    serde_json::to_string(&p.acked)?,
                    p.last_seen,
                    p.last_sync,
                    p.last_error,
                    p.app_version,
                    p.schema_version,
                    p.paired_at,
                    p.last_check
                ],
            )
            .map_err(|e| match e {
                rusqlite::Error::SqliteFailure(f, _)
                    if f.code == rusqlite::ErrorCode::ConstraintViolation =>
                {
                    Error::Invalid(tr!(
                        "Dieses Gerät ist schon gekoppelt",
                        "This device is already paired"
                    ))
                }
                e => e.into(),
            })?;
        Ok(())
    }

    /// Entfernt eine Gegenstelle (unbekannte Kennung ist kein Fehler).
    pub fn remove_sync_peer(&mut self, device_id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM sync_peers WHERE device_id = ?1", [device_id])?;
        Ok(())
    }

    /// Schreibt alle Felder außer der Kennung zurück (Fingerabdruck, Adresse, Stand, Fehler …).
    pub fn update_sync_peer(&mut self, p: &SyncPeer) -> Result<()> {
        let n = self.conn.execute(
            "UPDATE sync_peers SET name = ?2, fingerprint = ?3, address = ?4, acked = ?5, \
             last_seen = ?6, last_sync = ?7, last_error = ?8, app_version = ?9, \
             schema_version = ?10, paired_at = ?11, last_check = ?12 WHERE device_id = ?1",
            params![
                p.device_id,
                p.name,
                p.fingerprint,
                p.address,
                serde_json::to_string(&p.acked)?,
                p.last_seen,
                p.last_sync,
                p.last_error,
                p.app_version,
                p.schema_version,
                p.paired_at,
                p.last_check
            ],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("Gegenstelle {}", p.device_id)));
        }
        Ok(())
    }

    /// Speichert eine frisch gekoppelte Gegenstelle in einem Schritt (eine Transaktion):
    /// - Kennung schon mit **anderem** Fingerabdruck gekoppelt → `Invalid`, nichts geändert
    ///   (sonst könnte ein neuer Schlüssel ein gekoppeltes Gerät übernehmen);
    /// - Fingerabdruck unter einer anderen Kennung → jene Zeile entfällt;
    /// - Kennung mit gleichem Fingerabdruck → Zeile wird ersetzt, eine bekannte Adresse bleibt,
    ///   wenn `p.address` leer ist;
    /// - sonst neu eintragen.
    ///
    /// Liefert die gespeicherte Zeile.
    pub fn save_paired_peer(&mut self, p: &SyncPeer) -> Result<SyncPeer> {
        let tx = self.conn.transaction()?;
        let sql = format!("SELECT {COLS} FROM sync_peers WHERE device_id = ?1");
        let old = tx
            .query_row(&sql, [&p.device_id], from_row)
            .optional()?
            .map(finish)
            .transpose()?;
        let mut row = p.clone();
        if let Some(old) = &old {
            if old.fingerprint != p.fingerprint {
                let name = &old.name;
                return Err(Error::Invalid(tr!(
                    "{name} ist schon gekoppelt (anderer Schlüssel). Bitte das Gerät zuerst entfernen.",
                    "{name} is already paired (different key). Please remove the device first."
                )));
            }
            if row.address.is_empty() {
                row.address = old.address.clone();
            }
        }
        tx.execute(
            "DELETE FROM sync_peers WHERE fingerprint = ?1 AND device_id <> ?2",
            params![row.fingerprint, row.device_id],
        )?;
        tx.execute(
            "DELETE FROM sync_peers WHERE device_id = ?1",
            [&row.device_id],
        )?;
        let sql = format!(
            "INSERT INTO sync_peers ({COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)"
        );
        tx.execute(
            &sql,
            params![
                row.device_id,
                row.name,
                row.fingerprint,
                row.address,
                serde_json::to_string(&row.acked)?,
                row.last_seen,
                row.last_sync,
                row.last_error,
                row.app_version,
                row.schema_version,
                row.paired_at,
                row.last_check
            ],
        )?;
        tx.commit()?;
        Ok(row)
    }

    /// Gegenstelle zu einem Fingerabdruck (so erkennt die Verbindung, wer anklopft).
    pub fn peer_by_fingerprint(&self, fp: &str) -> Result<Option<SyncPeer>> {
        let sql = format!("SELECT {COLS} FROM sync_peers WHERE fingerprint = ?1");
        self.conn
            .query_row(&sql, [fp], from_row)
            .optional()?
            .map(finish)
            .transpose()
    }

    /// Verlässt den Verbund: vergisst alle Gegenstellen und gemerkten unerfüllbaren Wünsche. Die
    /// Daten bleiben unverändert.
    pub fn leave_sync(&mut self) -> Result<()> {
        // Gemerkte unerfüllbare Wünsche galten den bisherigen Gegenstellen.
        self.conn
            .execute_batch("DELETE FROM sync_peers; DELETE FROM sync_unservable;")?;
        Ok(())
    }

    /// Schreibt einen Schnappschuss der Bibliothek für ein beitretendes Gerät nach `target`
    /// (`VACUUM INTO`, konsistent auch im laufenden Betrieb). In der Kopie fehlen die in
    /// `reset_settings` genannten Einstellungen (Geräteeigenes wie Sicherungsordner), alle
    /// Gegenstellen und gemerkten unerfüllbaren Wünsche. Das Änderungsprotokoll bleibt vollständig; die Gerätekennung steht nicht in
    /// der Datenbank (`device.json`), das beitretende Gerät behält also seine eigene.
    pub fn sync_snapshot(&self, target: &Path, reset_settings: &[&str]) -> Result<()> {
        let path = target.to_str().ok_or_else(|| {
            Error::Invalid(tr!(
                "Pfad ist kein gültiges UTF-8: {}",
                "Path is not valid UTF-8: {}",
                target.display()
            ))
        })?;
        self.conn.execute("VACUUM INTO ?1", [path])?;
        let result = (|| {
            let copy = rusqlite::Connection::open(target)?;
            for key in reset_settings {
                copy.execute("DELETE FROM settings WHERE key = ?1", [key])?;
            }
            copy.execute_batch("DELETE FROM sync_peers; DELETE FROM sync_unservable;")?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(target);
        }
        result
    }
}
