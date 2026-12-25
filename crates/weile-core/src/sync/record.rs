//! Fremde Versionen: Protokolleintrag samt Datensatz lesen (Paketeintrag) und beim Empfänger
//! speichern.

use std::borrow::Cow;
use std::collections::BTreeSet;

use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::log::{log_foreign, ChangeEntry, ChangeKind};
use super::sets;
use crate::calendar;
use crate::library::redacted_setting;
use crate::model::StructureNode;
use crate::store::check_unique_ids;
use crate::{tr, Error, Result};

/// Ein Eintrag eines Änderungspakets: Protokolleintrag und Datensatz. `record` enthält die
/// Spalten der Zeile außer `version_id`, `uid`, `origin_device`, `hlc` und `rev` (die stehen im
/// Eintrag); `bases` und `known` als JSON-Werte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackageEntry {
    pub origin_device: String,
    pub seq: i64,
    pub kind: ChangeKind,
    pub uid: String,
    pub rev: i64,
    pub hlc: i64,
    pub record: Value,
}

/// Art einer Spalte im Datensatz.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Col {
    Text,
    OptText,
    Int,
    OptInt,
    /// JSON-Text in der Tabelle, JSON-Wert im Datensatz: `[[uid, rev], …]`.
    Bases,
    /// JSON-Text in der Tabelle, JSON-Objekt (oder `null`) im Datensatz.
    OptKnown,
    /// Wie `OptKnown`, aber Pflicht.
    Known,
}

/// Spalten des Datensatzes je Art, in Tabellenreihenfolge.
pub(crate) fn columns(kind: ChangeKind) -> &'static [(&'static str, Col)] {
    use Col::*;
    match kind {
        ChangeKind::Block => &[
            ("document_id", Text),
            ("block_id", Text),
            ("op", Text),
            ("type", OptText),
            ("props", OptText),
            ("content", OptText),
            ("valid_from", Int),
            ("last_edit", Int),
            ("by_agent", Int),
            ("bases", Bases),
        ],
        ChangeKind::Structure => &[
            ("document_id", Text),
            ("structure", Text),
            ("valid_from", Int),
            ("last_edit", Int),
            ("by_agent", Int),
            ("bases", Bases),
        ],
        ChangeKind::Document => &[
            ("document_id", Text),
            ("title", Text),
            ("anchor_at", Int),
            ("anchor_tz", Text),
            ("kind", Text),
            ("deleted_at", OptInt),
            ("valid_from", Int),
            ("last_edit", Int),
            ("bases", Bases),
            ("known", OptKnown),
        ],
        ChangeKind::Person => &[
            ("person_id", Text),
            ("data", Text),
            ("deleted_at", OptInt),
            ("valid_from", Int),
            ("last_edit", Int),
            ("bases", Bases),
            ("known", OptKnown),
        ],
        ChangeKind::Deletion => &[
            ("target_kind", Text),
            ("target_id", Text),
            ("parent_uid", OptText),
            ("decision", OptText),
            ("known", Known),
            ("at", Int),
        ],
        // Mengen: Spalten der sichtbaren Tabelle ohne `uid`, `origin_device`, `hlc`.
        ChangeKind::Reminder => &[
            ("document_id", Text),
            ("block_id", Text),
            ("due_at", Int),
            ("sent_at", Int),
        ],
        ChangeKind::MailImport => &[
            ("message_key", Text),
            ("document_id", OptText),
            ("imported_at", Int),
        ],
        ChangeKind::Attachment => &[
            ("hash", Text),
            ("name", Text),
            ("mime", Text),
            ("ext", Text),
            ("size", Int),
            ("created_at", Int),
        ],
        // Kalender-Abo ohne Abrufstatus; die Kennung `id` steht als `uid` im Eintrag.
        ChangeKind::Calendar => &[
            ("name", Text),
            ("url", Text),
            ("created_at", Int),
            ("deleted_at", OptInt),
        ],
        // Termin-Notiz; `row_uid` steht als `uid` im Eintrag.
        ChangeKind::EventNote => &[
            ("calendar_id", Text),
            ("uid", Text),
            ("instance", Int),
            ("document_id", Text),
        ],
        // Entfernen eines Geräteschlüssels; der Fingerabdruck steht als `uid` im Eintrag.
        ChangeKind::DeviceRemoval => &[("device_id", Text), ("removed", Int)],
        // Geteilte Einstellung: JSON als Text; der Schlüssel steht als `uid` im Eintrag.
        ChangeKind::Setting => &[("value", Text)],
    }
}

