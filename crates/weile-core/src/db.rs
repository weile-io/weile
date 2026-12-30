//! Verbindung öffnen, Pragmas setzen, Migrationen anwenden.

use crate::tr;
use std::path::Path;

use rusqlite::Connection;

use crate::Result;

/// Migrationen in Reihenfolge; Index + 1 = `PRAGMA user_version` nach Anwendung.
const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_init.sql"),
    // Reihenfolge: Personen kamen zuerst nach main, Aufgaben danach (bestehende DBs stehen auf 2).
    include_str!("../migrations/0002_people.sql"),
    include_str!("../migrations/0003_tasks.sql"),
    include_str!("../migrations/0004_task_due.sql"),
    include_str!("../migrations/0005_reminders.sql"),
    include_str!("../migrations/0006_attachments.sql"),
    include_str!("../migrations/0007_task_status.sql"),
    include_str!("../migrations/0008_topics.sql"),
    include_str!("../migrations/0009_agent_log.sql"),
    include_str!("../migrations/0010_agent_provenance.sql"),
    include_str!("../migrations/0011_calendars.sql"),
    include_str!("../migrations/0012_mail_inbox.sql"),
    include_str!("../migrations/0013_search_text.sql"),
    include_str!("../migrations/0014_version_span.sql"),
    include_str!("../migrations/0015_topic_titles.sql"),
    include_str!("../migrations/0016_sync_foundation.sql"),
    include_str!("../migrations/0017_sync_merge.sql"),
    include_str!("../migrations/0018_sync_net.sql"),
    include_str!("../migrations/0019_sync_settings.sql"),
    include_str!("../migrations/0020_canvas.sql"),
    include_str!("../migrations/0021_bookmarks.sql"),
];

/// Schema-Version nach allen Migrationen.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

