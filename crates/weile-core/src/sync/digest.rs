//! Prüfwerte und Prüfbaum: Zwei Geräte vergleichen die Wurzel, dann die 256 Fächer, dann die
//! Prüfwerte der Objekte, um zu sehen, worin sie sich nach dem Abgleich noch unterscheiden.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::deletion::open_targets;
use super::log::{vector_of, ChangeEntry, ChangeKind};
use super::package::{ChangePackage, SyncObject};
use super::record::read_entry;
use super::sets;
use crate::attachments::{file_path, is_hash, missing_in, references_except};
use crate::blocks::canonical;
use crate::{Error, Result, Store};

/// Wurzel und 256 Fachwerte (Fach = erstes Byte von SHA-256 des Objektschlüssels).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncDigest {
    pub root: String,
    pub buckets: Vec<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn sha_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// Fach eines Objektschlüssels (erstes Byte von SHA-256 über den Schlüssel).
pub fn bucket_of(key: &str) -> u8 {
    Sha256::digest(key.as_bytes())[0]
}

fn parse(s: &str) -> Result<Value> {
    Ok(serde_json::from_str(s)?)
}

fn parse_opt(s: Option<String>) -> Result<Value> {
    s.map(|s| parse(&s))
        .transpose()
        .map(|v| v.unwrap_or(Value::Null))
}

/// Ungeordnete Menge von Zeilen als sortierte Liste `"<uid>:<rev>"`.
fn versions_of(out: &mut BTreeMap<String, Vec<String>>, sql: &str, c: &Connection) -> Result<()> {
    let mut st = c.prepare(sql)?;
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    for row in rows {
        let (id, uid, rev) = row?;
        out.entry(id).or_default().push(format!("{uid}:{rev}"));
    }
    Ok(())
}

fn digest_of(state: Value, versions: &[String]) -> String {
    sha_hex(canonical(&json!({"state": state, "versions": versions})).as_bytes())
}

/// Prüfwerte aller Objekte und der Versionsvektor, für den sie stehen, aus demselben Stand.
#[derive(Debug, Clone, PartialEq)]
pub struct DigestState {
    pub vector: BTreeMap<String, i64>,
    pub objects: BTreeMap<String, String>,
    /// Zu mindestens einem Anhang fehlt hier die Datei; kommt sie an, ändert sich sein Prüfwert,
    /// ohne dass der Vektor steigt.
    pub files_missing: bool,
}

/// Lesender Blick auf eine Bibliothek über irgendeine Verbindung: die des `Store`
/// ([`Store::view`]) oder eine eigene ([`Store::open_reader`]), damit der gemeinsame `Store`
/// währenddessen frei bleibt.
pub struct LibraryView<'a> {
    conn: &'a Connection,
    attachments: Option<&'a Path>,
}

/// Anhang ohne Datei: Zeile und Versionen, falls sie doch noch da ist.
struct Absent {
    key: String,
    row: Map<String, Value>,
    versions: Vec<String>,
}

