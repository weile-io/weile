//! Bibliotheksordner in der Desktop-App (F22). Die Dateiarbeit macht `weile_core::library`.
//!
//! - Beim Start: Ort aus `location.json`. Ist er nicht erreichbar oder von einem anderen Rechner
//!   gesperrt, fragt ein Dialog (in einem eigenen Thread, damit er blockieren darf) – nie wird
//!   still eine neue, leere Datenbank angelegt.
//! - Verschieben und Wechseln tauschen den Store im geteilten Mutex aus; Oberfläche und MCP-Server
//!   arbeiten danach mit der neuen Bibliothek, ohne Neustart.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, TryLockError};
use std::time::Duration;
use weile_core::tr;

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};
use weile_core::backup::Reason;
use weile_core::library::{self, Location, Lock};
use weile_core::sync::device;
use weile_core::Store;

pub struct State {
    dir: Mutex<PathBuf>,
    default_dir: PathBuf,
    config_dir: PathBuf,
    host: String,
    /// Bibliothek, die nach einer Sperr-Rückfrage geöffnet werden soll.
    pending: Mutex<Option<PathBuf>>,
}

impl State {
    pub fn new<R: Runtime>(app: &AppHandle<R>) -> Result<Self, String> {
        let p = app.path();
        let default_dir = p.app_data_dir().map_err(|e| e.to_string())?;
        let config_dir = p.app_config_dir().map_err(|e| e.to_string())?;
        let (dir, _) = library::resolve(&config_dir, &default_dir);
        Ok(Self {
            dir: Mutex::new(dir),
            default_dir,
            config_dir,
            host: library::hostname(),
            pending: Mutex::new(None),
        })
    }
}

#[cfg(test)]
impl State {
    /// Offene Bibliothek im Standardordner `default_dir`.
    pub fn at(default_dir: PathBuf, config_dir: PathBuf) -> Self {
        Self {
            dir: Mutex::new(default_dir.clone()),
            default_dir,
            config_dir,
            host: "hier".into(),
            pending: Mutex::new(None),
        }
    }
}

/// Konfigurationsordner der App (dort liegt `device.json`).
pub fn config_dir<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    app.state::<State>().config_dir.clone()
}

/// Aktueller Bibliotheksordner.
pub fn dir<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    let st = app.state::<State>();
    let d = st.dir.lock().map(|d| d.clone());
    d.unwrap_or_else(|_| st.default_dir.clone())
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "LibraryStatus"))]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub dir: String,
    pub is_default: bool,
    /// Name des Sync-Dienstes, wenn der Ordner in einem liegt (Warnung).
    pub sync_service: Option<String>,
    /// Alter Ordner nach einem Umzug (zum Löschen angeboten).
    pub previous: Option<String>,
    /// Liegt im Standardordner eine Bibliothek (zum Zurückwechseln)?
    pub default_has_library: bool,
    pub host: String,
}

/// Antwort auf „Andere Bibliothek öffnen“: geöffnet oder Rückfrage wegen fremder Sperre.
#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "LibraryOpenResult"))]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum OpenResult {
    Opened {
        status: Status,
    },
    Locked {
        dir: String,
        host: String,
        since: String,
    },
    Cancelled,
}

pub fn status<R: Runtime>(app: &AppHandle<R>) -> Status {
    let st = app.state::<State>();
    let d = dir(app);
    let loc = library::load_location(&st.config_dir);
    Status {
        dir: d.display().to_string(),
        is_default: d == st.default_dir,
        sync_service: library::sync_service(&d),
        previous: loc
            .previous
            .filter(|p| Path::new(p) != d && library::has_library(Path::new(p))),
        default_has_library: d != st.default_dir && library::has_library(&st.default_dir),
        host: st.host.clone(),
    }
}

/// Was beim Start gegen das Öffnen spricht.
pub enum Problem {
    Unreachable(PathBuf),
    Locked(PathBuf, Lock),
}

