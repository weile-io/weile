//! Mengen (Regel 4.10 ohne Termine, 4.8): verschickte Erinnerungen, Mail-Importe und
//! Anhang-Metadaten.
//!
//! Jeder Datensatz ist unveränderlich (`rev` 1) und steht mit seinem Objektschlüssel in
//! `sync_set_records`. Die sichtbare Tabelle (`reminders_sent`, `mail_imports`, `attachments`)
//! zeigt je Schlüssel genau den Datensatz mit kleinstem `(hlc, origin_device, uid)`; so ist der
//! sichtbare Stand eine Funktion der Datensatzmenge, gleich in welcher Reihenfolge sie ankommt.
//! Mengen wachsen nur: Auch das endgültige Löschen einer Notiz entfernt keinen Datensatz (es
//! sind nur Kennungen und Zeiten). Einzige Ausnahme ist `gc_attachments` (siehe dort).

use std::collections::BTreeMap;

use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{Map, Value};

use super::log::{log_change, log_foreign, ChangeKind};
use super::record::{columns, invalid, relog_same_revision, to_json, to_sql, PackageEntry, Stored};
use super::stamp::Stamper;
use crate::attachments::{extension, is_hash};
use crate::{tr, Error, Result};

/// Mengenarten in fester Reihenfolge.
pub(crate) const KINDS: [ChangeKind; 3] = [
    ChangeKind::Reminder,
    ChangeKind::MailImport,
    ChangeKind::Attachment,
];

/// Sichtbare Tabelle und ihre Schlüsselspalten.
fn visible(kind: ChangeKind) -> (&'static str, &'static [&'static str]) {
    match kind {
        ChangeKind::Reminder => ("reminders_sent", &["document_id", "block_id", "due_at"]),
        ChangeKind::MailImport => ("mail_imports", &["message_key"]),
        ChangeKind::Attachment => ("attachments", &["hash"]),
        _ => unreachable!("keine Mengenart: {}", kind.as_str()),
    }
}

/// Objektschlüssel als SQL-Ausdruck über die Spalten der sichtbaren Tabelle.
pub(crate) fn key_sql(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Reminder => "'rem:' || document_id || ':' || block_id || ':' || due_at",
        ChangeKind::MailImport => "'mail:' || message_key",
        ChangeKind::Attachment => "'att:' || hash",
        _ => unreachable!("keine Mengenart: {}", kind.as_str()),
    }
}

/// Objektschlüssel eines (geprüften) Datensatzes.
fn key_of(kind: ChangeKind, rec: &Map<String, Value>) -> String {
    let s = |k: &str| rec.get(k).and_then(Value::as_str).unwrap_or_default();
    match kind {
        ChangeKind::Reminder => format!(
            "rem:{}:{}:{}",
            s("document_id"),
            s("block_id"),
            rec.get("due_at")
                .and_then(Value::as_i64)
                .unwrap_or_default()
        ),
        ChangeKind::MailImport => format!("mail:{}", s("message_key")),
        ChangeKind::Attachment => format!("att:{}", s("hash")),
        _ => unreachable!("keine Mengenart: {}", kind.as_str()),
    }
}

/// Prüft Typen und Inhalt eines Datensatzes und gibt ihn mit genau den Spalten der Art zurück.
fn checked(kind: ChangeKind, uid: &str, obj: &Map<String, Value>) -> Result<Map<String, Value>> {
    let mut rec = Map::new();
    for (name, col) in columns(kind) {
        to_sql(uid, name, *col, obj.get(*name))?;
        rec.insert(name.to_string(), obj[*name].clone());
    }
    let s = |k: &str| rec[k].as_str().unwrap_or_default();
    let ok = match kind {
        // Der Objektschlüssel trennt mit ':'; Weile-Kennungen enthalten keinen.
        ChangeKind::Reminder => !s("document_id").contains(':') && !s("block_id").contains(':'),
        // Hash und Endung werden zum Dateipfad.
        ChangeKind::Attachment => {
            is_hash(s("hash")) && extension(&format!("x.{}", s("ext"))) == s("ext")
        }
        _ => true,
    };
    if !ok {
        return Err(Error::Invalid(tr!(
            "Paketeintrag {}: ungültiger Schlüssel",
            "Package entry {}: invalid key",
            uid
        )));
    }
    Ok(rec)
}

