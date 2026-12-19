//! Erinnerungen an fällige Aufgaben als Systembenachrichtigung.
//!
//! Ein Hintergrund-Thread fragt alle [`TICK`] die Datenbank nach Aufgaben, deren Fälligkeit
//! erreicht ist und an die noch nicht erinnert wurde (`Store::pending_reminders`). Erinnert wird
//! zur Fälligkeit, bei ganztägigen zur eingestellten Uhrzeit des Tages. Mehrere fällige Aufgaben
//! auf einmal (z. B. nach dem Start der App) ergeben eine Sammelmeldung statt vieler einzelner.
//!
//! Das wirkt nur, solange die App läuft (auch versteckt im Hintergrund). Ein Klick auf die
//! Meldung holt das Fenster nach vorn und öffnet die Aufgabenansicht.

use std::time::{Duration, SystemTime, UNIX_EPOCH};
use weile_core::tr;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_notification::NotificationExt;
use weile_core::{blocks::truncate, Store, Task};

pub const SETTING: &str = "reminders";
/// Frontend soll die Aufgabenansicht öffnen (Klick auf eine Meldung).
pub const EVENT_OPEN_TASKS: &str = "open-tasks";
pub const TICK: Duration = Duration::from_secs(30);
/// So viele Aufgaben nennt eine Sammelmeldung einzeln.
const LISTED: usize = 3;
const TEXT_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ReminderSettings"))]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub enabled: bool,
    /// Uhrzeit für ganztägige Fälligkeiten, `HH:MM`.
    pub all_day_time: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            all_day_time: "09:00".into(),
        }
    }
}

/// `HH:MM` → Millisekunden nach Tagesbeginn; `None` bei ungültiger Angabe.
pub fn parse_time(s: &str) -> Option<i64> {
    let (hs, ms) = s.trim().split_once(':')?;
    let digits = |p: &str| (1..=2).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    if !digits(hs) || !digits(ms) {
        return None;
    }
    let (h, m): (i64, i64) = (hs.parse().ok()?, ms.parse().ok()?);
    (h < 24 && m < 60).then_some((h * 60 + m) * 60_000)
}

pub fn load(store: &Store) -> Settings {
    store
        .get_setting(SETTING)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value::<Settings>(v).ok())
        .filter(|s| parse_time(&s.all_day_time).is_some())
        .unwrap_or_default()
}

pub fn save(store: &mut Store, settings: &Settings) -> Result<Settings, String> {
    let ms = parse_time(&settings.all_day_time).ok_or_else(|| {
        tr!(
            "Ungültige Uhrzeit: {}",
            "Invalid time: {}",
            settings.all_day_time
        )
    })?;
    let clean = Settings {
        enabled: settings.enabled,
        all_day_time: format!("{:02}:{:02}", ms / 3_600_000, ms / 60_000 % 60),
    };
    let value = serde_json::to_value(&clean).map_err(|e| e.to_string())?;
    store
        .set_setting(SETTING, &value)
        .map_err(|e| e.to_string())?;
    Ok(clean)
}

fn label(t: &Task) -> String {
    if t.text.is_empty() {
        tr!("(leere Aufgabe)", "(empty task)")
    } else {
        truncate(&t.text, TEXT_CHARS)
    }
}

fn document_label(t: &Task) -> String {
    let d = &t.document;
    if !d.title.is_empty() {
        truncate(&d.title, TEXT_CHARS)
    } else if !d.snippet.is_empty() {
        truncate(&d.snippet, TEXT_CHARS)
    } else {
        tr!("Dokument ohne Titel", "Untitled document")
    }
}

