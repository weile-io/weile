//! Weiterlaufen im Hintergrund: Schließen versteckt das Hauptfenster (abschaltbar), ein
//! Tray-Symbol holt es zurück, Beenden geht über Tray, Strg/⌘+Q oder die Befehlspalette.
//!
//! Damit beim Beenden nichts verloren geht, beendet Rust nicht sofort: Es meldet dem Frontend
//! `quit-requested`, das Frontend speichert ausstehende Änderungen und ruft dann `quit_app`.
//! Antwortet das Frontend nicht, beendet ein Zeitgeber die App nach [`QUIT_TIMEOUT`].

use std::sync::Mutex;
use std::time::Duration;
use weile_core::tr;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use weile_core::Store;

pub const SETTING_ENABLED: &str = "runInBackground";
pub const SETTING_ASKED: &str = "backgroundAsked";
/// Frontend soll einmalig fragen, ob die App im Hintergrund weiterlaufen soll.
pub const EVENT_ASK: &str = "background-ask";
/// Fenster wurde versteckt: Frontend speichert ausstehende Änderungen sofort.
pub const EVENT_HIDDEN: &str = "window-hidden";
/// Frontend speichert und ruft danach `quit_app`.
pub const EVENT_QUIT: &str = "quit-requested";
pub const QUIT_TIMEOUT: Duration = Duration::from_secs(3);

pub const MENU_SHOW: &str = "show";
pub const MENU_NEW_NOTE: &str = "new-note";
pub const MENU_NEW_TASK: &str = "new-task";
pub const MENU_QUIT: &str = "quit";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "BackgroundStatus"))]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Schließen versteckt nur das Fenster (Standard: an).
    pub enabled: bool,
    /// Die einmalige Frage wurde beantwortet oder die Einstellung bewusst gesetzt.
    pub asked: bool,
    /// Frage ist gerade offen (Frontend hat `background-ask` bekommen).
    #[serde(skip)]
    pub asking: bool,
    /// Beenden läuft; Schließen-Anfragen werden dann nicht mehr abgefangen.
    #[serde(skip)]
    pub quitting: bool,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            enabled: true,
            asked: false,
            asking: false,
            quitting: false,
        }
    }
}

pub type State = Mutex<Status>;

/// Was ein Klick auf „Schließen“ bewirkt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// Nicht abfangen (Beenden läuft schon).
    Allow,
    Hide,
    Ask,
    Quit,
}

/// Entscheidung beim Schließen; ändert `asking`, wenn gefragt wird. Kommt ein zweites Schließen,
/// während die Frage noch offen ist (z. B. weil das Frontend hängt), wird versteckt, ohne die
/// Frage als beantwortet zu merken.
pub fn on_close(st: &mut Status) -> CloseAction {
    if st.quitting {
        CloseAction::Allow
    } else if !st.enabled {
        CloseAction::Quit
    } else if st.asked || st.asking {
        CloseAction::Hide
    } else {
        st.asking = true;
        CloseAction::Ask
    }
}

pub fn load(store: &Store) -> Status {
    let flag = |key: &str| {
        store
            .get_setting(key)
            .ok()
            .flatten()
            .and_then(|v| v.as_bool())
    };
    Status {
        enabled: flag(SETTING_ENABLED).unwrap_or(true),
        asked: flag(SETTING_ASKED).unwrap_or(false),
        ..Status::default()
    }
}

fn save<R: Runtime>(app: &AppHandle<R>, st: &Status) -> Result<(), String> {
    let db = app.state::<crate::SharedStore>();
    let mut store = db
        .lock()
        .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))?;
    store
        .set_setting(SETTING_ENABLED, &Value::Bool(st.enabled))
        .and_then(|_| store.set_setting(SETTING_ASKED, &Value::Bool(st.asked)))
        .map_err(|e| e.to_string())
}

/// Einstellung setzen; zählt als beantwortete Frage.
pub fn set_enabled<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> Result<Status, String> {
    let state = app.state::<State>();
    let mut st = state.lock().map_err(|e| e.to_string())?;
    st.enabled = enabled;
    st.asked = true;
    st.asking = false;
    save(app, &st)?;
    Ok(*st)
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn hide_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    let _ = app.emit(EVENT_HIDDEN, ());
}