/// Prüft den Ort vor dem Öffnen. Der Standardordner ohne Datenbank ist kein Problem (erste
/// Nutzung); ein gewählter Ordner ohne Datenbank schon (Platte abgezogen?).
pub fn check<R: Runtime>(app: &AppHandle<R>) -> Option<Problem> {
    let st = app.state::<State>();
    let d = dir(app);
    if d != st.default_dir && !library::has_library(&d) {
        return Some(Problem::Unreachable(d));
    }
    library::foreign_lock(&d, &st.host).map(|l| Problem::Locked(d, l))
}

/// Öffnet die Bibliothek im aktuellen Ordner und setzt die Sperre.
pub fn open<R: Runtime>(app: &AppHandle<R>) -> Result<(Store, Vec<String>), String> {
    let (st, d) = (app.state::<State>(), dir(app));
    let opened = open_at(&st, &d, Origin::Existing)?;
    lock_dir(&st, &d);
    Ok(opened)
}

/// Woher eine Bibliothek kommt, zu der gewechselt wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Eine Bibliothek, die es schon gab.
    Existing,
    /// Gerade aus einer Sicherung angelegt: Ohne eigene Gerätekennung wird sie nicht geöffnet.
    Backup,
}

/// Setzt die Sperrdatei in `d`. Geht das nicht, wird trotzdem gearbeitet.
fn lock_dir(st: &State, d: &Path) {
    if let Err(e) = library::write_lock(d, &st.host, crate::now()) {
        eprintln!("weile: Sperrdatei nicht geschrieben: {e}");
    }
}

/// Wie [`lock_dir`] für den aktuellen Ordner: Nach einem Beitritt liegt dort eine andere Bibliothek.
pub fn lock_current<R: Runtime>(app: &AppHandle<R>) {
    lock_dir(&app.state::<State>(), &dir(app));
}

/// Öffnet die Bibliothek in `d` unter ihrer Gerätekennung (`weile_core::sync::device`).
fn open_at(st: &State, d: &Path, origin: Origin) -> Result<(Store, Vec<String>), String> {
    if *d == st.default_dir {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let (backups, now) = (d.join("backups"), crate::now());
    let opened = match origin {
        Origin::Existing => device::open_library_store(d, &backups, &st.config_dir, now),
        Origin::Backup => device::open_created_store(d, &backups, &st.config_dir, now),
    };
    let (mut store, warnings) = opened.map_err(|e| e.to_string())?;
    // Leere Notizen, die nach einem Absturz oder Beenden übrig sind (nie Inhalt gehabt).
    match store.discard_empty_documents() {
        Ok(0) => {}
        Ok(n) => eprintln!("weile: {n} leere Notiz(en) verworfen"),
        Err(e) => eprintln!("weile: Leere Notizen nicht aufgeräumt: {e}"),
    }
    let store = store.with_attachments_dir(d.join("attachments"));
    match store.sweep_unfinished_attachments() {
        Ok(0) => {}
        Ok(n) => eprintln!("weile: {n} angefangene Anhangdatei(en) gelöscht"),
        Err(e) => eprintln!("weile: Angefangene Anhangdateien nicht aufgeräumt: {e}"),
    }
    Ok((store, warnings))
}

/// Beim Beenden: Stand der Gerätekennung festhalten ([`device::record`]) und die Sperre freigeben.
pub fn release<R: Runtime>(app: &AppHandle<R>) {
    if let Some(db) = app.try_state::<crate::SharedStore>() {
        // Hält gerade jemand die Bibliothek (Sicherung), nicht ewig warten: Das Beenden geht vor.
        for _ in 0..40 {
            match db.try_lock() {
                Ok(store) => {
                    record(app, &store);
                    break;
                }
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(50)),
                Err(TryLockError::Poisoned(_)) => break,
            }
        }
    }
    if let Some(st) = app.try_state::<State>() {
        library::release_lock(&dir(app), &st.host);
    }
}

