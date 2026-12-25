//! Stempel für neue Versionen: Gerätekennung und Uhr des Stores.

use rusqlite::{params, Connection};

use super::clock::Clock;
use crate::{Result, Store};

/// Gerät und Uhr, mit denen der Store Versionen stempelt. Gerät `""` heißt „noch keinem Gerät
/// zugeordnet“.
#[derive(Debug, Clone)]
pub(crate) struct Stamper {
    device: String,
    clock: Clock,
}

impl Stamper {
    /// Lädt die Uhr aus der Datenbank: Sie startet beim größten HLC im Änderungsprotokoll
    /// (0, wenn es leer ist).
    pub(crate) fn load(conn: &Connection, device: &str) -> Result<Stamper> {
        let last: i64 =
            conn.query_row("SELECT COALESCE(MAX(hlc), 0) FROM sync_changes", [], |r| {
                r.get(0)
            })?;
        Ok(Stamper {
            device: device.to_string(),
            clock: Clock::new(last),
        })
    }

    pub(crate) fn device(&self) -> &str {
        &self.device
    }

    /// Andere Gerätekennung, gleiche Uhr (die Bibliothek wurde gerade ersetzt; die Uhr lädt
    /// `refresh_after_restore`).
    pub(crate) fn rename(&mut self, device: &str) {
        self.device = device.to_string();
    }

    /// Nächster HLC; immer größer als alle bisherigen, auch bei zurückspringender Systemuhr.
    pub(crate) fn next(&mut self, now_ms: i64) -> i64 {
        self.clock.tick(now_ms)
    }

    /// Übernimmt den größten fremden Zeitstempel.
    pub(crate) fn observe(&mut self, hlc: i64) {
        self.clock.observe(hlc);
    }

    #[cfg(test)]
    pub(crate) fn last(&self) -> i64 {
        self.clock.last()
    }
}