impl<'a> LibraryView<'a> {
    /// `attachments` ist der Ordner der Anhänge ([`Store::attachments_dir`]).
    pub fn new(conn: &'a Connection, attachments: Option<&'a Path>) -> LibraryView<'a> {
        LibraryView { conn, attachments }
    }

    /// Prüfwerte und Versionsvektor in einer Lesetransaktion: Was währenddessen geschrieben wird,
    /// steht in keinem von beiden. `pinned` wird gerufen, sobald der Stand feststeht.
    ///
    /// Ob die Datei eines Anhangs da ist, steht nicht in der Datenbank. Kommt eine währenddessen
    /// an, zählt sie als da; ebenso eine, die inzwischen anders heißt (ein eingespielter Datensatz
    /// hat die Endung geändert).
    pub fn digest_state(&self, pinned: impl FnOnce()) -> Result<DigestState> {
        let tx = self.conn.unchecked_transaction()?;
        let vector = vector_of(&tx)?;
        pinned();
        let (mut objects, mut absent) = self.object_digests(None)?;
        tx.finish()?;
        if !absent.is_empty() {
            // Außerhalb der Transaktion: der Stand von jetzt.
            let mut st = self
                .conn
                .prepare("SELECT ext FROM attachments WHERE hash = ?1")?;
            let mut still = Vec::new();
            for mut a in absent {
                let ext = match &a.row["hash"] {
                    Value::String(h) => optional(st.query_row([h], |r| r.get::<_, String>(0)))?,
                    _ => None,
                };
                if self.is_present(&a.row["hash"], &ext.into()) {
                    a.row.insert("present".into(), Value::Bool(true));
                    objects.insert(a.key, digest_of(Value::Object(a.row), &a.versions));
                } else {
                    still.push(a);
                }
            }
            absent = still;
        }
        Ok(DigestState {
            vector,
            objects,
            files_missing: !absent.is_empty(),
        })
    }

    /// `PRAGMA integrity_check`: leer, wenn die Datenbank in Ordnung ist, sonst die gemeldeten
    /// Probleme.
    pub fn integrity_problems(&self) -> Result<Vec<String>> {
        let mut st = self.conn.prepare("PRAGMA integrity_check")?;
        let rows = st
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(if rows == ["ok"] { Vec::new() } else { rows })
    }

    /// Siehe [`Store::missing_attachments`].
    pub fn missing_attachments(&self) -> Result<Vec<String>> {
        missing_in(self.conn, self.attachments)
    }

    fn is_present(&self, hash: &Value, ext: &Value) -> bool {
        match (self.attachments, hash, ext) {
            (Some(dir), Value::String(h), Value::String(e)) if is_hash(h) => {
                file_path(dir, h, e).is_file()
            }
            _ => false,
        }
    }

    /// Siehe [`Store::object_digests`]; dazu die Anhänge, deren Datei fehlt.
    ///
    /// Ziele mit offener Löschabfrage fehlen, solange sie nicht beantwortet ist: Wer gelöscht hat,
    /// hat nur die Versionen, die die Löschung nicht kannte, die anderen haben alle. Ob eine Frage
    /// offen ist, folgt aus Löschdatensätzen und Versionen samt Protokolleintrag; bei gleichem
    /// Versionsvektor kommen also alle Geräte zum selben Schluss.
    fn object_digests(
        &self,
        bucket: Option<u8>,
    ) -> Result<(BTreeMap<String, String>, Vec<Absent>)> {
        let c = self.conn;
        let want = |key: &str| bucket.is_none_or(|b| bucket_of(key) == b);
        let held: BTreeSet<String> = c
            .prepare("SELECT document_id FROM sync_held")?
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        let open = open_targets(c)?;
        let undecided = |target: SyncObject| open.contains(&target);

        let mut doc_versions: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for t in ["document_versions", "block_versions", "structure_versions"] {
            versions_of(
                &mut doc_versions,
                &format!("SELECT document_id, uid, rev FROM {t}"),
                c,
            )?;
        }
        let mut person_versions: BTreeMap<String, Vec<String>> = BTreeMap::new();
        versions_of(
            &mut person_versions,
            "SELECT person_id, uid, rev FROM person_versions",
            c,
        )?;

        let mut out = BTreeMap::new();

        // Dokumente
        let mut doc_ids: BTreeSet<String> = doc_versions.keys().cloned().collect();
        let mut st = c.prepare("SELECT id FROM documents")?;
        for id in st.query_map([], |r| r.get::<_, String>(0))? {
            doc_ids.insert(id?);
        }
        for id in doc_ids.iter().filter(|id| !held.contains(*id)) {
            let key = format!("doc:{id}");
            if !want(&key) || undecided(SyncObject::Document(id.clone())) {
                continue;
            }
            let state = document_state(c, id)?;
            let mut v = doc_versions.remove(id).unwrap_or_default();
            v.sort();
            out.insert(key, digest_of(state, &v));
        }

        // Personen
        let mut person_ids: BTreeSet<String> = person_versions.keys().cloned().collect();
        let mut st = c.prepare("SELECT id FROM people")?;
        for id in st.query_map([], |r| r.get::<_, String>(0))? {
            person_ids.insert(id?);
        }
        for id in &person_ids {
            let key = format!("person:{id}");
            if !want(&key) || undecided(SyncObject::Person(id.clone())) {
                continue;
            }
            let row: Option<(String, Option<i64>)> = optional(c.query_row(
                "SELECT data, deleted_at FROM people WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            ))?;
            let state = match row {
                Some((data, del)) => json!({"data": parse(&data)?, "deleted_at": del}),
                None => Value::Null,
            };
            let mut v = person_versions.remove(id).unwrap_or_default();
            v.sort();
            out.insert(key, digest_of(state, &v));
        }

        // Löschdatensätze
        let mut st = c.prepare(
            "SELECT uid, target_kind, target_id, parent_uid, decision, known, origin_device, hlc, at
             FROM sync_deletions",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, i64>(7)?,
                r.get::<_, i64>(8)?,
            ))
        })?;
        for row in rows {
            let (uid, kind, target, parent, decision, known, origin, hlc, at) = row?;
            let key = format!("del:{uid}");
            if !want(&key) {
                continue;
            }
            let state = json!({
                "uid": uid, "target_kind": kind, "target_id": target,
                "parent_uid": parent, "decision": decision, "known": parse(&known)?,
                "origin_device": origin, "hlc": hlc, "at": at,
            });
            out.insert(key, digest_of(state, &[]));
        }

        // Kalender-Abos: Zustand ohne Abrufstatus, eine Version (die gewinnende Zeile).
        let mut st = c.prepare(
            "SELECT id, name, url, created_at, deleted_at, origin_device, hlc, rev FROM calendars",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                json!({
                    "name": r.get::<_, String>(1)?, "url": r.get::<_, String>(2)?,
                    "created_at": r.get::<_, i64>(3)?, "deleted_at": r.get::<_, Option<i64>>(4)?,
                    "origin_device": r.get::<_, String>(5)?, "hlc": r.get::<_, i64>(6)?,
                }),
                r.get::<_, i64>(7)?,
            ))
        })?;
        for row in rows {
            let (id, state, rev) = row?;
            let key = format!("cal:{id}");
            if want(&key) {
                out.insert(key, digest_of(state, &[format!("{id}:{rev}")]));
            }
        }

        // Entfernte Schlüssel: eine Version (die gewinnende Zeile).
        let mut st = c.prepare(
            "SELECT fingerprint, device_id, removed, origin_device, hlc, rev FROM sync_removals",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                json!({
                    "device_id": r.get::<_, String>(1)?, "removed": r.get::<_, i64>(2)?,
                    "origin_device": r.get::<_, String>(3)?, "hlc": r.get::<_, i64>(4)?,
                }),
                r.get::<_, i64>(5)?,
            ))
        })?;
        for row in rows {
            let (fp, state, rev) = row?;
            let key = format!("rmv:{fp}");
            if want(&key) {
                out.insert(key, digest_of(state, &[format!("{fp}:{rev}")]));
            }
        }

        // Geteilte Einstellungen: je Schlüssel eine Version (die gewinnende Zeile).
        let mut st = c.prepare("SELECT key, value, origin_device, hlc, rev FROM sync_settings")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                json!({
                    "value": r.get::<_, String>(1)?, "origin_device": r.get::<_, String>(2)?,
                    "hlc": r.get::<_, i64>(3)?,
                }),
                r.get::<_, i64>(4)?,
            ))
        })?;
        for row in rows {
            let (name, state, rev) = row?;
            let key = format!("set:{name}");
            if want(&key) {
                out.insert(key, digest_of(state, &[format!("{name}:{rev}")]));
            }
        }

        // Termin-Notizen: alle Zeilen eines Termins (Vereinigung), nach `row_uid` sortiert.
        let mut notes: BTreeMap<String, (Vec<Value>, Vec<String>)> = BTreeMap::new();
        let mut st = c.prepare(
            "SELECT calendar_id, uid, instance, row_uid, document_id, origin_device, hlc
             FROM event_notes ORDER BY row_uid",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                format!(
                    "evn:{}:{}:{}",
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?
                ),
                r.get::<_, String>(3)?,
                json!({
                    "row_uid": r.get::<_, String>(3)?, "document_id": r.get::<_, String>(4)?,
                    "origin_device": r.get::<_, String>(5)?, "hlc": r.get::<_, i64>(6)?,
                }),
            ))
        })?;
        for row in rows {
            let (key, row_uid, state) = row?;
            if want(&key) {
                let (states, versions) = notes.entry(key).or_default();
                states.push(state);
                versions.push(format!("{row_uid}:1"));
            }
        }
        for (key, (states, versions)) in notes {
            out.insert(key, digest_of(Value::Array(states), &versions));
        }

        // Mengen: Zustand = sichtbare Zeile, Versionen = alle Datensätze des Schlüssels.
        // Verwaiste Anhänge (kein Block, keine Blockversion verweist darauf) zählen nicht: Wann
        // ein Gerät sie aufräumt, hängt davon ab, welche seiner Gegenstellen gerade abgeglichen
        // sind (U7); die Prüfung soll diesen Zeitpunkt nicht sehen.
        // Was nur in Notizen mit offener Löschabfrage steckt, zählt ebenso nicht: Wer gelöscht hat,
        // hat auch die Verweise der gelöschten Versionen nicht mehr.
        let undecided_docs = open.iter().filter_map(|t| match t {
            SyncObject::Document(id) => Some(id.as_str()),
            SyncObject::Person(_) => None,
        });
        let referenced = references_except(c, &undecided_docs.collect())?;
        let orphan = |key: &str| {
            key.strip_prefix("att:")
                .is_some_and(|h| !referenced.contains(h))
        };
        let mut absent = Vec::new();
        let mut set_versions = sets::versions(c)?;
        for kind in sets::KINDS {
            for (key, mut row) in sets::visible_rows(c, kind)? {
                if !want(&key) {
                    continue;
                }
                if orphan(&key) {
                    set_versions.remove(&key);
                    continue;
                }
                let v = set_versions.remove(&key).unwrap_or_default();
                if kind == ChangeKind::Attachment {
                    let present = self.is_present(&row["hash"], &row["ext"]);
                    row.insert("present".into(), Value::Bool(present));
                    if !present {
                        absent.push(Absent {
                            key: key.clone(),
                            row: row.clone(),
                            versions: v.clone(),
                        });
                    }
                }
                out.insert(key, digest_of(Value::Object(row), &v));
            }
        }
        // Datensätze ohne sichtbare Zeile (verletzt die Invariante, fällt so aber auf).
        for (key, v) in set_versions {
            if want(&key) && !orphan(&key) {
                out.insert(key, digest_of(Value::Null, &v));
            }
        }
        Ok((out, absent))
    }
}