/// Hält fest, wie weit die offene Bibliothek unter ihrer Gerätekennung ist. Ein Fehler hält hier
/// nichts auf; der Stand liegt dann höchstens zurück.
pub fn record<R: Runtime>(app: &AppHandle<R>, store: &Store) {
    if let Err(e) = device::record(&config_dir(app), store) {
        eprintln!("weile: Stand der Gerätekennung nicht gespeichert: {e}");
    }
}

/// Merkt sich `d` als Ort der Bibliothek, in `location.json` und im Zustand; bei einem Fehler
/// ändert sich nichts.
fn set_location(st: &State, d: &Path, previous: Option<&Path>) -> Result<(), String> {
    let loc = Location {
        dir: if *d == st.default_dir {
            None
        } else {
            Some(library::path_string(d).map_err(|e| e.to_string())?)
        },
        previous: previous
            .map(library::path_string)
            .transpose()
            .map_err(|e| e.to_string())?,
    };
    let mut dir = st
        .dir
        .lock()
        .map_err(|_| tr!("Zustand gesperrt", "State locked"))?;
    library::save_location(&st.config_dir, &loc).map_err(|e| e.to_string())?;
    *dir = d.to_path_buf();
    Ok(())
}

/// Schaltet auf die Bibliothek in `new_dir` um: Stand der bisherigen festhalten, öffnen,
/// `location.json` schreiben, Sperren tauschen, Store im Mutex ersetzen. Scheitert etwas, bleibt die
/// bisherige Bibliothek offen, mit Ort, Sperre und Gerätekennung. Liefert die Warnungen vom Öffnen.
fn switch(
    st: &State,
    store: &mut Store,
    new_dir: &Path,
    previous: Option<&Path>,
    origin: Origin,
) -> Result<Vec<String>, String> {
    // Vor dem Öffnen: Die neue kann eine ältere Kopie der offenen sein. Ohne festgehaltenen Stand
    // liefen dann beide unter derselben Kennung. Läuft die offene ohne Gerät, weil `device.json` nicht
    // zu lesen ist, bekommt auch die neue keins.
    if let Err(e) = device::record(&st.config_dir, store) {
        if !store.device_id().is_empty() {
            return Err(tr!(
                "Der Stand der Gerätekennung ließ sich nicht speichern, die Bibliothek wurde nicht gewechselt: {e}",
                "The state of the device ID could not be saved, the library was not switched: {e}"
            ));
        }
    }
    let old = st
        .dir
        .lock()
        .map_err(|_| tr!("Zustand gesperrt", "State locked"))?
        .clone();
    let switched = open_at(st, new_dir, origin).and_then(|opened| {
        set_location(st, new_dir, previous)?;
        Ok(opened)
    });
    let (new_store, warnings) = match switched {
        Ok(opened) => opened,
        Err(e) => {
            // Die offene Bibliothek ist wieder die zuletzt benutzte.
            let _ = device::record(&st.config_dir, store);
            return Err(e);
        }
    };
    *store = new_store;
    lock_dir(st, new_dir);
    library::release_lock(&old, &st.host);
    Ok(warnings)
}

fn switch_and_warn<R: Runtime>(
    app: &AppHandle<R>,
    store: &mut Store,
    new_dir: &Path,
    previous: Option<&Path>,
    origin: Origin,
) -> Result<(), String> {
    for w in switch(&app.state::<State>(), store, new_dir, previous, origin)? {
        crate::backups::add_warning(app, w);
    }
    Ok(())
}