/// Spalte der Tabelle, die die `uid` des Protokolleintrags hält.
pub(crate) fn uid_column(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Calendar => "id",
        ChangeKind::EventNote => "row_uid",
        ChangeKind::DeviceRemoval => "fingerprint",
        ChangeKind::Setting => "key",
        _ => "uid",
    }
}

/// Hat die Tabelle eine Revisionsspalte? Löschdatensätze, Termin-Notizen und Mengen sind
/// unveränderlich (`rev` immer 1).
pub(crate) fn has_rev(kind: ChangeKind) -> bool {
    !(matches!(kind, ChangeKind::Deletion | ChangeKind::EventNote) || kind.is_set())
}

/// Spalten, die das Objekt einer Version festlegen und sich bei einer Ersetzung nicht ändern.
fn object_columns(kind: ChangeKind) -> &'static [&'static str] {
    match kind {
        ChangeKind::Block => &["document_id", "block_id"],
        ChangeKind::Structure | ChangeKind::Document => &["document_id"],
        ChangeKind::Person => &["person_id"],
        // `created_at` legt fest, welches von mehreren Abos derselben Adresse kanonisch ist.
        ChangeKind::Calendar => &["created_at"],
        // Die ganze Zeile wird ersetzt (wer zuletzt entschieden hat, gilt).
        ChangeKind::DeviceRemoval | ChangeKind::Setting => &[],
        // Löschdatensätze, Termin-Notizen und Mengen sind unveränderlich.
        ChangeKind::Deletion
        | ChangeKind::EventNote
        | ChangeKind::MailImport
        | ChangeKind::Reminder
        | ChangeKind::Attachment => &[],
    }
}

/// `uid` für Fehlertexte: Bei einer Einstellung ist sie der Schlüssel und kann eine Adresse enthalten.
pub(crate) fn shown(kind: ChangeKind, uid: &str) -> Cow<'_, str> {
    match kind {
        ChangeKind::Setting => redacted_setting(uid).into(),
        _ => uid.into(),
    }
}

/// `uid` wie von [`shown`].
pub(crate) fn invalid(uid: &str, field: &str) -> Error {
    Error::Invalid(tr!(
        "Paketeintrag {0}: Feld '{1}' fehlt oder hat den falschen Typ",
        "Package entry {0}: field '{1}' is missing or has the wrong type",
        uid,
        field
    ))
}

/// Spaltenwert der Tabelle → JSON-Wert des Datensatzes.
pub(crate) fn to_json(uid: &str, name: &str, col: Col, v: Sql) -> Result<Value> {
    let parse = |t: &str| serde_json::from_str::<Value>(t).map_err(|_| invalid(uid, name));
    Ok(match (col, v) {
        (_, Sql::Null) => Value::Null,
        (Col::Int | Col::OptInt, Sql::Integer(i)) => Value::from(i),
        (Col::Text | Col::OptText, Sql::Text(t)) => Value::String(t),
        (Col::Bases | Col::OptKnown | Col::Known, Sql::Text(t)) => parse(&t)?,
        _ => return Err(invalid(uid, name)),
    })
}

/// JSON-Wert des Datensatzes → Spaltenwert; prüft Typ und Pflicht.
pub(crate) fn to_sql(uid: &str, name: &str, col: Col, v: Option<&Value>) -> Result<Sql> {
    let bad = || invalid(uid, name);
    let v = v.ok_or_else(bad)?;
    Ok(match col {
        Col::Text => Sql::Text(v.as_str().ok_or_else(bad)?.to_string()),
        Col::Int => Sql::Integer(v.as_i64().ok_or_else(bad)?),
        Col::OptText if v.is_null() => Sql::Null,
        Col::OptText => Sql::Text(v.as_str().ok_or_else(bad)?.to_string()),
        Col::OptInt if v.is_null() => Sql::Null,
        Col::OptInt => Sql::Integer(v.as_i64().ok_or_else(bad)?),
        Col::Bases => {
            let list: Vec<(String, i64)> = serde_json::from_value(v.clone()).map_err(|_| bad())?;
            Sql::Text(serde_json::to_string(&list)?)
        }
        Col::OptKnown if v.is_null() => Sql::Null,
        Col::OptKnown | Col::Known => {
            let vector: std::collections::BTreeMap<String, i64> =
                serde_json::from_value(v.clone()).map_err(|_| bad())?;
            Sql::Text(serde_json::to_string(&vector)?)
        }
    })
}

