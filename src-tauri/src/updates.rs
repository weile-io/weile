//! Automatische Updates (F25) über `tauri-plugin-updater`.
//!
//! Die App fragt beim Start (nach [`FIRST_CHECK`]) und danach alle [`CHECK_EVERY`] die
//! `latest.json` im öffentlichen Release-Repo ab (Adresse in `tauri.conf.json`,
//! `plugins.updater.endpoints`). Gibt es eine neuere Version, meldet sie das der Oberfläche
//! ([`EVENT_STATUS`]); installiert wird erst, wenn der Nutzer zustimmt. Das Plugin prüft die
//! Signatur jedes Updates gegen den öffentlichen Schlüssel (`plugins.updater.pubkey`).
//!
//! Den Schlüssel setzt erst der Release-Workflow (`.github/workflows/release.yml`) beim Bauen
//! ein. Builds ohne Schlüssel (Entwicklung, CI-Artefakte) suchen nicht nach Updates; siehe
//! [`configured`].
//!
//! Die Datenbank sichert sich selbst: Ändert eine neue Version das Schema, legt sie vorher ein
//! geprüftes Backup an (`context_core::backup`).

use std::sync::Mutex;
use std::time::Duration;

use context_core::Store;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_updater::UpdaterExt;

pub const SETTING: &str = "updates";
/// Der Stand hat sich geändert (Suche fertig, Update gefunden, Fehler); Nutzlast: [`Status`].
pub const EVENT_STATUS: &str = "update-status";
/// Fortschritt beim Laden; Nutzlast: [`Progress`].
pub const EVENT_PROGRESS: &str = "update-progress";
/// Erste Suche kurz nach dem Start, damit der Start selbst nicht warten muss.
const FIRST_CHECK: Duration = Duration::from_secs(60);
/// Die App läuft oft tagelang im Hintergrund.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Regelmäßig selbst suchen. Aus: nur auf Knopfdruck.
    pub auto_check: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { auto_check: true }
    }
}

pub fn load(store: &Store) -> Settings {
    store
        .get_setting(SETTING)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

pub fn save(store: &mut Store, settings: &Settings) -> Result<(), String> {
    let value = serde_json::to_value(settings).map_err(|e| e.to_string())?;
    store
        .set_setting(SETTING, &value)
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Available {
    pub version: String,
    /// Text des Releases, falls vorhanden.
    pub notes: Option<String>,
}

/// Was gerade läuft und was die letzte Suche ergab (nur im Speicher).
#[derive(Debug, Clone, Default)]
struct Run {
    checking: bool,
    installing: bool,
    available: Option<Available>,
    last_check: Option<i64>,
    error: Option<String>,
}

#[derive(Default)]
pub struct State(Mutex<Run>);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub current_version: String,
    /// Dieser Build kann Updates suchen (Schlüssel und Adresse eingetragen, keine Entwicklung).
    pub configured: bool,
    pub auto_check: bool,
    pub checking: bool,
    pub installing: bool,
    pub available: Option<Available>,
    /// Zeitpunkt der letzten abgeschlossenen Suche (ms seit 1970).
    pub last_check: Option<i64>,
    pub error: Option<String>,
    /// Hinweis, warum nicht gesucht wird.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

/// Ist der Updater eingerichtet? `plugin` ist `plugins.updater` aus der Konfiguration.
pub fn configured(plugin: Option<&Value>) -> bool {
    let Some(p) = plugin else { return false };
    let key = p.get("pubkey").and_then(Value::as_str).unwrap_or("");
    let endpoints = p
        .get("endpoints")
        .and_then(Value::as_array)
        .is_some_and(|e| !e.is_empty());
    !key.trim().is_empty() && endpoints
}

fn note(configured: bool, dev: bool) -> Option<String> {
    if dev {
        Some("Entwicklungsversion: Updates gibt es nur für veröffentlichte Versionen.".into())
    } else if !configured {
        Some(
            "Dieser Build ist kein Release (z. B. ein CI-Artefakt) und sucht nicht nach Updates."
                .into(),
        )
    } else {
        None
    }
}

fn is_configured<R: Runtime>(app: &AppHandle<R>) -> bool {
    !tauri::is_dev() && configured(app.config().plugins.0.get("updater"))
}

fn settings<R: Runtime>(app: &AppHandle<R>) -> Settings {
    app.try_state::<crate::SharedStore>()
        .and_then(|db| db.lock().ok().map(|s| load(&s)))
        .unwrap_or_default()
}

pub fn status<R: Runtime>(app: &AppHandle<R>) -> Status {
    let run = app
        .state::<State>()
        .0
        .lock()
        .map(|r| r.clone())
        .unwrap_or_default();
    let configured = is_configured(app);
    Status {
        current_version: app.package_info().version.to_string(),
        configured,
        auto_check: settings(app).auto_check,
        checking: run.checking,
        installing: run.installing,
        available: run.available,
        last_check: run.last_check,
        error: run.error,
        note: note(configured, tauri::is_dev()),
    }
}

fn update_run<R: Runtime>(app: &AppHandle<R>, f: impl FnOnce(&mut Run)) {
    if let Ok(mut run) = app.state::<State>().0.lock() {
        f(&mut run);
    }
    let _ = app.emit(EVENT_STATUS, status(app));
}

/// Einmal suchen. Fehler landen im Status (und werden zurückgegeben).
pub async fn check<R: Runtime>(app: &AppHandle<R>) -> Result<Status, String> {
    if !is_configured(app) {
        return Err(note(false, tauri::is_dev()).unwrap_or_default());
    }
    let busy = app
        .state::<State>()
        .0
        .lock()
        .map(|mut r| std::mem::replace(&mut r.checking, true) || r.installing)
        .unwrap_or(true);
    if busy {
        return Ok(status(app));
    }
    let _ = app.emit(EVENT_STATUS, status(app));
    let result = match app.updater() {
        Ok(updater) => updater.check().await.map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let mut failure = None;
    update_run(app, |run| {
        run.checking = false;
        run.last_check = Some(crate::now());
        match result {
            Ok(found) => {
                run.error = None;
                run.available = found.map(|u| Available {
                    version: u.version,
                    notes: u.body.filter(|b| !b.trim().is_empty()),
                });
            }
            Err(e) => {
                let text = format!("Suche nach Updates fehlgeschlagen: {e}");
                failure = Some(text.clone());
                run.error = Some(text);
            }
        }
    });
    match failure {
        Some(e) => {
            eprintln!("weile: {e}");
            Err(e)
        }
        None => Ok(status(app)),
    }
}

/// Lädt das Update, prüft die Signatur, installiert und startet neu. Das Frontend hat vorher
/// gespeichert. Unter Windows beendet der Installer die App selbst.
pub async fn install<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    if !is_configured(app) {
        return Err(note(false, tauri::is_dev()).unwrap_or_default());
    }
    let already = app
        .state::<State>()
        .0
        .lock()
        .map(|mut r| std::mem::replace(&mut r.installing, true))
        .unwrap_or(true);
    if already {
        return Err("Das Update wird bereits installiert.".into());
    }
    let _ = app.emit(EVENT_STATUS, status(app));
    let result = download_and_install(app).await;
    if let Err(e) = &result {
        let text = format!("Update nicht installiert: {e}");
        eprintln!("weile: {text}");
        update_run(app, |run| {
            run.installing = false;
            run.error = Some(text.clone());
        });
        return Err(text);
    }
    app.restart();
}

async fn download_and_install<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("Es ist kein Update mehr verfügbar.")?;
    let handle = app.clone();
    let mut downloaded: u64 = 0;
    let mut last_percent = None;
    update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                // Höchstens einmal pro Prozent melden.
                let percent = total.map(|t| downloaded * 100 / t.max(1));
                if percent.is_none() || percent != last_percent {
                    last_percent = percent;
                    let _ = handle.emit(EVENT_PROGRESS, Progress { downloaded, total });
                }
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())
}