/// Verschiebt die Bibliothek in den leeren Ordner `target`. Der Store bleibt währenddessen
/// gesperrt, damit zwischen Kopie und Umschalten nichts verloren geht.
pub fn move_to<R: Runtime>(
    app: &AppHandle<R>,
    store: &mut Store,
    target: &Path,
) -> Result<(), String> {
    let old = dir(app);
    if target == old || target.starts_with(&old) {
        return Err(tr!(
            "Bitte einen Ordner außerhalb der jetzigen Bibliothek wählen.",
            "Please choose a folder outside the current library."
        ));
    }
    if library::has_library(target) {
        return Err(tr!("Dort liegt schon eine Bibliothek. Zum Wechseln „Andere Bibliothek öffnen …“ verwenden.", "There is already a library there. Use “Open another library …” to switch."));
    }
    store
        .backup_now(
            &crate::backups::default_dir(app)?,
            Reason::BeforeMove,
            crate::now(),
        )
        .map_err(|e| {
            tr!(
                "Backup vor dem Verschieben fehlgeschlagen: {e}",
                "Backup before moving failed: {e}"
            )
        })?;
    store
        .copy_library(&old, target)
        .map_err(|e| e.to_string())?;
    switch_and_warn(app, store, target, Some(&old), Origin::Existing)
}

/// Öffnet eine vorhandene oder gerade aus einer Sicherung angelegte Bibliothek (`origin`). Bei
/// fremder Sperre ohne `force`: Rückfrage.
pub fn open_other<R: Runtime>(
    app: &AppHandle<R>,
    store: &mut Store,
    target: &Path,
    force: bool,
    origin: Origin,
) -> Result<OpenResult, String> {
    if target == dir(app) {
        return Err(tr!(
            "Diese Bibliothek ist schon geöffnet.",
            "This library is already open."
        ));
    }
    library::verify_library(target).map_err(|e| e.to_string())?;
    let st = app.state::<State>();
    if !force {
        if let Some(l) = library::foreign_lock(target, &st.host) {
            *st.pending
                .lock()
                .map_err(|_| tr!("Zustand gesperrt", "State locked"))? = Some(target.to_path_buf());
            return Ok(OpenResult::Locked {
                dir: target.display().to_string(),
                host: l.host,
                since: library::format_utc(l.since),
            });
        }
    }
    store
        .backup_now(
            &crate::backups::default_dir(app)?,
            Reason::BeforeMove,
            crate::now(),
        )
        .map_err(|e| {
            tr!(
                "Backup vor dem Wechsel fehlgeschlagen: {e}",
                "Backup before switching failed: {e}"
            )
        })?;
    switch_and_warn(app, store, target, None, origin)?;
    Ok(OpenResult::Opened {
        status: status(app),
    })
}

/// Nach der Rückfrage: die gemerkte Bibliothek trotz fremder Sperre öffnen.
pub fn take_pending<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    app.state::<State>()
        .pending
        .lock()
        .map_err(|_| tr!("Zustand gesperrt", "State locked"))?
        .take()
        .ok_or_else(|| {
            tr!(
                "Keine Bibliothek zum Öffnen vorgemerkt",
                "No library queued for opening"
            )
        })
}

pub fn default_dir<R: Runtime>(app: &AppHandle<R>) -> PathBuf {
    app.state::<State>().default_dir.clone()
}

/// Löscht den alten Ordner nach einem Umzug (nur die Dateien der Bibliothek).
pub fn delete_previous<R: Runtime>(app: &AppHandle<R>) -> Result<Status, String> {
    let st = app.state::<State>();
    let mut loc = library::load_location(&st.config_dir);
    let Some(prev) = loc.previous.clone().map(PathBuf::from) else {
        return Err(tr!(
            "Kein alter Ordner vorgemerkt",
            "No previous folder remembered"
        ));
    };
    if prev == dir(app) {
        return Err(tr!(
            "Das ist die geöffnete Bibliothek",
            "That is the open library"
        ));
    }
    if library::foreign_lock(&prev, &st.host).is_some() {
        return Err(tr!(
            "Der alte Ordner ist auf einem anderen Rechner geöffnet",
            "The previous folder is open on another computer"
        ));
    }
    library::remove_library_files(&prev).map_err(|e| e.to_string())?;
    loc.previous = None;
    library::save_location(&st.config_dir, &loc).map_err(|e| e.to_string())?;
    Ok(status(app))
}

