//! Weiterlaufen im Hintergrund: Schließen versteckt das Hauptfenster (abschaltbar), ein
//! Tray-Symbol holt es zurück, Beenden geht über Tray, Strg/⌘+Q oder die Befehlspalette.
//!
//! Damit beim Beenden nichts verloren geht, beendet Rust nicht sofort: Es meldet allen Fenstern
//! `quit-requested`. Jedes speichert Ausstehendes und antwortet mit `quit_ready`. Beendet wird, wenn
//! alle geantwortet haben oder zu sind, spätestens nach [`QUIT_TIMEOUT`]. Alle Wege (Kürzel in jedem
//! Fenster, Menü, Tray, Schließen ohne Hintergrundbetrieb) führen über [`request_quit`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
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
/// Jedes Fenster speichert und antwortet danach mit `quit_ready`.
pub const EVENT_QUIT: &str = "quit-requested";
/// So lange darf ein Fenster zum Speichern brauchen, wie beim Schließen der Notizfenster vor einem
/// Bibliothekswechsel (`windows.rs`). Danach beendet sich Weile auch ohne seine Antwort.
pub const QUIT_TIMEOUT: Duration = Duration::from_secs(5);
const QUIT_STEP: Duration = Duration::from_millis(20);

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
    /// Beenden läuft: Es geht kein Fenster mehr auf und keine Schnellnotiz los.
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
    Hide,
    Ask,
    Quit,
}

/// Entscheidung beim Schließen; ändert `asking`, wenn gefragt wird. Kommt ein zweites Schließen,
/// während die Frage noch offen ist (z. B. weil das Frontend hängt), wird versteckt, ohne die
/// Frage als beantwortet zu merken. Läuft das Beenden schon, verschwindet das Fenster nur und speichert weiter:
/// Anders als ein Notizfenster speicherte es beim Schließen nicht.
pub fn on_close(st: &mut Status) -> CloseAction {
    if st.quitting {
        CloseAction::Hide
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

/// Was ein Fenster vor dem Beenden geschafft hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    All,
    /// Es steht noch Text da, der sich nicht speichern ließ.
    Unsaved,
    /// Keine Antwort in der Frist.
    NoAnswer,
}

/// Antworten der Fenster auf [`EVENT_QUIT`], nach Kennung.
#[derive(Default, Clone)]
pub struct Answers(Arc<Mutex<BTreeMap<String, Saved>>>);

impl Answers {
    /// Ein Fenster ist fertig mit Speichern.
    pub fn put(&self, label: &str, unsaved: bool) {
        let saved = if unsaved { Saved::Unsaved } else { Saved::All };
        if let Ok(mut map) = self.0.lock() {
            map.insert(label.to_string(), saved);
        }
    }

    /// Wartet, bis jedes Fenster aus `asked` geantwortet hat oder nicht mehr offen ist (ein Notizfenster speichert
    /// beim Schließen selbst, das Hauptfenster wird nur versteckt), höchstens `timeout`.
    fn wait(
        &self,
        asked: &[String],
        open: impl Fn(&str) -> bool,
        timeout: Duration,
    ) -> BTreeMap<String, Saved> {
        let deadline = Instant::now() + timeout;
        loop {
            let mut result = self.0.lock().map(|m| m.clone()).unwrap_or_default();
            let missing: Vec<_> = asked
                .iter()
                .filter(|l| !result.contains_key(*l) && open(l))
                .collect();
            if missing.is_empty() {
                return result;
            }
            if Instant::now() >= deadline {
                result.extend(missing.into_iter().map(|l| (l.clone(), Saved::NoAnswer)));
                return result;
            }
            std::thread::sleep(QUIT_STEP);
        }
    }
}

pub fn is_quitting<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<State>()
        .is_some_and(|s| s.lock().unwrap_or_else(PoisonError::into_inner).quitting)
}

/// Beenden anfordern. Weitere Aufrufe, während die Fenster noch speichern, ändern nichts (sonst beendete
/// eine gehaltene Taste sofort).
pub fn request_quit<R: Runtime>(app: &AppHandle<R>) {
    quit_when_saved(app, QUIT_TIMEOUT, finish_quit);
}

fn quit_when_saved<R: Runtime>(
    app: &AppHandle<R>,
    timeout: Duration,
    finish: impl FnOnce(&AppHandle<R>, BTreeMap<String, Saved>) + Send + 'static,
) {
    let already = {
        let state = app.state::<State>();
        // Beenden muss immer gehen, auch wenn ein anderer Thread mit der Sperre abgestürzt ist.
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut st.quitting, true)
    };
    if already {
        return;
    }
    let asked: Vec<String> = app.webview_windows().into_keys().collect();
    let _ = app.emit(EVENT_QUIT, ());
    let (app, answers) = (app.clone(), app.state::<Answers>().inner().clone());
    std::thread::spawn(move || {
        let open = |label: &str| app.get_webview_window(label).is_some();
        let result = answers.wait(&asked, open, timeout);
        finish(&app, result);
    });
}

/// Die eine Stelle, an der feststeht, was jedes Fenster gespeichert hat. Beendet wird immer, auch wenn Text
/// ungespeichert blieb; ob dann gefragt wird, ist noch nicht entschieden (docs/OPEN_ITEMS.md 2n).
fn finish_quit<R: Runtime>(app: &AppHandle<R>, windows: BTreeMap<String, Saved>) {
    log_unsaved(&windows, std::io::stderr());
    app.exit(0);
}

