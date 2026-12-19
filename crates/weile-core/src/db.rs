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

/// Aktuelle Schema-Version der Datenbank (`PRAGMA user_version`).
pub fn schema_version(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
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

/// Wendet fehlende Migrationen an. Eine Datenbank aus einer neueren Version wird abgelehnt.
pub fn migrate(conn: &mut Connection) -> Result<()> {
    let version = schema_version(conn)?;
    if version > SCHEMA_VERSION {
        return Err(crate::Error::Invalid(tr!(
            "Die Datenbank stammt aus einer neueren Version von Weile (Schema {version}, diese Version kennt {SCHEMA_VERSION})", "The database comes from a newer version of Weile (schema {version}, this version knows {SCHEMA_VERSION})"
        )));
    }
    let current = version as usize;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.transaction()?;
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

    #[test]
    fn fts5_is_available() {
        let conn = open_in_memory().unwrap();
        conn.execute(
            "INSERT INTO blocks_fts(document_id, block_id, text) VALUES ('d', 'b', 'Übermorgen')",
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
