//! Backups in der Desktop-App (F21): Standardordner, stündliche Prüfung im Hintergrund und die
//! Befehle für die Einstellungen. Die eigentliche Arbeit macht `weile_core::backup`.
//!
//! Der Zielordner wird wie beim Export nur über den nativen Ordnerdialog gewählt; `set_setting`
//! lehnt den Schlüssel ab (siehe `is_protected` in lib.rs).

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use weile_core::tr;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use weile_core::backup::{self, BackupInfo, Reason};
use weile_core::Store;

/// Wie oft geprüft wird, ob die tägliche Sicherung fällig ist (die App läuft oft tagelang).
const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);

/// Meldungen, die die Oberfläche beim Start bzw. nach einem Fehler zeigt.
#[derive(Default)]
pub struct State {
    pub warnings: Mutex<Vec<String>>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "BackupStatus"))]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub dir: String,
    pub is_default: bool,
    /// Neueste zuerst.
    pub backups: Vec<BackupInfo>,
    pub warnings: Vec<String>,
    /// Zweiter Sicherungsort; `None`, wenn keiner eingerichtet ist.
    pub second: Option<weile_core::second::SecondStatus>,
}

/// Standardordner: `backups/` neben der Datenbank.
/// Standardordner: `backups/` in der Bibliothek.
pub fn default_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    Ok(crate::library::dir(app).join("backups"))
}

pub fn status<R: Runtime>(app: &AppHandle<R>, store: &Store) -> Result<Status, String> {
    let default = default_dir(app)?;
    let dir = store.backup_dir(&default);
    Ok(Status {
        is_default: dir == default,
        backups: backup::list(&dir).map_err(|e| e.to_string())?,
        dir: dir.display().to_string(),
        warnings: app
            .state::<State>()
            .warnings
            .lock()
            .map(|w| w.clone())
            .unwrap_or_default(),
        second: crate::second_backup::status(app, store),
    })
}

pub fn add_warning<R: Runtime>(app: &AppHandle<R>, text: String) {
    eprintln!("weile: {text}");
    if let Ok(mut w) = app.state::<State>().warnings.lock() {
        // Dieselbe Meldung (z. B. stündlich derselbe Fehler) nur einmal.
        if !w.contains(&text) {
            w.push(text);
        }
    }
    let _ = app.emit("backup-warning", ());
}

pub fn clear_warnings<R: Runtime>(app: &AppHandle<R>) {
    if let Ok(mut w) = app.state::<State>().warnings.lock() {
        w.clear();
    }
}

pub fn backup_now<R: Runtime>(
    app: &AppHandle<R>,
    store: &Store,
    now: i64,
) -> Result<Status, String> {
    store
        .backup_now(&default_dir(app)?, Reason::Manual, now)
        .map_err(|e| e.to_string())?;
    status(app, store)
}

/// Ist die Sicherung eine andere Bibliothek als die offene (etwa die von vor einem Beitritt)? Es zählt
/// ihre Kennung; ältere Sicherungen haben keine und gehören zur offenen.
pub fn is_other_library(
    store: &Store,
    default_dir: &Path,
    file_name: &str,
) -> Result<bool, String> {
    let dir = store.backup_dir(default_dir);
    let path = backup::path_of(&dir, file_name).map_err(|e| e.to_string())?;
    let own = store.library_id().map_err(|e| e.to_string())?;
    Ok(backup::library_id_of(&path).is_some_and(|id| Some(id) != own))
}

pub fn restore<R: Runtime>(
    app: &AppHandle<R>,
    store: &mut Store,
    file_name: &str,
    now: i64,
) -> Result<(), String> {
    // Danach arbeitet die Bibliothek mit einer neuen Gerätekennung (R23).
    store
        .restore_backup(
            &default_dir(app)?,
            &crate::library::config_dir(app),
            file_name,
            now,
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Speichert den gewählten Ordner (`None` = zurück zum Standard).
pub fn set_dir(store: &mut Store, dir: Option<&Path>) -> Result<(), String> {
    let value = match dir {
        Some(d) => Value::String(
            d.to_str()
                .ok_or_else(|| {
                    tr!(
                        "Ordnername ist kein gültiges UTF-8: {}",
                        "Folder name is not valid UTF-8: {}",
                        d.display()
                    )
                })?
                .to_string(),
        ),
        None => Value::String(String::new()),
    };
    store
        .set_setting(backup::DIR_SETTING, &value)
        .map_err(|e| e.to_string())
}

/// Prüft stündlich, ob die tägliche Sicherung fällig ist, und frischt dabei bei Bedarf die Statistiken des
/// Abfrageplaners auf (die App läuft oft wochenlang im Hintergrund; beim Öffnen allein veralten sie).
pub fn start<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(CHECK_EVERY);
        let Ok(default) = default_dir(&app) else {
            continue;
        };
        let result = {
            let db = app.state::<crate::SharedStore>();
            let Ok(store) = db.lock() else { continue };
            store.optimize();
            let result = store.daily_backup(&default, crate::now());
            if !matches!(result, Ok(None)) {
                crate::library::record(&app, &store);
            }
            result
        };
        crate::second_backup::kick(&app);
        if let Err(e) = result {
            add_warning(
                &app,
                tr!(
                    "Tägliches Backup fehlgeschlagen: {e}",
                    "Daily backup failed: {e}"
                ),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Es zählt die Kennung in der Sicherung, nicht der Anlass im Namen.
    #[test]
    fn other_library_is_known_by_its_id() {
        let dir = std::env::temp_dir().join(format!("weile-backups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (mut own, mut other) = (
            Store::open_in_memory().unwrap(),
            Store::open_in_memory().unwrap(),
        );
        let old = Store::open_in_memory().unwrap();
        own.ensure_library_id().unwrap();
        other.ensure_library_id().unwrap();
        let check = |from: &Store, reason, at, expected| {
            let b = from.backup_now(&dir, reason, at).unwrap();
            let got = is_other_library(&own, &dir, &b.file_name).unwrap();
            assert_eq!(got, expected, "{}", b.file_name);
        };
        check(&own, Reason::BeforeSync, 1_000, false);
        check(&other, Reason::Daily, 2_000, true);
        check(&other, Reason::BeforeSync, 3_000, true);
        check(&old, Reason::Manual, 4_000, false);
        assert!(is_other_library(&own, &dir, "../fremd.db").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