/// Nicht mit `eprintln!`: Das bricht ab, wenn die Ausgabe geschlossen ist, und Weile ließe sich nie mehr beenden.
fn log_unsaved(windows: &BTreeMap<String, Saved>, mut out: impl std::io::Write) {
    for (label, saved) in windows.iter().filter(|(_, s)| **s != Saved::All) {
        let _ = writeln!(out, "weile: Beenden, Fenster {label}: {saved:?}");
    }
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
    api.prevent_close();
    match action {
        CloseAction::Hide => hide_main(app),
        CloseAction::Ask => {
            let _ = app.emit(EVENT_ASK, ());
        }
        CloseAction::Quit => request_quit(app),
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
    fn answered_hides_disabled_quits_quitting_hides() {
        let mut st = Status {
            asked: true,
            ..Status::default()
        };
        assert_eq!(on_close(&mut st), CloseAction::Hide);
        st.enabled = false;
        assert_eq!(on_close(&mut st), CloseAction::Quit);
        // Es speichert noch: Ginge das Fenster zu, bräche das ab.
        st.quitting = true;
        assert_eq!(on_close(&mut st), CloseAction::Hide);
    }

    const LONG: Duration = Duration::from_secs(20);

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn quitting_waits_for_every_window() {
        let answers = Answers::default();
        answers.put("main", false);
        let late = answers.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            late.put("doc-1", true);
        });
        let r = answers.wait(&labels(&["main", "doc-1"]), |_| true, LONG);
        t.join().unwrap();
        assert_eq!(
            r.into_iter().collect::<Vec<_>>(),
            [
                ("doc-1".to_string(), Saved::Unsaved),
                ("main".to_string(), Saved::All)
            ]
        );
    }

    #[test]
    fn a_closed_window_needs_no_answer_a_silent_one_ends_with_the_deadline() {
        let answers = Answers::default();
        answers.put("main", false);
        let asked = labels(&["main", "doc-1", "doc-2"]);
        let r = answers.wait(&asked, |l| l != "doc-1", Duration::from_millis(60));
        assert_eq!(r.get("main"), Some(&Saved::All));
        assert_eq!(r.get("doc-1"), None);
        assert_eq!(r.get("doc-2"), Some(&Saved::NoAnswer));
    }

    /// Mit echten (nachgebauten) Fenstern: Alle werden gefragt, ein zweites Beenden ändert nichts.
    #[test]
    fn requesting_twice_asks_all_windows_and_finishes_once() {
        use tauri::{Listener, WebviewUrl, WebviewWindowBuilder};
        let app = tauri::test::mock_app();
        app.manage(State::default());
        app.manage(Answers::default());
        let asked = Arc::new(Mutex::new(Vec::new()));
        for label in ["main", "doc-1"] {
            let w = WebviewWindowBuilder::new(&app, label, WebviewUrl::default())
                .build()
                .unwrap();
            let asked = asked.clone();
            w.listen(EVENT_QUIT, move |_| asked.lock().unwrap().push(label));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..2 {
            let tx = tx.clone();
            quit_when_saved(app.handle(), LONG, move |_, r| tx.send(r).unwrap());
        }
        drop(tx);
        let answers = app.state::<Answers>();
        answers.put("main", false);
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        answers.put("doc-1", false);
        assert_eq!(rx.recv_timeout(LONG).unwrap().len(), 2);
        assert!(rx.recv().is_err(), "nur einmal beenden");
        let mut asked = asked.lock().unwrap().clone();
        asked.sort_unstable();
        assert_eq!(asked, ["doc-1", "main"]);
    }

    /// Beendet wird immer, auch ohne Antwort und wenn niemand mehr die Ausgabe liest (Terminal geschlossen).
    #[test]
    fn quits_whatever_the_windows_answered_and_with_a_closed_stderr() {
        struct Closed;
        impl std::io::Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let app = tauri::test::mock_app();
        app.manage(State::default());
        app.manage(Answers::default());
        for label in ["main", "doc-1", "doc-2"] {
            let url = tauri::WebviewUrl::default();
            tauri::WebviewWindowBuilder::new(&app, label, url)
                .build()
                .unwrap();
        }
        app.state::<Answers>().put("main", false);
        app.state::<Answers>().put("doc-1", true); // „doc-2“ antwortet nie
        let (tx, rx) = std::sync::mpsc::channel();
        let deadline = Duration::from_millis(100);
        quit_when_saved(app.handle(), deadline, move |_, windows| {
            log_unsaved(&windows, Closed);
            tx.send(windows).unwrap();
        });
        let windows: Vec<_> = rx.recv_timeout(LONG).unwrap().into_values().collect();
        assert_eq!(windows, [Saved::Unsaved, Saved::NoAnswer, Saved::All]);
        let mut out = Vec::new();
        log_unsaved(
            &BTreeMap::from([("doc-1".into(), Saved::Unsaved)]),
            &mut out,
        );
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "weile: Beenden, Fenster doc-1: Unsaved\n"
        );
    }

    /// Während des Beendens geht kein Fenster mehr auf und keine Schnellnotiz los: Darin Getipptes wäre weg.
    #[test]
    fn nothing_opens_while_quitting() {
        use tauri::Listener;
        let app = tauri::test::mock_app();
        app.manage(State::default());
        let notes = Arc::new(Mutex::new(0));
        let seen = notes.clone();
        app.listen_any(crate::quick_note::Kind::Note.event(), move |_| {
            *seen.lock().unwrap() += 1;
        });
        crate::windows::open(app.handle(), "a").unwrap();
        on_menu(app.handle(), MENU_NEW_NOTE);
        app.state::<State>().lock().unwrap().quitting = true;
        assert!(crate::windows::open(app.handle(), "b").is_err());
        on_menu(app.handle(), MENU_NEW_NOTE);
        assert!(app.get_webview_window("doc-a").is_some());
        assert!(app.get_webview_window("doc-b").is_none());
        assert_eq!(*notes.lock().unwrap(), 1);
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
