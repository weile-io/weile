//! Grabsteine und Löschabfragen (Regeln 4.6 und 4.7).
//!
//! Endgültiges Löschen schreibt einen Grabstein in `sync_deletions`: Er nennt den Versionsvektor
//! (`known`), den das löschende Gerät kannte. Versionen des Ziels, die dieser Vektor deckt, werden
//! überall gelöscht; gibt es ungedeckte (eine Bearbeitung, die der Löschende nie sah), entsteht
//! eine Löschabfrage. Antworten darauf sind ebenfalls Datensätze in `sync_deletions`
//! (`parent_uid` = beantwortete Löschung). Der Zustand ist eine Funktion aller Datensätze des
//! Ziels, sortiert nach `(hlc, origin_device, uid)`; so gilt auf allen Geräten dieselbe Antwort.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::dag::{by_uid, collect_strict, load_nodes, VersionNode};
use super::log::{log_change, vector_of, ChangeEntry, ChangeKind};
use super::materialize::{materialize_document, materialize_person, ParseCounter};
use super::package::{ChangePackage, SyncObject};
use super::record::{read_entry, PackageEntry};
use super::review::check_question;
use super::stamp::Stamper;
use crate::model::PersonData;
use crate::people::{display_name, purge_person_rows};
use crate::store::{never_had_content, purge_rows};
use crate::{tr, Error, Result, Store};

/// Löschzustand eines Ziels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DeletionState {
    /// Kein (gültiger) Grabstein, oder „Behalten“ hat ihn aufgehoben.
    Alive,
    /// Gelöscht: `covered` ist die Vereinigung der `known`-Vektoren, `head_uid` die zuletzt
    /// gültige Löschung (Grabstein oder Antwort „löschen“), auf die eine Antwort sich beziehen muss.
    Deleted {
        covered: BTreeMap<String, i64>,
        head_uid: String,
    },
}

/// Eine offene Löschabfrage: Das Ziel wurde endgültig gelöscht, es gibt aber Versionen, die die
/// Löschung nicht kannte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PurgeQuestion {
    pub target: SyncObject,
    /// Titel (Dokument) bzw. Anzeigename (Person) der neuesten Version.
    pub title: String,
    /// Die Löschung, auf die eine Antwort sich bezieht.
    pub deletion_uid: String,
    /// Gerät, das gelöscht hat.
    pub deleted_by: String,
    /// Geräte der Bearbeitungen, die die Löschung nicht kannte (sortiert).
    pub edited_by: Vec<String>,
    /// Das Ziel ist auf diesem Gerät sichtbar.
    pub present_here: bool,
}

/// Eine Anfrage an eine Gegenstelle ([`Store::objects_to_request`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectRequest {
    pub object: SyncObject,
    /// Mögliche Lücke nach „Behalten“, nach der die Gegenstelle noch nicht gefragt wurde; für
    /// [`Store::mark_asked`], sobald die Antwort da ist.
    pub gap: Option<String>,
}

/// Was `materialize_*` mit einem Ziel tun soll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gate {
    /// Nicht gelöscht, oder gelöscht mit gedeckten und ungedeckten Versionen (Frage offen):
    /// normal zusammenführen.
    Normal,
    /// Gelöscht und keine ungedeckte Version: alles entfernen.
    Erase,
    /// Gelöscht und nur ungedeckte Versionen: Versionen behalten, Ziel nicht anzeigen.
    Hide,
}

pub(super) fn target_parts(t: &SyncObject) -> (&'static str, &str) {
    match t {
        SyncObject::Document(id) => ("document", id),
        SyncObject::Person(id) => ("person", id),
    }
}

fn bad_known(uid: &str) -> Error {
    Error::Invalid(tr!(
        "Löschdatensatz {} hat einen ungültigen Versionsvektor",
        "Deletion record {} has an invalid version vector",
        uid
    ))
}

/// Je Gerät das Maximum.
fn unite(into: &mut BTreeMap<String, i64>, other: BTreeMap<String, i64>) {
    for (dev, seq) in other {
        let e = into.entry(dev).or_insert(seq);
        *e = (*e).max(seq);
    }
}

/// Ist der Protokolleintrag `(origin, seq)` vom Vektor gedeckt? Ohne Eintrag: nein.
fn covers(covered: &BTreeMap<String, i64>, origin: &str, seq: Option<i64>) -> bool {
    seq.is_some_and(|s| s <= covered.get(origin).copied().unwrap_or(0))
}

