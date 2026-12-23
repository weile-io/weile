//! Personen: Kontaktdaten (mit Firma und Abteilung), Historie, Erwähnungen in Dokumenten.
//!
//! Firma und Abteilung sind bewusst einfache Textfelder an der Person (keine eigenen
//! Einträge); Vorschläge kommen aus den vorhandenen Werten (`companies`, `departments`).

use crate::tr;
use std::collections::{BTreeSet, HashSet};

use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};

use crate::blocks::canonical;
use crate::model::*;
use crate::store::{
    drop_conflicts, load_mark, load_meta, meta_from_row, reindex_mentions, META_COLS,
};
use crate::sync::basis::{is_shown, not_shown, Basis};
use crate::sync::dag::{trash_known, VersionNode};
use crate::sync::deletion::write_tombstone;
use crate::sync::edit::{expect_shown, Change, Drafts, Object};
use crate::sync::log::{log_change, ChangeKind};
use crate::sync::materialize::{fields_of_person, materialize_person, person_from_fields};
use crate::sync::peers::has_peers;
use crate::sync::stamp::Stamper;
use crate::sync::SyncObject;
use crate::{Error, Result, Store};

const PERSON_COLS: &str =
    "id, data, display_name, created_at, updated_at, deleted_at, agent_created";

fn person_from_row(r: &Row) -> rusqlite::Result<Person> {
    let data: String = r.get(1)?;
    Ok(Person {
        id: r.get(0)?,
        data: serde_json::from_str(&data).unwrap_or_default(),
        display_name: r.get(2)?,
        created_at: r.get(3)?,
        updated_at: r.get(4)?,
        deleted_at: r.get(5)?,
        agent_created: r.get(6)?,
    })
}

// ---------------------------------------------------------------------- reine Funktionen

/// Faltet Groß-/Kleinschreibung und gängige Akzente/Umlaute (ä → a, ß → ss), damit
/// Sortierung und Suche „Müller“ wie „Muller“ behandeln.
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ü' | 'ú' | 'ù' | 'û' => out.push('u'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ç' => out.push('c'),
            'ß' => out.push_str("ss"),
            c => out.push(c),
        }
    }
    out
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Anzeigename: Anrede/Titel, Vor- und Nachname; sonst Spitzname, Firma, erste E-Mail.
pub fn display_name(d: &PersonData) -> String {
    if !d.first_name.trim().is_empty() || !d.last_name.trim().is_empty() {
        return collapse(&format!("{} {} {}", d.prefix, d.first_name, d.last_name));
    }
    [&d.nickname, &d.company]
        .into_iter()
        .chain(d.emails.iter().map(|e| &e.value))
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .unwrap_or("Ohne Namen")
        .to_string()
}

fn sort_key(d: &PersonData) -> String {
    fold(&format!(
        "{}\u{1f}{}\u{1f}{}",
        d.last_name.trim(),
        d.first_name.trim(),
        display_name(d)
    ))
}

fn search_text(d: &PersonData) -> String {
    let mut parts: Vec<&str> = vec![
        &d.prefix,
        &d.first_name,
        &d.last_name,
        &d.nickname,
        &d.company,
        &d.department,
        &d.job_title,
    ];
    parts.extend(d.emails.iter().map(|e| e.value.as_str()));
    parts.extend(d.phones.iter().map(|e| e.value.as_str()));
    parts.extend(d.addresses.iter().map(|a| a.city.as_str()));
    let mut text = fold(&collapse(&parts.join(" ")));
    // Telefonnummern zusätzlich nur als Ziffern, damit „0171 23“ auch „017123“ findet.
    for p in &d.phones {
        let digits: String = p.value.chars().filter(char::is_ascii_digit).collect();
        if !digits.is_empty() {
            text.push(' ');
            text.push_str(&digits);
        }
    }
    text
}

fn days_in_month(year: Option<u32>, month: u32) -> u32 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 => match year {
            Some(y) if !(y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)) => 28,
            _ => 29,
        },
        _ => 31,
    }
}