/// Datensatz zu `uid` aus `sync_set_records`.
pub(crate) fn read_record(conn: &Connection, uid: &str) -> Result<Value> {
    let text: Option<String> = conn
        .query_row(
            "SELECT record FROM sync_set_records WHERE uid = ?1",
            [uid],
            |r| r.get(0),
        )
        .optional()?;
    let text = text.ok_or_else(|| {
        Error::NotFound(tr!(
            "Datensatz {} zum Protokolleintrag",
            "Record {} of the change log entry",
            uid
        ))
    })?;
    Ok(serde_json::from_str(&text)?)
}

fn insert_record(
    tx: &Transaction,
    kind: ChangeKind,
    uid: &str,
    rec: &Map<String, Value>,
    origin: &str,
    hlc: i64,
) -> Result<()> {
    let key = key_of(kind, rec);
    tx.execute(
        "INSERT INTO sync_set_records (uid, kind, key, record, origin_device, hlc) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            uid,
            kind.as_str(),
            key,
            serde_json::to_string(rec)?,
            origin,
            hlc
        ],
    )?;
    refresh(tx, kind, &key)
}

/// Zeigt in der sichtbaren Tabelle den Datensatz des Schlüssels mit kleinstem
/// `(hlc, origin_device, uid)`.
fn refresh(tx: &Transaction, kind: ChangeKind, key: &str) -> Result<()> {
    let winner: Option<(String, String, i64, String)> = tx
        .query_row(
            "SELECT uid, origin_device, hlc, record FROM sync_set_records WHERE key = ?1 \
             ORDER BY hlc, origin_device, uid LIMIT 1",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((uid, origin, hlc, record)) = winner else {
        return Ok(());
    };
    let rec: Map<String, Value> = serde_json::from_str(&record)?;
    let cols = columns(kind);
    let mut values = Vec::with_capacity(cols.len() + 3);
    for (name, col) in cols {
        values.push(to_sql(&uid, name, *col, rec.get(*name))?);
    }
    let (table, key_cols) = visible(kind);
    let key_values: Vec<Sql> = key_cols
        .iter()
        .map(|k| {
            values[cols
                .iter()
                .position(|(n, _)| n == k)
                .expect("Schlüsselspalte")]
            .clone()
        })
        .collect();
    let cond: Vec<String> = key_cols
        .iter()
        .enumerate()
        .map(|(i, k)| format!("{k} = ?{}", i + 1))
        .collect();
    let cond = cond.join(" AND ");
    let current: Option<Option<String>> = tx
        .query_row(
            &format!("SELECT uid FROM {table} WHERE {cond}"),
            rusqlite::params_from_iter(&key_values),
            |r| r.get(0),
        )
        .optional()?;
    if current.flatten().as_deref() == Some(uid.as_str()) {
        return Ok(());
    }
    tx.execute(
        &format!("DELETE FROM {table} WHERE {cond}"),
        rusqlite::params_from_iter(&key_values),
    )?;
    let mut names: Vec<&str> = cols.iter().map(|(n, _)| *n).collect();
    names.extend(["uid", "origin_device", "hlc"]);
    values.extend([Sql::Text(uid), Sql::Text(origin), Sql::Integer(hlc)]);
    let marks: Vec<String> = (1..=names.len()).map(|i| format!("?{i}")).collect();
    tx.execute(
        &format!(
            "INSERT INTO {table} ({}) VALUES ({})",
            names.join(", "),
            marks.join(", ")
        ),
        rusqlite::params_from_iter(values),
    )?;
    Ok(())
}

/// Neuer lokaler Datensatz, falls der Schlüssel noch keinen hat (sonst `false`, nichts
/// geschrieben). `rec` ist ein JSON-Objekt mit genau den Spalten der Art.
pub(crate) fn insert_local(
    tx: &Transaction,
    stamper: &mut Stamper,
    kind: ChangeKind,
    rec: Value,
    now: i64,
) -> Result<bool> {
    let Value::Object(rec) = rec else {
        return Err(invalid("", "record"));
    };
    let key = key_of(kind, &rec);
    let known: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_set_records WHERE key = ?1)",
        [&key],
        |r| r.get(0),
    )?;
    if known {
        return Ok(false);
    }
    let uid = uuid::Uuid::now_v7().to_string();
    let hlc = stamper.next(now);
    insert_record(tx, kind, &uid, &rec, stamper.device(), hlc)?;
    log_change(tx, stamper.device(), kind, &uid, 1, hlc)?;
    Ok(true)
}