/// Liest den Datensatz zu einem Protokolleintrag.
pub(crate) fn read_entry(conn: &Connection, change: &ChangeEntry) -> Result<PackageEntry> {
    if change.kind.is_set() {
        let record = sets::read_record(conn, &change.uid)?;
        return Ok(PackageEntry {
            origin_device: change.origin_device.clone(),
            seq: change.seq,
            kind: change.kind,
            uid: change.uid.clone(),
            rev: change.rev,
            hlc: change.hlc,
            record,
        });
    }
    let cols = columns(change.kind);
    let names: Vec<&str> = cols.iter().map(|(n, _)| *n).collect();
    let sql = format!(
        "SELECT {} FROM {} WHERE {} = ?1",
        names.join(", "),
        change.kind.table(),
        uid_column(change.kind)
    );
    let raw: Option<Vec<Sql>> = conn
        .query_row(&sql, [&change.uid], |r| {
            (0..cols.len()).map(|i| r.get::<_, Sql>(i)).collect()
        })
        .optional()?;
    let raw = raw.ok_or_else(|| {
        Error::NotFound(tr!(
            "Version {} zum Protokolleintrag",
            "Version {} of the change log entry",
            shown(change.kind, &change.uid)
        ))
    })?;
    let mut record = Map::new();
    for ((name, col), v) in cols.iter().zip(raw) {
        let uid = shown(change.kind, &change.uid);
        record.insert(name.to_string(), to_json(&uid, name, *col, v)?);
    }
    Ok(PackageEntry {
        origin_device: change.origin_device.clone(),
        seq: change.seq,
        kind: change.kind,
        uid: change.uid.clone(),
        rev: change.rev,
        hlc: change.hlc,
        record: Value::Object(record),
    })
}

/// Ergebnis von [`store_foreign`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stored {
    /// Unbekannte `uid`: neu eingefügt.
    New,
    /// Bekannt mit kleinerem `rev`: aktualisiert.
    Replaced,
    /// Schon in dieser oder höherer Revision vorhanden.
    Ignored,
}

/// Eine fremde Blockreihenfolge muss ein Baum sein, mit jeder Block-ID höchstens einmal (wie beim
/// lokalen Speichern). Eine doppelte ID, etwa als eigenes Kind, machte die Elternzuordnung beim
/// Zusammenführen zyklisch.
fn check_structure(e: &PackageEntry, obj: &Map<String, Value>) -> Result<()> {
    let text = obj
        .get("structure")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(&e.uid, "structure"))?;
    let tree: Vec<StructureNode> =
        serde_json::from_str(text).map_err(|_| invalid(&e.uid, "structure"))?;
    let mut ids = Vec::new();
    let mut stack: Vec<&StructureNode> = tree.iter().collect();
    while let Some(n) = stack.pop() {
        ids.push(n.id.as_str());
        stack.extend(n.children.iter());
    }
    check_unique_ids(ids).map_err(|err| match err {
        Error::Invalid(m) => Error::Invalid(tr!(
            "Paketeintrag {0}: {1}",
            "Package entry {0}: {1}",
            e.uid,
            m
        )),
        other => other,
    })
}

