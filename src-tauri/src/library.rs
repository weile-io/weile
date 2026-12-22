//! Bibliotheksordner in der Desktop-App (F22). Die Dateiarbeit macht `weile_core::library`.
//!
//! - Beim Start: Ort aus `location.json`. Ist er nicht erreichbar oder von einem anderen Rechner
//!   gesperrt, fragt ein Dialog (in einem eigenen Thread, damit er blockieren darf) – nie wird
//!   still eine neue, leere Datenbank angelegt.
//! - Verschieben und Wechseln tauschen den Store im geteilten Mutex aus; Oberfläche und MCP-Server
//!   arbeiten danach mit der neuen Bibliothek, ohne Neustart.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use weile_core::tr;

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};
use weile_core::backup::Reason;
use weile_core::library::{self, Location, Lock};
use weile_core::sync::device::{self, Origin};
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
    let d = dir(app);
    open_at(app, &d, None)
}

/// Öffnet die Bibliothek in `d`; `instead` ist die bisher offene, an deren Stelle sie tritt. Ist die
/// neue ein älterer Stand davon, bekommt das Gerät eine neue Kennung (`device::open_instead`).
fn open_at<R: Runtime>(
    app: &AppHandle<R>,
    d: &Path,
    instead: Option<(&Store, Origin)>,
) -> Result<(Store, Vec<String>), String> {
    let st = app.state::<State>();
    if *d == st.default_dir {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let (backups, now) = (d.join("backups"), crate::now());
    let opened = match instead {
        Some((open, origin)) => {
            device::open_instead(open, d, origin, &backups, &st.config_dir, now)
        }
        None => device::open_library_store(d, &backups, &st.config_dir, now),
    };
    let (mut store, warnings) = opened.map_err(|e| e.to_string())?;
    // Leere Notizen, die nach einem Absturz oder Beenden übrig sind (nie Inhalt gehabt).
    match store.discard_empty_documents() {
        Ok(0) => {}
        Ok(n) => eprintln!("weile: {n} leere Notiz(en) verworfen"),
        Err(e) => eprintln!("weile: Leere Notizen nicht aufgeräumt: {e}"),
    }
    if let Err(e) = library::write_lock(d, &st.host, crate::now()) {
        eprintln!("weile: Sperrdatei nicht geschrieben: {e}");
    }
    Ok((store.with_attachments_dir(d.join("attachments")), warnings))
}

pub fn release<R: Runtime>(app: &AppHandle<R>) {
    if let Some(st) = app.try_state::<State>() {
        library::release_lock(&dir(app), &st.host);
    }
}

fn set_location<R: Runtime>(
    app: &AppHandle<R>,
    d: &Path,
    previous: Option<&Path>,
) -> Result<(), String> {
    let st = app.state::<State>();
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
    library::save_location(&st.config_dir, &loc).map_err(|e| e.to_string())?;
    *st.dir
        .lock()
        .map_err(|_| tr!("Zustand gesperrt", "State locked"))? = d.to_path_buf();
    Ok(())
}

/// Schaltet auf die Bibliothek in `new_dir` um: öffnen, Sperren tauschen, Store im Mutex ersetzen,
/// `location.json` schreiben.
fn switch<R: Runtime>(
    app: &AppHandle<R>,
    store: &mut Store,
    new_dir: &Path,
    previous: Option<&Path>,
    origin: Origin,
) -> Result<(), String> {
    let old = dir(app);
    let (new_store, warnings) = open_at(app, new_dir, Some((store, origin)))?;
    *store = new_store;
    let st = app.state::<State>();
    library::release_lock(&old, &st.host);
    set_location(app, new_dir, previous)?;
    for w in warnings {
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
    switch(app, store, target, Some(&old), Origin::Existing)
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
    switch(app, store, target, None, origin)?;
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
                    } else if let Err(e) = set_location(app, &p, None) {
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
