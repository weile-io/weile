//! Zweiter Sicherungsort in der Desktop-App: Ordner prüfen, Abgleich im Hintergrund anstoßen,
//! Warnungen. Die eigentliche Arbeit macht `weile_core::second`.

use std::path::{Path, PathBuf};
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
    /// Ergebnis des letzten Abgleichs. Die Backup-Ansicht liest nur das, damit sie nie unter dem
    /// Store-Lock auf einen (vielleicht langsamen oder getrennten) Cloud-Ordner zugreift.
    cache: Mutex<Option<SecondStatus>>,
}

/// Status für `dir` aus dem Zwischenspeicher; ohne passenden Eintrag „noch nicht geprüft“.
/// Greift nicht auf den Ordner zu.
fn cached_status(cache: Option<&SecondStatus>, dir: &Path) -> SecondStatus {
    let shown = dir.display().to_string();
    match cache {
        Some(c) if c.dir == shown => c.clone(),
        _ => SecondStatus {
            dir: shown,
            service: weile_core::library::sync_service(dir).map(str::to_string),
            newest_at: None,
            stale: false,
            error: None,
        },
    }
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

/// Zustand für die Backup-Ansicht (aus dem Zwischenspeicher); `None`, wenn kein zweiter Ordner
/// eingerichtet ist.
pub fn status<R: Runtime>(app: &AppHandle<R>, store: &Store) -> Option<SecondStatus> {
    let dir = store.second_backup_dir()?;
    let cache = app.state::<State>().cache.lock().ok()?.clone();
    Some(cached_status(cache.as_ref(), &dir))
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

/// Ein Abgleich: Pfade unter dem Lock lesen, dann ohne Lock kopieren. Das Ergebnis landet im
/// Zwischenspeicher, auch ein Fehler.
fn run<R: Runtime>(app: &AppHandle<R>) -> Result<Option<SecondStatus>, String> {
    let (id, local, dir): (String, PathBuf, PathBuf) = {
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
    let synced = second::sync(&id, &local, &dir, now).map_err(|e| e.to_string());
    let mut st = second::status(&id, &dir, now);
    if let Err(e) = &synced {
        st.error.get_or_insert_with(|| e.clone());
    }
    if let Ok(mut c) = app.state::<State>().cache.lock() {
        *c = Some(st.clone());
    }
    synced.map(|_| Some(st))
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

    #[test]
    fn status_comes_from_cache_without_touching_the_folder() {
        let dir = PathBuf::from("/Volumes/nicht-da/Dropbox/Weile");
        let pending = cached_status(None, &dir);
        assert_eq!(pending.dir, dir.display().to_string());
        assert_eq!(pending.service.as_deref(), Some("Dropbox"));
        assert_eq!(pending.newest_at, None);
        assert!(!pending.stale, "noch nicht geprüft ist nicht veraltet");
        assert_eq!(pending.error, None);

        let known = SecondStatus {
            dir: dir.display().to_string(),
            service: Some("Dropbox".into()),
            newest_at: Some(5),
            stale: true,
            error: None,
        };
        assert_eq!(cached_status(Some(&known), &dir), known);
        // Zwischengespeichert für einen anderen (alten) Ordner: gilt nicht.
        let other = PathBuf::from("/anderswo");
        assert_eq!(cached_status(Some(&known), &other).newest_at, None);
    }
}
