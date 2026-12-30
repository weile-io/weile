//! Kalender-Abos (ICS-URL) abrufen: beim Start, alle [`INTERVAL`] und auf Knopfdruck.
//!
//! Lesen und Speichern liegen in `weile_core::{ical, calendar}`; hier passiert nur der Abruf über
//! HTTPS (rustls mit `ring`, Zertifikate aus dem System) und der Zeitplan. Nach jedem Abruf geht
//! [`EVENT_CHANGED`] an die Oberfläche, die dann ihre Termine neu lädt.

use std::sync::OnceLock;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, Runtime};
use weile_core::calendar::{normalize_url, Calendar};
use weile_core::{ical, tr, DocumentMeta};

use crate::db::{Checked, Db, WriteDb, WriteResult};

pub const EVENT_CHANGED: &str = "calendar-changed";
pub const INTERVAL: Duration = Duration::from_secs(30 * 60);
const TIMEOUT: Duration = Duration::from_secs(30);
/// Größere Antworten werden abgelehnt (ein Jahreskalender hat selten mehr als ein paar MB).
pub const MAX_BYTES: usize = 20 * 1024 * 1024;
const DAY_MS: i64 = 86_400_000;
/// Gespeichert werden Termine von so vielen Tagen zurück bis so viele Tage voraus.
pub const PAST_DAYS: i64 = 366;
pub const FUTURE_DAYS: i64 = 183;

fn client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(TIMEOUT)
                .user_agent(concat!("Weile/", env!("CARGO_PKG_VERSION")))
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Lädt die Kalenderdatei (höchstens [`MAX_BYTES`]) und prüft, dass es eine ist.
pub async fn fetch(url: &str) -> Result<String, String> {
    let url = normalize_url(url).map_err(|e| e.to_string())?;
    let mut resp = client()?
        .get(&url)
        .header("Accept", "text/calendar, */*;q=0.5")
        .send()
        .await
        .map_err(|e| tr!("Abruf fehlgeschlagen: {}", "Fetch failed: {}", describe(&e)))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(tr!(
            "Der Server antwortet mit {} – Adresse oder Freigabe prüfen",
            "The server answered {} – check the address or sharing",
            status
        ));
    }
    let mut body: Vec<u8> = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| tr!("Abruf fehlgeschlagen: {}", "Fetch failed: {}", describe(&e)))?
    {
        if body.len() + chunk.len() > MAX_BYTES {
            return Err(tr!(
                "Kalender größer als {} MB",
                "Calendar larger than {} MB",
                MAX_BYTES / 1024 / 1024
            ));
        }
        body.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    if !text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .to_ascii_uppercase()
        .starts_with("BEGIN:VCALENDAR")
    {
        return Err(tr!(
            "Unter der Adresse liegt keine Kalenderdatei (iCalendar). Oft ist es eine Anmeldeseite: den privaten bzw. „geheimen“ ICS-Link des Kalenders verwenden.",
            "The address does not return a calendar file (iCalendar). Often it is a sign-in page: use the calendar's private or “secret” ICS link."
        ));
    }
    Ok(text)
}

/// Fehler von reqwest ohne die Adresse (die ein Geheimnis enthalten kann).
pub(crate) fn describe(e: &reqwest::Error) -> String {
    let kind = if e.is_timeout() {
        tr!("Zeitüberschreitung", "timeout")
    } else if e.is_connect() {
        tr!("keine Verbindung", "no connection")
    } else {
        tr!("Netzwerkfehler", "network error")
    };
    // Die Ursache (z. B. Zertifikat, DNS) ohne URL.
    let mut source = std::error::Error::source(e);
    let mut detail = String::new();
    while let Some(s) = source {
        detail = s.to_string();
        source = s.source();
    }
    if detail.is_empty() {
        kind
    } else {
        format!("{kind} ({detail})")
    }
}

fn window(now: i64) -> (i64, i64) {
    (now - PAST_DAYS * DAY_MS, now + FUTURE_DAYS * DAY_MS)
}

fn parse(text: &str, now: i64) -> ical::Parsed {
    let (from, to) = window(now);
    ical::parse(text, from, to, &jiff::tz::TimeZone::system())
}

fn store<R: Runtime>(app: &AppHandle<R>) -> crate::SharedStore {
    app.state::<crate::SharedStore>().inner().clone()
}

fn lock(db: &crate::SharedStore) -> Result<std::sync::MutexGuard<'_, weile_core::Store>, String> {
    db.lock()
        .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))
}

