//! Weiterlaufen im Hintergrund: Schließen versteckt das Hauptfenster (abschaltbar), ein
//! Tray-Symbol holt es zurück, Beenden geht über Tray, Strg/⌘+Q oder die Befehlspalette.
//!
//! Damit beim Beenden nichts verloren geht, beendet Rust nicht sofort: Es meldet allen Fenstern
//! `quit-requested`. Jedes speichert Ausstehendes und antwortet mit `quit_ready`. Haben alle
//! geantwortet oder sind zu, spätestens nach [`QUIT_TIMEOUT`], wird beendet. Steht dann noch etwas da, das
//! nicht gespeichert ist, oder hat ein Fenster nicht geantwortet, fragt vorher eines der Fenster ([`ask`]),
//! und wenn keines dazu in der Lage ist, das System. Alle Wege (Kürzel in jedem
//! Fenster, Menü, Tray, Schließen ohne Hintergrundbetrieb) führen über [`request_quit`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use weile_core::tr;

use serde::{Deserialize, Serialize};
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
/// Ein Fenster soll fragen (oder ein anderes fragt, dann nicht mehr dieses): [`QuitQuestion`].
pub const EVENT_QUESTION: &str = "quit-question";
/// Es wird doch nicht beendet: Die Fenster nehmen wieder Eingaben an.
pub const EVENT_CANCELLED: &str = "quit-cancelled";
/// So lange darf es dauern, bis die Frage in einem Fenster steht. Danach fragt ein anderes oder das System.
const SHOWN_TIMEOUT: Duration = Duration::from_secs(2);
const ASK_STEP: Duration = Duration::from_millis(100);
/// So schnell antwortet kaum jemand: Der Dialog des Systems war vielleicht gar nicht zu sehen (Windows meldet das als
/// „Abbrechen“). Es kann aber auch eine gehaltene Taste gewesen sein.
const NOT_SEEN: Duration = Duration::from_millis(200);
/// Wer danach so bald noch einmal in Tray oder Menü „Beenden“ wählt, meint es auch ohne diesen Dialog.
const INSIST_WITHIN: Duration = Duration::from_secs(10);
/// Erst danach beendet ein zweites „Beenden“ über dem Dialog des Systems: Eines von vorhin meinte ihn nicht.
const AGAIN_AFTER: Duration = Duration::from_secs(1);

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
    show_window(app, "main");
}

fn show_window<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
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

/// Text, der sich nicht speichern ließ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct UnsavedText {
    pub title: String,
    pub text: String,
}

/// Ein Fenster, in dem etwas offen ist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct QuitWindow {
    main: bool,
    /// Name eines Notizfensters; leer, wenn er nicht zu haben war.
    title: String,
    /// `false`: Es hat nicht geantwortet, also ist unbekannt, ob dort noch etwas steht.
    answered: bool,
    texts: Vec<UnsavedText>,
    /// Das Speichern wird weiter versucht. Text einer endgültig gelöschten Notiz ist nur noch zu kopieren.
    retrying: bool,
}

/// Was ein Fenster auf [`EVENT_QUIT`] antwortet.
#[derive(Debug, Clone)]
struct Answer {
    saved: Saved,
    texts: Vec<UnsavedText>,
    retrying: bool,
}

/// Die Frage vor dem Beenden.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct QuitQuestion {
    round: u64,
    /// Zählt, wie oft gefragt wurde; das Fenster bestätigt damit, dass die Frage zu sehen ist.
    ask: u64,
    /// Kennung des Fensters, das fragt.
    asker: String,
    /// Leer: Inzwischen ist alles gespeichert.
    windows: Vec<QuitWindow>,
}

#[derive(Default)]
struct Round {
    /// Zählt die Versuche zu beenden. Was ein Fenster zu einem abgebrochenen meldet, gilt nicht mehr.
    number: u64,
    /// Fenster, die [`EVENT_QUIT`] hören. Auf andere wird nicht gewartet: Sie laden noch, darin steht nichts.
    listening: BTreeSet<String>,
    windows: BTreeMap<String, Answer>,
    ask: u64,
    asker: Option<String>,
    shown: bool,
    /// Während gefragt wird, wurde noch einmal Beenden verlangt.
    again: bool,
    /// Es fragt der Dialog des Systems.
    native: bool,
    /// Der Dialog des Systems kam eben sofort zurück. Gilt nur, bis wieder beendet oder abgebrochen wird.
    unseen: Option<Instant>,
    /// Gleich danach wurde in Tray oder Menü noch einmal „Beenden“ gewählt: Diesmal geht es ohne diesen Dialog,
    /// solange auch kein Fenster fragen konnte.
    insisted: bool,
}

