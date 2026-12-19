//! Kalender-Abos: Abos verwalten, abgerufene Termine speichern und abfragen.
//!
//! Den Abruf über das Netz macht die App (`src-tauri/src/calendar.rs`); hier liegt nur, was sich
//! ohne Netz prüfen lässt. Ein Abruf ersetzt alle Termine eines Kalenders auf einmal, damit
//! gelöschte und verschobene Termine nicht stehen bleiben.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::ical::{Attendee, EventInstance, Parsed};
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

impl Store {
    /// Legt ein Abo an (ohne Abruf). Der Name darf leer sein („Kalender“).
    pub fn add_calendar(&mut self, name: &str, url: &str, now: i64) -> Result<Calendar> {
        let url = normalize_url(url)?;
        let name = match name.trim() {
            "" => tr!("Kalender", "Calendar"),
            n => n.to_string(),
        };
        let id = uuid::Uuid::now_v7().to_string();
        self.conn.execute(
            "INSERT INTO calendars (id, name, url, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, name, url, now],
        )?;
        self.calendar(&id)
    }

    pub fn calendar(&self, id: &str) -> Result<Calendar> {
        self.calendars()?
            .into_iter()
            .find(|c| c.id == id)
            .ok_or_else(|| Error::NotFound(tr!("Kalender {}", "calendar {}", id)))
    }

    /// Alle Abos, in der Reihenfolge des Anlegens.
    pub fn calendars(&self) -> Result<Vec<Calendar>> {
        let mut stmt = self.conn.prepare(
            "SELECT c.id, c.name, c.url, c.created_at, c.fetched_at, c.error, c.warnings,
                    (SELECT COUNT(*) FROM calendar_events e WHERE e.calendar_id = c.id)
             FROM calendars c ORDER BY c.created_at, c.id",
        )?;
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

    pub fn rename_calendar(&mut self, id: &str, name: &str) -> Result<Calendar> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid(tr!("Name fehlt", "Name missing")));
        }
        self.conn.execute(
            "UPDATE calendars SET name = ?2 WHERE id = ?1",
            params![id, name],
        )?;
        self.calendar(id)
    }

    /// Entfernt das Abo mit seinen Terminen. Angelegte Notizen bleiben.
    pub fn remove_calendar(&mut self, id: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM event_notes WHERE calendar_id = ?1", [id])?;
        tx.execute("DELETE FROM calendars WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Ersetzt die Termine eines Kalenders durch das Ergebnis eines Abrufs.
    pub fn store_calendar_events(&mut self, id: &str, parsed: &Parsed, now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        let exists: Option<i64> = tx
            .query_row("SELECT 1 FROM calendars WHERE id = ?1", [id], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            // Während des Abrufs entfernt: nichts speichern.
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

    /// Termine, die `[from, to)` berühren, nach Beginn.
    pub fn calendar_events(&self, from: i64, to: i64) -> Result<Vec<CalendarEvent>> {
        let mut stmt = self.conn.prepare(
            "SELECT e.calendar_id, c.name, e.uid, e.instance, e.start_at, e.end_at, e.all_day, e.tz,
                    e.summary, e.location, e.description, e.attendees,
                    (SELECT n.document_id FROM event_notes n JOIN documents d ON d.id = n.document_id
                      WHERE n.calendar_id = e.calendar_id AND n.uid = e.uid
                        AND n.instance = e.instance AND d.deleted_at IS NULL)
             FROM calendar_events e JOIN calendars c ON c.id = e.calendar_id
             WHERE e.start_at < ?2 AND (e.end_at > ?1 OR (e.end_at = e.start_at AND e.start_at >= ?1))
             ORDER BY e.start_at, e.summary, e.uid",
        )?;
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
                note_id: r.get(12)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Verbindet eine (gerade angelegte) Notiz mit einem Termin.
    pub fn link_event_note(
        &mut self,
        calendar_id: &str,
        uid: &str,
        instance: i64,
        document_id: &str,
    ) -> Result<()> {
        self.get_meta(document_id)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO event_notes (calendar_id, uid, instance, document_id)
             VALUES (?1, ?2, ?3, ?4)",
            params![calendar_id, uid, instance, document_id],
        )?;
        Ok(())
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
        s.link_event_note(&c.id, "a", 0, &doc.id).unwrap();
        assert_eq!(
            s.calendar_events(T0, T0 + 1).unwrap()[0].note_id.as_deref(),
            Some(doc.id.as_str())
        );
        s.trash(&doc.id, T0).unwrap();
        assert_eq!(s.calendar_events(T0, T0 + 1).unwrap()[0].note_id, None);
        assert!(s.link_event_note(&c.id, "a", 0, "fehlt").is_err());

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

        s.rename_calendar(&c.id, "Arbeit").unwrap();
        assert!(s.rename_calendar(&c.id, " ").is_err());
        s.remove_calendar(&c.id).unwrap();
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