/// Löschzustand des Ziels aus allen seinen Löschdatensätzen, nach `(hlc, origin_device, uid)`.
/// Grabstein: aus `Alive` → `Deleted{known, uid}`, aus `Deleted` → `covered ∪= known`,
/// `head = uid`. Antwort nur, wenn sie die aktuelle Löschung nennt (sonst kam eine andere Antwort
/// zuerst, oder sie gilt einer überholten Löschung): `purge` → `covered ∪= known`, `head = uid`;
/// `keep` → `Alive`.
pub(crate) fn deletion_state(conn: &Connection, target: &SyncObject) -> Result<DeletionState> {
    let (kind, id) = target_parts(target);
    let mut stmt = conn.prepare_cached(
        "SELECT uid, parent_uid, decision, known FROM sync_deletions \
         WHERE target_kind = ?1 AND target_id = ?2 ORDER BY hlc, origin_device, uid",
    )?;
    let rows: Vec<(String, Option<String>, Option<String>, String)> = stmt
        .query_map(params![kind, id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<std::result::Result<_, _>>()?;
    let mut state = DeletionState::Alive;
    for (uid, parent, decision, known) in rows {
        let known: BTreeMap<String, i64> =
            serde_json::from_str(&known).map_err(|_| bad_known(&uid))?;
        state = match (state, parent) {
            (DeletionState::Alive, None) => DeletionState::Deleted {
                covered: known,
                head_uid: uid,
            },
            (DeletionState::Deleted { mut covered, .. }, None) => {
                unite(&mut covered, known);
                DeletionState::Deleted {
                    covered,
                    head_uid: uid,
                }
            }
            (
                DeletionState::Deleted {
                    mut covered,
                    head_uid,
                },
                Some(parent),
            ) if parent == head_uid => {
                if decision.as_deref() == Some("keep") {
                    DeletionState::Alive
                } else {
                    unite(&mut covered, known);
                    DeletionState::Deleted {
                        covered,
                        head_uid: uid,
                    }
                }
            }
            // Antwort auf eine nicht (mehr) aktuelle Löschung: ignoriert.
            (s, Some(_)) => s,
        };
    }
    Ok(state)
}

/// Versionen des Ziels als `(uid, origin, seq)` ihres Protokolleintrags (`None` ohne Eintrag).
fn target_versions(
    conn: &Connection,
    target: &SyncObject,
) -> Result<Vec<(String, String, Option<i64>)>> {
    let sql = match target {
        SyncObject::Document(_) => {
            "SELECT uid, origin_device FROM block_versions WHERE document_id = ?1 \
             UNION ALL SELECT uid, origin_device FROM structure_versions WHERE document_id = ?1 \
             UNION ALL SELECT uid, origin_device FROM document_versions WHERE document_id = ?1"
        }
        SyncObject::Person(_) => {
            "SELECT uid, origin_device FROM person_versions WHERE person_id = ?1"
        }
    };
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT v.uid, COALESCE(c.origin_device, v.origin_device), c.seq FROM ({sql}) v \
         LEFT JOIN sync_changes c ON c.uid = v.uid WHERE v.uid IS NOT NULL ORDER BY v.uid"
    ))?;
    let rows = stmt
        .query_map([target_parts(target).1], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<std::result::Result<_, _>>()?;
    Ok(rows)
}

/// Alle Versionen des Ziels, über Blöcke, Reihenfolge und Metadaten hinweg, für [`collect_strict`].
fn target_nodes(conn: &Connection, target: &SyncObject) -> Result<Vec<VersionNode>> {
    let id = target_parts(target).1;
    let SyncObject::Document(_) = target else {
        return load_nodes(conn, ChangeKind::Person, id, None);
    };
    let mut nodes = load_nodes(conn, ChangeKind::Document, id, None)?;
    nodes.extend(load_nodes(conn, ChangeKind::Structure, id, None)?);
    let blocks: Vec<String> = conn
        .prepare_cached("SELECT DISTINCT block_id FROM block_versions WHERE document_id = ?1")?
        .query_map([id], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    for block in blocks {
        nodes.extend(load_nodes(conn, ChangeKind::Block, id, Some(&block))?);
    }
    Ok(nodes)
}

/// Fingerabdruck der Versionen eines Ziels: SHA-256 hex über die sortierten `"<uid>:<rev>"`,
/// durch Zeilenumbrüche getrennt.
pub(super) fn versions_fingerprint(conn: &Connection, target: &SyncObject) -> Result<String> {
    let sql = match target {
        SyncObject::Document(_) => {
            "SELECT uid, rev FROM block_versions WHERE document_id = ?1 AND uid IS NOT NULL \
             UNION ALL SELECT uid, rev FROM structure_versions \
               WHERE document_id = ?1 AND uid IS NOT NULL \
             UNION ALL SELECT uid, rev FROM document_versions \
               WHERE document_id = ?1 AND uid IS NOT NULL"
        }
        SyncObject::Person(_) => {
            "SELECT uid, rev FROM person_versions WHERE person_id = ?1 AND uid IS NOT NULL"
        }
    };
    let mut stmt = conn.prepare_cached(sql)?;
    let mut lines: Vec<String> = stmt
        .query_map([target_parts(target).1], |r| {
            Ok(format!(
                "{}:{}",
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?
            ))
        })?
        .collect::<std::result::Result<_, _>>()?;
    lines.sort();
    Ok(sha256_lines(&lines))
}

/// Je Gerät die höchste Protokollnummer, die ein Löschdatensatz des Ziels deckt und die der eigene
/// Vektor schon enthält (den Rest bringt der Paketstrom). Nur darunter kann nach „Behalten“ etwas
/// fehlen. Dazu die `uid`s aller Löschdatensätze des Ziels.
fn lifted_range(
    conn: &Connection,
    target: &SyncObject,
) -> Result<(BTreeMap<String, i64>, Vec<String>)> {
    let (kind, id) = target_parts(target);
    let mut stmt = conn.prepare_cached(
        "SELECT uid, known, COALESCE(decision, '') FROM sync_deletions \
         WHERE target_kind = ?1 AND target_id = ?2 ORDER BY uid",
    )?;
    let rows: Vec<(String, String, String)> = stmt
        .query_map(params![kind, id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut range: BTreeMap<String, i64> = BTreeMap::new();
    let mut uids = Vec::with_capacity(rows.len());
    for (uid, known, decision) in rows {
        if decision != "keep" {
            unite(
                &mut range,
                serde_json::from_str(&known).map_err(|_| bad_known(&uid))?,
            );
        }
        uids.push(uid);
    }
    let own = vector_of(conn)?;
    for (dev, seq) in range.iter_mut() {
        *seq = (*seq).min(own.get(dev).copied().unwrap_or(0));
    }
    Ok((range, uids))
}

/// Mögliche Lücke nach „Behalten“: Solange das Ziel gelöscht war, nahm dieses Gerät gedeckte
/// Versionen nicht an ([`DropCheck`]), oder der Absender hatte sie schon gelöscht und sein Paketstrom
/// übersprang sie. Verweist keine Version auf sie, ist das nur daran zu sehen, dass in
/// [`lifted_range`] Protokollnummern fehlen. Das kann auch harmlos sein (ersetzte Revisionen, andere
/// gelöschte Ziele), deshalb wird jede Gegenstelle höchstens einmal je Lücke gefragt
/// ([`Mark::asked`]). Der Rückgabewert kennzeichnet die Lücke: Löschdatensätze und Bereich, also
/// unabhängig von späteren Bearbeitungen und gelieferten Versionen. `None`: nichts kann fehlen.
fn gap_id(conn: &Connection, target: &SyncObject) -> Result<Option<String>> {
    let (range, mut lines) = lifted_range(conn, target)?;
    let mut count = conn.prepare_cached(
        "SELECT COUNT(*) FROM sync_changes WHERE origin_device = ?1 AND seq BETWEEN 1 AND ?2",
    )?;
    let mut gap = false;
    for (dev, seq) in &range {
        gap = gap || count.query_row(params![dev, seq], |r| r.get::<_, i64>(0))? < *seq;
    }
    if !gap {
        return Ok(None);
    }
    lines.extend(range.iter().map(|(d, s)| format!("{d}:{s}")));
    Ok(Some(sha256_lines(&lines)))
}

/// Was `sync_unservable.fingerprint` zu einem Ziel festhält, als Wörter mit Leerzeichen getrennt
/// (Gerätekennungen enthalten keine): [`versions_fingerprint`] eines unerfüllbaren Wunsches (oder
/// `-`), dann [`gap_id`] und die dazu schon gefragten Gegenstellen.
#[derive(Default)]
struct Mark {
    versions: Option<String>,
    gap: Option<String>,
    asked: BTreeSet<String>,
}

impl Mark {
    fn read(conn: &Connection, target: &SyncObject) -> Result<Mark> {
        let (kind, id) = target_parts(target);
        let text: Option<String> = conn
            .prepare_cached(
                "SELECT fingerprint FROM sync_unservable WHERE target_kind = ?1 AND target_id = ?2",
            )?
            .query_row(params![kind, id], |r| r.get(0))
            .optional()?;
        let text = text.unwrap_or_default();
        let mut words = text.split_whitespace().map(str::to_string);
        Ok(Mark {
            versions: words.next().filter(|v| v != "-"),
            gap: words.next(),
            asked: words.collect(),
        })
    }

    fn write(&self, conn: &Connection, target: &SyncObject) -> Result<()> {
        let (kind, id) = target_parts(target);
        let mut words = vec![self.versions.as_deref().unwrap_or("-")];
        words.extend(self.gap.as_deref());
        words.extend(self.asked.iter().map(String::as_str));
        conn.execute(
            "INSERT INTO sync_unservable (target_kind, target_id, fingerprint) \
             VALUES (?1, ?2, ?3) ON CONFLICT(target_kind, target_id) \
             DO UPDATE SET fingerprint = excluded.fingerprint",
            params![kind, id, words.join(" ")],
        )?;
        Ok(())
    }

    fn was_asked(&self, gap: &str, peer: &str) -> bool {
        self.gap.as_deref() == Some(gap) && self.asked.contains(peer)
    }
}

/// Kennungen der gekoppelten Gegenstellen.
fn paired(conn: &Connection) -> Result<BTreeSet<String>> {
    Ok(conn
        .prepare_cached("SELECT device_id FROM sync_peers")?
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?)
}

/// `known` eines neuen Grabsteins: der Versionsvektor, außer dem Ziel könnte hier etwas fehlen. Dann behauptet der
/// Vektor zu viel: Eine nie gesehene Bearbeitung würde ohne Frage gelöscht. Das ist so,
/// - wenn eine Basis fehlt ([`lacks_base`]): Der Paketstrom überspringt, was der
///   Absender schon endgültig gelöscht hat, und dessen Grabstein kann noch unterwegs sein (Paket abgeschnitten);
/// - wenn das Ziel schon einmal gelöscht wurde, solange nicht alle gekoppelten Gegenstellen nach der Lücke gefragt
///   sind. „Behalten“ muss hier noch nicht angekommen sein: Ein anderes Gerät kann es schon geantwortet haben.
///
/// `known` endet dann je Gerät vor der ersten Nummer, unter der sie stehen könnte. Folge ist schlimmstenfalls eine
/// unnötige Löschabfrage. Die Nummern des eigenen Geräts `me` bleiben: Seine Bearbeitungen hatte es alle (eine
/// ersetzte oder beigetretene Bibliothek läuft unter neuer Kennung), Lücken stammen dort vom
/// Zusammenfassen.
fn tombstone_known(
    conn: &Connection,
    target: &SyncObject,
    me: &str,
) -> Result<BTreeMap<String, i64>> {
    let mut known = vector_of(conn)?;
    let (range, created) = if lacks_base(conn, target)? {
        // Vielleicht fehlt auch der Anfang: Jede Lücke zählt.
        (known.clone(), i64::MIN)
    } else {
        let (kind, id) = target_parts(target);
        let deleted_before: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_deletions \
             WHERE target_kind = ?1 AND target_id = ?2)",
            params![kind, id],
            |r| r.get(0),
        )?;
        if !deleted_before {
            return Ok(known);
        }
        let Some(gap) = gap_id(conn, target)? else {
            return Ok(known);
        };
        let mark = Mark::read(conn, target)?;
        if paired(conn)?.iter().all(|p| mark.was_asked(&gap, p)) {
            return Ok(known);
        }
        // Was sicher vor dem Anlegen des Ziels entstand, gehört nicht zu ihm: Fehlt keine Basis, ist der
        // Anfang der Historie da. So bleibt die Notiz auf den anderen Geräten sichtbar (`Gate::Normal`).
        (lifted_range(conn, target)?.0, creation(conn, target)?)
    };
    let mut latest = Latest::new();
    for (dev, upto) in range.into_iter().filter(|(dev, _)| dev != me) {
        if let Some(first) = first_missing(conn, target, &dev, upto, created, &mut latest)? {
            if let Some(seq) = known.get_mut(&dev) {
                *seq = (*seq).min(first - 1);
            }
        }
    }
    known.retain(|_, seq| *seq > 0);
    Ok(known)
}

/// Höchster `hlc`, der sicher nicht nach dem Anlegen des Ziels vergeben wurde. Genau ist das der der
/// ersten Version, solange sie nicht fortgeschrieben ist. Sonst ist er verloren (Fortschreiben erhöht
/// ihn), und es bleibt die Zeit des Anlegens (`valid_from`): Schon ihre erste Millisekunde zählt als
/// danach, denn bei nachgehender oder zurückgestellter Uhr tragen spätere Bearbeitungen sie auch.
fn creation(conn: &Connection, target: &SyncObject) -> Result<i64> {
    let (roots, times) = match target {
        SyncObject::Document(_) => (
            "document_versions WHERE document_id = ?1",
            "SELECT valid_from FROM block_versions WHERE document_id = ?1 \
             UNION ALL SELECT valid_from FROM structure_versions WHERE document_id = ?1 \
             UNION ALL SELECT valid_from FROM document_versions WHERE document_id = ?1",
        ),
        SyncObject::Person(_) => (
            "person_versions WHERE person_id = ?1",
            "SELECT valid_from FROM person_versions WHERE person_id = ?1",
        ),
    };
    let id = target_parts(target).1;
    let exact: Option<i64> = conn.query_row(
        &format!("SELECT CASE WHEN MAX(rev) = 1 THEN MIN(hlc) END FROM {roots} AND bases = '[]'"),
        [id],
        |r| r.get(0),
    )?;
    if let Some(hlc) = exact {
        return Ok(hlc);
    }
    let ms: i64 = conn.query_row(
        &format!("SELECT COALESCE(MIN(valid_from), 0) FROM ({times})"),
        [id],
        |r| r.get(0),
    )?;
    Ok((ms << 16) - 1)
}

/// Je Notiz der höchste `hlc` ihrer Fassungen; `None`, wenn es sie nicht gibt oder sie nie Inhalt
/// hatte. Gemerkt für die Dauer eines Aufrufs: Eine lange Historie wird so nicht für jede ihrer
/// Fassungen neu durchsucht.
type Latest = HashMap<String, Option<i64>>;

fn latest_with_content(conn: &Connection, doc: &str) -> Result<Option<i64>> {
    let hlc: Option<i64> = conn.query_row(
        "SELECT MAX(hlc) FROM (SELECT hlc FROM block_versions WHERE document_id = ?1 \
           UNION ALL SELECT hlc FROM structure_versions WHERE document_id = ?1 \
           UNION ALL SELECT hlc FROM document_versions WHERE document_id = ?1) \
         WHERE EXISTS(SELECT 1 FROM documents WHERE id = ?1)",
        [doc],
        |r| r.get(0),
    )?;
    Ok(match hlc {
        Some(hlc) if !never_had_content(conn, doc)? => Some(hlc),
        _ => None,
    })
}

/// Kleinste Protokollnummer von `dev` bis `upto`, die hier fehlt und unter der eine Bearbeitung von
/// `target` stehen könnte, das nach `created` entstand. Bis [`last_before`] ist das ausgeschlossen.
fn first_missing(
    conn: &Connection,
    target: &SyncObject,
    dev: &str,
    upto: i64,
    created: i64,
    latest: &mut Latest,
) -> Result<Option<i64>> {
    let mut next = last_before(conn, target, dev, created, latest)? + 1;
    let mut stmt = conn.prepare_cached(
        "SELECT seq FROM sync_changes WHERE origin_device = ?1 AND seq >= ?2 ORDER BY seq",
    )?;
    let mut rows = stmt.query(params![dev, next])?;
    while let Some(r) = rows.next()? {
        if next > upto || r.get::<_, i64>(0)? > next {
            break;
        }
        next += 1;
    }
    Ok((next <= upto).then_some(next))
}

/// Höchste Protokollnummer von `dev`, bis zu der sicher nichts zu `target` steht, das nach `created` entstand
/// (0: keine). Das belegt ein Eintrag mit `hlc` bis `created`, der beim Protokollieren frisch gestempelt war:
/// Alles davor hat einen kleineren.
///
/// Nach `hlc` geordnet ist ein Protokoll nämlich nicht. Mit altem `hlc` stehen hinter neueren Einträgen:
/// - was eine Umstellung des Schemas nachtrug: Einstellungen (`hlc` 0), Kalender, Termin-Notizen und Mengen
///   (Zeit des Anlegens). Diese Arten belegen nichts, Einstellungen erst mit echtem Stempel;
/// - die Fassungen einer Notiz, die leer zurückgehalten war (`sync::held`). Mit ihnen kam die
///   erste Fassung mit Inhalt, frisch gestempelt: Ein Eintrag zählt nur, wenn die Notiz Inhalt hat
///   und keine Fassung mit höherem `hlc`.
///
/// Der unveränderte Anfang des Ziels zählt immer: Vor ihm steht keine andere Fassung des Ziels.
fn last_before(
    conn: &Connection,
    target: &SyncObject,
    dev: &str,
    created: i64,
    latest: &mut Latest,
) -> Result<i64> {
    let own = match target {
        SyncObject::Document(id) => id.as_str(),
        SyncObject::Person(_) => "",
    };
    let mut stmt = conn.prepare_cached(
        "SELECT seq, kind, uid, rev, hlc FROM sync_changes \
         WHERE origin_device = ?1 AND hlc BETWEEN 1 AND ?2 ORDER BY seq DESC",
    )?;
    let mut rows = stmt.query(params![dev, created])?;
    while let Some(r) = rows.next()? {
        let seq: i64 = r.get(0)?;
        let kind = r.get::<_, String>(1)?.parse::<ChangeKind>();
        let table = match kind {
            Ok(ChangeKind::Person | ChangeKind::Deletion | ChangeKind::Setting) => return Ok(seq),
            Ok(k @ (ChangeKind::Block | ChangeKind::Structure | ChangeKind::Document)) => k.table(),
            _ => continue,
        };
        let (uid, rev, hlc): (String, i64, i64) = (r.get(2)?, r.get(3)?, r.get(4)?);
        let version: Option<(String, bool)> = conn
            .prepare_cached(&format!(
                "SELECT document_id, bases = '[]' FROM {table} WHERE uid = ?1"
            ))?
            .query_row([&uid], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let Some((doc, root)) = version else {
            continue;
        };
        if doc == own && root && rev == 1 && kind == Ok(ChangeKind::Document) {
            return Ok(seq);
        }
        let newest = match latest.get(&doc) {
            Some(newest) => *newest,
            None => {
                let newest = latest_with_content(conn, &doc)?;
                latest.insert(doc, newest);
                newest
            }
        };
        if newest.is_some_and(|newest| newest <= hlc) {
            return Ok(seq);
        }
    }
    Ok(0)
}

/// SHA-256 hex über die Zeilen, durch Zeilenumbrüche getrennt.
pub(super) fn sha256_lines(lines: &[String]) -> String {
    Sha256::digest(lines.join("\n").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Entscheidet, wie das Ziel zusammengeführt wird (Aufruf am Anfang von `materialize_*`).
pub(crate) fn gate(conn: &Connection, target: &SyncObject) -> Result<Gate> {
    let DeletionState::Deleted { covered, .. } = deletion_state(conn, target)? else {
        return Ok(Gate::Normal);
    };
    let versions = target_versions(conn, target)?;
    let (old, new): (Vec<_>, Vec<_>) = versions
        .iter()
        .partition(|(_, origin, seq)| covers(&covered, origin, *seq));
    Ok(match (old.is_empty(), new.is_empty()) {
        (_, true) => Gate::Erase,
        (true, false) => Gate::Hide,
        (false, false) => Gate::Normal,
    })
}

/// Entfernt das gelöschte Ziel vollständig (Versionen, Protokolleinträge, Zustand und
/// abgeleitete Zeilen; `sync_deletions` bleibt). Gibt zurück, ob es etwas zu entfernen gab.
pub(crate) fn erase(tx: &Transaction, target: &SyncObject) -> Result<bool> {
    let (table, col) = match target {
        SyncObject::Document(_) => ("documents", "id"),
        SyncObject::Person(_) => ("people", "id"),
    };
    let id = target_parts(target).1;
    let present: bool = tx.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE {col} = ?1)"),
        [id],
        |r| r.get(0),
    )?;
    let existed = present || !target_versions(tx, target)?.is_empty();
    match target {
        SyncObject::Document(id) => purge_rows(tx, id)?,
        SyncObject::Person(id) => purge_person_rows(tx, id)?,
    }
    Ok(existed)
}

/// Schreibt einen Löschdatensatz (Grabstein ohne `parent`, sonst Antwort) und protokolliert ihn.
/// `known` ist der Versionsvektor davor (Grabstein: [`tombstone_known`]). Gibt die `uid` zurück.
fn write_record(
    tx: &Transaction,
    stamper: &mut Stamper,
    target: &SyncObject,
    answer: Option<(&str, bool)>,
    now: i64,
) -> Result<String> {
    let (kind, id) = target_parts(target);
    let known = match answer {
        None => tombstone_known(tx, target, stamper.device())?,
        Some(_) => vector_of(tx)?,
    };
    let known = serde_json::to_string(&known)?;
    let uid = uuid::Uuid::now_v7().to_string();
    let hlc = stamper.next(now);
    let (parent, decision) = match answer {
        None => (None, None),
        Some((p, keep)) => (Some(p), Some(if keep { "keep" } else { "purge" })),
    };
    tx.execute(
        "INSERT INTO sync_deletions (uid, target_kind, target_id, parent_uid, decision, known, \
         origin_device, hlc, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            uid,
            kind,
            id,
            parent,
            decision,
            known,
            stamper.device(),
            hlc,
            now
        ],
    )?;
    log_change(tx, stamper.device(), ChangeKind::Deletion, &uid, 1, hlc)?;
    Ok(uid)
}

/// Grabstein vor dem endgültigen Löschen (Regeln 4.6, 4.7).
pub(crate) fn write_tombstone(
    tx: &Transaction,
    stamper: &mut Stamper,
    target: &SyncObject,
    now: i64,
) -> Result<()> {
    write_record(tx, stamper, target, None, now).map(|_| ())
}

/// Grabstein für ein Dokument, außer es ist eine gehaltene leere Notiz (nie übertragen, also
/// auf keinem anderen Gerät zu löschen).
pub(crate) fn tombstone_document(
    tx: &Transaction,
    stamper: &mut Stamper,
    id: &str,
    now: i64,
) -> Result<()> {
    let held: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_held WHERE document_id = ?1)",
        [id],
        |r| r.get(0),
    )?;
    if held {
        return Ok(());
    }
    write_tombstone(tx, stamper, &SyncObject::Document(id.to_string()), now)
}