/// Antworten der Fenster auf [`EVENT_QUIT`], nach Kennung, und die Frage, die daraus wird.
#[derive(Default, Clone)]
pub struct Answers(Arc<Mutex<Round>>);

impl Answers {
    /// Beenden muss immer gehen, auch wenn ein anderer Thread mit der Sperre abgestürzt ist.
    fn round(&self) -> MutexGuard<'_, Round> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ein Fenster hört von jetzt an auf [`EVENT_QUIT`]. Liefert die Nummer des Versuchs.
    fn listen(&self, label: &str) -> u64 {
        let mut r = self.round();
        r.listening.insert(label.to_string());
        r.number
    }

    /// Das Fenster ist zu oder lädt neu.
    pub fn forget(&self, label: &str) {
        let mut r = self.round();
        r.listening.remove(label);
        r.windows.remove(label);
    }

    /// Ein Fenster hat gespeichert, was ging; auch später noch einmal, wenn sich daran etwas ändert.
    pub fn answer(
        &self,
        label: &str,
        round: u64,
        unsaved: bool,
        texts: Vec<UnsavedText>,
        retrying: bool,
    ) {
        let mut r = self.round();
        if r.number == round {
            let saved = if unsaved { Saved::Unsaved } else { Saved::All };
            let answer = Answer {
                saved,
                texts,
                retrying,
            };
            r.windows.insert(label.to_string(), answer);
        }
    }

    /// Die Frage ist zu sehen.
    pub fn shown(&self, ask: u64) {
        let mut r = self.round();
        if r.ask == ask {
            r.shown = true;
            r.insisted = false; // Ein Fenster kann doch fragen; stürzt es noch ab, ist das ein neuer Fall.
        }
    }

    #[cfg(test)]
    fn put(&self, label: &str, unsaved: bool) {
        let round = self.round().number;
        self.answer(label, round, unsaved, Vec::new(), unsaved);
    }

