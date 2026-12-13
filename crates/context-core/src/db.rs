//! Verbindung öffnen, Pragmas setzen, Migrationen anwenden.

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
];

pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    prepare(conn)
}

pub fn open_in_memory() -> Result<Connection> {
    prepare(Connection::open_in_memory()?)
}

fn prepare(mut conn: Connection) -> Result<Connection> {
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "secure_delete", "ON")?;
    migrate(&mut conn)?;
    Ok(conn)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let current: usize =
        conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize;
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
        let dir = std::env::temp_dir().join(format!("context-db-test-{}", uuid::Uuid::now_v7()));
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