/// `""`, `"JJJJ-MM-TT"` oder `"--MM-TT"` mit gültigem Datum.
pub fn is_valid_birthday(s: &str) -> bool {
    if s.is_empty() {
        return true;
    }
    let num = |t: &str| -> Option<u32> {
        (!t.is_empty() && t.chars().all(|c| c.is_ascii_digit()))
            .then(|| t.parse().ok())
            .flatten()
    };
    let (year, rest) = match s.strip_prefix("--") {
        Some(rest) => (None, rest),
        None => match s.split_once('-') {
            Some((y, rest)) if y.len() == 4 => match num(y) {
                Some(y) => (Some(y), rest),
                None => return false,
            },
            _ => return false,
        },
    };
    let Some((m, d)) = rest.split_once('-') else {
        return false;
    };
    if m.len() != 2 || d.len() != 2 {
        return false;
    }
    match (num(m), num(d)) {
        (Some(m), Some(d)) => (1..=12).contains(&m) && d >= 1 && d <= days_in_month(year, m),
        _ => false,
    }
}

/// Bereinigt die Angaben: Leerzeichen am Rand weg, leere Einträge in Listen weg,
/// Geburtstag prüfen.
pub fn normalize(d: &PersonData) -> Result<PersonData> {
    let t = |s: &str| s.trim().to_string();
    let values = |v: &[LabeledValue]| -> Vec<LabeledValue> {
        v.iter()
            .map(|x| LabeledValue {
                label: t(&x.label),
                value: t(&x.value),
            })
            .filter(|x| !x.value.is_empty())
            .collect()
    };
    let birthday = t(&d.birthday);
    if !is_valid_birthday(&birthday) {
        return Err(Error::Invalid(tr!(
            "Geburtstag {birthday:?}",
            "Birthday {birthday:?}"
        )));
    }
    Ok(PersonData {
        prefix: t(&d.prefix),
        first_name: t(&d.first_name),
        last_name: t(&d.last_name),
        nickname: t(&d.nickname),
        company: t(&d.company),
        department: t(&d.department),
        job_title: t(&d.job_title),
        emails: values(&d.emails),
        phones: values(&d.phones),
        addresses: d
            .addresses
            .iter()
            .map(|a| PostalAddress {
                label: t(&a.label),
                street: t(&a.street),
                postal_code: t(&a.postal_code),
                city: t(&a.city),
                region: t(&a.region),
                country: t(&a.country),
            })
            .filter(|a| {
                [&a.street, &a.postal_code, &a.city, &a.region, &a.country]
                    .iter()
                    .any(|s| !s.is_empty())
            })
            .collect(),
        urls: values(&d.urls),
        birthday,
        note: d.note.trim().to_string(),
    })
}

/// Schlüssel für die Duplikatprüfung beim Import: gefalteter Name (nur wenn Vor- oder
/// Nachname gesetzt ist) und E-Mail-Adressen.
fn identity(d: &PersonData) -> (Option<String>, Vec<String>) {
    let name = (!d.first_name.is_empty() || !d.last_name.is_empty())
        .then(|| fold(&collapse(&format!("{} {}", d.first_name, d.last_name))));
    let emails = d.emails.iter().map(|e| e.value.to_lowercase()).collect();
    (name, emails)
}

// ---------------------------------------------------------------------- Hilfen für store.rs