/// Ziel eines Versions-Paketeintrags (`None` für Löschdatensätze oder ohne Ziel).
fn entry_target(e: &PackageEntry) -> Option<SyncObject> {
    let get = |k: &str| e.record.get(k).and_then(|v| v.as_str()).map(str::to_string);
    match e.kind {
        ChangeKind::Block | ChangeKind::Structure | ChangeKind::Document => {
            get("document_id").map(SyncObject::Document)
        }
        ChangeKind::Person => get("person_id").map(SyncObject::Person),
        // Mengen wachsen nur (ihre Datensätze bleiben auch nach dem endgültigen Löschen der
        // Notiz); Kalender kommen in Aufgabe 4.
        ChangeKind::Deletion
        | ChangeKind::Calendar
        | ChangeKind::EventNote
        | ChangeKind::DeviceRemoval
        | ChangeKind::Setting
        | ChangeKind::MailImport
        | ChangeKind::Reminder
        | ChangeKind::Attachment => None,
    }
}

/// Merkt sich die Löschzustände während eines Imports (Löschdatensätze sind dann schon
/// gespeichert, Versionen ändern den Zustand nicht).
#[derive(Default)]
pub(crate) struct DropCheck(HashMap<SyncObject, DeletionState>);

impl DropCheck {
    /// Späte Kopie einer schon gelöschten Version: Das Ziel ist gelöscht und die Löschung deckt
    /// den Eintrag. Solche Einträge werden nicht gespeichert.
    pub(crate) fn drops(&mut self, conn: &Connection, e: &PackageEntry) -> Result<bool> {
        let Some(target) = entry_target(e) else {
            return Ok(false);
        };
        if !self.0.contains_key(&target) {
            let s = deletion_state(conn, &target)?;
            self.0.insert(target.clone(), s);
        }
        Ok(match &self.0[&target] {
            DeletionState::Alive => false,
            DeletionState::Deleted { covered, .. } => {
                covers(covered, &e.origin_device, Some(e.seq))
            }
        })
    }
}