/// Speichert einen fremden Mengen-Datensatz (Rumpf von `store_foreign`).
pub(crate) fn store_foreign(
    tx: &Transaction,
    e: &PackageEntry,
    obj: &Map<String, Value>,
) -> Result<Stored> {
    if e.rev != 1 {
        return Err(invalid(&e.uid, "rev"));
    }
    let rec = checked(e.kind, &e.uid, obj)?;
    let known: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_set_records WHERE uid = ?1)",
        [&e.uid],
        |r| r.get(0),
    )?;
    if known {
        relog_same_revision(tx, e)?;
        return Ok(Stored::Ignored);
    }
    insert_record(tx, e.kind, &e.uid, &rec, &e.origin_device, e.hlc)?;
    log_foreign(tx, &e.origin_device, e.seq, e.kind, &e.uid, e.rev, e.hlc)?;
    Ok(Stored::New)
}

/// Entfernt alle Datensätze eines Schlüssels samt Protokolleinträgen und sichtbarer Zeile
/// (nur für `gc_attachments`, in dessen Transaktion).
pub(crate) fn forget(conn: &Transaction, kind: ChangeKind, key: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM sync_changes WHERE uid IN (SELECT uid FROM sync_set_records WHERE key = ?1)",
        [key],
    )?;
    conn.execute("DELETE FROM sync_set_records WHERE key = ?1", [key])?;
    let (table, _) = visible(kind);
    conn.execute(
        &format!("DELETE FROM {table} WHERE {} = ?1", key_sql(kind)),
        [key],
    )?;
    Ok(())
}

/// Objektschlüssel → sortierte `"<uid>:1"` aller Datensätze.
pub(crate) fn versions(conn: &Connection) -> Result<BTreeMap<String, Vec<String>>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut st = conn.prepare("SELECT key, uid FROM sync_set_records ORDER BY key, uid")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (key, uid) = row?;
        out.entry(key).or_default().push(format!("{uid}:1"));
    }
    Ok(out)
}

/// Objektschlüssel → sichtbare Zeile als JSON-Objekt (Spalten der Art) einer Mengenart.
pub(crate) fn visible_rows(
    conn: &Connection,
    kind: ChangeKind,
) -> Result<BTreeMap<String, Map<String, Value>>> {
    let cols = columns(kind);
    let names: Vec<&str> = cols.iter().map(|(n, _)| *n).collect();
    let (table, _) = visible(kind);
    let mut st = conn.prepare(&format!(
        "SELECT {}, {} FROM {table}",
        key_sql(kind),
        names.join(", ")
    ))?;
    let raw = st
        .query_map([], |r| {
            let key: String = r.get(0)?;
            let vals = (0..cols.len())
                .map(|i| r.get::<_, Sql>(i + 1))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((key, vals))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut out = BTreeMap::new();
    for (key, vals) in raw {
        let mut obj = Map::new();
        for ((name, col), v) in cols.iter().zip(vals) {
            obj.insert(name.to_string(), to_json(&key, name, *col, v)?);
        }
        out.insert(key, obj);
    }
    Ok(out)
}

/// Prüfhelfer: sichtbare Zeilen, die nicht dem kleinsten Datensatz ihres Schlüssels entsprechen,
/// und Schlüssel ohne sichtbare Zeile.
pub(crate) fn violations(conn: &Connection) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for kind in KINDS {
        let (table, _) = visible(kind);
        let pairs = |sql: &str| -> Result<BTreeMap<String, Option<String>>> {
            Ok(conn
                .prepare(sql)?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?)
        };
        let winners = pairs(&format!(
            "SELECT key, uid FROM (SELECT key, uid, ROW_NUMBER() OVER \
             (PARTITION BY key ORDER BY hlc, origin_device, uid) AS n \
             FROM sync_set_records WHERE kind = '{}') WHERE n = 1",
            kind.as_str()
        ))?;
        let shown = pairs(&format!("SELECT {}, uid FROM {table}", key_sql(kind)))?;
        for key in winners.keys().chain(shown.keys()) {
            let (w, s) = (
                winners.get(key).cloned().flatten(),
                shown.get(key).cloned().flatten(),
            );
            if w != s {
                out.push(format!(
                    "{} {key}: sichtbar {s:?}, Datensatz {w:?}",
                    kind.as_str()
                ));
            }
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}
