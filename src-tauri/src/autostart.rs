//! Autostart beim Anmelden. Der Eintrag liegt beim Betriebssystem (Linux:
//! `~/.config/autostart/Weile.desktop` nach dem Produktnamen, macOS: LaunchAgent, Windows: Registry), nicht in der
//! Datenbank; Quelle der Wahrheit ist also immer `is_enabled` des Plugins.
//!
//! Beim Autostart bekommt die App [`ARG`] mit und startet versteckt: nur Tray-Symbol,
//! Schnellnotiz-Kürzel und Erinnerungen laufen. Dafür ist das Hauptfenster in `tauri.conf.json`
//! unsichtbar angelegt und wird beim normalen Start in `setup` gezeigt.

use serde::Serialize;
use tauri::{AppHandle, Runtime};
use tauri_plugin_autostart::ManagerExt;
use weile_core::tr;

/// Kommandozeilen-Argument des Autostart-Eintrags.
pub const ARG: &str = "--autostart";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "AutostartStatus"))]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub enabled: bool,
    /// Hinweis für die Oberfläche, z. B. in der Entwicklungsversion.
    pub note: Option<String>,
}

/// Wurde die App vom Autostart gestartet (und soll versteckt bleiben)?
pub fn is_login_start<I: IntoIterator<Item = S>, S: AsRef<str>>(args: I) -> bool {
    args.into_iter().any(|a| a.as_ref() == ARG)
}

fn note() -> Option<String> {
    tauri::is_dev().then(|| {
        tr!("Entwicklungsversion: Ein Autostart-Eintrag würde auf diese Debug-Programmdatei zeigen.", "Development build: an autostart entry would point to this debug executable.")
    })
}

pub fn status<R: Runtime>(app: &AppHandle<R>) -> Result<Status, String> {
    let enabled = app.autolaunch().is_enabled().map_err(|e| e.to_string())?;
    Ok(Status {
        enabled,
        note: note(),
    })
}

pub fn set<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> Result<Status, String> {
    let manager = app.autolaunch();
    if enabled {
        manager.enable()
    } else {
        manager.disable()
    }
    .map_err(|e| {
        tr!(
            "Autostart nicht geändert: {e}",
            "Autostart not changed: {e}"
        )
    })?;
    status(app)
}

/// Beim Start: Ist Autostart an, den Eintrag neu schreiben, damit er auf die aktuelle
/// Programmdatei zeigt (z. B. nach dem Verschieben oder Ersetzen eines AppImage). Nicht in der
/// Entwicklungsversion, sonst würde `tauri dev` den Eintrag der installierten App verbiegen.
pub fn refresh<R: Runtime>(app: &AppHandle<R>) {
    if tauri::is_dev() {
        return;
    }
    let manager = app.autolaunch();
    if manager.is_enabled().unwrap_or(false) {
        if let Err(e) = manager.enable() {
            eprintln!("weile: Autostart-Eintrag nicht erneuert: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_login_start() {
        assert!(is_login_start(["Weile", ARG]));
        assert!(!is_login_start(["Weile"]));
        assert!(!is_login_start(["Weile", "--autostart=1"]));
        assert!(!is_login_start(Vec::<String>::new()));
    }
}
