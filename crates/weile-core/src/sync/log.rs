//! Änderungsprotokoll: Jede geschriebene Version steht mit Gerät und fortlaufender `seq` in
//! `sync_changes`. Wird eine Version neu revidiert (Zusammenfassen), rutscht ihr Eintrag ans Ende.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, Transaction};
use serde::{Deserialize, Serialize};

use crate::{tr, Error, Result, Store};

/// Art der Version im Protokoll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Block,
    Structure,
    Document,
    Person,
    /// Löschdatensatz (Grabstein oder Antwort) aus `sync_deletions`.
    Deletion,
    /// Kalender-Abo (Aufgabe 4).
    Calendar,
    /// Notiz zu einem Termin (Aufgabe 4).
    #[serde(rename = "event_note")]
    EventNote,
    /// Mengen (Regel 4.10, 4.8): Datensätze in `sync_set_records`, sichtbar in `mail_imports`,
    /// `reminders_sent` bzw. `attachments`.
    #[serde(rename = "mail_import")]
    MailImport,
    Reminder,
    Attachment,
    /// Entfernen oder erneutes Koppeln eines Geräteschlüssels (Aufgabe 13), Zeile in
    /// `sync_removals`, Kennung = Fingerabdruck.
    #[serde(rename = "device_removal")]
    DeviceRemoval,
    /// Geteilte Einstellung (Etappe 5), Zeile in `sync_settings`, Kennung = Schlüssel.
    Setting,
}

/// Fehler beim Lesen einer unbekannten Art aus dem Protokoll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownKind;

impl std::fmt::Display for UnknownKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&tr!(
            "Unbekannte Art im Änderungsprotokoll",
            "Unknown kind in change log"
        ))
    }
}

impl std::error::Error for UnknownKind {}

impl std::str::FromStr for ChangeKind {
    type Err = UnknownKind;

    /// Gegenstück zu `as_str`: liest die gespeicherte Art, sonst `UnknownKind`.
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "block" => Ok(ChangeKind::Block),
            "structure" => Ok(ChangeKind::Structure),
            "document" => Ok(ChangeKind::Document),
            "person" => Ok(ChangeKind::Person),
            "deletion" => Ok(ChangeKind::Deletion),
            "calendar" => Ok(ChangeKind::Calendar),
            "event_note" => Ok(ChangeKind::EventNote),
            "mail_import" => Ok(ChangeKind::MailImport),
            "reminder" => Ok(ChangeKind::Reminder),
            "attachment" => Ok(ChangeKind::Attachment),
            "device_removal" => Ok(ChangeKind::DeviceRemoval),
            "setting" => Ok(ChangeKind::Setting),
            _ => Err(UnknownKind),
        }
    }
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Block => "block",
            ChangeKind::Structure => "structure",
            ChangeKind::Document => "document",
            ChangeKind::Person => "person",
            ChangeKind::Deletion => "deletion",
            ChangeKind::Calendar => "calendar",
            ChangeKind::EventNote => "event_note",
            ChangeKind::MailImport => "mail_import",
            ChangeKind::Reminder => "reminder",
            ChangeKind::Attachment => "attachment",
            ChangeKind::DeviceRemoval => "device_removal",
            ChangeKind::Setting => "setting",
        }
    }

    /// Mengenart (Datensätze in `sync_set_records`, unveränderlich, `rev` immer 1)?
    pub(crate) fn is_set(self) -> bool {
        matches!(
            self,
            ChangeKind::MailImport | ChangeKind::Reminder | ChangeKind::Attachment
        )
    }

    pub(crate) fn table(self) -> &'static str {
        match self {
            ChangeKind::Block => "block_versions",
            ChangeKind::Structure => "structure_versions",
            ChangeKind::Document => "document_versions",
            ChangeKind::Person => "person_versions",
            ChangeKind::Deletion => "sync_deletions",
            ChangeKind::Calendar => "calendars",
            ChangeKind::EventNote => "event_notes",
            ChangeKind::DeviceRemoval => "sync_removals",
            ChangeKind::Setting => "sync_settings",
            ChangeKind::MailImport | ChangeKind::Reminder | ChangeKind::Attachment => {
                "sync_set_records"
            }
        }
    }
}

/// Ein Eintrag des Änderungsprotokolls.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangeEntry {
    pub origin_device: String,
    pub seq: i64,
    pub kind: ChangeKind,
    pub uid: String,
    pub rev: i64,
    pub hlc: i64,
}