    fn listens(&self, label: &str) -> bool {
        self.round().listening.contains(label)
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
            let mut result: BTreeMap<_, _> = {
                let r = self.round(); // `open` braucht die Sperre selbst
                r.windows
                    .iter()
                    .map(|(l, a)| (l.clone(), a.saved))
                    .collect()
            };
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

/// Ein Fenster hört von jetzt an auf [`EVENT_QUIT`]: Nummer des Versuchs, und ob er schon läuft. Beides gehört zusammen,
/// also unter der Sperre, die auch [`cancel_quit`] nimmt.
pub fn listen<R: Runtime>(app: &AppHandle<R>, label: &str) -> (u64, bool) {
    let state = app.state::<State>();
    let st = state.lock().unwrap_or_else(PoisonError::into_inner);
    (app.state::<Answers>().listen(label), st.quitting)
}

/// Ein Fenster verlangt Beenden. Über dem Dialog des Systems zählt das nicht: Fing es sich gerade wieder, kann es ein
/// Tastendruck von vorhin sein.
pub fn request_quit_from_window<R: Runtime>(app: &AppHandle<R>) {
    let on_native = {
        let answers = app.state::<Answers>();
        let r = answers.round();
        r.native
    };
    if !on_native {
        request_quit(app);
    }
}

/// Beenden anfordern. Weitere Aufrufe, während die Fenster noch speichern, ändern nichts (sonst beendete
/// eine gehaltene Taste sofort); steht schon die Frage da, kommt sie noch einmal nach vorn.
pub fn request_quit<R: Runtime>(app: &AppHandle<R>) {
    quit_when_saved(app, false, QUIT_TIMEOUT, finish_quit);
}

fn quit_when_saved<R: Runtime>(
    app: &AppHandle<R>,
    from_menu: bool,
    timeout: Duration,
    finish: impl FnOnce(&AppHandle<R>, BTreeMap<String, Saved>) + Send + 'static,
) {
    let answers = app.state::<Answers>().inner().clone();
    let (already, round) = {
        let state = app.state::<State>();
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        let already = std::mem::replace(&mut st.quitting, true);
        let mut r = answers.round();
        if !already {
            let unseen = r.unseen.take();
            r.insisted = from_menu && unseen.is_some_and(|at| at.elapsed() < INSIST_WITHIN);
        }
        (already, r.number)
    };
    if already {
        answers.round().again = true;
        return;
    }
    let asked: Vec<String> = app.webview_windows().into_keys().collect();
    let _ = app.emit(EVENT_QUIT, round);
    let app = app.clone();
    std::thread::spawn(move || {
        let open = |label: &str| app.get_webview_window(label).is_some() && answers.listens(label);
        let result = answers.wait(&asked, open, timeout);
        finish(&app, result);
    });
}

/// Die eine Stelle, an der feststeht, was jedes Fenster gespeichert hat: beenden oder vorher fragen.
fn finish_quit<R: Runtime>(app: &AppHandle<R>, windows: BTreeMap<String, Saved>) {
    log_unsaved(&windows, std::io::stderr());
    let all_saved = windows.values().all(|s| *s == Saved::All);
    if all_saved || ask(app, windows.keys(), SHOWN_TIMEOUT, native_question) {
        app.exit(0);
    }
}

/// Doch nicht beenden: Alles ist wieder wie vorher, und ein späteres Beenden fragt neu.
pub fn cancel_quit<R: Runtime>(app: &AppHandle<R>) {
    end_round(app, None);
}

fn end_round<R: Runtime>(app: &AppHandle<R>, unseen: Option<Instant>) {
    let next = {
        let state = app.state::<State>();
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.quitting = false;
        let answers = app.state::<Answers>();
        let mut r = answers.round();
        let listening = std::mem::take(&mut r.listening);
        *r = Round {
            number: r.number + 1,
            ask: r.ask,
            unseen,
            listening,
            ..Round::default()
        };
        r.number
    };
    let _ = app.emit(EVENT_CANCELLED, next);
}

/// Fragt, ob trotzdem beendet werden soll, in dem Fenster, das den Text hat; kann es das nicht (eingefroren, abgestürzt),
/// in einem anderen, sonst mit `native`. `false`: abgebrochen. „Trotzdem beenden“ beendet Weile sofort und kehrt nie hierher
/// zurück. `known`: Fenster, die geantwortet haben oder hätten antworten sollen.
fn ask<'a, R: Runtime>(
    app: &AppHandle<R>,
    known: impl Iterator<Item = &'a String>,
    timeout: Duration,
    native: impl Fn(&AppHandle<R>, &[QuitWindow]) -> Receiver<bool>,
) -> bool {
    let answers = app.state::<Answers>().inner().clone();
    let round = answers.round().number;
    // Der Name ist nur über den Haupt-Thread zu haben: einmal genügt.
    let titles: Vec<(&String, String)> = known.map(|l| (l, window_name(app, l))).collect();
    let is_open = |l: &str| app.get_webview_window(l).is_some() && answers.listens(l);
    let open_windows = || {
        let r = answers.round();
        let unsaved = titles.iter().filter_map(|(label, title)| {
            let (answered, texts, retrying) = match r.windows.get(*label) {
                Some(a) if a.saved == Saved::All => return None,
                Some(a) => (true, a.texts.clone(), a.retrying),
                None if r.listening.contains(*label) => (false, Vec::new(), false),
                None => return None, // zu oder neu geladen
            };
            let window = QuitWindow {
                main: *label == "main",
                title: title.clone(),
                answered,
                texts,
                retrying,
            };
            Some((*label, window))
        });
        unsaved.collect::<Vec<_>>()
    };
    let mut silent = BTreeSet::new();
    loop {
        let windows = open_windows();
        if answers.round().number != round {
            return false;
        }
        if windows.is_empty() {
            return true; // Inzwischen ist alles gespeichert, und niemand sieht eine Frage.
        }
        // Wer antwortet, kann fragen; am besten dort, wo der Text steht, und davon das Fenster vorn.
        let able =
            |l: &str| is_open(l) && !silent.contains(l) && answers.round().windows.contains_key(l);
        let focused = |l: &str| {
            let window = app.get_webview_window(l);
            window.is_some_and(|w| w.is_focused().unwrap_or(false))
        };
        let holders: Vec<&String> = windows
            .iter()
            .map(|(l, _)| *l)
            .filter(|l| able(l))
            .collect();
        let all = titles.iter().map(|(l, _)| *l);
        let asker = holders
            .iter()
            .copied()
            .find(|l| focused(l))
            .or(holders.first().copied())
            .or_else(|| all.clone().find(|l| *l == "main" && able(l)))
            .or_else(|| all.clone().find(|l| able(l)));
        let Some(asker) = asker else {
            let windows: Vec<_> = windows.into_iter().map(|(_, w)| w).collect();
            return ask_native(app, round, &windows, native);
        };
        let ask = {
            let mut r = answers.round();
            if r.number != round {
                return false;
            }
            r.ask += 1;
            r.asker = Some(asker.clone());
            (r.shown, r.again) = (false, false);
            r.ask
        };
        show_window(app, asker);
        let deadline = Instant::now() + timeout;
        let mut sent = None;
        loop {
            let windows = open_windows();
            let (shown, again) = {
                let mut r = answers.round();
                if r.number != round {
                    return false;
                }
                // Erst wieder, wenn die Frage zu sehen ist: Eine gehaltene Taste hielte sonst die Frist auf.
                (r.shown, r.shown && std::mem::take(&mut r.again))
            };
            if again || !is_open(asker) {
                break;
            }
            if !shown && Instant::now() >= deadline {
                silent.insert(asker.clone());
                break;
            }
            if sent.as_ref() != Some(&windows) {
                let question = QuitQuestion {
                    round,
                    ask,
                    asker: asker.clone(),
                    windows: windows.iter().map(|(_, w)| w.clone()).collect(),
                };
                let _ = app.emit(EVENT_QUESTION, question);
                sent = Some(windows);
            }
            std::thread::sleep(ASK_STEP);
        }
    }
}

/// Kein Fenster kann fragen: `native` tut es. Von da an gilt nur diese Frage; ein Fenster, das sich wieder fängt, zeigt keine
/// zweite.
fn ask_native<R: Runtime>(
    app: &AppHandle<R>,
    round: u64,
    windows: &[QuitWindow],
    native: impl Fn(&AppHandle<R>, &[QuitWindow]) -> Receiver<bool>,
) -> bool {
    let answers = app.state::<Answers>().inner().clone();
    let ask = {
        let mut r = answers.round();
        if r.number != round {
            return false;
        }
        if r.insisted {
            return true; // Weile muss sich immer beenden lassen.
        }
        r.ask += 1;
        (r.asker, r.shown, r.again, r.native) = (None, false, false, true);
        r.ask
    };
    let nobody = QuitQuestion {
        round,
        ask,
        asker: String::new(),
        windows: Vec::new(),
    };
    let _ = app.emit(EVENT_QUESTION, nobody);
    let opened = Instant::now();
    let answer = native(app, windows);
    loop {
        let answered = answer.recv_timeout(ASK_STEP);
        let again = {
            let mut r = answers.round();
            if r.number != round {
                return false;
            }
            std::mem::take(&mut r.again) && opened.elapsed() >= AGAIN_AFTER
        };
        match answered {
            Ok(false) => {
                end_round(app, (opened.elapsed() < NOT_SEEN).then(Instant::now));
                return false;
            }
            Err(RecvTimeoutError::Timeout) if !again => {}
            // Ja, noch einmal „Beenden“, oder er kam gar nicht zustande.
            _ => return true,
        }
    }
}

fn window_name<R: Runtime>(app: &AppHandle<R>, label: &str) -> String {
    let window = app.get_webview_window(label);
    let title = window.and_then(|w| w.title().ok()).unwrap_or_default();
    title.strip_suffix(" – Weile").unwrap_or(&title).to_string()
}

/// Dialog des Systems. `true`: beenden. Endet ohne Antwort, wenn er sich nicht öffnen lässt.
///
/// Der erste Knopf hat überall den Fokus. Escape und das Schließen des Dialogs meldet das Plugin als letzten Knopf; bei
/// zweien hieße das „Trotzdem beenden“, sobald „Abbrechen“ der erste ist. Deshalb drei.
fn native_question<R: Runtime>(app: &AppHandle<R>, windows: &[QuitWindow]) -> Receiver<bool> {
    use tauri_plugin_dialog::{
        DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let quit = tr!("Trotzdem beenden", "Quit anyway");
    app.dialog()
        .message(native_text(windows))
        .title(tr!(
            "Nicht alles ist gespeichert",
            "Not everything is saved"
        ))
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            tr!("Weile offen lassen", "Keep Weile open"),
            quit.clone(),
            tr!("Abbrechen", "Cancel"),
        ))
        .show_with_result(move |chosen| {
            let _ = tx.send(chosen == MessageDialogResult::Custom(quit));
        });
    rx
}