/// Beenden anfordern. Ein zweiter Aufruf, während das erste Beenden noch wartet, beendet sofort.
pub fn request_quit<R: Runtime>(app: &AppHandle<R>) {
    let state = app.state::<State>();
    let already = {
        let mut st = state.lock().expect("Hintergrund-Status");
        std::mem::replace(&mut st.quitting, true)
    };
    if already {
        app.exit(0);
        return;
    }
    let _ = app.emit(EVENT_QUIT, ());
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(QUIT_TIMEOUT);
        handle.exit(0);
    });
}

/// Schließen-Knopf des Hauptfensters.
pub fn on_close_requested<R: Runtime>(window: &tauri::Window<R>, api: &tauri::CloseRequestApi) {
    if window.label() != "main" {
        return;
    }
    let app = window.app_handle();
    let action = {
        let state = app.state::<State>();
        let mut st = state.lock().expect("Hintergrund-Status");
        on_close(&mut st)
    };
    if action == CloseAction::Allow {
        return;
    }
    api.prevent_close();
    match action {
        CloseAction::Hide => hide_main(app),
        CloseAction::Ask => {
            let _ = app.emit(EVENT_ASK, ());
        }
        CloseAction::Quit => request_quit(app),
        CloseAction::Allow => {}
    }
}

pub fn on_menu<R: Runtime>(app: &AppHandle<R>, id: &str) {
    match id {
        MENU_SHOW => show_main(app),
        MENU_NEW_NOTE => super::quick_note::trigger(app, super::quick_note::Kind::Note),
        MENU_NEW_TASK => super::quick_note::trigger(app, super::quick_note::Kind::Task),
        MENU_QUIT => request_quit(app),
        _ => {}
    }
}

/// Unter Linux: Lädt sich eine der Bibliotheken, die `libappindicator-sys` versucht? Gleiche
/// Namen und Reihenfolge wie dort (0.10.0, `src/lib.rs`, inkl. der Namen ohne `.1`).
#[cfg(target_os = "linux")]
fn appindicator_available() -> bool {
    [
        "libayatana-appindicator3.so.1",
        "libappindicator3.so.1",
        "libayatana-appindicator3.so",
        "libappindicator3.so",
    ]
    .iter()
    // SAFETY: wie in libappindicator-sys; die Bibliothek wird nur geladen und wieder freigegeben.
    .any(|&name| unsafe { libloading::Library::new(name) }.is_ok())
}

/// Tray-Symbol mit Menü. Unter Linux kommen Klicks auf das Symbol nicht an (nur das Menü), und
/// `libappindicator-sys` bricht mit einem Panic ab, wenn keine AppIndicator-Bibliothek installiert
/// ist. Deshalb wird vorher geprüft, ob sie ladbar ist; der Panic bleibt zusätzlich abgefangen.
/// Die App läuft dann ohne Tray-Symbol weiter.
pub fn create_tray<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    use tauri::tray::TrayIconBuilder;

    #[cfg(target_os = "linux")]
    if !appindicator_available() {
        return Err(tr!(
            "Tray-Symbol nicht verfügbar: AppIndicator-Bibliothek fehlt \
                    (Paket libayatana-appindicator3-1)",
            "Tray icon not available: AppIndicator library missing \
                    (package libayatana-appindicator3-1)"
        ));
    }

    let build = || -> tauri::Result<()> {
        let menu = tray_menu(app)?;
        let mut tray = TrayIconBuilder::with_id("main")
            .menu(&menu)
            .tooltip(crate::env::title(crate::env::Env::of(app.config())));
        // macOS: einfarbiges „Template“-Symbol (F10), das die Menüleiste hell/dunkel einfärbt.
        // Sonst das farbige App-Symbol.
        #[cfg(target_os = "macos")]
        {
            tray = tray.icon_templated(tauri::image::Image::from_bytes(include_bytes!(
                "../icons/tray-template.png"
            ))?);
        }
        #[cfg(not(target_os = "macos"))]
        if let Some(icon) = app.default_window_icon() {
            tray = tray.icon(icon.clone());
        }
        // Windows: Linksklick öffnet das Fenster, Rechtsklick das Menü. macOS: Menü bei Klick
        // (üblich für Menüleisten-Symbole). Linux: nur Menü, Klick-Ereignisse gibt es dort nicht.
        #[cfg(windows)]
        {
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
            tray = tray
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = ev
                    {
                        show_main(tray.app_handle());
                    }
                });
        }
        tray.build(app)?;
        Ok(())
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(build)) {
        Ok(r) => r.map_err(|e| e.to_string()),
        Err(_) => Err(tr!(
            "Tray-Symbol nicht verfügbar (AppIndicator-Bibliothek fehlt?)",
            "Tray icon not available (AppIndicator library missing?)"
        )),
    }
}

