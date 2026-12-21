//! Kalender-Abos: Abos verwalten, abgerufene Termine speichern und abfragen.
//!
//! Den Abruf über das Netz macht die App (`src-tauri/src/calendar.rs`); hier liegt nur, was sich
//! ohne Netz prüfen lässt. Ein Abruf ersetzt alle Termine eines Kalenders auf einmal, damit
//! gelöschte und verschobene Termine nicht stehen bleiben.
//!
//! Sync (Regeln 4.10, 4.11): Ein Abo ist eine veränderliche Zeile, protokolliert unter seiner
//! Kennung; beim Einspielen gewinnt der höhere `(hlc, origin_device, id)`. Nicht entfernte Abos
//! mit gleicher Adresse sind eins (kanonisch ist das mit kleinstem Stempel). Termine und
//! Abrufstatus bleiben lokal. Termin-Notizen sind eine Vereinigung unveränderlicher Zeilen.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::ical::{Attendee, EventInstance, Parsed};
use crate::sync::log::{log_change, ChangeKind};
use crate::sync::record::PackageEntry;
use crate::sync::stamp::Stamper;
use crate::{tr, Error, Result, Store};

/// Ein Kalender-Abo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: String,
    pub name: String,
    pub url: String,
    pub created_at: i64,
    /// Letzter erfolgreicher Abruf.
    pub fetched_at: Option<i64>,
    /// Fehler des letzten Abrufs; leer, wenn er geklappt hat.
    pub error: String,
    /// Hinweise des letzten erfolgreichen Abrufs (z. B. unbekannte Zeitzonen).
    pub warnings: Vec<String>,
    /// Gespeicherte Termine.
    pub events: i64,
}

/// Ein Termin, wie ihn die Oberfläche bekommt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CalendarEvent {
    pub calendar_id: String,
    pub calendar_name: String,
    pub uid: String,
    pub instance: i64,
    pub start_at: i64,
    pub end_at: i64,
    pub all_day: bool,
    pub tz: String,
    pub summary: String,
    pub location: String,
    pub description: String,
    pub attendees: Vec<Attendee>,
    /// Notiz zu diesem Termin (nicht im Papierkorb), falls schon angelegt.
    pub note_id: Option<String>,
}

/// `webcal://` wird zu `https://`; nur `http(s)` ist erlaubt.
pub fn normalize_url(url: &str) -> Result<String> {
    let url = url.trim();
    let lower = url.to_ascii_lowercase();
    let url = if let Some(rest) = lower.strip_prefix("webcal://").map(|_| &url[9..]) {
        format!("https://{rest}")
    } else {
        url.to_string()
    };
    let lower = url.to_ascii_lowercase();
    let host_ok = |rest: &str| !rest.is_empty() && !rest.starts_with('/');
    match lower.split_once("://") {
        Some(("https" | "http", rest)) if host_ok(rest) => Ok(url),
        _ => Err(Error::Invalid(tr!(
            "Bitte eine Kalender-Adresse mit https://, http:// oder webcal:// angeben",
            "Please enter a calendar address starting with https://, http:// or webcal://"
        ))),
    }
}

/// Bedingung „Abo `c` ist nicht entfernt und kanonisch“: Unter den nicht entfernten Abos mit
/// gleicher Adresse hat es den kleinsten `(hlc, origin_device, id)`.
const LIVE_CANONICAL: &str = "c.deleted_at IS NULL AND NOT EXISTS (
       SELECT 1 FROM calendars o WHERE o.url = c.url AND o.deleted_at IS NULL
          AND (o.hlc, o.origin_device, o.id) < (c.hlc, c.origin_device, c.id))";