/// Zustand eines Dokuments aus den Zustandszeilen (ohne lokale und abgeleitete Felder).
fn document_state(c: &Connection, id: &str) -> Result<Value> {
    let meta: Option<(String, i64, String, String, Option<i64>)> = optional(c.query_row(
        "SELECT title, anchor_at, anchor_tz, kind, deleted_at FROM documents WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    ))?;
    let Some((title, anchor_at, anchor_tz, kind, deleted_at)) = meta else {
        return Ok(Value::Null);
    };
    let structure: Option<String> = optional(c.query_row(
        "SELECT structure FROM document_structure WHERE document_id = ?1",
        [id],
        |r| r.get(0),
    ))?;
    let mut blocks = Map::new();
    let mut st =
        c.prepare("SELECT block_id, type, props, content FROM blocks WHERE document_id = ?1")?;
    let rows = st.query_map([id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
        ))
    })?;
    for row in rows {
        let (bid, btype, props, content) = row?;
        blocks.insert(
            bid,
            json!({"type": btype, "props": parse(&props)?, "content": parse_opt(content)?}),
        );
    }
    Ok(json!({
        "title": title, "anchor_at": anchor_at, "anchor_tz": anchor_tz,
        "kind": kind, "deleted_at": deleted_at,
        "structure": parse_opt(structure)?, "blocks": blocks,
    }))
}