/// Startet die regelmäßige Suche (nur in eingerichteten Builds).
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    if !is_configured(app) {
        return;
    }
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        loop {
            if settings(&handle).auto_check {
                // Fehler stehen im Status; die Oberfläche zeigt sie in den Einstellungen.
                let _ = tauri::async_runtime::block_on(check(&handle));
            }
            std::thread::sleep(CHECK_EVERY);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn configured_needs_key_and_endpoint() {
        assert!(!configured(None));
        assert!(!configured(Some(&json!({}))));
        assert!(!configured(Some(
            &json!({"pubkey": "", "endpoints": ["https://x/latest.json"]})
        )));
        assert!(!configured(Some(
            &json!({"pubkey": "  ", "endpoints": ["https://x/latest.json"]})
        )));
        assert!(!configured(Some(
            &json!({"pubkey": "abc", "endpoints": []})
        )));
        assert!(configured(Some(
            &json!({"pubkey": "abc", "endpoints": ["https://x/latest.json"]})
        )));
    }

    #[test]
    fn notes() {
        assert!(note(true, true).unwrap().contains("Entwicklungsversion"));
        assert!(note(false, false).unwrap().contains("kein Release"));
        assert_eq!(note(true, false), None);
    }

    #[test]
    fn settings_default_and_roundtrip() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(load(&store), Settings { auto_check: true });
        save(&mut store, &Settings { auto_check: false }).unwrap();
        assert_eq!(load(&store), Settings { auto_check: false });
        store.set_setting(SETTING, &json!("kaputt")).unwrap();
        assert_eq!(load(&store), Settings::default());
    }

    #[test]
    fn shipped_config_points_to_release_repo_without_key() {
        // Der Schlüssel kommt erst im Release-Workflow dazu; ohne ihn sucht ein Build nicht.
        let conf: Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let plugin = &conf["plugins"]["updater"];
        assert_eq!(plugin["pubkey"], "");
        assert_eq!(
            plugin["endpoints"][0],
            "https://github.com/pwoehrl/weile-releases/releases/latest/download/latest.json"
        );
        assert!(!configured(Some(plugin)));
        let mut released = plugin.clone();
        released["pubkey"] = json!("dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWdu");
        assert!(configured(Some(&released)));
    }
}