/// Zuletzt gültige Löschung des Ziels und die Geräte der Versionen, die sie nicht kannte; `None`,
/// wenn keine Löschabfrage offen ist.
fn undecided(conn: &Connection, target: &SyncObject) -> Result<Option<(String, BTreeSet<String>)>> {
    let DeletionState::Deleted { covered, head_uid } = deletion_state(conn, target)? else {
        return Ok(None);
    };
    let edited_by: BTreeSet<String> = target_versions(conn, target)?
        .into_iter()
        .filter(|(_, origin, seq)| !covers(&covered, origin, *seq))
        .map(|(_, origin, _)| origin)
        .collect();
    Ok((!edited_by.is_empty()).then_some((head_uid, edited_by)))
}

/// Ziele mit offener Löschabfrage.
pub(crate) fn open_targets(conn: &Connection) -> Result<BTreeSet<SyncObject>> {
    let mut out = BTreeSet::new();
    for t in deleted_targets(conn)? {
        if undecided(conn, &t)?.is_some() {
            out.insert(t);
        }
    }
    Ok(out)
}

/// Geräte aus `edited_by`, deren Bearbeitungen `deleted_by` beim Löschen nicht nachweislich hatte. Fehlt eine Basis
/// überall, deckt jeder Grabstein weniger, als bekannt war ([`tombstone_known`]). Worauf eine gedeckte Version des
/// löschenden Geräts aufsetzt, kannte es aber sicher. Bliebe kein Gerät übrig, stehen alle da: Entschieden wird hier nichts.
fn unseen_editors(
    conn: &Connection,
    target: &SyncObject,
    deleted_by: &str,
    edited_by: BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    let DeletionState::Deleted { covered, .. } = deletion_state(conn, target)? else {
        return Ok(edited_by);
    };
    let versions = target_versions(conn, target)?;
    let (old, new): (Vec<_>, Vec<_>) = versions
        .iter()
        .partition(|(_, origin, seq)| covers(&covered, origin, *seq));
    let nodes = target_nodes(conn, target)?;
    let by_uid = by_uid(&nodes);
    let own = old.iter().filter(|(_, origin, _)| origin == deleted_by);
    let own = own.filter_map(|(uid, ..)| by_uid.get(uid.as_str()).copied());
    let known = collect_strict(&by_uid, &own.collect::<Vec<_>>());
    let unseen = new.iter().filter(|(uid, ..)| !known.contains(uid.as_str()));
    let unseen: BTreeSet<String> = unseen.map(|(_, origin, _)| origin.clone()).collect();
    Ok(if unseen.is_empty() { edited_by } else { unseen })
}