/// Menü des Tray-Symbols in der aktuellen Sprache.
fn tray_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<tauri::menu::Menu<R>> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    Menu::with_items(
        app,
        &[
            &MenuItem::with_id(
                app,
                MENU_SHOW,
                tr!("Weile öffnen", "Open Weile"),
                true,
                None::<&str>,
            )?,
            &MenuItem::with_id(
                app,
                MENU_NEW_NOTE,
                tr!("Neue Notiz", "New note"),
                true,
                None::<&str>,
            )?,
            &MenuItem::with_id(
                app,
                MENU_NEW_TASK,
                tr!("Neue Aufgabe", "New task"),
                true,
                None::<&str>,
            )?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, MENU_QUIT, tr!("Beenden", "Quit"), true, None::<&str>)?,
        ],
    )
}

/// Nach einem Sprachwechsel: Tray- und (macOS) App-Menü neu beschriften.
pub fn relabel<R: Runtime>(app: &AppHandle<R>) {
    if let Some(tray) = app.tray_by_id("main") {
        match tray_menu(app) {
            Ok(menu) => {
                let _ = tray.set_menu(Some(menu));
            }
            Err(e) => eprintln!("weile: {e}"),
        }
    }
    #[cfg(target_os = "macos")]
    if let Err(e) = install_macos_menu(app) {
        eprintln!("weile: {e}");
    }
}

/// macOS: Das Standardmenü beendet mit ⌘Q sofort (`terminate:`), ohne dass die App vorher
/// speichern kann. Deshalb ersetzt ein eigener Eintrag mit demselben Kürzel das vorgegebene
/// „Quit“ (letzter Eintrag im App-Menü von `Menu::default`).
#[cfg(target_os = "macos")]
pub fn install_macos_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, MenuItemKind};
    let menu = Menu::default(app)?;
    if let Some(MenuItemKind::Submenu(app_menu)) = menu.items()?.into_iter().next() {
        let n = app_menu.items()?.len();
        if n > 0 {
            app_menu.remove_at(n - 1)?;
        }
        app_menu.append(&MenuItem::with_id(
            app,
            MENU_QUIT,
            &tr!("Weile beenden", "Quit Weile"),
            true,
            Some("CmdOrCtrl+Q"),
        )?)?;
    }
    app.set_menu(menu)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_close_asks_then_hides() {
        let mut st = Status::default();
        assert_eq!(on_close(&mut st), CloseAction::Ask);
        assert!(st.asking);
        // Frage offen und erneut geschlossen: verstecken, aber nicht als beantwortet merken.
        assert_eq!(on_close(&mut st), CloseAction::Hide);
        assert!(!st.asked);
    }

    #[test]
    fn answered_hides_disabled_quits_quitting_allows() {
        let mut st = Status {
            asked: true,
            ..Status::default()
        };
        assert_eq!(on_close(&mut st), CloseAction::Hide);
        st.enabled = false;
        assert_eq!(on_close(&mut st), CloseAction::Quit);
        st.quitting = true;
        assert_eq!(on_close(&mut st), CloseAction::Allow);
    }

    #[test]
    fn settings_roundtrip() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(load(&store), Status::default());
        store
            .set_setting(SETTING_ENABLED, &Value::Bool(false))
            .unwrap();
        store
            .set_setting(SETTING_ASKED, &Value::Bool(true))
            .unwrap();
        let st = load(&store);
        assert!(!st.enabled && st.asked);
    }

    #[test]
    fn status_serializes_without_runtime_flags() {
        let v = serde_json::to_value(Status::default()).unwrap();
        assert_eq!(v, serde_json::json!({ "enabled": true, "asked": false }));
    }
}
