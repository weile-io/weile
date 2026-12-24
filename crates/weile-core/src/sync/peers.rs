//! Gekoppelte Gegenstellen (Sync-Etappe 3a, Aufgabe 6), Schnappschuss zum Beitreten und
//! Austritt aus dem Verbund.
//!
//! `sync_peers` wird nicht übertragen: Jedes Gerät kennt nur seine eigenen Kopplungen.
//!
//! Übertragen wird dagegen, dass ein Schlüssel entfernt ist (`sync_removals`, Aufgabe 13): je
//! Fingerabdruck eine Zeile, immer `removed = 1`. [`Store::remove_paired_peer`] schreibt sie, und
//! jedes Gerät, das den Datensatz einspielt, löscht seine Zeile zu diesem Schlüssel.
//!
//! **Entfernen ist endgültig** (Entscheidung U4): Kein Datensatz hebt eine Entfernung auf, ein
//! fremder Datensatz mit `removed = 0` wird abgewiesen, und ein entfernter Schlüssel lässt sich
//! nicht wieder koppeln ([`Store::save_paired_peer`]). Wer zurück will, wählt „Neuen Schlüssel
//! erzeugen“ und koppelt damit wie ein neues Gerät; die Gerätekennung bleibt.
//! Grund: Woher ein Datensatz stammt (`origin_device`), ist nicht authentisiert; ein entferntes
//! Gerät (etwa ein gestohlener Laptop) könnte sonst eine „Rücknahme“ fälschen und bei Geräten,
//! die von der Entfernung noch nichts wissen, wieder hineinkommen. Umgekehrt kann jedes
//! *gekoppelte* Gerät jeden anderen Schlüssel endgültig entfernen; gekoppelte Geräte gelten als
//! voll vertrauenswürdig (wie beim Löschen aller Notizen).
//!
//! Gleichzeitige Entfernungen desselben Schlüssels laufen zusammen: Alle Zeilen sagen
//! `removed = 1`, beim Einspielen gewinnt der höhere `(hlc, origin_device)`.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{params, OptionalExtension, Row, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::log::{log_change, ChangeKind};
use super::stamp::Stamper;
use crate::db::overwrite_deleted;
use crate::tr;
use crate::{Error, Result, Store};

/// Höchstlänge einer Gerätekennung in einem Entfernen-Datensatz (wie in der Begrüßung).
const MAX_DEVICE_ID: usize = 128;

/// Prüft einen fremden Entfernen-Datensatz: Fingerabdruck 64 Zeichen hex klein, Gerätekennung
/// sichtbares ASCII (höchstens 128 Zeichen), `removed` genau 1 (eine Rücknahme gibt es nicht,
/// siehe Moduldoku). Kein Gerät entscheidet über
/// seinen eigenen Schlüssel (ehrliches Koppeln und Entfernen erzeugen das nie): Ursprungsgerät
/// gleich `device_id` → abgewiesen.
pub(crate) fn check_foreign_removal(
    uid: &str,
    origin: &str,
    obj: &Map<String, Value>,
) -> Result<()> {
    let fp_ok = uid.len() == 64 && uid.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let id = obj.get("device_id").and_then(Value::as_str).unwrap_or("");
    let id_ok =
        !id.is_empty() && id.len() <= MAX_DEVICE_ID && id.bytes().all(|b| b.is_ascii_graphic());
    let removed_ok = obj.get("removed").and_then(Value::as_i64) == Some(1);
    if !(fp_ok && id_ok && removed_ok) || id == origin {
        return Err(Error::Invalid(tr!(
            "Paketeintrag {}: ungültiger Entfernen-Datensatz",
            "Package entry {}: invalid removal record",
            uid
        )));
    }
    Ok(())
}

/// Schreibt die eigene Entfernung eines Schlüssels (`removed = 1`): neuer Stempel, `rev` steigt,
/// der Fingerabdruck wird protokolliert.
fn write_removal(
    tx: &Transaction,
    stamper: &mut Stamper,
    fingerprint: &str,
    device_id: &str,
    now: i64,
) -> Result<()> {
    let hlc = stamper.next(now);
    let device = stamper.device();
    let rev: i64 = tx.query_row(
        "INSERT INTO sync_removals (fingerprint, device_id, removed, origin_device, hlc, rev)
         VALUES (?1, ?2, 1, ?3, ?4, 1)
         ON CONFLICT(fingerprint) DO UPDATE SET device_id = excluded.device_id,
           origin_device = excluded.origin_device, hlc = excluded.hlc, rev = rev + 1
         RETURNING rev",
        params![fingerprint, device_id, device, hlc],
        |r| r.get(0),
    )?;
    log_change(tx, device, ChangeKind::DeviceRemoval, fingerprint, rev, hlc)?;
    Ok(())
}