/// Offene Löschabfrage zum Ziel, falls es eine gibt.
pub(super) fn question_for(
    conn: &Connection,
    target: &SyncObject,
) -> Result<Option<PurgeQuestion>> {
    let Some((head_uid, edited_by)) = undecided(conn, target)? else {
        return Ok(None);
    };
    let deleted_by: String = conn.query_row(
        "SELECT origin_device FROM sync_deletions WHERE uid = ?1",
        [&head_uid],
        |r| r.get(0),
    )?;
    let newest = |sql: &str, id: &str| -> Result<Option<String>> {
        Ok(conn
            .query_row(
                &format!("{sql} AND uid IS NOT NULL ORDER BY hlc DESC, origin_device DESC, uid DESC LIMIT 1"),
                [id],
                |r| r.get(0),
            )
            .optional()?)
    };
    let (title, present_here) = match target {
        SyncObject::Document(id) => (
            newest(
                "SELECT title FROM document_versions WHERE document_id = ?1",
                id,
            )?
            .unwrap_or_default(),
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM documents WHERE id = ?1)",
                [id],
                |r| r.get(0),
            )?,
        ),
        SyncObject::Person(id) => {
            let data = newest("SELECT data FROM person_versions WHERE person_id = ?1", id)?;
            let title = match data {
                Some(text) => display_name(&serde_json::from_str::<PersonData>(&text)?),
                None => String::new(),
            };
            let present: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM people WHERE id = ?1)",
                [id],
                |r| r.get(0),
            )?;
            (title, present)
        }
    };
    let edited_by = if edited_by.len() > 1 {
        unseen_editors(conn, target, &deleted_by, edited_by)?
    } else {
        edited_by
    };
    Ok(Some(PurgeQuestion {
        target: target.clone(),
        title,
        deletion_uid: head_uid,
        deleted_by,
        edited_by: edited_by.into_iter().collect(),
        present_here,
    }))
}