pub fn open(path: &Path) -> Result<Connection> {
    let mut conn = open_unmigrated(path)?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// Öffnen ohne Migrationen (etwa um vorher ein Backup zu ziehen). Danach [`migrate`] aufrufen.
pub fn open_unmigrated(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    pragmas(&conn)?;
    Ok(conn)
}

/// Öffnet die Kopie einer Bibliothek, um Einstellungen daraus zu entfernen, und bringt sie vorher auf
/// das aktuelle Schema: In einem älteren kann eine Geräteeinstellung noch etwas enthalten, das
/// inzwischen geteilt ist und bleiben muss (`reminders` bis Schema 18: die Uhrzeit). Ohne WAL: Die
/// Kopie wird danach umbenannt. Gelöschtes wird überschrieben ([`overwrite_deleted`]).
pub(crate) fn open_copy(path: &Path) -> Result<Connection> {
    prepare(Connection::open(path)?)
}

/// Was auf dieser Verbindung gelöscht wird, überschreibt SQLite mit Nullen. Sonst stünde es weiter in der
/// Datei, bis der Platz gebraucht wird: für Kopien, die an andere gehen.
pub(crate) fn overwrite_deleted(conn: &Connection) -> Result<()> {
    conn.pragma_update_and_check(None, "secure_delete", "ON", |_| Ok(()))?;
    Ok(())
}

/// Aktuelle Schema-Version der Datenbank (`PRAGMA user_version`).
pub fn schema_version(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// Schreiben scheitert hier: Wer nur liest, zeigt den gespeicherten Stand.
pub(crate) fn reads_only(conn: &Connection) -> Result<bool> {
    let query_only: bool = conn.pragma_query_value(None, "query_only", |r| r.get(0))?;
    Ok(query_only || conn.is_readonly(rusqlite::MAIN_DB)?)
}

pub fn open_in_memory() -> Result<Connection> {
    prepare(Connection::open_in_memory()?)
}

fn prepare(mut conn: Connection) -> Result<Connection> {
    pragmas(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

fn pragmas(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    Ok(())
}

/// Statistiken für den Abfrageplaner (`sqlite_stat1`) auffrischen: analysiert Tabellen, die noch
/// keine haben oder deren Größe sich verzehnfacht hat. `analysis_limit` begrenzt die Arbeit auch
/// bei großen Bibliotheken auf Millisekunden. Fehler werden ignoriert: Statistiken sind eine
/// Optimierung, kein Grund, nicht zu öffnen oder zu speichern.
///
/// Immer mit `0x10002`, auch zwischendurch: Ein einfaches `PRAGMA optimize` prüft nur Tabellen,
/// deren *Indexe* keine Statistik haben oder vom Planer benutzt wurden (Kommentar zu
/// `PragTyp_OPTIMIZE` in sqlite3.c, Bedingungen 4b/4c). `blocks_fts_data` von FTS5 hat keinen
/// Index; ihre Statistik aus der fast leeren Bibliothek („2 Zeilen“) blieb so bis zum nächsten
/// Start stehen, und FTS5 löschte alte Segmente per Scan der ganzen Tabelle (siehe
/// `Store::optimize_after_writes`). Ohne Statistiken wählte SQLite auch bei manchen Abfragen
/// Indexe, die mit der Bibliotheksgröße quadratisch langsamer wurden (siehe `META_COLS`).
pub fn optimize(conn: &Connection) {
    let _ = conn.execute_batch("PRAGMA analysis_limit = 400; PRAGMA optimize = 0x10002;");
}

/// Wendet fehlende Migrationen an. Eine Datenbank aus einer neueren Version wird abgelehnt.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    migrate_to(conn, SCHEMA_VERSION)
}

/// Wie `migrate`, aber nur bis `target` (für Tests, die einen Altbestand anlegen wollen).
#[doc(hidden)]
pub fn migrate_to(conn: &mut Connection, target: i64) -> Result<()> {
    let version = schema_version(conn)?;
    if version > SCHEMA_VERSION {
        return Err(crate::Error::Invalid(tr!(
            "Die Datenbank stammt aus einer neueren Version von Weile (Schema {version}, diese Version kennt {SCHEMA_VERSION})", "The database comes from a newer version of Weile (schema {version}, this version knows {SCHEMA_VERSION})"
        )));
    }
    let current = version as usize;
    for (i, sql) in MIGRATIONS
        .iter()
        .enumerate()
        .take(target as usize)
        .skip(current)
    {
        let tx = conn.transaction()?;
        if i + 1 == 19 {
            crate::sync::settings::prepare_migration(&tx)?;
        }
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_once_and_is_idempotent() {
        let dir = std::env::temp_dir().join(format!("weile-db-test-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        {
            let conn = open(&path).unwrap();
            let v: i64 = conn
                .pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap();
            assert_eq!(v as usize, MIGRATIONS.len());
            let mode: String = conn
                .pragma_query_value(None, "journal_mode", |r| r.get(0))
                .unwrap();
            assert_eq!(mode, "wal");
        }
        // Zweites Öffnen darf nichts erneut anwenden (würde an CREATE TABLE scheitern).
        open(&path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Beim Öffnen entstehen Statistiken für den Abfrageplaner (`PRAGMA optimize`), auch für eine
    /// bestehende Bibliothek, die noch nie analysiert wurde.
    #[test]
    fn opening_the_store_creates_planner_statistics() {
        let dir = std::env::temp_dir().join(format!("weile-db-test-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        {
            let conn = open(&path).unwrap();
            conn.execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 999) \
                 INSERT INTO tasks (document_id, block_id, checked, text, status) \
                 SELECT 'd' || (i % 50), 'b' || i, i % 2, '', 'open' FROM n;",
            )
            .unwrap();
        }
        let stats = |conn: &Connection| -> i64 {
            conn.query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'sqlite_stat1'",
                [],
                |r| r.get(0),
            )
            .and_then(|n: i64| {
                if n == 0 {
                    return Ok(0);
                }
                conn.query_row(
                    "SELECT count(*) FROM sqlite_stat1 WHERE tbl = 'tasks'",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap()
        };
        assert_eq!(stats(&Connection::open(&path).unwrap()), 0);
        drop(crate::Store::open(&path).unwrap());
        assert!(stats(&Connection::open(&path).unwrap()) > 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tasks_migration_takes_over_existing_checklists() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute_batch(
            "INSERT INTO documents (id, anchor_at, anchor_tz, created_at, updated_at) VALUES ('d', 1, 'UTC', 1, 1);
             INSERT INTO blocks VALUES ('d', 'a', 'checkListItem', '{\"checked\":true}', '[]', 42);
             INSERT INTO blocks VALUES ('d', 'b', 'checkListItem', '{\"checked\":false}', '[]', 43);
             INSERT INTO blocks VALUES ('d', 'c', 'paragraph', '{}', '[]', 44);
             INSERT INTO blocks_fts (document_id, block_id, text) VALUES ('d', 'a', 'Preise besorgen');",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let rows: Vec<(String, bool, String, Option<i64>)> = conn
            .prepare("SELECT block_id, checked, text, checked_at FROM tasks ORDER BY block_id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                (
                    "a".to_string(),
                    true,
                    "Preise besorgen".to_string(),
                    Some(42)
                ),
                ("b".to_string(), false, String::new(), None),
            ]
        );
        // 0007: Phase folgt aus dem Haken.
        let status: Vec<String> = conn
            .prepare("SELECT status FROM tasks ORDER BY block_id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(status, ["closed", "open"]);
    }

    /// 0013: Der bisherige Suchindex wird in `search_text` übernommen; Suche und Index stimmen.
    #[test]
    fn search_text_migration_takes_over_existing_index() {
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..12] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 12).unwrap();
        conn.execute_batch(
            "INSERT INTO blocks_fts (document_id, block_id, text) VALUES \
               ('d', '', 'Wattturnier'), ('d', 'a', 'Preise besorgen'), ('e', 'a', 'Übermorgen');",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let rows: Vec<(String, String, String)> = conn
            .prepare("SELECT document_id, block_id, text FROM search_text ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], ("d".into(), "a".into(), "Preise besorgen".into()));
        let hits = |q: &str| -> Vec<String> {
            conn.prepare("SELECT document_id FROM blocks_fts WHERE blocks_fts MATCH ?1")
                .unwrap()
                .query_map([q], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
        };
        assert_eq!(hits("preise"), ["d"]);
        assert_eq!(hits("ubermorgen"), ["e"]);
        conn.execute(
            "INSERT INTO blocks_fts (blocks_fts, rank) VALUES ('integrity-check', 1)",
            [],
        )
        .unwrap();
        // Löschen über die Inhaltstabelle nimmt den Eintrag aus dem Index (Trigger).
        conn.execute(
            "DELETE FROM search_text WHERE document_id = 'd' AND block_id = 'a'",
            [],
        )
        .unwrap();
        assert!(hits("preise").is_empty());
    }

    /// 0015: Titel von Themen, die ohne Suchindex-Eintrag angelegt wurden, werden nachgetragen;
    /// vorhandene Titel-Einträge bleiben einfach.
    #[test]
    fn topic_titles_migration_fills_in_missing_titles() {
        let mut conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..14] {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 14).unwrap();
        conn.execute_batch(
            "INSERT INTO documents (id, title, anchor_at, anchor_tz, created_at, updated_at, kind) VALUES \
               ('t', 'Projekt Halle', 1, 'UTC', 1, 1, 'topic'), \
               ('n', 'Notiz', 1, 'UTC', 1, 1, 'note'), \
               ('e', '  ', 1, 'UTC', 1, 1, 'topic');
             INSERT INTO search_text (document_id, block_id, text) VALUES ('n', '', 'Notiz');",
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        let rows: Vec<(String, String)> = conn
            .prepare("SELECT document_id, text FROM search_text WHERE block_id = '' ORDER BY document_id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            rows,
            [
                ("n".into(), "Notiz".into()),
                ("t".into(), "Projekt Halle".into())
            ]
        );
        let n: i64 = conn
            .query_row(
                "SELECT count(*) FROM blocks_fts WHERE blocks_fts MATCH 'halle'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn fts5_is_available() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO search_text (document_id, block_id, text) VALUES ('d', 'b', 'Übermorgen')",
            [],
        )
        .unwrap();
        let n: i64 = conn
            .query_row(
                "SELECT count(*) FROM blocks_fts WHERE blocks_fts MATCH 'ubermorgen'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1, "remove_diacritics soll Umlaute auflösen");
    }
}