/// Speichert eine fremde Version (oder einen Löschdatensatz) und trägt sie mit `(origin, seq)`
/// des Ursprungsgeräts ins Protokoll ein. Fehlende oder falsch getypte Felder → `Error::Invalid`.
pub(crate) fn store_foreign(tx: &Transaction, e: &PackageEntry) -> Result<Stored> {
    let uid = shown(e.kind, &e.uid);
    if e.origin_device.is_empty() {
        return Err(Error::Invalid(tr!(
            "Paketeintrag {} ohne Gerätekennung",
            "Package entry {} without device ID",
            uid
        )));
    }
    if e.uid.is_empty() || e.rev < 1 || e.seq < 1 {
        return Err(invalid(&uid, "uid/rev/seq"));
    }
    let cols = columns(e.kind);
    let obj = e
        .record
        .as_object()
        .ok_or_else(|| invalid(&uid, "record"))?;
    let mut values: Vec<Sql> = Vec::with_capacity(cols.len());
    for (name, col) in cols {
        values.push(to_sql(&uid, name, *col, obj.get(*name))?);
    }
    if e.kind == ChangeKind::Structure {
        check_structure(e, obj)?;
    }
    if e.kind.is_set() {
        return sets::store_foreign(tx, e, obj);
    }
    match e.kind {
        ChangeKind::Calendar => calendar::check_foreign(&e.uid, obj)?,
        ChangeKind::EventNote => calendar::check_foreign_note(&e.uid, obj)?,
        ChangeKind::DeviceRemoval => {
            crate::sync::peers::check_foreign_removal(&e.uid, &e.origin_device, obj)?
        }
        ChangeKind::Setting => {
            let value = obj.get("value").and_then(Value::as_str);
            super::settings::check(&e.uid, value.unwrap_or_default())?;
            // Der Eintrag verdrängte sonst den der anderen Art (`uid` ist über alle eindeutig).
            let taken: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_changes WHERE uid = ?1 AND kind <> 'setting')",
                [&e.uid],
                |r| r.get(0),
            )?;
            if taken {
                return Err(Error::Invalid(tr!(
                    "Einstellung {}: Der Schlüssel bezeichnet schon etwas anderes",
                    "Setting {}: the key already identifies something else",
                    uid
                )));
            }
        }
        _ => {}
    }
    let table = e.kind.table();
    let uid_col = uid_column(e.kind);
    let with_rev = has_rev(e.kind);
    // Löschdatensätze und Termin-Notizen sind unveränderlich und haben keine Revisionsspalte.
    let rev_col = if with_rev { "rev" } else { "1" };
    let existing: Option<(i64, i64, String)> = tx
        .query_row(
            &format!("SELECT {rev_col}, hlc, origin_device FROM {table} WHERE {uid_col} = ?1"),
            [&e.uid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let names: Vec<&str> = cols.iter().map(|(n, _)| *n).collect();
    // Neuer als der vorhandene Stand? Versionen ersetzen nach Revision, ein Kalender-Abo und ein
    // Entfernen-Datensatz nach `(hlc, origin_device)` (gleiche Kennung: höherer Stempel gewinnt,
    // Regel 4.11), eine Einstellung ebenso.
    let mut order = existing.as_ref().map(|(rev, hlc, origin)| match e.kind {
        ChangeKind::Calendar | ChangeKind::DeviceRemoval | ChangeKind::Setting => {
            (e.hlc, e.origin_device.as_str()).cmp(&(*hlc, origin.as_str()))
        }
        _ if with_rev => e.rev.cmp(rev),
        _ => std::cmp::Ordering::Equal,
    });
    // Derselbe Stempel mit anderem Wert ist ein beschädigter Stand. Der Text entscheidet, damit die
    // Reparatur beide Geräte auf denselben Wert bringt.
    if e.kind == ChangeKind::Setting && order == Some(std::cmp::Ordering::Equal) {
        let old: String = tx.query_row(
            "SELECT value FROM sync_settings WHERE key = ?1",
            [&e.uid],
            |r| r.get(0),
        )?;
        let new = obj.get("value").and_then(Value::as_str);
        order = new.map(|new| new.cmp(old.as_str()));
    }
    let stored = match order {
        None => {
            let mut all: Vec<&str> = names.clone();
            all.extend([uid_col, "origin_device", "hlc"]);
            if with_rev {
                all.push("rev");
            }
            let marks: Vec<String> = (1..=all.len()).map(|i| format!("?{i}")).collect();
            let mut p = values;
            p.push(Sql::Text(e.uid.clone()));
            p.push(Sql::Text(e.origin_device.clone()));
            p.push(Sql::Integer(e.hlc));
            if with_rev {
                p.push(Sql::Integer(e.rev));
            }
            tx.execute(
                &format!(
                    "INSERT INTO {table} ({}) VALUES ({})",
                    all.join(", "),
                    marks.join(", ")
                ),
                rusqlite::params_from_iter(p),
            )?;
            Stored::New
        }
        Some(std::cmp::Ordering::Greater) => {
            // Eine Ersetzung darf ihr Objekt nicht wechseln.
            for name in object_columns(e.kind) {
                let old_v: Sql = tx.query_row(
                    &format!("SELECT {name} FROM {table} WHERE {uid_col} = ?1"),
                    [&e.uid],
                    |r| r.get(0),
                )?;
                let i = names.iter().position(|n| n == name).expect("Objektspalte");
                if old_v != values[i] {
                    return Err(Error::Invalid(tr!(
                        "Paketeintrag {0}: Die Ersetzung ändert '{1}'",
                        "Package entry {0}: the replacement changes '{1}'",
                        uid,
                        name
                    )));
                }
            }
            let sets: Vec<String> = names
                .iter()
                .enumerate()
                .map(|(i, n)| format!("{n} = ?{}", i + 1))
                .collect();
            let n = names.len();
            let mut p = values;
            p.push(Sql::Text(e.origin_device.clone()));
            p.push(Sql::Integer(e.hlc));
            p.push(Sql::Integer(e.rev));
            p.push(Sql::Text(e.uid.clone()));
            tx.execute(
                &format!(
                    "UPDATE {table} SET {}, origin_device = ?{}, hlc = ?{}, rev = ?{} WHERE {uid_col} = ?{}",
                    sets.join(", "),
                    n + 1,
                    n + 2,
                    n + 3,
                    n + 4
                ),
                rusqlite::params_from_iter(p),
            )?;
            Stored::Replaced
        }
        Some(std::cmp::Ordering::Equal) => {
            relog_same_revision(tx, e)?;
            return Ok(Stored::Ignored);
        }
        Some(std::cmp::Ordering::Less) => return Ok(Stored::Ignored),
    };
    log_foreign(tx, &e.origin_device, e.seq, e.kind, &e.uid, e.rev, e.hlc)?;
    Ok(stored)
}

/// Gleiche Revision, vom Ursprungsgerät neu protokolliert (höhere `seq`): den Protokolleintrag
/// nachziehen, damit der Versionsvektor mit dem Ursprung übereinstimmt.
pub(crate) fn relog_same_revision(tx: &Transaction, e: &PackageEntry) -> Result<()> {
    let logged: Option<i64> = tx
        .query_row(
            "SELECT seq FROM sync_changes WHERE uid = ?1 AND origin_device = ?2",
            params![e.uid, e.origin_device],
            |r| r.get(0),
        )
        .optional()?;
    if logged.is_none_or(|s| s < e.seq) {
        log_foreign(tx, &e.origin_device, e.seq, e.kind, &e.uid, e.rev, e.hlc)?;
    }
    Ok(())
}

/// Von den Einträgen betroffene Dokumente und Personen. Einträge ohne erkennbares Ziel fehlen.
pub(crate) fn affected_targets(entries: &[PackageEntry]) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut docs = BTreeSet::new();
    let mut people = BTreeSet::new();
    let get =
        |e: &PackageEntry, k: &str| e.record.get(k).and_then(Value::as_str).map(str::to_string);
    for e in entries {
        match e.kind {
            ChangeKind::Block | ChangeKind::Structure | ChangeKind::Document => {
                docs.extend(get(e, "document_id"));
            }
            ChangeKind::Person => people.extend(get(e, "person_id")),
            ChangeKind::Deletion => match get(e, "target_kind").as_deref() {
                Some("document") => docs.extend(get(e, "target_id")),
                Some("person") => people.extend(get(e, "target_id")),
                _ => {}
            },
            // Mengen ändern keinen Dokument- oder Personenstand.
            ChangeKind::Calendar
            | ChangeKind::DeviceRemoval
            | ChangeKind::Setting
            | ChangeKind::EventNote
            | ChangeKind::MailImport
            | ChangeKind::Reminder
            | ChangeKind::Attachment => {}
        }
    }
    (docs, people)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Store};
    use serde_json::json;

    const TZ: &str = "Europe/Berlin";
    const T0: i64 = 1_796_000_000_000;

    fn store(dev: &str) -> Store {
        Store::open_in_memory().unwrap().with_device(dev).unwrap()
    }

    /// Paketeintrag der Blockversion eines frisch gefüllten Dokuments auf `dev-a`.
    fn block_entry() -> PackageEntry {
        let mut a = store("dev-a");
        let id = a.create_document(T0, TZ, None).unwrap().id;
        let b = Block {
            id: "x".into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(json!([{"type": "text", "text": "eins", "styles": {}}])),
            children: vec![],
        };
        a.save_document(&id, &[b], T0).unwrap();
        let c = a
            .changes_since("dev-a", 0, usize::MAX)
            .unwrap()
            .into_iter()
            .find(|c| c.kind == ChangeKind::Block)
            .unwrap();
        read_entry(&a.conn, &c).unwrap()
    }

    fn put(s: &mut Store, e: &PackageEntry) -> Result<Stored> {
        let tx = s.conn.transaction()?;
        let r = store_foreign(&tx, e)?;
        tx.commit()?;
        Ok(r)
    }

    fn logged(s: &Store) -> Vec<(i64, i64)> {
        s.changes_since("dev-a", 0, usize::MAX)
            .unwrap()
            .iter()
            .map(|c| (c.seq, c.rev))
            .collect()
    }

    #[test]
    fn record_has_json_bases_and_table_columns() {
        let e = block_entry();
        assert_eq!(e.record["block_id"], "x");
        assert_eq!(e.record["op"], "create");
        assert!(e.record["bases"].is_array());
        assert!(e.record.get("uid").is_none());
        let back: PackageEntry = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
    }

    #[test]
    fn new_replaced_ignored() {
        let e = block_entry();
        let mut b = store("dev-b");
        assert_eq!(put(&mut b, &e).unwrap(), Stored::New);
        assert_eq!(put(&mut b, &e).unwrap(), Stored::Ignored);
        let mut e2 = e.clone();
        e2.rev = 2;
        e2.seq = e.seq + 10;
        e2.record["content"] = json!("[]");
        assert_eq!(put(&mut b, &e2).unwrap(), Stored::Replaced);
        assert_eq!(logged(&b), vec![(e.seq + 10, 2)]);
        // Ältere Revision kommt später an: nichts ändert sich, auch nicht im Protokoll.
        assert_eq!(put(&mut b, &e).unwrap(), Stored::Ignored);
        assert_eq!(logged(&b), vec![(e.seq + 10, 2)]);
        let content: String = b
            .conn
            .query_row(
                "SELECT content FROM block_versions WHERE uid = ?1",
                [&e.uid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(content, "[]");
        let origin: String = b
            .conn
            .query_row(
                "SELECT origin_device FROM block_versions WHERE uid = ?1",
                [&e.uid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(origin, "dev-a");
    }

    #[test]
    fn same_revision_relogged_with_higher_seq_moves_log_entry() {
        let e = block_entry();
        let mut b = store("dev-b");
        put(&mut b, &e).unwrap();
        let mut relogged = e.clone();
        relogged.seq = e.seq + 7;
        assert_eq!(put(&mut b, &relogged).unwrap(), Stored::Ignored);
        assert_eq!(logged(&b), vec![(e.seq + 7, 1)]);
        assert_eq!(b.version_vector().unwrap()["dev-a"], e.seq + 7);
        // Der alte Eintrag (kleinere seq) setzt nichts zurück.
        put(&mut b, &e).unwrap();
        assert_eq!(logged(&b), vec![(e.seq + 7, 1)]);
    }

    #[test]
    fn missing_or_mistyped_fields_are_invalid() {
        let e = block_entry();
        let mut b = store("dev-b");
        let mut missing = e.clone();
        missing.record.as_object_mut().unwrap().remove("op");
        let mut wrong = e.clone();
        wrong.record["valid_from"] = json!("gestern");
        let mut bases = e.clone();
        bases.record["bases"] = json!("[]");
        let mut no_device = e.clone();
        no_device.origin_device = String::new();
        for bad in [missing, wrong, bases, no_device] {
            let err = put(&mut b, &bad).unwrap_err();
            assert!(matches!(err, Error::Invalid(_)), "war {err:?}");
        }
        assert!(logged(&b).is_empty());
    }

    #[test]
    fn deletion_record_roundtrip() {
        let a = store("dev-a");
        a.conn
            .execute_batch(
                "INSERT INTO sync_deletions (uid, target_kind, target_id, known, origin_device, hlc, at) \
                 VALUES ('g1', 'document', 'doc-1', '{\"dev-a\":3}', 'dev-a', 5, 6); \
                 INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) \
                 VALUES ('dev-a', 4, 'deletion', 'g1', 1, 5);",
            )
            .unwrap();
        let c = a.changes_since("dev-a", 3, 10).unwrap();
        let e = read_entry(&a.conn, &c[0]).unwrap();
        assert_eq!(e.record["known"], json!({"dev-a": 3}));
        assert_eq!(e.record["parent_uid"], Value::Null);
        let mut b = store("dev-b");
        assert_eq!(put(&mut b, &e).unwrap(), Stored::New);
        assert_eq!(put(&mut b, &e).unwrap(), Stored::Ignored);
        let row: (String, String, i64) = b
            .conn
            .query_row(
                "SELECT target_id, known, at FROM sync_deletions WHERE uid = 'g1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, ("doc-1".into(), "{\"dev-a\":3}".into(), 6));
        let (docs, people) = affected_targets(&[e]);
        assert_eq!(docs.into_iter().collect::<Vec<_>>(), ["doc-1"]);
        assert!(people.is_empty());
    }
}