/// Alle Ziele mit Löschdatensätzen, sortiert.
fn deleted_targets(conn: &Connection) -> Result<BTreeSet<SyncObject>> {
    let mut stmt = conn.prepare("SELECT DISTINCT target_kind, target_id FROM sync_deletions")?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .map(|(k, id)| {
            if k == "person" {
                SyncObject::Person(id)
            } else {
                SyncObject::Document(id)
            }
        })
        .collect())
}

/// Führt das Ziel neu zusammen; gibt zurück, ob es dabei entfernt wurde.
fn materialize_target(
    tx: &Transaction,
    target: &SyncObject,
    parsed: &ParseCounter,
) -> Result<bool> {
    Ok(match target {
        SyncObject::Document(id) => materialize_document(tx, id, parsed)?.removed,
        SyncObject::Person(id) => materialize_person(tx, id)?.removed,
    })
}

/// Objekte, von denen eine Version in `bases` eine unbekannte `uid` nennt.
fn unknown_base(table: &str, col: &str) -> String {
    format!(
        "SELECT DISTINCT v.{col} FROM {table} v, json_each(v.bases) j \
         WHERE v.uid IS NOT NULL AND NOT EXISTS \
         (SELECT 1 FROM {table} w WHERE w.uid = json_extract(j.value, '$[0]'))"
    )
}