/// IDs der in einem Dokument erwähnten Personen (auch solche im Papierkorb).
pub(crate) fn mentioned_ids(conn: &Connection, doc: &str) -> Result<BTreeSet<String>> {
    let mut stmt =
        conn.prepare("SELECT DISTINCT person_id FROM mentions WHERE document_id = ?1")?;
    let rows = stmt.query_map([doc], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Entfernt eine Person samt Versionen, Protokolleinträgen und Konflikten (lokales endgültiges
/// Löschen und Löschung von einem anderen Gerät). `sync_deletions` bleibt; Erwähnungen in
/// Dokumenten bleiben stehen.
pub(crate) fn purge_person_rows(tx: &Transaction, id: &str) -> Result<()> {
    for sql in [
        // Protokoll zuerst: danach sind die `uid`s der Versionen nicht mehr auffindbar.
        "DELETE FROM sync_changes WHERE uid IN (SELECT uid FROM person_versions WHERE person_id = ?1)",
        "DELETE FROM person_versions WHERE person_id = ?1",
        "DELETE FROM sync_conflicts WHERE object_kind = 'person' AND object_id = ?1",
        "DELETE FROM people WHERE id = ?1",
    ] {
        tx.execute(sql, [id])?;
    }
    reindex_mentions(tx, id)
}

pub(crate) fn load_person(conn: &Connection, id: &str) -> Result<Person> {
    conn.query_row(
        &format!("SELECT {PERSON_COLS} FROM people WHERE id = ?1"),
        [id],
        person_from_row,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("Person {id}")))
}

fn in_trash(id: &str) -> Error {
    Error::Invalid(tr!(
        "Person {id} liegt im Papierkorb",
        "Person {id} is in the trash"
    ))
}

/// Schreibt die abgeleiteten Spalten und die aktuelle Fassung.
pub(crate) fn write_row(tx: &Transaction, id: &str, d: &PersonData, now: i64) -> Result<()> {
    tx.execute(
        "UPDATE people SET data = ?2, display_name = ?3, sort_key = ?4, company = ?5, department = ?6, \
         search_text = ?7, updated_at = ?8 WHERE id = ?1",
        params![
            id,
            canonical(&serde_json::to_value(d)?),
            display_name(d),
            sort_key(d),
            d.company,
            d.department,
            search_text(d),
            now
        ],
    )?;
    Ok(())
}

/// Führt die Person `p` neu zusammen, wenn neben den eben geschriebenen Fassungen weitere Köpfe geblieben
/// sind (`beside`, Rückgabe von `write_version`).
fn rejoin_person(tx: &Transaction, p: Person, beside: bool) -> Result<Person> {
    if !beside {
        return Ok(p);
    }
    materialize_person(tx, &p.id)?;
    let merged = load_person(tx, &p.id)?;
    let same = (&merged.data, merged.deleted_at) == (&p.data, p.deleted_at);
    expect_shown(same, ChangeKind::Person, &p.id);
    Ok(merged)
}

/// Darf eine Bearbeitung, nach der `deleted_at` gilt, in die Fassung `h` zusammengefasst werden? Nur bei gleichem
/// Papierkorb-Zustand.
fn joins(
    tx: &Transaction,
    h: &VersionNode,
    deleted_at: Option<i64>,
    now: i64,
    window: i64,
    device: &str,
) -> Result<bool> {
    let (last_edit, deleted): (i64, Option<i64>) = tx.query_row(
        "SELECT last_edit, deleted_at FROM person_versions WHERE version_id = ?1",
        [h.version_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(now - last_edit < window && deleted == deleted_at && h.origin == device)
}

/// Schreibt die Person `p` (`shown`: die davor). `true`: Daneben bleiben andere Köpfe; der Aufrufer muss neu
/// zusammenführen.
fn write_version(
    tx: &Transaction,
    stamper: &mut Stamper,
    p: &Person,
    shown: Option<&Person>,
    now: i64,
    window: i64,
) -> Result<bool> {
    let object = Object::load(tx, ChangeKind::Person, &p.id, None)?;
    let from = object.heads();
    let device = stamper.device().to_string();
    let joins = |h: &VersionNode| joins(tx, h, p.deleted_at, now, window, &device);
    let change = shown.map(|shown| {
        move || {
            Ok(Change {
                input: fields_of_person(p)?,
                shown: fields_of_person(shown)?,
            })
        }
    });
    let change = change.as_ref().map(|c| c as &dyn Fn() -> Result<Change>);
    let drafts = object.edit(&from, change, &joins, has_peers(tx)?)?;
    write_person_drafts(tx, stamper, p, &object, &drafts, now)
}

/// Schreibt `drafts` für die Person `p`; Rückgabe wie `write_version`.
pub(crate) fn write_person_drafts(
    tx: &Transaction,
    stamper: &mut Stamper,
    p: &Person,
    object: &Object,
    drafts: &Drafts,
    now: i64,
) -> Result<bool> {
    let heads: Vec<&VersionNode> = object.heads().iter().map(|(n, _)| *n).collect();
    for d in &drafts.list {
        let (data, deleted_at) = match &d.fields {
            Some(f) => person_from_fields(f.clone()),
            None => (canonical(&serde_json::to_value(&p.data)?), p.deleted_at),
        };
        if d.join {
            let h = d.bases[0].0;
            let hlc = stamper.next(now);
            tx.execute(
                "UPDATE person_versions SET data = ?2, last_edit = ?3, hlc = ?4, rev = ?5 WHERE version_id = ?1",
                params![h.version_id, data, now, hlc, h.rev + 1],
            )?;
            log_change(
                tx,
                stamper.device(),
                ChangeKind::Person,
                &h.uid,
                h.rev + 1,
                hlc,
            )?;
            continue;
        }
        let known = trash_known(tx, ChangeKind::Person, &heads, deleted_at)?;
        let uid = uuid::Uuid::now_v7().to_string();
        let hlc = stamper.next(now);
        tx.execute(
            "INSERT INTO person_versions (person_id, data, deleted_at, valid_from, last_edit, uid, origin_device, hlc, rev, bases, known) \
             VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7, 1, ?8, ?9)",
            params![p.id, data, deleted_at, now, uid, stamper.device(), hlc, d.bases_json(), known],
        )?;
        log_change(tx, stamper.device(), ChangeKind::Person, &uid, 1, hlc)?;
    }
    if drafts.settled() {
        drop_conflicts(tx, "person", &p.id, None)?;
    }
    Ok(drafts.beside)
}

fn like_pattern(s: &str) -> String {
    format!(
        "%{}%",
        s.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

impl Store {
    pub fn create_person(&mut self, data: &PersonData, now: i64) -> Result<Person> {
        let d = normalize(data)?;
        let id = uuid::Uuid::now_v7().to_string();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO people (id, data, display_name, sort_key, created_at, updated_at, agent_created) \
             VALUES (?1, '{}', '', '', ?2, ?2, ?3)",
            params![id, now, self.agent_write],
        )?;
        write_row(&tx, &id, &d, now)?;
        let p = load_person(&tx, &id)?;
        // Neu, also ohne andere Köpfe.
        write_version(&tx, &mut self.stamper, &p, None, now, 0)?;
        tx.commit()?;
        Ok(p)
    }

    pub fn get_person(&self, id: &str) -> Result<Person> {
        load_person(&self.conn, id)
    }

    /// Speichert den vollständigen Stand der Angaben (versioniert, mit Zusammenfassen).
    /// Ändert sich der Anzeigename, werden Textanfang und Suchindex erwähnender Dokumente
    /// nachgezogen.
    pub fn update_person(&mut self, id: &str, data: &PersonData, now: i64) -> Result<Person> {
        let d = normalize(data)?;
        let window = self.coalesce_ms;
        let tx = self.conn.transaction()?;
        let old = load_person(&tx, id)?;
        if old.deleted_at.is_some() {
            return Err(in_trash(id));
        }
        if old.data == d {
            return Ok(old);
        }
        write_row(&tx, id, &d, now)?;
        let p = load_person(&tx, id)?;
        let beside = write_version(&tx, &mut self.stamper, &p, Some(&old), now, window)?;
        let p = rejoin_person(&tx, p, beside)?;
        if p.display_name != old.display_name {
            reindex_mentions(&tx, id)?;
        }
        tx.commit()?;
        Ok(p)
    }

    /// Marke der Person, wie `get_person` sie zeigt, für `update_person_from`.
    pub fn person_heads(&self, id: &str) -> Result<Heads> {
        load_person(&self.conn, id)?;
        load_mark(&self.conn, ChangeKind::Person, id)
    }

    /// Wie `update_person`, für ein Formular, das `before` mit der Marke `heads` zeigte. Geschrieben werden nur die
    /// hier geänderten Felder; ein inzwischen angekommener anderer Wert bleibt wählbar, der eingegebene gilt.
    ///
    /// Liefert den jetzigen Stand mit seiner Marke. Beide sind ein Paar: Für die nächste Speicherung werden `before` und
    /// `heads` beide daraus übernommen oder beide behalten, auch wenn nichts zu schreiben war.
    pub fn update_person_from(
        &mut self,
        id: &str,
        data: &PersonData,
        before: &PersonData,
        heads: &str,
        now: i64,
    ) -> Result<(Person, Heads)> {
        for anew in [false, true] {
            if let Some(p) = self.try_update_from(id, data, before, heads, now, anew)? {
                return Ok((p, load_mark(&self.conn, ChangeKind::Person, id)?));
            }
        }
        Err(not_shown(id))
    }

    /// Ein Durchgang von `update_person_from`. `None`: Eine Eingabe stünde danach nicht da; geschrieben ist nichts.
    fn try_update_from(
        &mut self,
        id: &str,
        data: &PersonData,
        before: &PersonData,
        heads: &str,
        now: i64,
        anew: bool,
    ) -> Result<Option<Person>> {
        let window = self.coalesce_ms;
        let tx = self.conn.transaction()?;
        let old = load_person(&tx, id)?;
        let basis = Basis::load(&tx, ChangeKind::Person, id, None, Some(heads))?;
        if basis.is_current() {
            drop(basis);
            drop(tx);
            return self.update_person(id, data, now).map(Some);
        }
        let known = Person {
            data: normalize(before)?,
            ..old.clone()
        };
        let mut input = Person {
            data: normalize(data)?,
            ..old.clone()
        };
        if let Some(t) = old.deleted_at {
            if basis.knew_trash(t)? {
                return Err(in_trash(id));
            }
            if input.data != known.data {
                input.deleted_at = None;
            }
        }
        let (known, wanted) = (fields_of_person(&known)?, fields_of_person(&input)?);
        let device = self.stamper.device().to_string();
        let joins = |h: &VersionNode| joins(&tx, h, input.deleted_at, now, window, &device);
        let shown = fields_of_person(&old)?;
        let alone = (!has_peers(&tx)?).then_some(device.as_str());
        let Some(plan) = basis.plan(Some(&shown), &known, &wanted, &joins, alone, anew)? else {
            return Ok(Some(old));
        };
        let (json, deleted_at) = person_from_fields(plan.fields);
        let p = Person {
            data: serde_json::from_str(&json)?,
            deleted_at,
            ..old.clone()
        };
        write_person_drafts(&tx, &mut self.stamper, &p, &basis.object, &plan.drafts, now)?;
        // Zieht auch die erwähnenden Dokumente nach.
        materialize_person(&tx, id)?;
        let saved = load_person(&tx, id)?;
        if !is_shown(Some(&fields_of_person(&saved)?), &known, &wanted) {
            return Ok(None);
        }
        drop(basis);
        tx.commit()?;
        Ok(Some(saved))
    }

    /// Personen außerhalb des Papierkorbs, nach Nachname/Vorname sortiert.
    ///
    /// `query`: alle Wörter müssen in Name, Firma, Abteilung, Position, E-Mail, Telefon oder Ort
    /// vorkommen (ohne Rücksicht auf Groß-/Kleinschreibung und Umlaute).
    /// `company`: genau diese Firma; `Some("")` = Personen ohne Firma.
    pub fn list_people(&self, query: Option<&str>, company: Option<&str>) -> Result<Vec<Person>> {
        let terms: Vec<String> = query
            .map(|q| {
                q.split_whitespace()
                    .map(|t| like_pattern(&fold(t)))
                    .collect()
            })
            .unwrap_or_default();
        let mut sql = format!(
            "SELECT {PERSON_COLS} FROM people WHERE deleted_at IS NULL AND (?1 IS NULL OR company = ?1)"
        );
        for i in 0..terms.len() {
            sql.push_str(&format!(" AND search_text LIKE ?{} ESCAPE '\\'", i + 2));
        }
        sql.push_str(" ORDER BY sort_key, id");
        let mut stmt = self.conn.prepare(&sql)?;
        let mut values: Vec<Option<String>> = vec![company.map(|c| c.trim().to_string())];
        values.extend(terms.into_iter().map(Some));
        let rows = stmt.query_map(rusqlite::params_from_iter(values), person_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Vorhandene Firmen mit Anzahl Personen, häufigste zuerst (für Vorschläge und Filter).
    pub fn companies(&self) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT company, count(*) FROM people WHERE deleted_at IS NULL AND company <> '' \
             GROUP BY company ORDER BY 2 DESC, 1",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Vorhandene Abteilungen, optional nur die einer Firma.
    pub fn departments(&self, company: Option<&str>) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT department, count(*) FROM people WHERE deleted_at IS NULL AND department <> '' \
             AND (?1 IS NULL OR company = ?1) GROUP BY department ORDER BY 2 DESC, 1",
        )?;
        let rows = stmt.query_map([company.map(str::trim)], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Alle Fassungen, älteste zuerst.
    pub fn person_history(&self, id: &str) -> Result<Vec<PersonVersion>> {
        load_person(&self.conn, id)?;
        let mut stmt = self.conn.prepare(
            "SELECT valid_from, last_edit, data, deleted_at FROM person_versions WHERE person_id = ?1 \
             ORDER BY version_id",
        )?;
        let rows = stmt.query_map([id], |r| {
            let data: String = r.get(2)?;
            Ok(PersonVersion {
                valid_from: r.get(0)?,
                last_edit: r.get(1)?,
                data: serde_json::from_str(&data).unwrap_or_default(),
                deleted_at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Angaben, wie sie zum Zeitpunkt `at` in Weile erfasst waren; `None`, wenn die Person
    /// damals noch nicht angelegt war. Maßgeblich ist der Zeitpunkt der Bearbeitung.
    pub fn person_at(&self, id: &str, at: i64) -> Result<Option<PersonData>> {
        load_person(&self.conn, id)?;
        let data: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM person_versions WHERE person_id = ?1 AND valid_from <= ?2 \
                 ORDER BY valid_from DESC, version_id DESC LIMIT 1",
                params![id, at],
                |r| r.get(0),
            )
            .optional()?;
        Ok(match data {
            Some(d) => Some(serde_json::from_str(&d)?),
            None => None,
        })
    }

    /// Dokumente außerhalb des Papierkorbs, die die Person erwähnen, neueste Ankerzeit zuerst.
    pub fn person_documents(&self, id: &str) -> Result<Vec<DocumentMeta>> {
        load_person(&self.conn, id)?;
        let sql = format!(
            "SELECT {META_COLS} FROM documents d WHERE d.deleted_at IS NULL AND d.id IN \
             (SELECT document_id FROM mentions WHERE person_id = ?1) ORDER BY d.anchor_at DESC, d.id DESC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([id], meta_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Im Dokument erwähnte Personen (ohne Papierkorb) samt Stand zur Ankerzeit.
    pub fn document_people(&self, doc: &str) -> Result<Vec<MentionedPerson>> {
        let meta = load_meta(&self.conn, doc)?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PERSON_COLS} FROM people WHERE deleted_at IS NULL AND id IN \
             (SELECT person_id FROM mentions WHERE document_id = ?1) ORDER BY sort_key, id"
        ))?;
        let people = stmt
            .query_map([doc], person_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        people
            .into_iter()
            .map(|person| {
                Ok(MentionedPerson {
                    then: self.person_at(&person.id, meta.anchor_at)?,
                    person,
                })
            })
            .collect()
    }

    // ------------------------------------------------------------------ Papierkorb

    pub fn trash_person(&mut self, id: &str, now: i64) -> Result<Person> {
        self.set_person_deleted(id, Some(now), now)
    }

    pub fn restore_person(&mut self, id: &str, now: i64) -> Result<Person> {
        self.set_person_deleted(id, None, now)
    }

    fn set_person_deleted(&mut self, id: &str, deleted: Option<i64>, now: i64) -> Result<Person> {
        let tx = self.conn.transaction()?;
        let old = load_person(&tx, id)?;
        if old.deleted_at == deleted {
            return Ok(old);
        }
        tx.execute(
            "UPDATE people SET deleted_at = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, deleted, now],
        )?;
        let p = load_person(&tx, id)?;
        let beside = write_version(&tx, &mut self.stamper, &p, Some(&old), now, 0)?;
        let p = rejoin_person(&tx, p, beside)?;
        reindex_mentions(&tx, id)?;
        tx.commit()?;
        Ok(p)
    }

    pub fn list_trashed_people(&self) -> Result<Vec<Person>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PERSON_COLS} FROM people WHERE deleted_at IS NOT NULL ORDER BY deleted_at DESC"
        ))?;
        let rows = stmt.query_map([], person_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Löscht eine Person aus dem Papierkorb endgültig, samt Historie. Erwähnungen in Dokumenten
    /// bleiben stehen und werden als „gelöschte Person“ angezeigt.
    /// Vorher wird ein Grabstein geschrieben (Regel 4.7).
    pub fn purge_person(&mut self, id: &str, now: i64) -> Result<()> {
        if load_person(&self.conn, id)?.deleted_at.is_none() {
            return Err(Error::Invalid(tr!(
                "Person {id} ist nicht im Papierkorb",
                "Person {id} is not in the trash"
            )));
        }
        let tx = self.conn.transaction()?;
        write_tombstone(
            &tx,
            &mut self.stamper,
            &SyncObject::Person(id.to_string()),
            now,
        )?;
        purge_person_rows(&tx, id)?;
        tx.commit()?;
        self.erase_deleted()?;
        Ok(())
    }

    // ------------------------------------------------------------------ Import & Export

    /// Legt die Personen an, außer sie sind schon vorhanden (gleicher Vor- und Nachname oder
    /// gemeinsame E-Mail-Adresse, auch innerhalb des Imports). Alles in einer Transaktion.
    pub fn import_people(&mut self, list: &[PersonData], now: i64) -> Result<ImportResult> {
        let list = list.iter().map(normalize).collect::<Result<Vec<_>>>()?;
        let mut names: HashSet<String> = HashSet::new();
        let mut emails: HashSet<String> = HashSet::new();
        for p in self.list_people(None, None)? {
            let (n, e) = identity(&p.data);
            names.extend(n);
            emails.extend(e);
        }
        let mut result = ImportResult::default();
        let tx = self.conn.transaction()?;
        for d in &list {
            let (name, mails) = identity(d);
            let reason = if name.as_ref().is_some_and(|n| names.contains(n)) {
                Some(tr!(
                    "gleicher Name schon vorhanden",
                    "same name already exists"
                ))
            } else {
                mails
                    .iter()
                    .find(|m| emails.contains(*m))
                    .map(|m| tr!("E-Mail {m} schon vorhanden", "email {m} already exists"))
            };
            if let Some(reason) = reason {
                result.skipped.push(ImportSkip {
                    name: display_name(d),
                    reason,
                });
                continue;
            }
            names.extend(name);
            emails.extend(mails);
            let id = uuid::Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO people (id, data, display_name, sort_key, created_at, updated_at, agent_created) \
                 VALUES (?1, '{}', '', '', ?2, ?2, ?3)",
                params![id, now, self.agent_write],
            )?;
            write_row(&tx, &id, d, now)?;
            let p = load_person(&tx, &id)?;
            // Neu, also ohne andere Köpfe.
            write_version(&tx, &mut self.stamper, &p, None, now, 0)?;
            result.created.push(p);
        }
        tx.commit()?;
        Ok(result)
    }

    /// Aktueller Stand plus Historie einer Person (für den JSON-Export).
    pub fn export_person(&self, id: &str) -> Result<ExportPerson> {
        Ok(ExportPerson {
            format: 1,
            person: self.get_person(id)?,
            history: self.person_history(id)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_handles_umlauts_and_case() {
        assert_eq!(fold("Müller ÄÖÜ ß Éric"), "muller aou ss eric");
    }

    #[test]
    fn display_name_fallbacks() {
        let mut d = PersonData {
            prefix: "Dr.".into(),
            last_name: "Müller".into(),
            ..Default::default()
        };
        assert_eq!(display_name(&d), "Dr. Müller");
        d.last_name.clear();
        assert_eq!(display_name(&d), "Ohne Namen");
        d.emails.push(LabeledValue {
            label: String::new(),
            value: "a@b.de".into(),
        });
        assert_eq!(display_name(&d), "a@b.de");
        d.company = "ACME".into();
        assert_eq!(display_name(&d), "ACME");
        d.nickname = "Anni".into();
        assert_eq!(display_name(&d), "Anni");
    }

    #[test]
    fn birthday_validation() {
        for ok in ["", "1980-12-06", "--02-29", "2024-02-29", "2000-02-29"] {
            assert!(is_valid_birthday(ok), "{ok}");
        }
        for bad in [
            "1980-13-01",
            "1900-02-29",
            "2023-02-29",
            "1980-4-1",
            "06.12.1980",
            "--04-31",
            "abcd-01-01",
            "--0101",
            "1980-01-00",
        ] {
            assert!(!is_valid_birthday(bad), "{bad}");
        }
    }

    #[test]
    fn normalize_trims_and_drops_empty_entries() {
        let d = PersonData {
            first_name: "  Anna ".into(),
            emails: vec![
                LabeledValue {
                    label: " Arbeit ".into(),
                    value: " anna@x.de ".into(),
                },
                LabeledValue {
                    label: "Privat".into(),
                    value: "  ".into(),
                },
            ],
            addresses: vec![
                PostalAddress {
                    label: "Arbeit".into(),
                    ..Default::default()
                },
                PostalAddress {
                    city: " Wien ".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let n = normalize(&d).unwrap();
        assert_eq!(n.first_name, "Anna");
        assert_eq!(n.emails.len(), 1);
        assert_eq!(n.emails[0].label, "Arbeit");
        assert_eq!(n.addresses.len(), 1);
        assert_eq!(n.addresses[0].city, "Wien");
        assert!(normalize(&PersonData {
            birthday: "31.12.".into(),
            ..Default::default()
        })
        .is_err());
    }

    #[test]
    fn json_shape_matches_frontend() {
        // So schickt das Frontend PersonData (src/api/types.ts); fehlende Felder sind leer,
        // zusätzliche (z. B. id/displayName aus einer Person) werden ignoriert.
        let d: PersonData = serde_json::from_str(
            r#"{"firstName":"Anna","jobTitle":"Chefin","emails":[{"label":"Arbeit","value":"a@b.de"}],
                "addresses":[{"postalCode":"1010","city":"Wien"}],"id":"x","displayName":"egal"}"#,
        )
        .unwrap();
        assert_eq!(d.first_name, "Anna");
        assert_eq!(d.job_title, "Chefin");
        assert_eq!(d.addresses[0].postal_code, "1010");
        assert_eq!(d.addresses[0].label, "");
        let p = Person {
            id: "p".into(),
            data: d,
            display_name: "Anna".into(),
            created_at: 1,
            updated_at: 2,
            deleted_at: None,
            agent_created: false,
        };
        let v = serde_json::to_value(&p).unwrap();
        for key in [
            "id",
            "firstName",
            "lastName",
            "jobTitle",
            "postalCode",
            "displayName",
            "createdAt",
            "deletedAt",
        ] {
            assert!(v.to_string().contains(&format!("\"{key}\"")), "{key}");
        }
        assert!(v.get("data").is_none(), "Angaben liegen flach in Person");
    }

    #[test]
    fn search_text_contains_phone_digits() {
        let d = PersonData {
            phones: vec![LabeledValue {
                label: String::new(),
                value: "+49 171 23-45".into(),
            }],
            ..Default::default()
        };
        assert!(search_text(&d).contains("491712345"));
    }
}