fn native_text(windows: &[QuitWindow]) -> String {
    let mut lines: Vec<String> = Vec::new();
    for w in windows {
        let name = match w.title.as_str() {
            _ if w.main => tr!("Das Hauptfenster", "The main window"),
            "" => tr!("Ein Notizfenster", "A note window"),
            title => tr!("Das Fenster „{title}“", "The window “{title}”"),
        };
        lines.push(if w.answered && !w.texts.is_empty() {
            let titles: Vec<_> = w
                .texts
                .iter()
                .map(|x| match x.title.trim() {
                    "" => tr!("Notiz ohne Titel", "Untitled note"),
                    title => title.to_string(),
                })
                .collect();
            let titles = titles.join(", ");
            tr!("Nicht gespeichert: {titles}", "Not saved: {titles}")
        } else {
            tr!(
                "{name} antwortet nicht. Vielleicht steht dort Text, der nicht gespeichert ist.",
                "{name} does not respond. It may contain text that is not saved."
            )
        });
    }
    lines.push(tr!(
        "Beendest du Weile jetzt, geht das verloren.",
        "If you quit Weile now, this will be lost."
    ));
    lines.join("\n\n")
}

/// Nicht mit `eprintln!`: Das bricht ab, wenn die Ausgabe geschlossen ist, und Weile ließe sich nie mehr beenden.
fn log_unsaved(windows: &BTreeMap<String, Saved>, mut out: impl std::io::Write) {
    for (label, saved) in windows.iter().filter(|(_, s)| **s != Saved::All) {
        let _ = writeln!(out, "weile: Beenden, Fenster {label}: {saved:?}");
    }
}