// ---------------------------------------------------------------- Start mit Rückfragen

#[cfg(desktop)]
enum Answer {
    First,
    Second,
    Third,
}

/// Dialog mit drei Knöpfen (blockierend, nur außerhalb des Hauptthreads).
#[cfg(desktop)]
fn ask<R: Runtime>(app: &AppHandle<R>, text: &str, buttons: [&str; 3]) -> Answer {
    use tauri_plugin_dialog::{
        DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
    };
    let res = app
        .dialog()
        .message(text)
        .title("Weile")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            buttons[0].into(),
            buttons[1].into(),
            buttons[2].into(),
        ))
        .blocking_show_with_result();
    match res {
        MessageDialogResult::Yes => Answer::First,
        MessageDialogResult::No => Answer::Second,
        MessageDialogResult::Custom(s) if s == buttons[0] => Answer::First,
        MessageDialogResult::Custom(s) if s == buttons[1] => Answer::Second,
        _ => Answer::Third,
    }
}

#[cfg(desktop)]
fn info<R: Runtime>(app: &AppHandle<R>, text: &str) {
    use tauri_plugin_dialog::DialogExt;
    app.dialog().message(text).title("Weile").blocking_show();
}

/// Klärt ein Startproblem mit dem Nutzer. `true`: jetzt öffnen; `false`: beenden.
/// Blockiert – nur in einem eigenen Thread aufrufen.
#[cfg(desktop)]
pub fn resolve_blocking<R: Runtime>(app: &AppHandle<R>, mut problem: Problem) -> bool {
    use tauri_plugin_dialog::DialogExt;
    loop {
        let (text, first) = match &problem {
            Problem::Unreachable(d) => (
                tr!(
                    "Die Bibliothek unter\n{}\nist nicht erreichbar (Platte abgezogen, Netzwerk weg?).\n\nWeile legt dort keine neue, leere Bibliothek an.", "The library at\n{}\nis not reachable (disk unplugged, network gone?).\n\nWeile will not create a new, empty library there.",
                    d.display()
                ),
                tr!("Erneut versuchen", "Try again"),
            ),
            Problem::Locked(d, l) => (
                tr!(
                    "Die Bibliothek unter\n{}\nist auf „{}“ geöffnet (seit {}).\n\nWird sie auf zwei Rechnern gleichzeitig benutzt, können Daten verloren gehen. Wurde Weile dort nicht sauber beendet, kann man sie trotzdem öffnen.", "The library at\n{}\nis open on “{}” (since {}).\n\nUsing it on two computers at the same time can lose data. If Weile did not quit cleanly there, you can open it anyway.",
                    d.display(),
                    l.host,
                    library::format_utc(l.since)
                ),
                tr!("Trotzdem öffnen", "Open anyway"),
            ),
        };
        let (other, quit) = (
            tr!("Anderen Ort wählen …", "Choose another location …"),
            tr!("Beenden", "Quit"),
        );
        match ask(app, &text, [&first, &other, &quit]) {
            Answer::First => {
                if matches!(problem, Problem::Locked(..)) {
                    return true;
                }
            }
            Answer::Second => {
                let picked = app
                    .dialog()
                    .file()
                    .set_title(&tr!(
                        "Ordner mit einer Weile-Bibliothek wählen",
                        "Choose a folder with a Weile library"
                    ))
                    .blocking_pick_folder()
                    .and_then(|p| p.into_path().ok());
                if let Some(p) = picked {
                    if let Err(e) = library::verify_library(&p) {
                        info(app, &e.to_string());
                    } else if let Err(e) = set_location(&app.state::<State>(), &p, None) {
                        info(app, &e);
                    }
                }
            }
            Answer::Third => return false,
        }
        match check(app) {
            None => return true,
            Some(p) => problem = p,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Offene Bibliothek im Standardordner mit einer Gegenstelle, daneben ein Ordner `neu`.
    fn setup(name: &str) -> (Dir, State, Store) {
        let root = std::env::temp_dir().join(format!("weile-switch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("neu")).unwrap();
        let st = State::at(root.join("std"), root.join("cfg"));
        let (store, _) = open_at(&st, &root.join("std"), Origin::Existing).unwrap();
        lock_dir(&st, &root.join("std"));
        (Dir(root), st, store)
    }

    fn locked(dir: &Path) -> bool {
        dir.join(library::LOCK_FILE).exists()
    }

    #[test]
    fn switching_swaps_store_lock_and_location() {
        let (d, st, mut store) = setup("ok");
        let (old, new) = (d.0.join("std"), d.0.join("neu"));
        let id = store.device_id().to_string();
        switch(&st, &mut store, &new, None, Origin::Existing).unwrap();
        assert_ne!(store.device_id(), id);
        assert_eq!(*st.dir.lock().unwrap(), new);
        assert_eq!(
            library::resolve(&st.config_dir, &st.default_dir),
            (new.clone(), false)
        );
        assert!(locked(&new) && !locked(&old));
        switch(&st, &mut store, &old, None, Origin::Existing).unwrap();
        assert_eq!(store.device_id(), id);
        assert!(locked(&old) && !locked(&new));
    }

    /// Was ein Absturz beim Anhängen liegen ließ, ist nach dem Öffnen weg, auch ohne Sync; was gerade
    /// geschrieben wird und was der Abgleich noch braucht, bleibt.
    #[test]
    fn opening_sweeps_unfinished_attachments() {
        let (d, st, store) = setup("sweep");
        let att = d.0.join("std/attachments");
        let parts = att.join(weile_core::attachments::PART_DIR);
        let adding =
            weile_core::attachments::PreparedFile::write(&att, "a.txt", "", b"neu").unwrap();
        let left = parts.join(format!("{}.x.tmp", "1".repeat(64)));
        let partial = parts.join("2".repeat(64));
        for f in [&left, &partial] {
            std::fs::write(f, b"halb").unwrap();
        }
        drop(store);
        let (mut store, _) = open_at(&st, &d.0.join("std"), Origin::Existing).unwrap();
        assert!(!left.exists());
        assert!(partial.exists(), "Teildateien räumt der Abgleich auf");
        store.add_prepared(adding, 1).unwrap();
    }

    /// Lässt sich der neue Ort oder der Stand der Kennung nicht speichern, bleibt alles bei der
    /// bisherigen Bibliothek.
    #[test]
    fn failed_switch_keeps_the_old_library_in_every_respect() {
        for blocked in ["location.json.tmp", "device.json.tmp"] {
            let (d, st, mut store) = setup(blocked);
            let (old, new) = (d.0.join("std"), d.0.join("neu"));
            store.create_document(1, "Europe/Berlin", None).unwrap();
            let (id, library) = (store.device_id().to_string(), store.library_id().unwrap());
            // Ein Ordner an der Stelle der Temporärdatei: Schreiben scheitert.
            std::fs::create_dir(st.config_dir.join(blocked)).unwrap();
            for origin in [Origin::Existing, Origin::Backup] {
                switch(&st, &mut store, &new, None, origin).unwrap_err();
                assert_eq!(store.device_id(), id);
                assert_eq!(store.library_id().unwrap(), library);
                assert_eq!(*st.dir.lock().unwrap(), old);
                assert_eq!(library::load_location(&st.config_dir), Location::default());
                assert!(locked(&old) && !locked(&new), "{blocked}");
            }
            let file = std::fs::read_to_string(st.config_dir.join("device.json")).unwrap();
            let file: serde_json::Value = serde_json::from_str(&file).unwrap();
            assert_eq!(file["deviceId"], *id);
            // Nach dem Neustart gilt dieselbe Kennung.
            drop(store);
            let (store, _) = open_at(&st, &old, Origin::Existing).unwrap();
            assert_eq!(store.device_id(), id);
        }
    }
}