/// [`unknown_base`] nur für ein Ziel (beim Leeren des Papierkorbs je Notiz einmal gefragt).
fn lacks_base(conn: &Connection, target: &SyncObject) -> Result<bool> {
    let (tables, col): (&[&str], _) = match target {
        SyncObject::Document(_) => (
            &["block_versions", "structure_versions", "document_versions"],
            "document_id",
        ),
        SyncObject::Person(_) => (&["person_versions"], "person_id"),
    };
    for table in tables {
        let sql = format!(
            "SELECT EXISTS({} AND v.{col} = ?1)",
            unknown_base(table, col)
        );
        if conn
            .prepare_cached(&sql)?
            .query_row([target_parts(target).1], |r| r.get(0))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Ziele, deren Historie hier nachweislich unvollständig ist (siehe [`Store::wanted_objects`]), auch
/// solche mit offener Löschabfrage.
fn incomplete(conn: &Connection) -> Result<BTreeSet<SyncObject>> {
    let docs_sql = format!(
        "{} UNION {} UNION {} \
         UNION SELECT x.document_id FROM (SELECT document_id FROM block_versions \
           WHERE uid IS NOT NULL UNION SELECT document_id FROM structure_versions \
           WHERE uid IS NOT NULL) x \
         WHERE NOT EXISTS (SELECT 1 FROM document_versions d \
           WHERE d.document_id = x.document_id AND d.uid IS NOT NULL)",
        unknown_base("block_versions", "document_id"),
        unknown_base("structure_versions", "document_id"),
        unknown_base("document_versions", "document_id"),
    );
    let read = |sql: &str| -> Result<Vec<String>> {
        Ok(conn
            .prepare(sql)?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?)
    };
    let mut out: BTreeSet<SyncObject> = BTreeSet::new();
    out.extend(read(&docs_sql)?.into_iter().map(SyncObject::Document));
    out.extend(
        read(&unknown_base("person_versions", "person_id"))?
            .into_iter()
            .map(SyncObject::Person),
    );
    // Nach „Behalten“, wenn dieses Gerät vorher schon gelöscht hatte (die Antwort „behalten“ eines
    // anderen Geräts war die frühere): keine Version mehr hier.
    for t in deleted_targets(conn)? {
        if deletion_state(conn, &t)? == DeletionState::Alive
            && target_versions(conn, &t)?.is_empty()
        {
            out.insert(t);
        }
    }
    Ok(out)
}

impl Store {
    /// Offene Löschabfragen: Ziele, die endgültig gelöscht wurden, aber Versionen haben, die die
    /// Löschung nicht kannte. Sortiert nach Ziel.
    pub fn purge_questions(&self) -> Result<Vec<PurgeQuestion>> {
        let mut out = Vec::new();
        for t in deleted_targets(&self.conn)? {
            out.extend(question_for(&self.conn, &t)?);
        }
        Ok(out)
    }

    /// Beantwortet eine Löschabfrage: `keep` hebt die Löschung auf, sonst wird überall gelöscht,
    /// was diese Antwort kennt. Die Frage muss noch aktuell sein (`deletion_uid` ist die gültige
    /// Löschung), sonst `Error::Invalid`.
    pub fn answer_purge_question(&mut self, q: &PurgeQuestion, keep: bool, now: i64) -> Result<()> {
        self.answer(q, None, keep, now)
    }

    /// `seen`: Fingerabdruck dessen, was der Nutzer sah (`review`).
    pub(super) fn answer(
        &mut self,
        q: &PurgeQuestion,
        seen: Option<&str>,
        keep: bool,
        now: i64,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        if let Some(seen) = seen {
            check_question(&tx, q, seen, keep)?;
        }
        match deletion_state(&tx, &q.target)? {
            DeletionState::Deleted { head_uid, .. } if head_uid == q.deletion_uid => {}
            _ => {
                return Err(Error::Invalid(tr!(
                    "Die Löschabfrage {} ist nicht mehr offen",
                    "The purge question {} is no longer open",
                    q.deletion_uid
                )))
            }
        }
        write_record(
            &tx,
            &mut self.stamper,
            &q.target,
            Some((&q.deletion_uid, keep)),
            now,
        )?;
        let removed = materialize_target(&tx, &q.target, &self.parsed)?;
        tx.commit()?;
        if !keep {
            // Im Verbund räumt erst der vollständige Abgleich Anhänge auf.
            self.gc_attachments_synced(false)?;
        }
        if removed {
            self.erase_deleted()?;
        }
        Ok(())
    }

    /// Ziele, deren Historie hier unvollständig ist: eine Version nennt in `bases` eine unbekannte
    /// `uid`, ein Dokument hat Block-/Strukturversionen, aber keine Dokumentversion (etwa nach
    /// „Behalten“ auf dem löschenden Gerät), oder ein Ziel mit Löschdatensätzen ist nicht
    /// gelöscht, hat hier aber keine Version (es wurde gelöscht, bevor eine frühere Antwort
    /// „behalten“ ankam). Ohne Ziele mit offener Löschabfrage und ohne Ziele, die
    /// [`Store::mark_unservable`] mit unverändertem Fingerabdruck gemerkt hat. Sortiert.
    pub fn wanted_objects(&self) -> Result<Vec<SyncObject>> {
        let mut out = incomplete(&self.conn)?;
        for q in self.purge_questions()? {
            out.remove(&q.target);
        }
        let mut keep = Vec::with_capacity(out.len());
        for t in out {
            // Als unerfüllbar gemerkt und seither keine neue Version: nicht erneut fragen.
            let marked = Mark::read(&self.conn, &t)?.versions;
            if marked != Some(versions_fingerprint(&self.conn, &t)?) {
                keep.push(t);
            }
        }
        Ok(keep)
    }

    /// Was die Sitzung bei `peer` anfragt: [`Store::wanted_objects`] und dazu nach „Behalten“ Ziele,
    /// deren Historie unvollständig sein **könnte** (Regel 4.6 verlangt sie vollständig) und nach
    /// denen `peer` noch nicht gefragt wurde ([`Store::mark_asked`]). Sortiert.
    pub fn objects_to_request(&self, peer: &str) -> Result<Vec<ObjectRequest>> {
        let mut out: BTreeMap<SyncObject, Option<String>> = self
            .wanted_objects()?
            .into_iter()
            .map(|t| (t, None))
            .collect();
        for (t, gap) in self.gaps()? {
            if !Mark::read(&self.conn, &t)?.was_asked(&gap, peer) {
                out.insert(t, Some(gap));
            }
        }
        Ok(out
            .into_iter()
            .map(|(object, gap)| ObjectRequest { object, gap })
            .collect())
    }

    /// Ist hier noch etwas zu erfragen: ein Wunsch, oder eine mögliche Lücke, nach der eine
    /// gekoppelte Gegenstelle noch nicht gefragt wurde?
    pub fn requests_open(&self) -> Result<bool> {
        if !self.wanted_objects()?.is_empty() {
            return Ok(true);
        }
        let peers = paired(&self.conn)?;
        for (t, gap) in self.gaps()? {
            let mark = Mark::read(&self.conn, &t)?;
            if peers.iter().any(|p| !mark.was_asked(&gap, p)) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Nicht (mehr) gelöschte Ziele mit möglicher Lücke ([`gap_id`]).
    fn gaps(&self) -> Result<Vec<(SyncObject, String)>> {
        let mut out = Vec::new();
        for t in deleted_targets(&self.conn)? {
            if deletion_state(&self.conn, &t)? == DeletionState::Alive {
                if let Some(gap) = gap_id(&self.conn, &t)? {
                    out.push((t, gap));
                }
            }
        }
        Ok(out)
    }

    /// `peer` hat vollständig geantwortet und geliefert, was es zu `object` hat: wegen der Lücke
    /// `gap` ([`ObjectRequest::gap`]) nicht noch einmal fragen. Ohne Wirkung, wenn die Lücke
    /// inzwischen eine andere ist. Entfernte Gegenstellen fallen dabei weg.
    pub fn mark_asked(&mut self, object: &SyncObject, gap: &str, peer: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        if gap_id(&tx, object)?.as_deref() != Some(gap) {
            return Ok(());
        }
        let mut mark = Mark::read(&tx, object)?;
        if mark.gap.as_deref() != Some(gap) {
            mark.gap = Some(gap.to_string());
            mark.asked.clear();
        }
        let peers = paired(&tx)?;
        mark.asked.retain(|p| peers.contains(p));
        mark.asked.insert(peer.to_string());
        mark.write(&tx, object)?;
        tx.commit()?;
        Ok(())
    }

    /// Merkt Ziele aus [`Store::wanted_objects`], zu denen keine verbundene Gegenstelle etwas
    /// Neues liefern konnte (R9): Sie werden erst wieder gewünscht, wenn sich ihre Versionen
    /// ändern ([`versions_fingerprint`]).
    pub fn mark_unservable(&mut self, objects: &[SyncObject]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for t in objects {
            let mut mark = Mark::read(&tx, t)?;
            mark.versions = Some(versions_fingerprint(&tx, t)?);
            mark.write(&tx, t)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Paket mit allen Versionen und Löschdatensätzen der Ziele (etwa für [`Store::objects_to_request`]
    /// eines anderen Geräts). Format wie [`Store::export_changes`], `covers` leer; gehaltene leere
    /// Notizen fehlen.
    pub fn export_objects(&self, objects: &[SyncObject]) -> Result<ChangePackage> {
        let (from_device, library_id) = self.package_header()?;
        let mut changes: Vec<ChangeEntry> = Vec::new();
        for t in objects {
            let (kind, id) = target_parts(t);
            let versions = match t {
                SyncObject::Document(_) => {
                    let held: bool = self.conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sync_held WHERE document_id = ?1)",
                        [id],
                        |r| r.get(0),
                    )?;
                    if held {
                        continue;
                    }
                    "SELECT uid FROM block_versions WHERE document_id = ?2 \
                     UNION ALL SELECT uid FROM structure_versions WHERE document_id = ?2 \
                     UNION ALL SELECT uid FROM document_versions WHERE document_id = ?2"
                }
                SyncObject::Person(_) => "SELECT uid FROM person_versions WHERE person_id = ?2",
            };
            let mut stmt = self.conn.prepare(&format!(
                "SELECT origin_device, seq, kind, uid, rev, hlc FROM sync_changes WHERE uid IN \
                 ({versions} UNION ALL SELECT uid FROM sync_deletions \
                  WHERE target_kind = ?1 AND target_id = ?2)"
            ))?;
            let rows = stmt
                .query_map(params![kind, id], |r| {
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
            for (origin_device, seq, kind, uid, rev, hlc) in rows {
                let kind = kind.parse::<ChangeKind>().map_err(|_| {
                    Error::Invalid(tr!(
                        "Unbekannte Art im Änderungsprotokoll: {0}",
                        "Unknown kind in change log: {0}",
                        kind
                    ))
                })?;
                changes.push(ChangeEntry {
                    origin_device,
                    seq,
                    kind,
                    uid,
                    rev,
                    hlc,
                });
            }
        }
        // Wie `export_changes`: Geräte sortiert, je Gerät aufsteigend nach `seq`.
        changes.sort_by(|a, b| (&a.origin_device, a.seq).cmp(&(&b.origin_device, b.seq)));
        changes.dedup_by(|a, b| a.uid == b.uid);
        let entries = changes
            .iter()
            .map(|c| read_entry(&self.conn, c))
            .collect::<Result<Vec<_>>>()?;
        Ok(ChangePackage::new(
            from_device,
            library_id,
            BTreeMap::new(),
            entries,
        ))
    }

    /// Prüfhelfer für Tests: Ist das Ziel gelöscht und deckt die Löschung den Eintrag
    /// `(origin, seq)`?
    #[doc(hidden)]
    pub fn deletion_covers(&self, target: &SyncObject, origin: &str, seq: i64) -> Result<bool> {
        Ok(match deletion_state(&self.conn, target)? {
            DeletionState::Alive => false,
            DeletionState::Deleted { covered, .. } => covers(&covered, origin, Some(seq)),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    use super::*;

    /// Rechenschritte (in Hundert) von `last_before` neben einer Notiz mit `n` Fassungen vor `created` und
    /// einer danach: Keine davon belegt etwas, also werden alle angesehen.
    fn steps(n: i64) -> u64 {
        const T0: i64 = 1_760_000_000_000;
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_document(T0, "UTC", None).unwrap().id;
        store.set_title(&id, "Alt", T0).unwrap();
        let block = |text: &str| {
            serde_json::from_value(serde_json::json!({
                "id": "b", "type": "paragraph", "props": {}, "children": [],
                "content": [{"type": "text", "text": text, "styles": {}}],
            }))
            .unwrap()
        };
        for i in 1..=n + 1 {
            let at = T0 + i * 3_600_000;
            store
                .save_document(&id, &[block(&format!("Fassung {i}"))], at)
                .unwrap();
        }
        let versions: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM block_versions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(versions, n + 1);
        let created = (T0 + n * 3_600_000 + 1_800_000) << 16;
        let device = store.stamper.device().to_string();
        let other = SyncObject::Document("andere".into());

        let count = Arc::new(AtomicU64::new(0));
        let counter = count.clone();
        let tick = move || {
            counter.fetch_add(1, Ordering::Relaxed);
            false
        };
        store.conn.progress_handler(100, Some(tick)).unwrap();
        let found = last_before(&store.conn, &other, &device, created, &mut Latest::new());
        assert_eq!(found.unwrap(), 0);
        count.load(Ordering::Relaxed)
    }

    /// Viermal so viele Fassungen kosten etwa viermal so viel, nicht sechzehnmal.
    #[test]
    fn a_long_history_does_not_slow_down_purging() {
        let (short, long) = (steps(100), steps(400));
        assert!(short > 0);
        assert!(long < 8 * short, "{short} → {long}");
    }
}