/// Ruft einen Kalender ab und speichert seine Termine bzw. den Fehler.
async fn refresh_one<R: Runtime>(app: &AppHandle<R>, cal: &Calendar) -> Result<(), String> {
    let db = store(app);
    match fetch(&cal.url).await {
        Ok(text) => {
            let now = crate::now();
            let parsed = parse(&text, now);
            lock(&db)?
                .store_calendar_events(&cal.id, &parsed, now)
                .map_err(|e| e.to_string())
        }
        Err(e) => {
            lock(&db)?
                .set_calendar_error(&cal.id, &e)
                .map_err(|e| e.to_string())?;
            Err(e)
        }
    }
}

/// Alle Abos nacheinander abrufen; Fehler stehen danach am jeweiligen Kalender.
pub async fn refresh_all<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<Calendar>, String> {
    let db = store(app);
    let calendars = lock(&db)?.calendars().map_err(|e| e.to_string())?;
    if calendars.is_empty() {
        return Ok(calendars);
    }
    for c in &calendars {
        let _ = refresh_one(app, c).await;
    }
    let _ = app.emit(EVENT_CHANGED, ());
    let calendars = lock(&db)?.calendars().map_err(|e| e.to_string())?;
    Ok(calendars)
}

/// Hintergrund-Abruf: sofort, dann alle [`INTERVAL`].
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        if let Err(e) = tauri::async_runtime::block_on(refresh_all(&app)) {
            eprintln!("weile: Kalender: {e}");
        }
        std::thread::sleep(INTERVAL);
    });
}

// ------------------------------------------------------------------------------ Commands

/// Prüft die Adresse durch einen Abruf und legt das Abo erst dann an.
#[tauri::command]
pub async fn add_calendar(
    app: AppHandle,
    db: WriteDb<'_>,
    name: String,
    url: String,
) -> WriteResult<Calendar> {
    let url = normalize_url(&url).map_err(|e| e.to_string())?;
    let text = fetch(&url).await?;
    let now = crate::now();
    let parsed = parse(&text, now);
    let cal = {
        let mut s = db.lock()?;
        let cal = s
            .add_calendar(&name, &url, now)
            .map_err(|e| e.to_string())?;
        s.store_calendar_events(&cal.id, &parsed, now)
            .map_err(|e| e.to_string())?;
        s.calendar(&cal.id).map_err(|e| e.to_string())?
    };
    let _ = app.emit(EVENT_CHANGED, ());
    Ok(cal)
}

#[tauri::command]
pub async fn refresh_calendars(_current: Checked, app: AppHandle) -> Result<Vec<Calendar>, String> {
    refresh_all(&app).await
}

#[tauri::command]
pub fn list_calendars(app: AppHandle) -> Result<Vec<Calendar>, String> {
    lock(&store(&app))?.calendars().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn rename_calendar(
    app: AppHandle,
    db: WriteDb,
    id: String,
    name: String,
) -> WriteResult<Calendar> {
    let cal = db
        .lock()?
        .rename_calendar(&id, &name, crate::now())
        .map_err(|e| e.to_string())?;
    let _ = app.emit(EVENT_CHANGED, ());
    Ok(cal)
}

#[tauri::command]
pub fn remove_calendar(app: AppHandle, db: WriteDb, id: String) -> WriteResult<()> {
    db.lock()?
        .remove_calendar(&id, crate::now())
        .map_err(|e| e.to_string())?;
    let _ = app.emit(EVENT_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub fn calendar_events(
    app: AppHandle,
    from: i64,
    to: i64,
) -> Result<Vec<weile_core::calendar::CalendarEvent>, String> {
    lock(&store(&app))?
        .calendar_events(from, to)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn link_event_note(
    app: AppHandle,
    db: WriteDb,
    calendar_id: String,
    uid: String,
    instance: i64,
    document_id: String,
) -> WriteResult<()> {
    db.lock()?
        .link_event_note(&calendar_id, &uid, instance, &document_id, crate::now())
        .map_err(|e| e.to_string())?;
    let _ = app.emit(EVENT_CHANGED, ());
    Ok(())
}

/// Die anderen Notizen zu den Terminen dieser Notiz (für „Zu diesem Termin gibt es 2 Notizen“). Auch für Notizfenster.
#[tauri::command(async)]
pub fn event_note_siblings(db: Db, id: String) -> Result<Vec<DocumentMeta>, String> {
    let s = db.lock()?;
    let others = s.event_note_siblings(&id).map_err(|e| e.to_string())?;
    let metas = others.iter().map(|id| s.get_meta(id));
    metas.collect::<Result<_, _>>().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetch_refuses_bad_urls_without_network() {
        let err = tauri::async_runtime::block_on(fetch("ftp://example.org/a.ics")).unwrap_err();
        assert!(err.contains("https://"), "{err}");
    }

    #[test]
    fn window_spans_a_year_back_and_half_a_year_ahead() {
        let (from, to) = window(1_000 * DAY_MS);
        assert_eq!((from, to), (634 * DAY_MS, 1_183 * DAY_MS));
    }
}