/// Kanonische Kennung eines Abos: Abos mit gleicher Adresse sind eins, es gilt das nicht
/// entfernte mit kleinstem `(hlc, origin_device, id)`. Ohne ein solches bleibt es bei `id`.
pub(crate) fn canonical_calendar(conn: &Connection, id: &str) -> Result<String> {
    let url: String = conn
        .query_row("SELECT url FROM calendars WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?
        .ok_or_else(|| Error::NotFound(tr!("Kalender {}", "calendar {}", id)))?;
    let canonical: Option<String> = conn
        .query_row(
            "SELECT id FROM calendars WHERE url = ?1 AND deleted_at IS NULL
             ORDER BY hlc, origin_device, id LIMIT 1",
            [&url],
            |r| r.get(0),
        )
        .optional()?;
    Ok(canonical.unwrap_or_else(|| id.to_string()))
}

/// Kennung jedes Abos → kanonische Kennung (wie [`canonical_calendar`], für alle auf einmal).
fn canonical_map(conn: &Connection) -> Result<HashMap<String, String>> {
    let mut stmt = conn.prepare(
        "SELECT id, url, deleted_at IS NULL FROM calendars ORDER BY hlc, origin_device, id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<Vec<(String, String, bool)>>>()?;
    let mut first_live: HashMap<&str, &str> = HashMap::new();
    for (id, url, live) in &rows {
        if *live {
            first_live.entry(url).or_insert(id);
        }
    }
    Ok(rows
        .iter()
        .map(|(id, url, _)| {
            let canon = first_live.get(url.as_str()).copied().unwrap_or(id);
            (id.clone(), canon.to_string())
        })
        .collect())
}

/// Termin-Notiz, die beim Lesen zählt (Dokument vorhanden und nicht im Papierkorb).
struct NoteRow {
    /// `(kanonischer Kalender, uid, instance)`
    event: (String, String, i64),
    document_id: String,
}

/// Alle zählenden Termin-Notizen, nach `(hlc, origin_device, row_uid)` sortiert.
fn live_notes(conn: &Connection) -> Result<Vec<NoteRow>> {
    let canon = canonical_map(conn)?;
    let mut stmt = conn.prepare(
        "SELECT n.calendar_id, n.uid, n.instance, n.document_id
         FROM event_notes n JOIN documents d ON d.id = n.document_id
         WHERE d.deleted_at IS NULL
         ORDER BY n.hlc, n.origin_device, n.row_uid",
    )?;
    let rows = stmt.query_map([], |r| {
        let cal: String = r.get(0)?;
        Ok(NoteRow {
            event: (
                canon.get(&cal).cloned().unwrap_or(cal),
                r.get(1)?,
                r.get(2)?,
            ),
            document_id: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Verwirft den Zwischenspeicher (Termine und Abrufstatus) entfernter und nicht kanonischer
/// Abos. Nach jeder Änderung an `calendars`.
pub(crate) fn settle(tx: &Transaction) -> Result<()> {
    tx.execute(
        &format!(
            "DELETE FROM calendar_events WHERE calendar_id NOT IN
               (SELECT c.id FROM calendars c WHERE {LIVE_CANONICAL})"
        ),
        [],
    )?;
    tx.execute(
        &format!(
            "UPDATE calendars SET fetched_at = NULL, error = '', warnings = '[]'
             WHERE fetched_at IS NOT NULL AND id NOT IN
               (SELECT c.id FROM calendars c WHERE {LIVE_CANONICAL})"
        ),
        [],
    )?;
    Ok(())
}

/// Prüft ein fremdes Abo: Die Adresse muss so gespeichert sein, wie `normalize_url` sie liefert.
pub(crate) fn check_foreign(uid: &str, obj: &Map<String, Value>) -> Result<()> {
    let url = obj.get("url").and_then(Value::as_str).unwrap_or_default();
    if normalize_url(url).ok().as_deref() != Some(url) {
        return Err(Error::Invalid(tr!(
            "Paketeintrag {}: ungültige Kalender-Adresse",
            "Package entry {}: invalid calendar address",
            uid
        )));
    }
    Ok(())
}

/// Prüft eine fremde Termin-Notiz: Der Prüfwert-Schlüssel trennt mit ':', eine Kalenderkennung
/// darf keinen enthalten.
pub(crate) fn check_foreign_note(uid: &str, obj: &Map<String, Value>) -> Result<()> {
    let cal = obj
        .get("calendar_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if cal.is_empty() || cal.contains(':') {
        return Err(Error::Invalid(tr!(
            "Paketeintrag {}: ungültiger Schlüssel",
            "Package entry {}: invalid key",
            uid
        )));
    }
    Ok(())
}

/// Dieselbe Verbindung (Kalender, Termin, Dokument) unter anderer `row_uid`, etwa auf zwei
/// Geräten offline angelegt: Es bleibt die Zeile mit kleinerem `(hlc, origin_device, row_uid)`.
/// `false`, wenn die vorhandene bleibt; sonst ist sie samt Protokolleintrag entfernt.
pub(crate) fn make_room_for_note(
    tx: &Transaction,
    e: &PackageEntry,
    obj: &Map<String, Value>,
) -> Result<bool> {
    let s = |k: &str| obj.get(k).and_then(Value::as_str).unwrap_or_default();
    let instance = obj
        .get("instance")
        .and_then(Value::as_i64)
        .unwrap_or_default();
    let clash: Option<(String, i64, String)> = tx
        .query_row(
            "SELECT row_uid, hlc, origin_device FROM event_notes
             WHERE calendar_id = ?1 AND uid = ?2 AND instance = ?3 AND document_id = ?4
               AND row_uid != ?5",
            params![
                s("calendar_id"),
                s("uid"),
                instance,
                s("document_id"),
                e.uid
            ],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((row_uid, hlc, origin)) = clash else {
        return Ok(true);
    };
    if (hlc, origin.as_str(), row_uid.as_str()) < (e.hlc, e.origin_device.as_str(), e.uid.as_str())
    {
        return Ok(false);
    }
    tx.execute("DELETE FROM event_notes WHERE row_uid = ?1", [&row_uid])?;
    tx.execute("DELETE FROM sync_changes WHERE uid = ?1", [&row_uid])?;
    Ok(true)
}

/// Schreibt eine neue Fassung eines Abos: `set` (SQL-Zuweisung mit `?1` als Wert) ändert die
/// Zeile, `rev` steigt, `hlc` und Gerät werden neu gestempelt, die Kennung wird protokolliert.
fn write_calendar(
    tx: &Transaction,
    stamper: &mut Stamper,
    id: &str,
    set: &str,
    value: &dyn rusqlite::ToSql,
    now: i64,
) -> Result<()> {
    let hlc = stamper.next(now);
    let device = stamper.device();
    let rev: i64 = tx.query_row(
        &format!(
            "UPDATE calendars SET {set}, rev = rev + 1, origin_device = ?2, hlc = ?3
             WHERE id = ?4 RETURNING rev"
        ),
        params![value, device, hlc, id],
        |r| r.get(0),
    )?;
    log_change(tx, device, ChangeKind::Calendar, id, rev, hlc)?;
    Ok(())
}

impl Store {
    /// Legt ein Abo an (ohne Abruf). Der Name darf leer sein („Kalender“). Ist die Adresse schon
    /// abonniert, kommt das vorhandene Abo zurück.
    pub fn add_calendar(&mut self, name: &str, url: &str, now: i64) -> Result<Calendar> {
        let url = normalize_url(url)?;
        let existing: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM calendars WHERE url = ?1 AND deleted_at IS NULL LIMIT 1",
                [&url],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return self.calendar(&id);
        }
        let name = match name.trim() {
            "" => tr!("Kalender", "Calendar"),
            n => n.to_string(),
        };
        let id = uuid::Uuid::now_v7().to_string();
        let tx = self.conn.transaction()?;
        let hlc = self.stamper.next(now);
        let device = self.stamper.device();
        tx.execute(
            "INSERT INTO calendars (id, name, url, created_at, origin_device, hlc, rev)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1)",
            params![id, name, url, now, device, hlc],
        )?;
        log_change(&tx, device, ChangeKind::Calendar, &id, 1, hlc)?;
        tx.commit()?;
        self.calendar(&id)
    }

    /// Das Abo (über seine kanonische Kennung); entfernte Abos gibt es nicht.
    pub fn calendar(&self, id: &str) -> Result<Calendar> {
        let id = canonical_calendar(&self.conn, id)?;
        self.calendars()?
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| Error::NotFound(tr!("Kalender {}", "calendar {}", id)))
    }

    /// Alle nicht entfernten, kanonischen Abos, in der Reihenfolge des Anlegens.
    pub fn calendars(&self) -> Result<Vec<Calendar>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT c.id, c.name, c.url, c.created_at, c.fetched_at, c.error, c.warnings,
                    (SELECT COUNT(*) FROM calendar_events e WHERE e.calendar_id = c.id)
             FROM calendars c WHERE {LIVE_CANONICAL} ORDER BY c.created_at, c.id"
        ))?;
        let rows = stmt.query_map([], |r| {
            let warnings: String = r.get(6)?;
            Ok(Calendar {
                id: r.get(0)?,
                name: r.get(1)?,
                url: r.get(2)?,
                created_at: r.get(3)?,
                fetched_at: r.get(4)?,
                error: r.get(5)?,
                warnings: serde_json::from_str(&warnings).unwrap_or_default(),
                events: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn rename_calendar(&mut self, id: &str, name: &str, now: i64) -> Result<Calendar> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid(tr!("Name fehlt", "Name missing")));
        }
        let id = self.calendar(id)?.id;
        let tx = self.conn.transaction()?;
        write_calendar(&tx, &mut self.stamper, &id, "name = ?1", &name, now)?;
        tx.commit()?;
        self.calendar(&id)
    }

    /// Entfernt das Abo (und alle Abos mit derselben Adresse): `deleted_at` wird gesetzt, die
    /// Termine werden verworfen. Angelegte Notizen und ihre Verbindungen bleiben.
    pub fn remove_calendar(&mut self, id: &str, now: i64) -> Result<()> {
        let url: Option<String> = self
            .conn
            .query_row(
                "SELECT url FROM calendars WHERE id = ?1 AND deleted_at IS NULL",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        // Unbekannt oder schon entfernt: nichts zu tun.
        let Some(url) = url else {
            return Ok(());
        };
        let ids: Vec<String> = self
            .conn
            .prepare("SELECT id FROM calendars WHERE url = ?1 AND deleted_at IS NULL")?
            .query_map([&url], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let tx = self.conn.transaction()?;
        for id in &ids {
            write_calendar(&tx, &mut self.stamper, id, "deleted_at = ?1", &now, now)?;
        }
        settle(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Ersetzt die Termine eines Kalenders durch das Ergebnis eines Abrufs. Für ein entferntes
    /// oder nicht kanonisches Abo (etwa während des Abrufs entfernt) wird nichts gespeichert.
    pub fn store_calendar_events(&mut self, id: &str, parsed: &Parsed, now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        let shown: bool = tx.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM calendars c WHERE c.id = ?1 AND {LIVE_CANONICAL})"
            ),
            [id],
            |r| r.get(0),
        )?;
        if !shown {
            return Ok(());
        }
        tx.execute("DELETE FROM calendar_events WHERE calendar_id = ?1", [id])?;
        {
            let mut insert = tx.prepare(
                "INSERT OR REPLACE INTO calendar_events
                   (calendar_id, uid, instance, start_at, end_at, all_day, tz, summary, location,
                    description, attendees)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for e in &parsed.events {
                insert.execute(params![
                    id,
                    e.uid,
                    e.instance,
                    e.start_at,
                    e.end_at,
                    e.all_day,
                    e.tz,
                    e.summary,
                    e.location,
                    e.description,
                    serde_json::to_string(&e.attendees)?,
                ])?;
            }
        }
        tx.execute(
            "UPDATE calendars SET fetched_at = ?2, error = '', warnings = ?3 WHERE id = ?1",
            params![id, now, serde_json::to_string(&parsed.warnings)?],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Merkt den Fehler eines Abrufs; die zuletzt gespeicherten Termine bleiben.
    pub fn set_calendar_error(&mut self, id: &str, error: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE calendars SET error = ?2 WHERE id = ?1",
            params![id, error],
        )?;
        Ok(())
    }

    /// Termine, die `[from, to)` berühren, nach Beginn. Ein Termin mit mehreren Notizen verweist
    /// auf die mit kleinstem `(hlc, origin_device, row_uid)`.
    pub fn calendar_events(&self, from: i64, to: i64) -> Result<Vec<CalendarEvent>> {
        let mut notes: HashMap<(String, String, i64), String> = HashMap::new();
        for n in live_notes(&self.conn)? {
            notes.entry(n.event).or_insert(n.document_id);
        }
        let mut stmt = self.conn.prepare(&format!(
            "SELECT e.calendar_id, c.name, e.uid, e.instance, e.start_at, e.end_at, e.all_day, e.tz,
                    e.summary, e.location, e.description, e.attendees
             FROM calendar_events e JOIN calendars c ON c.id = e.calendar_id
             WHERE {LIVE_CANONICAL}
               AND e.start_at < ?2 AND (e.end_at > ?1 OR (e.end_at = e.start_at AND e.start_at >= ?1))
             ORDER BY e.start_at, e.summary, e.uid"
        ))?;
        let rows = stmt.query_map(params![from, to], |r| {
            let attendees: String = r.get(11)?;
            Ok(CalendarEvent {
                calendar_id: r.get(0)?,
                calendar_name: r.get(1)?,
                uid: r.get(2)?,
                instance: r.get(3)?,
                start_at: r.get(4)?,
                end_at: r.get(5)?,
                all_day: r.get(6)?,
                tz: r.get(7)?,
                summary: r.get(8)?,
                location: r.get(9)?,
                description: r.get(10)?,
                attendees: serde_json::from_str(&attendees).unwrap_or_default(),
                note_id: None,
            })
        })?;
        let mut out = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        for e in &mut out {
            e.note_id = notes
                .get(&(e.calendar_id.clone(), e.uid.clone(), e.instance))
                .cloned();
        }
        Ok(out)
    }

    /// Verbindet eine (gerade angelegte) Notiz mit einem Termin. Weitere Notizen zum selben
    /// Termin kommen hinzu (Vereinigung); dieselbe Verbindung zweimal ändert nichts.
    pub fn link_event_note(
        &mut self,
        calendar_id: &str,
        uid: &str,
        instance: i64,
        document_id: &str,
        now: i64,
    ) -> Result<()> {
        self.get_meta(document_id)?;
        let calendar_id = canonical_calendar(&self.conn, calendar_id)?;
        let canon = canonical_map(&self.conn)?;
        let linked = self
            .conn
            .prepare(
                "SELECT calendar_id FROM event_notes
                 WHERE uid = ?1 AND instance = ?2 AND document_id = ?3",
            )?
            .query_map(params![uid, instance, document_id], |r| {
                r.get::<_, String>(0)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .any(|c| canon.get(&c) == Some(&calendar_id));
        if linked {
            return Ok(());
        }
        let row_uid = uuid::Uuid::now_v7().to_string();
        let tx = self.conn.transaction()?;
        let hlc = self.stamper.next(now);
        let device = self.stamper.device();
        tx.execute(
            "INSERT INTO event_notes
               (calendar_id, uid, instance, document_id, row_uid, origin_device, hlc)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                calendar_id,
                uid,
                instance,
                document_id,
                row_uid,
                device,
                hlc
            ],
        )?;
        log_change(&tx, device, ChangeKind::EventNote, &row_uid, 1, hlc)?;
        tx.commit()?;
        Ok(())
    }

    /// Die anderen zählenden Notizen derselben Termine wie `document_id`, in der Reihenfolge
    /// `(hlc, origin_device, row_uid)` (für den Hinweis „Zu diesem Termin gibt es 2 Notizen“).
    pub fn event_note_siblings(&self, document_id: &str) -> Result<Vec<String>> {
        let notes = live_notes(&self.conn)?;
        let events: Vec<&(String, String, i64)> = notes
            .iter()
            .filter(|n| n.document_id == document_id)
            .map(|n| &n.event)
            .collect();
        let mut out: Vec<String> = Vec::new();
        for n in &notes {
            if n.document_id != document_id
                && events.contains(&&n.event)
                && !out.contains(&n.document_id)
            {
                out.push(n.document_id.clone());
            }
        }
        Ok(out)
    }
}

impl From<&EventInstance> for CalendarEvent {
    fn from(e: &EventInstance) -> Self {
        CalendarEvent {
            calendar_id: String::new(),
            calendar_name: String::new(),
            uid: e.uid.clone(),
            instance: e.instance,
            start_at: e.start_at,
            end_at: e.end_at,
            all_day: e.all_day,
            tz: e.tz.clone(),
            summary: e.summary.clone(),
            location: e.location.clone(),
            description: e.description.clone(),
            attendees: e.attendees.clone(),
            note_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ical;

    const T0: i64 = 1_800_000_000_000;

    fn parsed(events: &[(&str, i64, i64)]) -> Parsed {
        Parsed {
            events: events
                .iter()
                .map(|(uid, instance, start)| EventInstance {
                    uid: uid.to_string(),
                    instance: *instance,
                    start_at: *start,
                    end_at: start + 3_600_000,
                    all_day: false,
                    tz: "Europe/Berlin".into(),
                    summary: format!("Termin {uid}"),
                    location: String::new(),
                    description: String::new(),
                    attendees: vec![Attendee {
                        name: "Anna Berger".into(),
                        email: "anna@example.org".into(),
                    }],
                })
                .collect(),
            warnings: vec!["Hinweis".into()],
        }
    }

    #[test]
    fn urls_are_checked_and_webcal_becomes_https() {
        assert_eq!(
            normalize_url(" webcal://example.org/a.ics ").unwrap(),
            "https://example.org/a.ics"
        );
        assert_eq!(
            normalize_url("HTTPS://Example.org/x?token=A").unwrap(),
            "HTTPS://Example.org/x?token=A"
        );
        for bad in [
            "",
            "example.org/a.ics",
            "ftp://x/a.ics",
            "file:///etc/passwd",
            "https://",
        ] {
            assert!(normalize_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn stores_replaces_and_queries_events_and_links_notes() {
        let mut s = Store::open_in_memory().unwrap();
        let c = s
            .add_calendar("  ", "webcal://example.org/a.ics", T0)
            .unwrap();
        assert_eq!(c.name, "Kalender");
        assert_eq!(c.url, "https://example.org/a.ics");
        assert_eq!(c.fetched_at, None);

        s.store_calendar_events(
            &c.id,
            &parsed(&[("a", 0, T0), ("b", T0 + 86_400_000, T0 + 86_400_000)]),
            T0,
        )
        .unwrap();
        let c2 = s.calendar(&c.id).unwrap();
        assert_eq!(
            (c2.events, c2.fetched_at, c2.warnings.len()),
            (2, Some(T0), 1)
        );

        let all = s.calendar_events(T0 - 1, T0 + 2 * 86_400_000).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].calendar_name, "Kalender");
        assert_eq!(all[0].attendees[0].email, "anna@example.org");
        // Fenster: endet genau am Beginn → nicht drin; beginnt im Fenster → drin.
        assert!(s
            .calendar_events(T0 + 3_600_000, T0 + 7_200_000)
            .unwrap()
            .is_empty());
        assert_eq!(s.calendar_events(T0 + 1, T0 + 2).unwrap().len(), 1);

        // Notiz zum Termin; im Papierkorb zählt sie nicht.
        let doc = s.create_document(T0, "Europe/Berlin", Some(T0)).unwrap();
        s.link_event_note(&c.id, "a", 0, &doc.id, T0).unwrap();
        assert_eq!(
            s.calendar_events(T0, T0 + 1).unwrap()[0].note_id.as_deref(),
            Some(doc.id.as_str())
        );
        s.trash(&doc.id, T0).unwrap();
        assert_eq!(s.calendar_events(T0, T0 + 1).unwrap()[0].note_id, None);
        assert!(s.link_event_note(&c.id, "a", 0, "fehlt", T0).is_err());

        // Neuer Abruf ersetzt alles; ein Fehler lässt die Termine stehen.
        s.store_calendar_events(&c.id, &parsed(&[("c", 0, T0)]), T0 + 5)
            .unwrap();
        let uids: Vec<String> = s
            .calendar_events(0, i64::MAX)
            .unwrap()
            .into_iter()
            .map(|e| e.uid)
            .collect();
        assert_eq!(uids, ["c"]);
        s.set_calendar_error(&c.id, "Zeitüberschreitung").unwrap();
        let c3 = s.calendar(&c.id).unwrap();
        assert_eq!((c3.error.as_str(), c3.events), ("Zeitüberschreitung", 1));
        s.store_calendar_events(&c.id, &parsed(&[]), T0 + 6)
            .unwrap();
        assert_eq!(s.calendar(&c.id).unwrap().error, "");

        s.rename_calendar(&c.id, "Arbeit", T0).unwrap();
        assert!(s.rename_calendar(&c.id, " ", T0).is_err());
        s.remove_calendar(&c.id, T0).unwrap();
        assert!(s.calendars().unwrap().is_empty());
        // Entfernt während eines Abrufs: Speichern tut nichts.
        s.store_calendar_events(&c.id, &parsed(&[("x", 0, T0)]), T0)
            .unwrap();
        assert!(s.calendar_events(0, i64::MAX).unwrap().is_empty());
    }

    #[test]
    fn parsed_ics_round_trips_through_the_store() {
        let mut s = Store::open_in_memory().unwrap();
        let c = s
            .add_calendar("Arbeit", "https://example.org/a.ics", T0)
            .unwrap();
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x\r\nDTSTART:20270115T090000Z\r\nDTEND:20270115T100000Z\r\nSUMMARY:Planung\r\nATTENDEE;CN=Sepp:mailto:sepp@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let p = ical::parse(text, T0, T0 + 400 * 86_400_000, &jiff::tz::TimeZone::UTC);
        s.store_calendar_events(&c.id, &p, T0).unwrap();
        let e = &s.calendar_events(T0, T0 + 400 * 86_400_000).unwrap()[0];
        assert_eq!(
            CalendarEvent {
                calendar_id: c.id.clone(),
                calendar_name: "Arbeit".into(),
                ..CalendarEvent::from(&p.events[0])
            },
            *e
        );
    }
}