/// Titel und Text der Meldung; `None` ohne Aufgaben.
pub fn compose(tasks: &[Task]) -> Option<(String, String)> {
    match tasks {
        [] => None,
        [t] => Some((
            tr!("Fällig: {}", "Due: {}", label(t)),
            tr!("in „{}“", "in “{}”", document_label(t)),
        )),
        _ => {
            let mut lines: Vec<String> = tasks
                .iter()
                .take(LISTED)
                .map(|t| format!("• {}", label(t)))
                .collect();
            if tasks.len() > LISTED {
                lines.push(tr!(
                    "… und {} weitere",
                    "… and {} more",
                    tasks.len() - LISTED
                ));
            }
            Some((
                tr!("{} Aufgaben fällig", "{} tasks due", tasks.len()),
                lines.join("\n"),
            ))
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Einmal prüfen und ggf. eine Meldung zeigen. Erinnerungen werden vor dem Zeigen als erledigt
/// gemerkt: Lieber eine verlorene Meldung als dieselbe alle 30 Sekunden.
pub fn tick<R: Runtime>(app: &AppHandle<R>, at: i64) -> Result<(), String> {
    let tasks = {
        let db = app.state::<crate::SharedStore>();
        let mut store = db
            .lock()
            .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))?;
        let settings = load(&store);
        if !settings.enabled {
            return Ok(());
        }
        let offset = parse_time(&settings.all_day_time).unwrap_or_default();
        let tasks = store
            .pending_reminders(at, offset)
            .map_err(|e| e.to_string())?;
        store.mark_reminded(&tasks, at).map_err(|e| e.to_string())?;
        tasks
    };
    if let Some((title, body)) = compose(&tasks) {
        show(app, &title, &body)?;
    }
    Ok(())
}

pub fn show<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str) -> Result<(), String> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| {
            tr!(
                "Benachrichtigung nicht gezeigt: {e}",
                "Notification not shown: {e}"
            )
        })
}

/// Startet den Zeitgeber und meldet Klicks auf Meldungen an das Frontend.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    let _ = app.notification().on_action(move |action| {
        if action.action_id() == "tap" {
            crate::background::show_main(&handle);
            let _ = handle.emit(EVENT_OPEN_TASKS, ());
        }
    });
    let handle = app.clone();
    std::thread::spawn(move || loop {
        if let Err(e) = tick(&handle, now()) {
            eprintln!("weile: Erinnerung: {e}");
        }
        std::thread::sleep(TICK);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use weile_core::DocumentMeta;

    fn task(text: &str, title: &str) -> Task {
        Task {
            document_id: "d".into(),
            block_id: text.into(),
            text: text.into(),
            checked: false,
            checked_at: None,
            due_at: Some(1),
            due_all_day: true,
            status: weile_core::TaskStatus::Open,
            document: DocumentMeta {
                id: "d".into(),
                title: title.into(),
                anchor_at: 0,
                anchor_tz: "UTC".into(),
                snippet: "Textanfang".into(),
                tags: vec![],
                created_at: 0,
                updated_at: 0,
                deleted_at: None,
                open_tasks: 1,
                next_due_at: Some(1),
                next_due_all_day: true,
                kind: weile_core::DocumentKind::Note,
                agent_created: false,
                agent_changed_at: None,
            },
        }
    }

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("09:00"), Some(9 * 3_600_000));
        assert_eq!(parse_time(" 7:5 "), Some((7 * 60 + 5) * 60_000));
        assert_eq!(parse_time("23:59"), Some((23 * 60 + 59) * 60_000));
        for bad in ["24:00", "12:60", "9", "", "a:b", "-1:00", "12:005"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }

    #[test]
    fn settings_default_roundtrip_and_validation() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(load(&store), Settings::default());
        let saved = save(
            &mut store,
            &Settings {
                enabled: false,
                all_day_time: "7:5".into(),
            },
        )
        .unwrap();
        assert_eq!(saved.all_day_time, "07:05");
        assert_eq!(load(&store), saved);
        assert!(save(
            &mut store,
            &Settings {
                enabled: true,
                all_day_time: "25:00".into()
            }
        )
        .is_err());
        assert_eq!(load(&store), saved, "ungültiges wird nicht gespeichert");
        // Kaputter Wert in der DB → Standard.
        store
            .set_setting(
                SETTING,
                &serde_json::json!({"enabled": true, "allDayTime": "x"}),
            )
            .unwrap();
        assert_eq!(load(&store), Settings::default());
    }

    #[test]
    fn composes_single_and_summary() {
        assert_eq!(compose(&[]), None);
        assert_eq!(
            compose(&[task("Preise besorgen", "Wattturnier")]),
            Some(("Fällig: Preise besorgen".into(), "in „Wattturnier“".into()))
        );
        assert_eq!(compose(&[task("", "")]).unwrap().1, "in „Textanfang“");
        let many: Vec<Task> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|t| task(t, "X"))
            .collect();
        assert_eq!(
            compose(&many),
            Some((
                "5 Aufgaben fällig".into(),
                "• a\n• b\n• c\n… und 2 weitere".into()
            ))
        );
        assert_eq!(compose(&many[..2]).unwrap().1, "• a\n• b");
    }
}