/// Ist der Schlüssel im Verbund entfernt (es gibt einen Entfernen-Datensatz)?
fn is_removed(conn: &rusqlite::Connection, fingerprint: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT removed FROM sync_removals WHERE fingerprint = ?1",
            [fingerprint],
            |r| r.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// Nach dem Einspielen von Entfernen-Datensätzen: Zeilen in `sync_peers` zu entfernten
/// Schlüsseln löschen. Liefert die Kennungen der gelöschten Gegenstellen. Der eigene Schlüssel
/// steht nie in `sync_peers`; ein Datensatz über dieses Gerät ändert hier also nichts.
pub(crate) fn apply_removals<'a>(
    tx: &Transaction,
    fingerprints: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for fp in fingerprints {
        if is_removed(tx, fp)? {
            let ids: Vec<String> = tx
                .prepare("DELETE FROM sync_peers WHERE fingerprint = ?1 RETURNING device_id")?
                .query_map([fp], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            out.extend(ids);
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Text, wenn ein Schlüssel wieder gekoppelt werden soll, den dieses Gerät als entfernt kennt.
pub fn removed_text() -> String {
    tr!(
        "Dieses Gerät hat das andere aus dem Verbund entfernt, und das ist endgültig. Bitte auf dem anderen Gerät „Neuen Schlüssel erzeugen“ wählen und dann noch einmal koppeln.",
        "This device removed the other one from the group, and that is final. Please choose “Create new key” on the other device and then pair again."
    )
}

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

/// Gibt es eine gekoppelte Gegenstelle? Ohne sie kann niemand einen früheren Stand einer Version nennen.
pub(crate) fn has_peers(conn: &rusqlite::Connection) -> Result<bool> {
    let mut stmt = conn.prepare_cached("SELECT EXISTS(SELECT 1 FROM sync_peers)")?;
    Ok(stmt.query_row([], |r| r.get(0))?)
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

    /// Entfernt die Gegenstelle `device_id` im ganzen Verbund: Ihre Zeile entfällt, und für ihren
    /// Schlüssel wird `removed = 1` geschrieben (übertragen; jedes Gerät vergisst ihn beim
    /// Einspielen). Liefert die entfernte Gegenstelle; unbekannte Kennung → `None`, nichts
    /// geschrieben.
    pub fn remove_paired_peer(&mut self, device_id: &str, now: i64) -> Result<Option<SyncPeer>> {
        let tx = self.conn.transaction()?;
        let sql = format!("SELECT {COLS} FROM sync_peers WHERE device_id = ?1");
        let Some(peer) = tx
            .query_row(&sql, [device_id], from_row)
            .optional()?
            .map(finish)
            .transpose()?
        else {
            return Ok(None);
        };
        write_removal(
            &tx,
            &mut self.stamper,
            &peer.fingerprint,
            &peer.device_id,
            now,
        )?;
        tx.execute("DELETE FROM sync_peers WHERE device_id = ?1", [device_id])?;
        tx.commit()?;
        Ok(Some(peer))
    }

    /// Ist dieser Schlüssel im Verbund entfernt? Ein solcher Schlüssel wird nie mehr angenommen,
    /// auch wenn noch eine Zeile in `sync_peers` steht, und lässt sich nicht wieder koppeln.
    pub fn peer_removed(&self, fingerprint: &str) -> Result<bool> {
        is_removed(&self.conn, fingerprint)
    }

    /// Speichert eine frisch gekoppelte Gegenstelle in einem Schritt (eine Transaktion):
    /// - Schlüssel im Verbund entfernt → `Invalid`, nichts geändert (Entfernen ist endgültig;
    ///   das Gerät braucht einen neuen Schlüssel);
    /// - Kennung schon mit **anderem** Fingerabdruck gekoppelt → `Invalid`, nichts geändert
    ///   (sonst könnte ein neuer Schlüssel ein gekoppeltes Gerät übernehmen);
    /// - Fingerabdruck unter einer anderen Kennung → jene Zeile entfällt;
    /// - Kennung mit gleichem Fingerabdruck → Zeile wird ersetzt, eine bekannte Adresse bleibt,
    ///   wenn `p.address` leer ist;
    /// - sonst neu eintragen.
    ///
    /// Protokolliert wird nichts (`sync_peers` wird nicht übertragen).
    ///
    /// Liefert die gespeicherte Zeile.
    pub fn save_paired_peer(&mut self, p: &SyncPeer) -> Result<SyncPeer> {
        let tx = self.conn.transaction()?;
        if is_removed(&tx, &p.fingerprint)? {
            return Err(Error::Invalid(removed_text()));
        }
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

    /// Gegenstelle zu einem Fingerabdruck (so erkennt die Verbindung, wer anklopft). Ein im
    /// Verbund entfernter Schlüssel hat keine Gegenstelle, auch wenn noch eine Zeile steht.
    pub fn peer_by_fingerprint(&self, fp: &str) -> Result<Option<SyncPeer>> {
        if is_removed(&self.conn, fp)? {
            return Ok(None);
        }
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
    /// Gegenstellen, gemerkten unerfüllbaren Wünsche und gehaltenen leeren Notizen (Regel 4.9).
    /// Es fehlt auch, unter welcher Gerätekennung diese Bibliothek läuft: Das beitretende Gerät
    /// darf sie nie übernehmen. Ebenso fehlen die Nummer der Regeln, nach denen zusammengeführt wurde, und
    /// die Erinnerungen, die dieses Gerät gezeigt hat.
    /// Das Änderungsprotokoll bleibt sonst vollständig.
    pub fn sync_snapshot(&self, target: &Path, reset_settings: &[&str]) -> Result<()> {
        write_snapshot(&self.conn, target, reset_settings)
    }
}

/// [`Store::sync_snapshot`] über eine eigene Verbindung ([`Store::open_reader`]): Der `Store`
/// bleibt währenddessen frei. Die Kopie zeigt den Stand vom Beginn des Schreibens.
pub fn write_snapshot(
    reader: &rusqlite::Connection,
    target: &Path,
    reset_settings: &[&str],
) -> Result<()> {
    let path = target.to_str().ok_or_else(|| {
        Error::Invalid(tr!(
            "Pfad ist kein gültiges UTF-8: {}",
            "Path is not valid UTF-8: {}",
            target.display()
        ))
    })?;
    reader.execute("VACUUM INTO ?1", [path])?;
    let result = (|| {
        let mut copy = rusqlite::Connection::open(target)?;
        overwrite_deleted(&copy)?;
        let tx = copy.transaction()?;
        let last_device = super::device::LAST_DEVICE_SETTING;
        // Auch die Nummer der Regeln: Ein älteres Weile führt nach seinen zusammen und muss es nach dem Update merken.
        let merge_rule = super::materialize::MERGE_RULE_KEY;
        let reminded = crate::reminders::SENT_KEY;
        let own = [&last_device, &merge_rule, &reminded];
        for key in reset_settings.iter().chain(own) {
            tx.execute("DELETE FROM settings WHERE key = ?1", [key])?;
        }
        tx.execute_batch("DELETE FROM sync_peers; DELETE FROM sync_unservable;")?;
        // Gehaltene leere Notizen (Regel 4.9) gehören nur diesem Gerät: nicht mitgeben. Sonst
        // protokollierte das beitretende Gerät sie beim ersten Tippen unter seiner Kennung
        // neu, obwohl die Versionen von hier stammen. `sync_seq` bleibt; die Einträge
        // galten ohnehin als gedeckt.
        let held: Vec<String> = tx
            .prepare("SELECT document_id FROM sync_held")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for doc in held {
            crate::store::purge_rows(&tx, &doc)?;
        }
        tx.commit()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(target);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn foreign_removal_is_checked() {
        let fp = "0123456789abcdef".repeat(4);
        let rec = |id: &str, removed: Value| {
            json!({"device_id": id, "removed": removed})
                .as_object()
                .unwrap()
                .clone()
        };
        assert!(check_foreign_removal(&fp, "dev-x", &rec("dev-a", json!(1))).is_ok());
        for (uid, obj) in [
            (fp.to_uppercase(), rec("dev-a", json!(1))),
            (fp[..63].to_string(), rec("dev-a", json!(1))),
            (fp.clone(), rec("", json!(1))),
            (fp.clone(), rec("dev a", json!(1))),
            (fp.clone(), rec(&"x".repeat(129), json!(1))),
            (fp.clone(), rec("dev-a", json!(2))),
            // Eine Rücknahme gibt es nicht (Entfernen ist endgültig).
            (fp.clone(), rec("dev-a", json!(0))),
        ] {
            assert!(
                check_foreign_removal(&uid, "dev-x", &obj).is_err(),
                "{uid} {obj:?}"
            );
        }
        // Über den eigenen Schlüssel entscheidet ein Gerät nie.
        assert!(check_foreign_removal(&fp, "dev-a", &rec("dev-a", json!(1))).is_err());
    }
}
