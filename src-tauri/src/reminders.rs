//! Erinnerungen an fällige Aufgaben als Systembenachrichtigung.
//!
//! Ein Hintergrund-Thread fragt alle [`TICK`] die Datenbank nach Aufgaben, deren Fälligkeit
//! erreicht ist und an die noch nicht erinnert wurde (`Store::pending_reminders`). Erinnert wird
//! zur Fälligkeit, bei ganztägigen zur eingestellten Uhrzeit des Tages. Mehrere fällige Aufgaben
//! auf einmal (z. B. nach dem Start der App) ergeben eine Sammelmeldung statt vieler einzelner.
//!
//! Jedes Gerät erinnert selbst (`weile_core::reminders`). Damit es nicht an etwas erinnert, das auf einem anderen
//! inzwischen erledigt ist, wartet es nach dem Start und nach dem Ruhezustand kurz auf den Abgleich ([`Catchup`]).
//!
//! Das wirkt nur, solange die App läuft (auch versteckt im Hintergrund). Ein Klick auf die
//! Meldung holt das Fenster nach vorn und öffnet die Aufgabenansicht.

use std::time::{Duration, SystemTime, UNIX_EPOCH};
use weile_core::tr;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_notification::NotificationExt;
use weile_core::reminders::{parse_time, DEFAULT_ALL_DAY_TIME, SETTING, TIME_SETTING};
use weile_core::{blocks::truncate, Store, Task};

use crate::sync::SyncStatus;

/// Frontend soll die Aufgabenansicht öffnen (Klick auf eine Meldung).
pub const EVENT_OPEN_TASKS: &str = "open-tasks";
pub const TICK: Duration = Duration::from_secs(30);
/// Höchstens so lange wartet eine Erinnerung auf den Abgleich …
const CATCHUP_LIMIT_MS: i64 = 30_000;
/// … und so oft wird dabei nachgesehen.
const CATCHUP_STEP: Duration = Duration::from_secs(3);
/// Liegt die letzte Prüfung länger zurück, hat der Rechner geschlafen.
const ASLEEP_MS: i64 = 3 * TICK.as_millis() as i64;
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
            all_day_time: DEFAULT_ALL_DAY_TIME.into(),
        }
    }
}

pub fn load(store: &Store) -> Settings {
    let enabled = store.get_setting(SETTING).ok().flatten();
    let time = store.shared_setting(TIME_SETTING).ok().flatten();
    let default = Settings::default();
    Settings {
        enabled: enabled
            .and_then(|v| v["enabled"].as_bool())
            .unwrap_or(default.enabled),
        all_day_time: time
            .and_then(|v| v.as_str().map(str::to_string))
            .filter(|t| parse_time(t).is_some())
            .unwrap_or(default.all_day_time),
    }
}

/// Speichert an/aus für dieses Gerät und die Uhrzeit für alle. Die Uhrzeit nur, wenn sie sich
/// ändert: Wer an- oder ausschaltet, soll keine verdrängen, die gerade vom anderen Gerät unterwegs
/// ist.
fn save(store: &mut Store, settings: &Settings, now: i64) -> Result<Settings, String> {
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
    if clean.all_day_time != load(store).all_day_time {
        store
            .set_shared_setting(TIME_SETTING, &json!(clean.all_day_time), now)
            .map_err(|e| e.to_string())?;
    }
    store
        .set_setting(SETTING, &json!({"enabled": clean.enabled}))
        .map_err(|e| e.to_string())?;
    Ok(clean)
}