impl Store {
    /// Blick über die Verbindung dieses `Store`.
    pub fn view(&self) -> LibraryView<'_> {
        LibraryView::new(&self.conn, self.attachments_dir.as_deref())
    }

    /// Prüfwerte aller Objekte (`None`) oder nur die eines Fachs, nach Schlüssel sortiert.
    pub fn object_digests(&self, bucket: Option<u8>) -> Result<BTreeMap<String, String>> {
        Ok(self.view().object_digests(bucket)?.0)
    }

    /// Wurzel und 256 Fachwerte über alle Objekte.
    pub fn sync_digest(&self) -> Result<SyncDigest> {
        Ok(digest_from_objects(&self.object_digests(None)?))
    }

    /// Alle Datensätze der Objekte mit diesen Prüfwert-Schlüsseln (Reparatur nach einer Prüfung):
    /// Dokumente und Personen samt ihrer Löschdatensätze wie [`Store::export_objects`],
    /// Löschdatensätze (`del:`), Kalender-Abos (`cal:`), Entfernen-Datensätze (`rmv:`),
    /// geteilte Einstellungen (`set:`), Termin-Notizen (`evn:`) und Mengen
    /// (`rem:`, `mail:`, `att:`) mit allen Datensätzen des Schlüssels. Format wie
    /// [`Store::export_changes`], `covers` leer. Unbekannte Schlüssel und Datensätze ohne
    /// Protokolleintrag fehlen.
    pub fn objects_for_keys(&self, keys: &[String]) -> Result<ChangePackage> {
        let mut objects = Vec::new();
        let mut uids: BTreeSet<String> = BTreeSet::new();
        let mut set_keys = Vec::new();
        let mut note_keys: BTreeSet<&str> = BTreeSet::new();
        for key in keys {
            if let Some(id) = key.strip_prefix("doc:") {
                objects.push(SyncObject::Document(id.to_string()));
            } else if let Some(id) = key.strip_prefix("person:") {
                objects.push(SyncObject::Person(id.to_string()));
            } else if let Some(uid) = key.strip_prefix("del:") {
                uids.insert(uid.to_string());
            } else if let Some(id) = key.strip_prefix("cal:") {
                uids.insert(id.to_string());
            } else if let Some(fp) = key.strip_prefix("rmv:") {
                uids.insert(fp.to_string());
            } else if let Some(name) = key.strip_prefix("set:") {
                uids.insert(name.to_string());
            } else if key.starts_with("evn:") {
                note_keys.insert(key.as_str());
            } else if ["rem:", "mail:", "att:"].iter().any(|p| key.starts_with(p)) {
                set_keys.push(key.as_str());
            }
        }
        let c = &self.conn;
        if !note_keys.is_empty() {
            // Der Schlüssel enthält die iCalendar-UID (darf `:` enthalten): vergleichen statt
            // zerlegen.
            let mut st =
                c.prepare("SELECT calendar_id, uid, instance, row_uid FROM event_notes")?;
            let rows = st.query_map([], |r| {
                Ok((
                    format!(
                        "evn:{}:{}:{}",
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?
                    ),
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (key, row_uid) = row?;
                if note_keys.contains(key.as_str()) {
                    uids.insert(row_uid);
                }
            }
        }
        // Wie in `object_digests`: verwaiste Anhänge gehören nicht zur Prüfung.
        if set_keys.iter().any(|k| k.starts_with("att:")) {
            let referenced = self.referenced_attachments()?;
            set_keys.retain(|k| {
                k.strip_prefix("att:")
                    .is_none_or(|h| referenced.contains(h))
            });
        }
        let mut st = c.prepare("SELECT uid FROM sync_set_records WHERE key = ?1")?;
        for key in set_keys {
            for uid in st.query_map([key], |r| r.get::<_, String>(0))? {
                uids.insert(uid?);
            }
        }
        let mut pkg = self.export_objects(&objects)?;
        let mut st = c.prepare(
            "SELECT origin_device, seq, kind, uid, rev, hlc FROM sync_changes WHERE uid = ?1",
        )?;
        for uid in &uids {
            let rows = st.query_map([uid], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?;
            for row in rows {
                let (origin_device, seq, kind, uid, rev, hlc) = row?;
                let kind = kind.parse::<ChangeKind>().map_err(|_| {
                    Error::Invalid(crate::tr!(
                        "Unbekannte Art im Änderungsprotokoll: {0}",
                        "Unknown kind in change log: {0}",
                        kind
                    ))
                })?;
                let change = ChangeEntry {
                    origin_device,
                    seq,
                    kind,
                    uid,
                    rev,
                    hlc,
                };
                pkg.entries.push(read_entry(c, &change)?);
            }
        }
        // Wie `export_changes`: Geräte sortiert, je Gerät aufsteigend nach `seq`, jede `uid` einmal.
        pkg.entries
            .sort_by(|a, b| (&a.origin_device, a.seq).cmp(&(&b.origin_device, b.seq)));
        let mut seen = BTreeSet::new();
        pkg.entries.retain(|e| seen.insert(e.uid.clone()));
        Ok(pkg)
    }

    /// Siehe [`LibraryView::integrity_problems`].
    pub fn integrity_problems(&self) -> Result<Vec<String>> {
        self.view().integrity_problems()
    }
}

/// Wurzel und 256 Fachwerte aus den Prüfwerten der Objekte ([`Store::object_digests`] ohne Fach).
pub fn digest_from_objects(objects: &BTreeMap<String, String>) -> SyncDigest {
    let mut lines: Vec<String> = vec![String::new(); 256];
    for (key, d) in objects {
        lines[bucket_of(key) as usize].push_str(&format!("{key}={d}\n"));
    }
    let buckets: Vec<String> = lines.iter().map(|l| sha_hex(l.as_bytes())).collect();
    let root = sha_hex(buckets.concat().as_bytes());
    SyncDigest { root, buckets }
}

fn optional<T>(r: rusqlite::Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Fächer (aufsteigend), in denen sich die Prüfwerte unterscheiden.
pub fn differing_buckets(a: &SyncDigest, b: &SyncDigest) -> Vec<u8> {
    (0..=255u8)
        .filter(|&i| a.buckets.get(i as usize) != b.buckets.get(i as usize))
        .collect()
}