impl Store {
    /// Einträge eines Geräts mit `seq` über `after_seq`, aufsteigend nach `seq`, höchstens `limit`.
    /// Mit dem letzten `seq` einer Seite als `after_seq` liest man die nächste Seite.
    /// `limit` 0 liefert eine leere Liste.
    pub fn changes_since(
        &self,
        origin_device: &str,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<ChangeEntry>> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.conn.prepare(
            "SELECT origin_device, seq, kind, uid, rev, hlc FROM sync_changes \
             WHERE origin_device = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
        )?;
        let raw = stmt
            .query_map(params![origin_device, after_seq, limit], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        raw.into_iter()
            .map(|(origin_device, seq, kind, uid, rev, hlc)| {
                let kind = kind.parse::<ChangeKind>().map_err(|_| {
                    Error::Invalid(tr!(
                        "Unbekannte Art im Änderungsprotokoll: {0}",
                        "Unknown kind in change log: {0}",
                        kind
                    ))
                })?;
                Ok(ChangeEntry {
                    origin_device,
                    seq,
                    kind,
                    uid,
                    rev,
                    hlc,
                })
            })
            .collect()
    }

    /// Höchstes `seq` je Gerät. Maßgeblich ist der Merkwert `sync_seq`, der beim Löschen von
    /// Protokolleinträgen nicht sinkt; zusätzlich zählt das höchste vorhandene `seq`. So bleibt
    /// ein Gerät auch dann im Vektor, wenn alle seine Einträge endgültig gelöscht wurden.
    pub fn version_vector(&self) -> Result<BTreeMap<String, i64>> {
        vector_of(&self.conn)
    }

    /// Prüfhelfer für Tests: Zeilen, die das Protokoll verletzen (leer = in Ordnung).
    /// (a) Version ohne Protokolleintrag, (b) Eintrag ohne Version bzw. ohne `sync_deletions`-Zeile,
    /// (c) abweichendes `rev`/`hlc`/`kind` zwischen Eintrag und Zeile, (d) `sync_seq` unter `MAX(seq)`,
    /// (e) sichtbare Mengenzeile, die nicht dem kleinsten Datensatz ihres Schlüssels entspricht.
    #[doc(hidden)]
    pub fn sync_invariant_violations(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        let c = &self.conn;
        let uids = |sql: &str| -> Result<Vec<String>> {
            Ok(c.prepare(sql)?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<std::result::Result<Vec<_>, _>>()?)
        };
        for kind in [
            ChangeKind::Block,
            ChangeKind::Structure,
            ChangeKind::Document,
            ChangeKind::Person,
            ChangeKind::Deletion,
            ChangeKind::Calendar,
            ChangeKind::EventNote,
            ChangeKind::DeviceRemoval,
            ChangeKind::Setting,
        ]
        .into_iter()
        .chain(super::sets::KINDS)
        {
            let k = kind.as_str();
            // Kennung, Revision und Stempel je Zeile; Mengen teilen sich `sync_set_records`,
            // Löschdatensätze, Termin-Notizen und Mengen haben keine `rev`-Spalte (immer 1).
            let t = if kind.is_set() {
                format!("(SELECT uid, 1 AS rev, hlc FROM sync_set_records WHERE kind = '{k}')")
            } else {
                format!(
                    "(SELECT {} AS uid, {} AS rev, hlc FROM {})",
                    super::record::uid_column(kind),
                    if super::record::has_rev(kind) {
                        "rev"
                    } else {
                        "1"
                    },
                    kind.table()
                )
            };
            for uid in uids(&format!(
                "SELECT uid FROM {t} WHERE uid NOT IN (SELECT uid FROM sync_changes) ORDER BY uid"
            ))? {
                out.push(format!("{k} {uid}: Eintrag im Protokoll fehlt"));
            }
            for uid in uids(&format!(
                "SELECT uid FROM sync_changes WHERE kind = '{k}' \
                 AND uid NOT IN (SELECT uid FROM {t}) ORDER BY uid"
            ))? {
                out.push(format!("{k} {uid}: Protokolleintrag ohne Datensatz"));
            }
            for uid in uids(&format!(
                "SELECT t.uid FROM {t} t JOIN sync_changes c ON c.uid = t.uid \
                 WHERE c.kind != '{k}' OR c.rev != t.rev OR c.hlc != t.hlc ORDER BY t.uid"
            ))? {
                out.push(format!(
                    "{k} {uid}: rev, hlc oder Art weichen vom Protokoll ab"
                ));
            }
        }
        out.extend(super::sets::violations(c)?);
        let mut stmt = c.prepare(
            "SELECT c.origin_device, MAX(c.seq), COALESCE(s.last_seq, 0) FROM sync_changes c \
             LEFT JOIN sync_seq s ON s.origin_device = c.origin_device \
             GROUP BY c.origin_device HAVING COALESCE(s.last_seq, 0) < MAX(c.seq) \
             ORDER BY c.origin_device",
        )?;
        let low = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for (dev, max, last) in low {
            out.push(format!(
                "Gerät '{dev}': sync_seq {last} liegt unter höchster seq {max}"
            ));
        }
        Ok(out)
    }
}

/// Trägt die Version ins Protokoll ein. Ein vorhandener Eintrag derselben `uid` wird ersetzt
/// (höhere `seq`), `seq` steigt pro Gerät streng.
pub(crate) fn log_change(
    tx: &Transaction,
    device: &str,
    kind: ChangeKind,
    uid: &str,
    rev: i64,
    hlc: i64,
) -> Result<()> {
    // Nächste `seq` vor dem Löschen berechnen und am Merkwert des Geräts ausrichten, damit sie
    // auch dann steigt, wenn der ersetzte Eintrag der höchste war oder Einträge entfernt wurden.
    let next: i64 = tx.query_row(
        "SELECT MAX(COALESCE((SELECT last_seq FROM sync_seq WHERE origin_device = ?1), 0), \
                    COALESCE((SELECT MAX(seq) FROM sync_changes WHERE origin_device = ?1), 0)) + 1",
        params![device],
        |r| r.get(0),
    )?;
    tx.execute("DELETE FROM sync_changes WHERE uid = ?1", params![uid])?;
    tx.execute(
        "INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![device, next, kind.as_str(), uid, rev, hlc],
    )?;
    tx.execute(
        "INSERT INTO sync_seq (origin_device, last_seq) VALUES (?1, ?2) \
         ON CONFLICT(origin_device) DO UPDATE SET last_seq = excluded.last_seq",
        params![device, next],
    )?;
    Ok(())
}

/// Höchstes `seq` je Gerät aus Merkwert und Protokoll (Rumpf von `Store::version_vector`).
pub(crate) fn vector_of(conn: &Connection) -> Result<BTreeMap<String, i64>> {
    let mut stmt = conn.prepare(
        "SELECT origin_device, MAX(v) FROM ( \
            SELECT origin_device, last_seq AS v FROM sync_seq \
            UNION ALL \
            SELECT origin_device, MAX(seq) AS v FROM sync_changes GROUP BY origin_device \
         ) GROUP BY origin_device",
    )?;
    let pairs = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<std::result::Result<BTreeMap<_, _>, _>>()?;
    Ok(pairs)
}

/// Trägt einen fremden Protokolleintrag mit `(origin, seq)` des Ursprungsgeräts ein. Ein Eintrag
/// derselben `uid` wird ersetzt; `sync_seq[origin]` steigt auf `max(alt, seq)`. Ist `(origin, seq)`
/// schon mit einer anderen `uid` belegt, ist das Paket widersprüchlich: `Error::LogTaken`.
pub(crate) fn log_foreign(
    tx: &Transaction,
    origin: &str,
    seq: i64,
    kind: ChangeKind,
    uid: &str,
    rev: i64,
    hlc: i64,
) -> Result<()> {
    let holder: Option<String> = tx
        .query_row(
            "SELECT uid FROM sync_changes WHERE origin_device = ?1 AND seq = ?2",
            params![origin, seq],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            e => Err(e),
        })?;
    if holder.is_some_and(|h| h != uid) {
        return Err(Error::LogTaken {
            origin: origin.to_string(),
            seq,
        });
    }
    tx.execute("DELETE FROM sync_changes WHERE uid = ?1", params![uid])?;
    tx.execute(
        "INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![origin, seq, kind.as_str(), uid, rev, hlc],
    )?;
    tx.execute(
        "INSERT INTO sync_seq (origin_device, last_seq) VALUES (?1, ?2) \
         ON CONFLICT(origin_device) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq)",
        params![origin, seq],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, PersonData, Store};
    use serde_json::json;