/// Schließen-Knopf des Hauptfensters.
pub fn on_close_requested<R: Runtime>(window: &tauri::Window<R>, api: &tauri::CloseRequestApi) {
    if window.label() == "main" {
        api.prevent_close();
        close_main(window.app_handle());
    }
}

fn close_main<R: Runtime>(app: &AppHandle<R>) {
    // Es fragt gerade, ob beendet werden soll: Schließen heißt dann „Abbrechen“.
    let asks = {
        let answers = app.state::<Answers>();
        let r = answers.round();
        r.shown && r.asker.as_deref() == Some("main")
    };
    if asks {
        cancel_quit(app);
        return;
    }
    let action = {
        let state = app.state::<State>();
        let mut st = state.lock().expect("Hintergrund-Status");
        on_close(&mut st)
    };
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
        MENU_QUIT => quit_when_saved(app, true, QUIT_TIMEOUT, finish_quit),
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
            app.state::<Answers>().listen(label);
            let asked = asked.clone();
            w.listen(EVENT_QUIT, move |_| asked.lock().unwrap().push(label));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        for _ in 0..2 {
            let tx = tx.clone();
            quit_when_saved(app.handle(), false, LONG, move |_, r| tx.send(r).unwrap());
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
            app.state::<Answers>().listen(label);
        }
        app.state::<Answers>().put("main", false);
        app.state::<Answers>().put("doc-1", true); // „doc-2“ antwortet nie
        let (tx, rx) = std::sync::mpsc::channel();
        let deadline = Duration::from_millis(100);
        quit_when_saved(app.handle(), false, deadline, move |_, windows| {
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

    type MockApp = tauri::App<tauri::test::MockRuntime>;

    /// App mit diesen Fenstern, die alle auf das Beenden hören.
    fn app_with(windows: &[&str]) -> MockApp {
        let app = tauri::test::mock_app();
        app.manage(State::default());
        app.manage(Answers::default());
        for label in windows {
            let url = tauri::WebviewUrl::default();
            tauri::WebviewWindowBuilder::new(&app, *label, url)
                .build()
                .unwrap();
            app.state::<Answers>().listen(label);
        }
        app
    }

    /// Ein Fenster, das noch lädt, kann keinen Text haben: Darauf wird nicht gewartet. Hört es erst während des
    /// Wartens zu, schon.
    #[test]
    fn a_window_that_does_not_listen_yet_is_not_waited_for() {
        let app = app_with(&["main", "doc-1"]);
        let answers = app.state::<Answers>();
        answers.forget("main");
        let (tx, rx) = std::sync::mpsc::channel();
        quit_when_saved(app.handle(), false, LONG, move |_, r| tx.send(r).unwrap());
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        answers.listen("main");
        answers.put("doc-1", false);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        answers.forget("main");
        assert_eq!(rx.recv_timeout(LONG).unwrap().len(), 1);
    }

    fn text(title: &str) -> Vec<UnsavedText> {
        vec![UnsavedText {
            title: title.into(),
            text: "Milch".into(),
        }]
    }

    /// Dialog des Systems, der gleich so antwortet.
    fn says(quit: bool) -> impl Fn() -> Receiver<bool> + Send + 'static {
        move || {
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(quit).unwrap();
            rx
        }
    }

    /// Dialog des Systems, der offen bleibt: meldet, dass er da ist, und mit welchem Ende man ihn beantwortet.
    fn stays_open() -> (
        impl Fn() -> Receiver<bool> + Send + 'static,
        Receiver<std::sync::mpsc::Sender<bool>>,
    ) {
        let (opened, dialogs) = std::sync::mpsc::channel();
        let native = move || {
            let (tx, rx) = std::sync::mpsc::channel();
            opened.send(tx).unwrap();
            rx
        };
        (native, dialogs)
    }

    /// Beginnt das Beenden und fragt. Liefert die Fragen und am Ende die Entscheidung; `native` ist die Antwort im Dialog
    /// des Systems.
    #[allow(clippy::type_complexity)]
    fn asking(
        app: &MockApp,
        native: impl Fn() -> Receiver<bool> + Send + 'static,
    ) -> (
        std::sync::mpsc::Receiver<serde_json::Value>,
        std::sync::mpsc::Receiver<(bool, Vec<QuitWindow>)>,
    ) {
        asking_from(app, false, native)
    }

    #[allow(clippy::type_complexity)]
    fn asking_from(
        app: &MockApp,
        from_menu: bool,
        native: impl Fn() -> Receiver<bool> + Send + 'static,
    ) -> (
        std::sync::mpsc::Receiver<serde_json::Value>,
        std::sync::mpsc::Receiver<(bool, Vec<QuitWindow>)>,
    ) {
        use tauri::Listener;
        let (tx, questions) = std::sync::mpsc::channel();
        app.listen_any(EVENT_QUESTION, move |e| {
            let _ = tx.send(serde_json::from_str(e.payload()).unwrap());
        });
        let (tx, end) = std::sync::mpsc::channel();
        let deadline = Duration::from_millis(300);
        quit_when_saved(app.handle(), from_menu, deadline, move |app, windows| {
            let seen = Mutex::new(Vec::new());
            let quit = ask(app, windows.keys(), deadline, |_, windows| {
                *seen.lock().unwrap() = windows.to_vec();
                native()
            });
            tx.send((quit, seen.into_inner().unwrap())).unwrap();
        });
        (questions, end)
    }

    #[test]
    fn asks_in_the_window_with_the_text_and_cancelling_starts_afresh() {
        let app = app_with(&["main", "doc-1"]);
        let answers = app.state::<Answers>();
        let (questions, end) = asking(&app, says(true));
        answers.answer("doc-1", 0, true, text("Einkauf"), true);
        answers.answer("main", 0, false, Vec::new(), false);
        let q = questions.recv_timeout(LONG).unwrap();
        assert_eq!(
            q,
            serde_json::json!({ "round": 0, "ask": 1, "asker": "doc-1", "windows": [
                { "main": false, "title": "", "answered": true, "texts": [{ "title": "Einkauf", "text": "Milch" }], "retrying": true }
            ] })
        );
        answers.shown(1);
        // Was sich ändert, steht gleich da, auch wenn am Ende alles gespeichert ist.
        answers.answer("doc-1", 0, false, Vec::new(), false);
        let q = questions.recv_timeout(LONG).unwrap();
        assert_eq!(
            (&q["ask"], &q["windows"]),
            (&1.into(), &serde_json::json!([]))
        );
        // Noch einmal „Beenden“: Die Frage kommt wieder nach vorn und muss wieder zu sehen sein.
        answers.answer("doc-1", 0, true, text("Einkauf"), true);
        questions.recv_timeout(LONG).unwrap();
        request_quit(app.handle());
        assert_eq!(questions.recv_timeout(LONG).unwrap()["ask"], 2);
        answers.shown(2);

        cancel_quit(app.handle());
        assert_eq!(end.recv_timeout(LONG).unwrap(), (false, vec![]));
        assert!(!is_quitting(app.handle()));
        // Eine Antwort von eben zählt beim nächsten Mal nicht: Seitdem kann Neues dastehen.
        answers.answer("doc-1", 0, false, Vec::new(), false);
        answers.answer("main", 0, false, Vec::new(), false);
        let (questions, _end) = asking(&app, says(true));
        answers.answer("main", 1, true, text("Brief"), true);
        let q = questions.recv_timeout(LONG).unwrap();
        assert_eq!((&q["round"], &q["asker"]), (&1.into(), &"main".into()));
        let windows: Vec<_> = (0..2)
            .map(|i| (&q["windows"][i]["main"], &q["windows"][i]["answered"]))
            .map(|(main, answered)| (main.as_bool().unwrap(), answered.as_bool().unwrap()))
            .collect();
        assert_eq!(windows, [(false, false), (true, true)]);
        cancel_quit(app.handle());
    }

    /// Ein eingefrorenes Fenster hält nichts auf: Erst fragt ein anderes, dann das System.
    #[test]
    fn a_window_that_cannot_show_the_question_does_not_block() {
        for native in [true, false] {
            let app = app_with(&["main", "doc-1", "doc-2"]);
            let answers = app.state::<Answers>();
            let (questions, end) = asking(&app, says(native));
            answers.answer("main", 0, false, Vec::new(), false);
            answers.answer("doc-1", 0, true, text("Einkauf"), true); // danach eingefroren; „doc-2“ antwortet nie
            let askers: Vec<_> = (0..2)
                .map(|_| questions.recv_timeout(LONG).unwrap()["asker"].clone())
                .collect();
            assert_eq!(askers, ["doc-1", "main"]);
            let (quit, windows) = end.recv_timeout(LONG).unwrap();
            assert_eq!(quit, native);
            assert_eq!(is_quitting(app.handle()), native);
            assert_eq!(
                native_text(&windows),
                "Nicht gespeichert: Einkauf\n\n\
                 Ein Notizfenster antwortet nicht. Vielleicht steht dort Text, der nicht gespeichert ist.\n\n\
                 Beendest du Weile jetzt, geht das verloren."
            );
        }
    }

    /// Kommt ein Fenster wieder zu sich, während der Dialog des Systems offen ist, steht dort keine zweite Frage, und was
    /// der Dialog nach dem Abbrechen noch sagt, gilt nicht mehr.
    #[test]
    fn only_the_native_dialog_asks_once_it_is_open() {
        let app = app_with(&["main"]);
        let answers = app.state::<Answers>();
        let (native, dialogs) = stays_open();
        let (questions, end) = asking(&app, native);
        answers.answer("main", 0, true, text("Einkauf"), true);
        let dialog = dialogs.recv_timeout(LONG).unwrap();
        // Das Fenster arbeitet jetzt alles ab, was sich angesammelt hat: Die letzte Frage ist an niemanden gerichtet.
        let q: Vec<_> = questions.try_iter().collect();
        assert_eq!(q[0]["asker"], "main");
        assert_eq!(q.last().unwrap()["asker"], "");
        answers.shown(1);
        close_main(app.handle()); // auch das ist keine Antwort auf die alte Frage
        assert!(is_quitting(app.handle()));

        cancel_quit(app.handle());
        assert!(!end.recv_timeout(LONG).unwrap().0);
        let _ = dialog.send(true);
        // Der nächste Versuch läuft unbeirrt.
        let (native, dialogs) = stays_open();
        let (_questions, end) = asking(&app, native);
        let dialog = dialogs.recv_timeout(LONG).unwrap();
        std::thread::sleep(NOT_SEEN);
        dialog.send(false).unwrap();
        assert!(!end.recv_timeout(LONG).unwrap().0);
        assert!(!is_quitting(app.handle()));
    }

    /// Weile lässt sich immer beenden, auch wenn der Dialog des Systems nicht zu sehen ist.
    #[test]
    fn quitting_again_over_the_native_dialog_quits() {
        let app = app_with(&["main"]);
        let (native, dialogs) = stays_open();
        let (_questions, end) = asking(&app, native);
        let _dialog = dialogs.recv_timeout(LONG).unwrap();
        // Von eben, oder ein Tastendruck, den ein Fenster erst jetzt weitergibt: nicht gemeint.
        request_quit(app.handle());
        std::thread::sleep(AGAIN_AFTER);
        request_quit_from_window(app.handle());
        assert!(end.recv_timeout(ASK_STEP * 3).is_err());
        request_quit(app.handle());
        assert!(end.recv_timeout(LONG).unwrap().0);
    }

    /// Ein gehaltenes Escape schließt den Dialog des Systems sofort. Später wird trotzdem wieder gefragt.
    #[test]
    fn a_dialog_that_came_back_at_once_is_shown_again_next_time() {
        let app = app_with(&["main"]);
        let (_questions, end) = asking(&app, says(false));
        assert!(!end.recv_timeout(LONG).unwrap().0);
        let (native, dialogs) = stays_open();
        let (_questions, end) = asking(&app, native);
        let dialog = dialogs.recv_timeout(LONG).expect("der Dialog geht auf");
        assert!(end.recv_timeout(ASK_STEP * 3).is_err());
        dialog.send(false).unwrap();
        assert!(!end.recv_timeout(LONG).unwrap().0);
    }

    /// Weile lässt sich immer beenden, auch wenn der Dialog des Systems nie zu sehen ist: Wer gleich noch einmal in Tray oder
    /// Menü „Beenden“ wählt, meint es. Zu spät, nach einem Versuch dazwischen oder aus einem Fenster gilt das nicht.
    #[test]
    fn choosing_quit_again_right_after_a_dialog_that_came_back_at_once_quits() {
        let quits_unasked = |from_menu: bool, between: &dyn Fn(&MockApp)| {
            let app = app_with(&["main"]);
            let (_questions, end) = asking_from(&app, true, says(false));
            assert!(!end.recv_timeout(LONG).unwrap().0);
            between(&app);
            let (native, dialogs) = stays_open();
            let (_questions, end) = asking_from(&app, from_menu, native);
            if let Ok((quit, _)) = end.recv_timeout(Duration::from_millis(700)) {
                assert!(quit && dialogs.try_recv().is_err());
                return true;
            }
            assert!(dialogs.try_recv().is_ok());
            cancel_quit(app.handle());
            false
        };
        assert!(quits_unasked(true, &|_| {}));
        assert!(!quits_unasked(false, &|_| {}));
        assert!(!quits_unasked(true, &|app| {
            let late = Instant::now().checked_sub(INSIST_WITHIN);
            app.state::<Answers>().round().unseen = Some(late.unwrap());
        }));
        assert!(!quits_unasked(true, &|app| cancel_quit(app.handle())));
        // Ein Versuch aus einem Fenster dazwischen, bei dem der Dialog zu sehen war.
        assert!(!quits_unasked(true, &|app| {
            let (native, dialogs) = stays_open();
            let (_questions, end) = asking(app, native);
            let dialog = dialogs.recv_timeout(LONG).unwrap();
            std::thread::sleep(NOT_SEEN);
            dialog.send(false).unwrap();
            assert!(!end.recv_timeout(LONG).unwrap().0);
        }));
    }

    /// Das gilt nur für diesen Moment: Konnte ein Fenster doch fragen und stürzt später ab, fragt das System.
    #[test]
    fn a_window_that_asked_after_all_ends_the_insisting() {
        let app = app_with(&["main", "doc-1"]);
        let (_questions, end) = asking_from(&app, true, says(false));
        assert!(!end.recv_timeout(LONG).unwrap().0);
        let answers = app.state::<Answers>();
        let round = answers.round().number;
        let (native, dialogs) = stays_open();
        let (questions, end) = asking_from(&app, true, native);
        answers.answer("doc-1", round, true, text("Einkauf"), true); // „main“ antwortet nie
        let q = questions.recv_timeout(LONG).unwrap();
        assert_eq!(q["asker"], "doc-1");
        answers.shown(q["ask"].as_u64().unwrap());
        std::thread::sleep(ASK_STEP * 3);
        answers.forget("doc-1");
        let dialog = dialogs.recv_timeout(LONG).expect("der Dialog geht auf");
        dialog.send(false).unwrap();
        assert!(!end.recv_timeout(LONG).unwrap().0);
    }

    /// Schließen des Hauptfensters: „Abbrechen“, solange dort die Frage steht, sonst wird es während des Beendens versteckt.
    #[test]
    fn closing_the_main_window_while_it_asks_cancels() {
        use tauri::Listener;
        let app = app_with(&["main", "doc-1"]);
        let answers = app.state::<Answers>();
        let hidden = Arc::new(Mutex::new(0));
        let count = hidden.clone();
        app.listen_any(EVENT_HIDDEN, move |_| *count.lock().unwrap() += 1);
        let (questions, end) = asking(&app, says(true));
        close_main(app.handle());
        assert_eq!(*hidden.lock().unwrap(), 1);
        answers.answer("doc-1", 0, false, Vec::new(), false);
        answers.answer("main", 0, true, text("Brief"), true);
        assert_eq!(questions.recv_timeout(LONG).unwrap()["asker"], "main");
        answers.shown(1);
        close_main(app.handle());
        assert!(!end.recv_timeout(LONG).unwrap().0);
        assert_eq!(*hidden.lock().unwrap(), 1);
        assert_eq!(listen(app.handle(), "main"), (1, false));
    }

    /// Geht das Fenster mit der Frage zu, fragt das nächste; bleibt nichts offen, wird beendet.
    #[test]
    fn the_question_moves_on_when_its_window_closes() {
        let app = app_with(&["main", "doc-1"]);
        let answers = app.state::<Answers>();
        let (questions, end) = asking(&app, says(false));
        answers.answer("main", 0, true, text("Brief"), true);
        answers.answer("doc-1", 0, true, text("Einkauf"), true);
        let q = questions.recv_timeout(LONG).unwrap();
        assert_eq!(q["windows"].as_array().unwrap().len(), 2);
        let asker = q["asker"].as_str().unwrap().to_string();
        answers.shown(1);
        answers.forget(&asker);
        let q = std::iter::from_fn(|| questions.recv_timeout(LONG).ok())
            .find(|q| q["asker"] != asker.as_str())
            .unwrap();
        assert_eq!(q["windows"].as_array().unwrap().len(), 1);
        answers.shown(2);
        let last = q["asker"].as_str().unwrap();
        answers.forget(last);
        assert!(end.recv_timeout(LONG).unwrap().0);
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