/// Ändert nur, was angegeben ist; das Übrige bleibt, wie es gespeichert ist. Die offenen
/// Einstellungen zeigen vielleicht noch eine Uhrzeit, die ein anderes Gerät inzwischen geändert hat.
pub fn change(
    store: &mut Store,
    enabled: Option<bool>,
    all_day_time: Option<&str>,
    now: i64,
) -> Result<Settings, String> {
    let current = load(store);
    let next = Settings {
        enabled: enabled.unwrap_or(current.enabled),
        all_day_time: all_day_time.map_or(current.all_day_time, str::to_string),
    };
    save(store, &next, now)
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
        store.mark_reminded(&tasks).map_err(|e| e.to_string())?;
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

/// Wartet nach dem Start und nach dem Ruhezustand, bis ein anderes Gerät seine Änderungen geschickt hat.
#[derive(Default)]
struct Catchup {
    since: i64,
    last: i64,
}

impl Catchup {
    /// Soll die Prüfung um `at` noch warten? `sync`: `None` ohne Abgleich.
    fn waits(&mut self, at: i64, sync: Option<&SyncStatus>) -> bool {
        // Oder die Uhr ging vor und wurde zurückgestellt.
        if at < self.since || at - self.last > ASLEEP_MS {
            self.since = at;
        }
        self.last = at;
        let Some(sync) = sync.filter(|s| s.available && s.enabled && !s.paused) else {
            return false;
        };
        let current = |last: Option<i64>| last.is_some_and(|l| l >= self.since);
        let behind = !sync.peers.is_empty()
            && !sync
                .peers
                .iter()
                .any(|p| p.connected && current(p.last_sync));
        behind && at - self.since < CATCHUP_LIMIT_MS
    }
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
    std::thread::spawn(move || {
        let mut catchup = Catchup::default();
        loop {
            let at = now();
            let sync = handle.try_state::<crate::sync::State>().map(|m| m.status());
            if catchup.waits(at, sync.as_ref()) {
                std::thread::sleep(CATCHUP_STEP);
                continue;
            }
            if let Err(e) = tick(&handle, at) {
                eprintln!("weile: Erinnerung: {e}");
            }
            std::thread::sleep(TICK);
        }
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
    fn waits_for_other_devices_after_start_and_sleep() {
        const S: i64 = 1_000;
        const T: i64 = 1_796_000_000_000;
        let peer = |connected, last_sync| crate::sync::SyncPeerView {
            connected,
            last_sync,
            ..Default::default()
        };
        let status = |peers| SyncStatus {
            available: true,
            enabled: true,
            peers,
            ..SyncStatus::default()
        };
        let away = status(vec![peer(false, Some(T - S))]);
        let mut c = Catchup::default();
        assert!(c.waits(T, Some(&away)));
        assert!(c.waits(T + 27 * S, Some(&away)));
        assert!(!c.waits(T + 30 * S, Some(&away)), "nicht für immer");
        assert!(!c.waits(T + 60 * S, Some(&away)));
        // Verbunden, aber noch nicht abgeglichen; ein Gerät genügt.
        let mut c = Catchup::default();
        assert!(c.waits(T, Some(&status(vec![peer(true, Some(T - S))]))));
        let one = status(vec![peer(false, None), peer(true, Some(T + S))]);
        assert!(!c.waits(T + 3 * S, Some(&one)));
        // Nach dem Ruhezustand wieder.
        assert!(c.waits(T + 8 * 3600 * S, Some(&one)));
        // Die Uhr ging beim Start eine Stunde vor und wurde dann berichtigt: Ab da gilt sie.
        let mut c = Catchup::default();
        assert!(c.waits(T + 3600 * S, Some(&away)));
        assert!(c.waits(T, Some(&away)));
        assert!(c.waits(T + 27 * S, Some(&away)));
        assert!(!c.waits(T + 30 * S, Some(&away)));
        let mut c = Catchup::default();
        assert!(c.waits(T + 3600 * S, Some(&away)));
        assert!(c.waits(T, Some(&away)));
        assert!(!c.waits(T + 3 * S, Some(&one)), "abgeglichen");
        // Ohne Abgleich, ohne Geräte und angehalten sofort.
        let paused = SyncStatus {
            paused: true,
            ..away.clone()
        };
        let prod = SyncStatus {
            available: false,
            ..away.clone()
        };
        for sync in [None, Some(&status(vec![])), Some(&paused), Some(&prod)] {
            assert!(!Catchup::default().waits(T, sync));
        }
    }

    #[test]
    fn settings_default_roundtrip_and_validation() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(load(&store), Settings::default());
        // Nur an/aus geändert: Die Uhrzeit bleibt ungeschrieben.
        let off = Settings {
            enabled: false,
            ..Settings::default()
        };
        save(&mut store, &off, 1).unwrap();
        assert_eq!(load(&store), off);
        assert_eq!(store.shared_setting(TIME_SETTING).unwrap(), None);
        let saved = save(
            &mut store,
            &Settings {
                enabled: false,
                all_day_time: "7:5".into(),
            },
            2,
        )
        .unwrap();
        assert_eq!(saved.all_day_time, "07:05");
        assert_eq!(load(&store), saved);
        // Getrennt gespeichert: an/aus hier, die Uhrzeit für alle Geräte.
        let own = store.get_setting(SETTING).unwrap();
        assert_eq!(own, Some(json!({"enabled": false})));
        let time = store.shared_setting(TIME_SETTING).unwrap();
        assert_eq!(time, Some(json!("07:05")));
        assert!(save(
            &mut store,
            &Settings {
                enabled: true,
                all_day_time: "25:00".into()
            },
            3
        )
        .is_err());
        assert_eq!(load(&store), saved, "ungültiges wird nicht gespeichert");
        // Kaputter Wert in der DB → Standard, je für sich.
        store
            .set_shared_setting(TIME_SETTING, &json!("x"), 4)
            .unwrap();
        assert_eq!(load(&store), off);
        store.set_setting(SETTING, &json!({"enabled": 1})).unwrap();
        assert_eq!(load(&store), Settings::default());
    }

    /// Zwei Geräte derselben Bibliothek.
    fn pair() -> [Store; 2] {
        ["dev-a", "dev-b"].map(|d| {
            let mut s = Store::open_in_memory().unwrap().with_device(d).unwrap();
            let library = json!("bibliothek");
            s.set_setting(weile_core::LIBRARY_ID_SETTING, &library)
                .unwrap();
            s
        })
    }

    fn sync(from: &Store, to: &mut Store) {
        let known = to.version_vector().unwrap();
        let changes = from.export_changes(&known, usize::MAX).unwrap();
        to.import_changes(&changes, 100).unwrap();
    }

    fn settings(enabled: bool, time: &str) -> Settings {
        Settings {
            enabled,
            all_day_time: time.into(),
        }
    }

    #[test]
    fn time_is_shared_and_switch_is_not() {
        let [mut a, mut b] = pair();
        change(&mut a, Some(false), Some("07:30"), 1).unwrap();
        sync(&a, &mut b);
        assert_eq!(load(&a), settings(false, "07:30"));
        assert_eq!(load(&b), settings(true, "07:30"));
        change(&mut b, None, Some("08:00"), 2).unwrap();
        sync(&b, &mut a);
        assert_eq!(load(&a), settings(false, "08:00"));
    }

    #[test]
    fn switching_off_does_not_touch_the_time() {
        let [mut a, mut b] = pair();
        // Die offenen Einstellungen auf B zeigen noch 09:00, inzwischen kam 07:30 von A.
        change(&mut a, None, Some("07:30"), 1).unwrap();
        sync(&a, &mut b);
        let logged = b.version_vector().unwrap();
        let shown = change(&mut b, Some(false), None, 2).unwrap();
        assert_eq!(shown, settings(false, "07:30"));
        assert_eq!(load(&b), shown);
        // Nichts zu übertragen: Auch eine spätere Uhrzeit von A, die noch unterwegs ist, gilt.
        assert_eq!(b.version_vector().unwrap(), logged);
        // Ebenso schaltet das Ändern der Uhrzeit nichts ein.
        let shown = change(&mut b, None, Some("10:00"), 3).unwrap();
        assert_eq!(shown, settings(false, "10:00"));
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