    const TZ: &str = "Europe/Berlin";
    const T0: i64 = 1_796_000_000_000;
    const ALL: [ChangeKind; 4] = [
        ChangeKind::Block,
        ChangeKind::Structure,
        ChangeKind::Document,
        ChangeKind::Person,
    ];

    fn para(id: &str, t: &str) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(json!([{"type": "text", "text": t, "styles": {}}])),
            children: vec![],
        }
    }

    fn store(dev: &str) -> Store {
        Store::open_in_memory().unwrap().with_device(dev).unwrap()
    }

    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// (uid, device, hlc, rev, bases) aller Zeilen einer Versionstabelle, nach version_id.
    fn rows(s: &Store, kind: ChangeKind) -> Vec<(String, String, i64, i64, String)> {
        s.conn
            .prepare(&format!(
                "SELECT uid, origin_device, hlc, rev, bases FROM {} ORDER BY version_id",
                kind.table()
            ))
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap()
    }

    /// (seq, kind, rev, hlc, device) der Protokolleinträge zu `uid` (leer, wenn keiner da ist).
    fn change(s: &Store, uid: &str) -> Vec<(i64, String, i64, i64, String)> {
        s.conn
            .prepare("SELECT seq, kind, rev, hlc, origin_device FROM sync_changes WHERE uid = ?1")
            .unwrap()
            .query_map([uid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap()
    }

    /// Zahl der Protokolleinträge, deren `uid` in `uids` steht.
    fn logged(s: &Store, uids: &[String]) -> usize {
        uids.iter().map(|u| change(s, u).len()).sum()
    }

    /// Alle `uid`s der Versionen eines Dokuments (Block-, Struktur- und Dokumentversionen).
    fn document_uids(s: &Store, id: &str) -> Vec<String> {
        ["block_versions", "structure_versions", "document_versions"]
            .iter()
            .flat_map(|t| {
                s.conn
                    .prepare(&format!("SELECT uid FROM {t} WHERE document_id = ?1"))
                    .unwrap()
                    .query_map([id], |r| r.get(0))
                    .unwrap()
                    .collect::<std::result::Result<Vec<String>, _>>()
                    .unwrap()
            })
            .collect()
    }

    /// `uid`s der Versionen einer Person.
    fn person_uids(s: &Store, id: &str) -> Vec<String> {
        s.conn
            .prepare("SELECT uid FROM person_versions WHERE person_id = ?1")
            .unwrap()
            .query_map([id], |r| r.get(0))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap()
    }

    /// Protokolleinträge, deren `uid` auf keine Zeile einer Versions- oder Löschtabelle zeigt.
    fn orphans(s: &Store) -> i64 {
        s.conn
            .query_row(
                "SELECT COUNT(*) FROM sync_changes WHERE uid NOT IN ( \
                    SELECT uid FROM block_versions UNION SELECT uid FROM structure_versions \
                    UNION SELECT uid FROM document_versions UNION SELECT uid FROM person_versions \
                    UNION SELECT uid FROM sync_deletions)",
                [],
                |r| r.get(0),
            )
            .unwrap()
    }

    /// Merkwert `last_seq` des Geräts (`sync_seq`).
    fn last_seq(s: &Store, dev: &str) -> i64 {
        s.conn
            .query_row(
                "SELECT last_seq FROM sync_seq WHERE origin_device = ?1",
                [dev],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn purge_removes_log_entries() {
        let mut s = store("dev-a");
        let a = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&a, &[para("a", "x")], T0).unwrap();
        s.set_title(&a, "Alt", T0 + 1_000).unwrap();
        let b = s.create_document(T0 + 2_000, TZ, None).unwrap().id;
        s.save_document(&b, &[para("b", "bleibt")], T0 + 2_000)
            .unwrap();
        let c = s.create_document(T0 + 3_000, TZ, None).unwrap().id;
        s.save_document(&c, &[para("c", "weg")], T0 + 3_000)
            .unwrap();

        let a_uids = document_uids(&s, &a);
        let b_uids = document_uids(&s, &b);
        let c_uids = document_uids(&s, &c);
        assert!(logged(&s, &a_uids) > 0);
        assert_eq!(logged(&s, &b_uids), b_uids.len());

        // Dokument a endgültig über `purge`.
        s.trash(&a, T0 + 4_000).unwrap();
        let seq_before = last_seq(&s, "dev-a");
        s.purge(&a, T0 + 4_500).unwrap();
        assert_eq!(logged(&s, &a_uids), 0, "Einträge von a sind weg");
        assert_eq!(orphans(&s), 0);
        // Nur der Grabstein kommt hinzu; `sync_seq` sinkt nie.
        assert_eq!(last_seq(&s, "dev-a"), seq_before + 1);

        // Dokument c über `empty_trash`; b bleibt unberührt.
        s.trash(&c, T0 + 5_000).unwrap();
        // Nach dem Papierkorb-Schreibvorgang, weil der selbst neue Einträge anlegt.
        let seq_before = last_seq(&s, "dev-a");
        assert_eq!(s.empty_trash(T0 + 5_500).unwrap(), 1);
        assert_eq!(logged(&s, &c_uids), 0, "Einträge von c sind weg");
        assert_eq!(orphans(&s), 0);
        assert_eq!(logged(&s, &b_uids), b_uids.len(), "b bleibt protokolliert");
        // Nur der Grabstein kommt hinzu; `sync_seq` sinkt nie.
        assert_eq!(last_seq(&s, "dev-a"), seq_before + 1);
    }

    #[test]
    fn purging_person_removes_log_entries() {
        let mut s = store("dev-a");
        let p = s
            .create_person(
                &PersonData {
                    first_name: "Anna".into(),
                    ..Default::default()
                },
                T0,
            )
            .unwrap();
        // Zweite Fassung außerhalb des Zusammenfassens: zwei Versionen, zwei Einträge.
        s.update_person(
            &p.id,
            &PersonData {
                first_name: "Berta".into(),
                ..Default::default()
            },
            T0 + 60_000,
        )
        .unwrap();
        let q = s
            .create_person(
                &PersonData {
                    first_name: "Carl".into(),
                    ..Default::default()
                },
                T0 + 61_000,
            )
            .unwrap();

        let p_uids = person_uids(&s, &p.id);
        let q_uids = person_uids(&s, &q.id);
        assert_eq!(p_uids.len(), 2);
        assert_eq!(logged(&s, &p_uids), 2);

        s.trash_person(&p.id, T0 + 120_000).unwrap();
        let seq_before = last_seq(&s, "dev-a");
        s.purge_person(&p.id, T0 + 121_000).unwrap();
        assert_eq!(logged(&s, &p_uids), 0, "Einträge der Person sind weg");
        assert_eq!(orphans(&s), 0);
        assert_eq!(logged(&s, &q_uids), q_uids.len(), "andere Person bleibt");
        // Nur der Grabstein kommt hinzu; `sync_seq` sinkt nie.
        assert_eq!(last_seq(&s, "dev-a"), seq_before + 1);
    }

    #[test]
    fn new_version_is_stamped_and_logged() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        for kind in ALL {
            for (uid, dev, hlc, rev, _) in rows(&s, kind) {
                assert_eq!(uid.len(), 36);
                assert_eq!(dev, "dev-a");
                assert!(hlc > 0);
                assert_eq!(rev, 1);
                let c = change(&s, &uid);
                assert_eq!(c.len(), 1, "genau ein Eintrag je uid");
                assert_eq!(c[0].1, kind.as_str());
                assert_eq!((c[0].2, c[0].3, c[0].4.as_str()), (rev, hlc, "dev-a"));
            }
        }
        assert_eq!(rows(&s, ChangeKind::Block).len(), 1);
        assert_eq!(rows(&s, ChangeKind::Structure).len(), 1);
        assert_eq!(rows(&s, ChangeKind::Document).len(), 1);
    }

    #[test]
    fn coalescing_bumps_revision_and_moves_change() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        let before = rows(&s, ChangeKind::Block).remove(0);
        let seq_before = change(&s, &before.0)[0].0;
        s.save_document(&id, &[para("a", "xy")], T0 + 5_000)
            .unwrap();
        let after = rows(&s, ChangeKind::Block);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].0, before.0);
        assert_eq!(after[0].3, 2);
        assert!(after[0].2 > before.2);
        let c = change(&s, &before.0);
        assert_eq!(c.len(), 1);
        assert!(c[0].0 > seq_before);
        assert_eq!((c[0].2, c[0].3), (2, after[0].2));
    }

    #[test]
    fn foreign_version_is_never_coalesced() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        s.conn
            .execute("UPDATE block_versions SET origin_device = 'dev-x'", [])
            .unwrap();
        let foreign = rows(&s, ChangeKind::Block).remove(0);
        s.save_document(&id, &[para("a", "xy")], T0 + 5_000)
            .unwrap();
        let r = rows(&s, ChangeKind::Block);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0], foreign);
        assert_ne!(r[1].0, foreign.0);
        assert_eq!(r[1].4, json!([[foreign.0, 1]]).to_string());
        assert_eq!(r[1].1, "dev-a");
    }

    #[test]
    fn revision_of_highest_entry_gets_higher_seq() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        let uid = rows(&s, ChangeKind::Block).remove(0).0;
        let mut last = change(&s, &uid)[0].0;
        for i in 1..4 {
            s.save_document(&id, &[para("a", &"x".repeat(i + 1))], T0 + i as i64 * 1000)
                .unwrap();
            // Block ist der zuletzt protokollierte Eintrag des Geräts.
            let seq = change(&s, &uid)[0].0;
            assert!(seq > last, "seq {seq} muss über {last} liegen");
            last = seq;
        }
        // Titel zweimal im Fenster: Dokumenteintrag ist der höchste.
        s.set_title(&id, "A", T0 + 10_000).unwrap();
        let duid = rows(&s, ChangeKind::Document).remove(0).0;
        let before = change(&s, &duid)[0].0;
        s.set_title(&id, "AB", T0 + 11_000).unwrap();
        s.set_title(&id, "ABC", T0 + 12_000).unwrap();
        assert!(change(&s, &duid)[0].0 > before);
    }

    #[test]
    fn seq_never_drops_after_deleting_highest_entry() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        let max: i64 = s
            .conn
            .query_row("SELECT MAX(seq) FROM sync_changes", [], |r| r.get(0))
            .unwrap();
        s.conn
            .execute("DELETE FROM sync_changes WHERE seq = ?1", [max])
            .unwrap();
        s.save_document(&id, &[para("a", "x"), para("b", "y")], T0 + 60_000)
            .unwrap();
        let new_max: i64 = s
            .conn
            .query_row("SELECT MAX(seq) FROM sync_changes", [], |r| r.get(0))
            .unwrap();
        assert!(new_max > max);
    }

    #[test]
    fn bases_name_previous_revision() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        s.save_document(&id, &[para("a", "xy")], T0 + 5_000)
            .unwrap(); // rev 2
        s.save_document(&id, &[para("a", "xyz")], T0 + 31_000 + 5_000)
            .unwrap();
        let r = rows(&s, ChangeKind::Block);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].4, "[]");
        assert_eq!(r[1].4, json!([[r[0].0, 2]]).to_string());
    }

    #[test]
    fn all_write_paths_are_logged() {
        let mut s = store("dev-a").with_coalesce_ms(0);
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.as_agent(|s| s.save_document(&id, &[para("a", "agent")], T0 + 1_000))
            .unwrap();
        s.save_document(&id, &[para("a", "eins"), para("b", "zwei")], T0 + 2_000)
            .unwrap();
        s.restore_version(&id, T0 + 1_000, T0 + 3_000).unwrap();
        let vid: i64 = s
            .conn
            .query_row(
                "SELECT MIN(version_id) FROM block_versions WHERE block_id = 'a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        s.restore_block(&id, vid, T0 + 4_000).unwrap();
        s.set_title(&id, "Titel", T0 + 5_000).unwrap();
        s.set_anchor(&id, T0 + 6_000, TZ, T0 + 6_000).unwrap();
        s.set_kind(&id, crate::DocumentKind::Topic, T0 + 7_000)
            .unwrap();
        s.trash(&id, T0 + 8_000).unwrap();
        s.restore(&id, T0 + 9_000).unwrap();
        s.create_topic(T0 + 10_000, TZ, "Thema").unwrap();
        let data = PersonData {
            first_name: "Anna".into(),
            ..Default::default()
        };
        let p = s.create_person(&data, T0 + 11_000).unwrap();
        let data2 = PersonData {
            first_name: "Berta".into(),
            ..Default::default()
        };
        s.update_person(&p.id, &data2, T0 + 12_000).unwrap();
        s.trash_person(&p.id, T0 + 13_000).unwrap();
        s.restore_person(&p.id, T0 + 14_000).unwrap();

        let mut total = 0;
        for kind in ALL {
            let r = rows(&s, kind);
            assert!(!r.is_empty(), "{}", kind.as_str());
            total += r.len() as i64;
            for (uid, _, hlc, rev, _) in r {
                let c = change(&s, &uid);
                assert_eq!(c.len(), 1, "{uid}");
                assert_eq!((c[0].1.as_str(), c[0].2, c[0].3), (kind.as_str(), rev, hlc));
            }
        }
        let logged: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM sync_changes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(logged, total);
    }

    #[test]
    fn copied_library_keeps_origin_of_old_versions() {
        let d = std::env::temp_dir().join(format!("weile-log-copy-{}", uuid::Uuid::now_v7()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let _guard = Dir(d.clone());
        let path = d.join("lib.db");
        {
            let mut s = Store::open(&path).unwrap().with_device("dev-a").unwrap();
            let id = s.create_document(T0, TZ, None).unwrap().id;
            s.save_document(&id, &[para("a", "x")], T0).unwrap();
        }
        let mut s = Store::open(&path).unwrap().with_device("dev-b").unwrap();
        let id: String = s
            .conn
            .query_row("SELECT id FROM documents", [], |r| r.get(0))
            .unwrap();
        s.save_document(&id, &[para("a", "y")], T0 + 60_000)
            .unwrap();

        let r = rows(&s, ChangeKind::Block);
        assert_eq!(r.len(), 2, "fremde Version wird nicht zusammengefasst");
        assert_eq!(r[0].1, "dev-a");
        assert_eq!(r[1].1, "dev-b");
        let seqs: Vec<(String, i64)> = s
            .conn
            .prepare("SELECT origin_device, seq FROM sync_changes ORDER BY origin_device, seq")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        let a: Vec<i64> = seqs
            .iter()
            .filter(|x| x.0 == "dev-a")
            .map(|x| x.1)
            .collect();
        let b: Vec<i64> = seqs
            .iter()
            .filter(|x| x.0 == "dev-b")
            .map(|x| x.1)
            .collect();
        assert_eq!(a.len(), 3, "Dokument, Struktur, Block bleiben bei dev-a");
        assert_eq!(b.len(), 1);
        assert!(a.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(b, vec![1]);
    }

    #[test]
    fn unknown_kind_in_log_is_invalid() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        // Die CHECK-Klausel verhindert unbekannte Arten; für diesen Test wird sie abgeschaltet.
        s.conn
            .execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        s.conn
            .execute(
                "UPDATE sync_changes SET kind = 'unbekannt' WHERE seq = (SELECT MIN(seq) FROM sync_changes)",
                [],
            )
            .unwrap();
        let err = s.changes_since("dev-a", 0, 100).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "war {err:?}");
    }

    #[test]
    fn changes_since_with_limit_zero_is_empty() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        assert!(!s.changes_since("dev-a", 0, 100).unwrap().is_empty());
        assert!(s.changes_since("dev-a", 0, 0).unwrap().is_empty());
    }

    #[test]
    fn unknown_kind_is_a_displayable_error() {
        let e: Box<dyn std::error::Error> = Box::new(UnknownKind);
        assert!(!e.to_string().is_empty());
    }

    /// Fremder Eintrag wie aus einem Paket: Gerät `dev-x`, `uid` frei gewählt.
    fn foreign(s: &mut Store, seq: i64, uid: &str, rev: i64) -> Result<()> {
        let tx = s.conn.transaction()?;
        log_foreign(&tx, "dev-x", seq, ChangeKind::Block, uid, rev, 77)?;
        tx.commit()?;
        Ok(())
    }

    #[test]
    fn log_foreign_keeps_origin_seq() {
        let mut s = store("dev-a");
        foreign(&mut s, 41, "u1", 1).unwrap();
        let e = s.changes_since("dev-x", 0, 10).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].seq, e[0].uid.as_str(), e[0].hlc), (41, "u1", 77));
        assert_eq!(s.version_vector().unwrap()["dev-x"], 41);
    }

    #[test]
    fn log_foreign_replaces_older_revision() {
        let mut s = store("dev-a");
        foreign(&mut s, 41, "u1", 1).unwrap();
        foreign(&mut s, 57, "u1", 2).unwrap();
        let e = s.changes_since("dev-x", 0, 10).unwrap();
        assert_eq!(e.len(), 1);
        assert_eq!((e[0].seq, e[0].rev), (57, 2));
        assert_eq!(s.version_vector().unwrap()["dev-x"], 57);
    }

    #[test]
    fn log_foreign_never_lowers_seq_marker() {
        let mut s = store("dev-a");
        foreign(&mut s, 57, "u1", 1).unwrap();
        foreign(&mut s, 41, "u2", 1).unwrap();
        assert_eq!(s.version_vector().unwrap()["dev-x"], 57);
    }

    #[test]
    fn log_foreign_rejects_seq_collision() {
        let mut s = store("dev-a");
        foreign(&mut s, 41, "u1", 1).unwrap();
        let err = foreign(&mut s, 41, "u2", 1).unwrap_err();
        assert!(
            matches!(err, Error::LogTaken { seq: 41, .. }),
            "war {err:?}"
        );
    }

    #[test]
    fn deletion_kind_maps_to_its_table() {
        assert_eq!(ChangeKind::Deletion.as_str(), "deletion");
        assert_eq!(ChangeKind::Deletion.table(), "sync_deletions");
        assert_eq!(
            serde_json::to_string(&ChangeKind::Deletion).unwrap(),
            "\"deletion\""
        );
        let k: ChangeKind = serde_json::from_str("\"structure\"").unwrap();
        assert_eq!(k, ChangeKind::Structure);
    }

    #[test]
    fn invariants_hold_after_local_writes() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0 + 1000).unwrap();
        s.set_title(&id, "Titel", T0 + 2000).unwrap();
        s.trash(&id, T0 + 3000).unwrap();
        s.create_person(
            &PersonData {
                first_name: "Anna".into(),
                ..Default::default()
            },
            T0 + 4000,
        )
        .unwrap();
        assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());

        s.conn
            .execute(
                "DELETE FROM sync_changes WHERE seq = (SELECT MAX(seq) FROM sync_changes)",
                [],
            )
            .unwrap();
        assert_eq!(s.sync_invariant_violations().unwrap().len(), 1);
    }

    #[test]
    fn invariants_detect_each_kind_of_damage() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0 + 1000).unwrap();
        // (c) abweichendes rev
        s.conn
            .execute(
                "UPDATE sync_changes SET rev = rev + 5 WHERE kind = 'block'",
                [],
            )
            .unwrap();
        assert_eq!(s.sync_invariant_violations().unwrap().len(), 1);
        s.conn
            .execute(
                "UPDATE sync_changes SET rev = rev - 5 WHERE kind = 'block'",
                [],
            )
            .unwrap();
        // (b) Eintrag ohne Version; seq 99 liegt zugleich über dem Merkwert (d)
        s.conn
            .execute(
                "INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) \
                 VALUES ('dev-a', 99, 'block', 'waise', 1, 1)",
                [],
            )
            .unwrap();
        let v = s.sync_invariant_violations().unwrap();
        assert_eq!(v.len(), 2, "{v:?}");
        s.conn
            .execute(
                "UPDATE sync_seq SET last_seq = 99 WHERE origin_device = 'dev-a'",
                [],
            )
            .unwrap();
        assert_eq!(s.sync_invariant_violations().unwrap().len(), 1);
    }

    #[test]
    fn from_str_accepts_deletion() {
        assert_eq!("deletion".parse::<ChangeKind>(), Ok(ChangeKind::Deletion));
    }

    #[test]
    fn new_kinds_roundtrip() {
        for (kind, name) in [
            (ChangeKind::Calendar, "calendar"),
            (ChangeKind::EventNote, "event_note"),
            (ChangeKind::MailImport, "mail_import"),
            (ChangeKind::Reminder, "reminder"),
            (ChangeKind::Attachment, "attachment"),
            (ChangeKind::DeviceRemoval, "device_removal"),
            (ChangeKind::Setting, "setting"),
        ] {
            assert_eq!(kind.as_str(), name);
            assert_eq!(name.parse::<ChangeKind>(), Ok(kind));
            assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{name}\""));
        }
    }

    #[test]
    fn from_str_roundtrips_as_str() {
        for kind in ALL {
            assert_eq!(kind.as_str().parse::<ChangeKind>(), Ok(kind));
        }
        assert!("Block".parse::<ChangeKind>().is_err());
    }

    /// Fügt eine fremde Blockversion (Gerät `dev-x`) samt Protokolleintrag ein.
    fn foreign_block(s: &mut Store, doc: &str, uid: &str, bases: &str, seq: i64, hlc: i64) {
        let tx = s.conn.transaction().unwrap();
        tx.execute(
            "INSERT INTO block_versions (document_id, block_id, op, type, props, content, valid_from, \
             last_edit, by_agent, uid, origin_device, hlc, rev, bases) \
             VALUES (?1, 'a', 'update', 'paragraph', '{}', '[]', ?2, ?2, 0, ?3, 'dev-x', ?4, 1, ?5)",
            params![doc, T0, uid, hlc, bases],
        )
        .unwrap();
        log_foreign(&tx, "dev-x", seq, ChangeKind::Block, uid, 1, hlc).unwrap();
        tx.commit().unwrap();
    }

    /// Dokument mit einem Block „x“ und zwei fremden Köpfen `fx1`, `fx2` darauf.
    fn forked_block(s: &mut Store) -> (String, String) {
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        let first = rows(s, ChangeKind::Block)[0].0.clone();
        let b = json!([[first, 1]]).to_string();
        foreign_block(s, &id, "fx1", &b, 1, 5);
        foreign_block(s, &id, "fx2", &b, 2, 6);
        (id, first)
    }

    #[test]
    fn new_version_names_all_heads() {
        let mut s = store("dev-a");
        let (id, _) = forked_block(&mut s);
        s.save_document(&id, &[para("a", "y")], T0 + 100_000)
            .unwrap();
        let r = rows(&s, ChangeKind::Block);
        assert_eq!(r.len(), 4);
        assert_eq!(r[3].4, r#"[["fx1",1],["fx2",1]]"#);
    }

    #[test]
    fn no_coalescing_with_several_heads() {
        let mut s = store("dev-a");
        let (id, _) = forked_block(&mut s);
        s.save_document(&id, &[para("a", "y")], T0 + 100_000)
            .unwrap();
        s.save_document(&id, &[para("a", "yz")], T0 + 110_000)
            .unwrap();
        let r = rows(&s, ChangeKind::Block);
        assert_eq!(
            r.len(),
            4,
            "zweite Speicherung fasst mit der ersten zusammen"
        );
        assert_eq!(r[3].3, 2);
        assert_eq!(r[3].4, r#"[["fx1",1],["fx2",1]]"#);
    }

    fn latest_known(s: &Store, table: &str, col: &str, id: &str) -> Option<String> {
        s.conn
            .query_row(
                &format!(
                    "SELECT known FROM {table} WHERE {col} = ?1 ORDER BY version_id DESC LIMIT 1"
                ),
                [id],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[test]
    fn trash_records_known_vector() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        let before = serde_json::to_string(&s.version_vector().unwrap()).unwrap();
        s.trash(&id, T0 + 1_000).unwrap();
        assert_eq!(
            latest_known(&s, "document_versions", "document_id", &id),
            Some(before)
        );
        s.restore(&id, T0 + 2_000).unwrap();
        assert_eq!(
            latest_known(&s, "document_versions", "document_id", &id),
            None
        );

        let p = s
            .create_person(
                &PersonData {
                    first_name: "Anna".into(),
                    ..Default::default()
                },
                T0,
            )
            .unwrap();
        let before = serde_json::to_string(&s.version_vector().unwrap()).unwrap();
        s.trash_person(&p.id, T0 + 1_000).unwrap();
        assert_eq!(
            latest_known(&s, "person_versions", "person_id", &p.id),
            Some(before)
        );
        s.restore_person(&p.id, T0 + 2_000).unwrap();
        assert_eq!(
            latest_known(&s, "person_versions", "person_id", &p.id),
            None
        );
    }
}
