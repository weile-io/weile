//! Zweiter Sicherungsort in der Desktop-App: Ordner prüfen, Abgleich im Hintergrund anstoßen,
//! Warnungen. Die eigentliche Arbeit macht `weile_core::second`.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager, Runtime};
use weile_core::second::{self, SecondStatus};
use weile_core::{tr, Store};

const DAY: i64 = 86_400_000;

/// Verhindert parallele Abgleiche und merkt sich, wann zuletzt vor Veralten gewarnt wurde.
#[derive(Default)]
pub struct State {
    running: AtomicBool,
    /// Tag (ms / DAY) der letzten Warnung „veraltet“.
    stale_warned: Mutex<Option<i64>>,
}

/// Der zweite Ordner darf weder der lokale Backup-Ordner (oder darin) noch in der Bibliothek sein:
/// Dann läge die „zweite“ Kopie wieder auf derselben Platte.
pub fn validate_second_dir(
    second: &Path,
    local_backups: &Path,
    library: &Path,
) -> Result<(), String> {
    if second.starts_with(local_backups) || second.starts_with(library) {
        return Err(tr!(
            "Der zweite Sicherungsort muss außerhalb der Bibliothek und des Backup-Ordners liegen, am besten in einem Cloud-Ordner oder auf einer anderen Platte.",
            "The second backup location must be outside the library and the backup folder, ideally in a cloud folder or on another disk."
        ));
    }
    Ok(())
}

/// Höchstens einmal am Tag vor einem veralteten zweiten Sicherungsort warnen.
fn stale_warning_due(last_day: Option<i64>, now: i64) -> bool {
    last_day != Some(now.div_euclid(DAY))
}

/// Zustand für die Backup-Ansicht; `None`, wenn kein zweiter Ordner eingerichtet ist.
pub fn status(store: &Store, now: i64) -> Option<SecondStatus> {
    let dir = store.second_backup_dir()?;
    let id = store.library_id().ok().flatten().unwrap_or_default();
    Some(second::status(&id, &dir, now))
}

/// Speichert den zweiten Ordner (`None` = aus).
pub fn set_dir(store: &mut Store, dir: Option<&Path>) -> Result<(), String> {
    let value = match dir {
        Some(d) => d
            .to_str()
            .ok_or_else(|| {
                tr!(
                    "Ordnername ist kein gültiges UTF-8: {}",
                    "Folder name is not valid UTF-8: {}",
                    d.display()
                )
            })?
            .to_string(),
        None => String::new(),
    };
    store
        .set_setting(second::DIR_SETTING, &serde_json::Value::String(value))
        .map_err(|e| e.to_string())
}

/// Ein Abgleich: Pfade unter dem Lock lesen, dann ohne Lock kopieren.
fn run<R: Runtime>(app: &AppHandle<R>) -> Result<Option<SecondStatus>, String> {
    let (id, local, dir) = {
        let db = app.state::<crate::SharedStore>();
        let mut store = db
            .lock()
            .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))?;
        let Some(dir) = store.second_backup_dir() else {
            return Ok(None);
        };
        let id = store.ensure_library_id().map_err(|e| e.to_string())?;
        (
            id,
            store.backup_dir(&crate::backups::default_dir(app)?),
            dir,
        )
    };
    let now = crate::now();
    second::sync(&id, &local, &dir, now).map_err(|e| e.to_string())?;
    Ok(Some(second::status(&id, &dir, now)))
}

/// Stößt einen Abgleich im Hintergrund an. Läuft schon einer, passiert nichts (die nächste
/// stündliche Prüfung holt Neues nach).
pub fn kick<R: Runtime>(app: &AppHandle<R>) {
    if app.state::<State>().running.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let result = run(&app);
        let state = app.state::<State>();
        state.running.store(false, Ordering::SeqCst);
        match result {
            Err(e) => crate::backups::add_warning(
                &app,
                tr!(
                    "Kopie an den zweiten Sicherungsort fehlgeschlagen: {e}",
                    "Copy to the second backup location failed: {e}"
                ),
            ),
            Ok(Some(st)) if st.stale => {
                let now = crate::now();
                let due = state
                    .stale_warned
                    .lock()
                    .map(|mut last| {
                        let due = stale_warning_due(*last, now);
                        if due {
                            *last = Some(now.div_euclid(DAY));
                        }
                        due
                    })
                    .unwrap_or(false);
                if due {
                    crate::backups::add_warning(
                        &app,
                        tr!(
                            "Seit mehr als 3 Tagen keine Kopie am zweiten Sicherungsort.",
                            "No copy at the second backup location for more than 3 days."
                        ),
                    );
                } else {
                    let _ = app.emit("backup-warning", ());
                }
            }
            Ok(_) => {
                let _ = app.emit("backup-warning", ());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn second_dir_must_differ_from_local_backups_and_library() {
        let lib = PathBuf::from("/home/x/Weile");
        let local = lib.join("backups");
        assert!(validate_second_dir(&local, &local, &lib).is_err());
        assert!(validate_second_dir(&lib.join("anderes"), &local, &lib).is_err());
        assert!(validate_second_dir(&lib, &local, &lib).is_err());
        assert!(validate_second_dir(Path::new("/home/x/Dropbox/Weile"), &local, &lib).is_ok());
    }

    #[test]
    fn second_dir_must_differ_from_an_outside_backup_folder() {
        let lib = PathBuf::from("/home/x/Weile");
        let local = PathBuf::from("/mnt/platte/backups");
        assert!(validate_second_dir(&local, &local, &lib).is_err());
        assert!(validate_second_dir(&local.join("unter"), &local, &lib).is_err());
        assert!(validate_second_dir(Path::new("/home/x/Dropbox"), &local, &lib).is_ok());
    }

    #[test]
    fn stale_warning_once_per_day() {
        const DAY: i64 = 86_400_000;
        let t = 20_000 * DAY + 5;
        assert!(stale_warning_due(None, t));
        assert!(!stale_warning_due(Some(t / DAY), t + 1000));
        assert!(stale_warning_due(Some(t / DAY), t + DAY));
    }
}