/// Ordnet alle Zeilen ohne Gerät (`origin_device = ''`) dem Gerät zu. Die `seq` der
/// Protokolleinträge wird hinter den Merkwert `sync_seq` des Geräts (und sein höchstes
/// vorhandenes `seq`) verschoben: So stößt der Primärschlüssel nicht zusammen, und auch
/// endgültig gelöschte `seq`-Werte werden nicht wiederverwendet.
pub(crate) fn claim_unassigned(conn: &mut Connection, device: &str) -> Result<()> {
    if device.is_empty() {
        return Ok(());
    }
    // Jede Version ohne Gerät hat einen Protokolleintrag ohne Gerät. Gibt es keinen, ist nichts
    // zuzuordnen, und die Tabellen mit Datensätzen (ohne Index auf `origin_device`) bleiben ungelesen.
    let pending: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_changes WHERE origin_device = '')",
        [],
        |r| r.get(0),
    )?;
    if !pending {
        return Ok(());
    }
    let tx = conn.transaction()?;
    let max_seq: i64 = tx.query_row(
        "SELECT MAX(COALESCE((SELECT last_seq FROM sync_seq WHERE origin_device = ?1), 0), \
                    COALESCE((SELECT MAX(seq) FROM sync_changes WHERE origin_device = ?1), 0))",
        params![device],
        |r| r.get(0),
    )?;
    tx.execute(
        "UPDATE sync_changes SET origin_device = ?1, seq = seq + ?2 WHERE origin_device = ''",
        params![device, max_seq],
    )?;
    for table in [
        "block_versions",
        "structure_versions",
        "document_versions",
        "person_versions",
        "sync_deletions",
        "sync_set_records",
        "reminders_sent",
        "mail_imports",
        "attachments",
        "calendars",
        "event_notes",
        "sync_removals",
        "sync_settings",
    ] {
        tx.execute(
            &format!("UPDATE {table} SET origin_device = ?1 WHERE origin_device = ''"),
            params![device],
        )?;
    }
    // `known`-Vektoren (Papierkorb-Versionen, Löschdatensätze) nennen das leere Gerät mit den
    // alten `seq`-Werten: auf das Gerät umschreiben, um denselben Versatz verschoben, und mit
    // einem vorhandenen Eintrag des Geräts per Maximum vereinigen.
    for table in ["document_versions", "person_versions", "sync_deletions"] {
        let rows: Vec<(i64, String)> = tx
            .prepare(&format!(
                "SELECT rowid, known FROM {table} WHERE known LIKE '%\"\":%'"
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        for (rowid, known) in rows {
            let mut vector: std::collections::BTreeMap<String, i64> = serde_json::from_str(&known)?;
            let Some(seq) = vector.remove("") else {
                continue;
            };
            let e = vector.entry(device.to_string()).or_insert(0);
            *e = (*e).max(seq + max_seq);
            tx.execute(
                &format!("UPDATE {table} SET known = ?2 WHERE rowid = ?1"),
                params![rowid, serde_json::to_string(&vector)?],
            )?;
        }
    }
    // Merkwert des Geräts nachziehen (nie niedriger als bisher), den des leeren Geräts entfernen.
    tx.execute(
        "INSERT INTO sync_seq (origin_device, last_seq) \
         SELECT ?1, MAX(seq) FROM sync_changes WHERE origin_device = ?1 HAVING COUNT(*) > 0 \
         ON CONFLICT(origin_device) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq)",
        params![device],
    )?;
    tx.execute("DELETE FROM sync_seq WHERE origin_device = ''", [])?;
    tx.commit()?;
    Ok(())
}

impl Store {
    /// Ordnet den Store einem Gerät zu: Bestand ohne Gerät gehört fortan diesem Gerät, die Uhr
    /// wird neu geladen.
    pub fn with_device(mut self, device_id: &str) -> Result<Store> {
        self.set_device(device_id)?;
        Ok(self)
    }

    /// Wie [`Store::with_device`] für einen offenen Store (etwa nach dem Zurückspielen einer
    /// Sicherung mit neuer Gerätekennung). Einträge der bisherigen Kennung bleiben, wie sie sind,
    /// und zählen von nun an wie die eines fremden Geräts.
    pub fn set_device(&mut self, device_id: &str) -> Result<()> {
        claim_unassigned(&mut self.conn, device_id)?;
        self.stamper = Stamper::load(&self.conn, device_id)?;
        Ok(())
    }

    /// Gerätekennung; `""`, solange kein Gerät zugeordnet ist.
    pub fn device_id(&self) -> &str {
        self.stamper.device()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::Reason;

    const T0: i64 = 1_765_627_501_000;
    const DAY: i64 = 86_400_000;

    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn tmp(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("weile-stamp-{name}-{}", uuid::Uuid::now_v7()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn log(conn: &Connection, device: &str, seq: i64, uid: &str, hlc: i64) {
        conn.execute(
            "INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) VALUES (?1, ?2, 'block', ?3, 1, ?4)",
            params![device, seq, uid, hlc],
        )
        .unwrap();
    }

    #[test]
    fn new_store_has_unassigned_device() {
        assert_eq!(Store::open_in_memory().unwrap().device_id(), "");
    }

    #[test]
    fn with_device_claims_unassigned_deletions() {
        let s = Store::open_in_memory().unwrap();
        s.conn
            .execute_batch(
                "INSERT INTO sync_deletions (uid, target_kind, target_id, known, origin_device, hlc, at) VALUES ('g1', 'document', 'd', '{}', '', 5, 5);
                 INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) VALUES ('', 1, 'deletion', 'g1', 1, 5);",
            )
            .unwrap();
        let s = s.with_device("dev-a").unwrap();
        let dev: String = s
            .conn
            .query_row("SELECT origin_device FROM sync_deletions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(dev, "dev-a");
        assert_eq!(s.sync_invariant_violations().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn with_device_claims_unassigned_versions() {
        let s = Store::open_in_memory().unwrap();
        s.conn.execute_batch(
            "INSERT INTO block_versions (version_id, document_id, block_id, op, valid_from, last_edit, uid) VALUES (1, 'd', 'b', 'create', 1, 1, 'u1');
             INSERT INTO structure_versions (version_id, document_id, structure, valid_from, last_edit, uid) VALUES (1, 'd', '[]', 1, 1, 'u2');
             INSERT INTO document_versions (version_id, document_id, title, anchor_at, anchor_tz, valid_from, last_edit, uid) VALUES (1, 'd', 't', 1, 'UTC', 1, 1, 'u3');
             INSERT INTO person_versions (version_id, person_id, data, valid_from, last_edit, uid) VALUES (1, 'p', '{}', 1, 1, 'u4');",
        )
        .unwrap();
        log(&s.conn, "", 1, "u1", 10);
        log(&s.conn, "", 2, "u2", 20);
        // Das Gerät hat schon eigene Einträge: Die übernommenen müssen darüber landen.
        log(&s.conn, "dev-a", 1, "u5", 5);
        log(&s.conn, "dev-a", 7, "u6", 6);
        let s = s.with_device("dev-a").unwrap();
        assert_eq!(s.device_id(), "dev-a");
        for t in [
            "block_versions",
            "structure_versions",
            "document_versions",
            "person_versions",
            "sync_changes",
        ] {
            let n: i64 = s
                .conn
                .query_row(
                    &format!("SELECT COUNT(*) FROM {t} WHERE origin_device != 'dev-a'"),
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 0, "{t}");
        }
        let seqs: Vec<i64> = s
            .conn
            .prepare("SELECT seq FROM sync_changes ORDER BY seq")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        assert_eq!(seqs, vec![1, 7, 8, 9]);
        let marks: Vec<(String, i64)> = s
            .conn
            .prepare("SELECT origin_device, last_seq FROM sync_seq")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        assert_eq!(marks, vec![("dev-a".to_string(), 9)]);
        assert_eq!(s.stamper.last(), 20);
    }

    #[test]
    fn claim_does_not_reuse_purged_seq() {
        let s = Store::open_in_memory().unwrap();
        for seq in 1..=10 {
            log(&s.conn, "dev-a", seq, &format!("a{seq}"), seq);
        }
        s.conn
            .execute(
                "INSERT INTO sync_seq (origin_device, last_seq) VALUES ('dev-a', 10)",
                [],
            )
            .unwrap();
        // Die höchsten Einträge sind endgültig gelöscht: MAX(seq) = 8, Merkwert bleibt 10.
        s.conn
            .execute("DELETE FROM sync_changes WHERE seq > 8", [])
            .unwrap();
        log(&s.conn, "", 1, "u1", 100);
        log(&s.conn, "", 2, "u2", 101);
        let s = s.with_device("dev-a").unwrap();
        let claimed: Vec<i64> = s
            .conn
            .prepare("SELECT seq FROM sync_changes WHERE uid IN ('u1','u2') ORDER BY seq")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        assert_eq!(claimed, vec![11, 12]);
        let last: i64 = s
            .conn
            .query_row(
                "SELECT last_seq FROM sync_seq WHERE origin_device = 'dev-a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(last, 12);
    }

    #[test]
    fn clock_starts_above_stored_versions() {
        let d = tmp("clock");
        let path = d.0.join("c.db");
        let big = (T0 + DAY) << 16;
        {
            let s = Store::open(&path).unwrap().with_device("dev-a").unwrap();
            log(&s.conn, "dev-a", 1, "u1", big);
        }
        let mut s = Store::open(&path).unwrap().with_device("dev-a").unwrap();
        assert!(s.stamper.next(T0) > big);
    }

    #[test]
    fn restore_backup_reloads_clock() {
        let d = tmp("restore");
        let path = d.0.join("c.db");
        let bdir = d.0.join("backups");
        let (h1, h2) = (T0 << 16, (T0 + DAY) << 16);
        let mut s = Store::open(&path).unwrap().with_device("dev-a").unwrap();
        log(&s.conn, "dev-a", 1, "u1", h1);
        s = s.with_device("dev-a").unwrap();
        let saved = s.backup_now(&bdir, Reason::Manual, T0).unwrap();
        log(&s.conn, "dev-a", 2, "u2", h2);
        s = s.with_device("dev-a").unwrap();
        assert!(s.stamper.next(T0 + DAY) > h2);
        s.restore_backup(&bdir, &d.0.join("cfg"), &saved.file_name, T0 + 1000)
            .unwrap();
        assert_eq!(s.stamper.last(), h1);
        // Neue Gerätekennung nach dem Zurückspielen (R23).
        assert_ne!(s.device_id(), "dev-a");
        assert!(!s.device_id().is_empty());
        assert!(s.stamper.next(T0) > h1);
    }
}
