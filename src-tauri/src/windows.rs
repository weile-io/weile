//! Notizen in eigenen Fenstern. Jede Notiz hat höchstens ein Fenster (Kennung `doc-<id>`); sonst
//! zeigt sie das Hauptfenster. Bekommt sie eines, gibt das Hauptfenster sie ab, auch wenn ein anderes Notizfenster es öffnete
//! ([`EVENT_DOC_WINDOW`]). Bis dahin ist sie kurz in zweien offen: Dann übernimmt jedes, was das andere speichert
//! (`tell_others` in lib.rs). Das Frontend erkennt ein Notizfenster an seiner Kennung.

use std::time::{Duration, Instant};
use weile_core::tr;

use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

/// So lange darf ein Notizfenster zum Speichern und Schließen brauchen.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Ereignis an das Hauptfenster: dort etwas öffnen (Link aus einem Notizfenster).
pub const EVENT_OPEN_IN_MAIN: &str = "open-in-main";

/// Ereignis an das Hauptfenster: Ein Notizfenster hat diese Notiz in einem eigenen Fenster geöffnet.
pub const EVENT_DOC_WINDOW: &str = "doc-window-opened";

/// Fensterkennung einer Notiz; nur IDs aus Buchstaben, Ziffern und `-` (UUIDs).
pub fn label(id: &str) -> Result<String, String> {
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(tr!(
            "Ungültige Dokument-ID: {id}",
            "Invalid document ID: {id}"
        ));
    }
    Ok(format!("doc-{id}"))
}

/// Holt das Fenster einer Notiz nach vorn, falls es offen ist.
pub fn focus<R: Runtime>(app: &AppHandle<R>, id: &str) -> Result<bool, String> {
    let Some(w) = app.get_webview_window(&label(id)?) else {
        return Ok(false);
    };
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
    Ok(true)
}

/// Öffnet eine Notiz in einem eigenen Fenster (oder holt es nach vorn).
pub fn open<R: Runtime>(app: &AppHandle<R>, id: &str) -> Result<(), String> {
    if focus(app, id)? {
        return Ok(());
    }
    // Es bekäme die Aufforderung zum Speichern nicht mehr.
    if crate::background::is_quitting(app) {
        return Err(tr!("Weile wird beendet.", "Weile is quitting."));
    }
    WebviewWindowBuilder::new(app, label(id)?, WebviewUrl::App("index.html".into()))
        .title("Weile")
        .inner_size(820.0, 860.0)
        .min_inner_size(520.0, 420.0)
        // Wie im Hauptfenster: Dateien per HTML5-Drop in den Editor (Anhänge).
        .disable_drag_drop_handler()
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Das Hauptfenster zeigt eine Notiz nicht mehr, die jetzt ihr eigenes Fenster hat. Öffnete es sie selbst, weiß es das schon.
pub fn tell_main<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let _ = app.emit_to("main", EVENT_DOC_WINDOW, id);
}

/// Schließt das Fenster einer Notiz, falls es offen ist.
pub fn close<R: Runtime>(app: &AppHandle<R>, id: &str) {
    let window = label(id).ok().and_then(|l| app.get_webview_window(&l));
    if let Some(w) = window {
        let _ = w.close();
    }
}

/// Im Hauptfenster etwas öffnen (`route` wie im Frontend, z. B. `{view: "doc", id}`).
pub fn show_in_main<R: Runtime>(
    app: &AppHandle<R>,
    route: serde_json::Value,
) -> Result<(), String> {
    crate::background::show_main(app);
    app.emit_to("main", EVENT_OPEN_IN_MAIN, route)
        .map_err(|e| e.to_string())
}

/// Schließt alle Notizfenster und wartet, bis sie weg sind. Jedes speichert beim Schließen noch
/// (`DocWindow`, `flushAll`). Nötig, bevor die Datenbank unter den Fenstern ausgetauscht wird
/// (Backup zurückspielen, andere Bibliothek): Ein offener Editor speichert sonst später seinen
/// ganzen alten Stand und macht das still rückgängig. Blockiert; nur aus `async`-Befehlen über
/// `spawn_blocking` aufrufen.
pub fn close_all_blocking<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let doc_windows = || {
        app.webview_windows()
            .into_iter()
            .filter(|(l, _)| l.starts_with("doc-"))
            .map(|(_, w)| w)
            .collect::<Vec<_>>()
    };
    close_and_wait(
        || {
            for w in doc_windows() {
                let _ = w.close();
            }
        },
        || doc_windows().len(),
        CLOSE_TIMEOUT,
        Duration::from_millis(50),
    )
}

/// Ruft `close` auf und wartet, bis `remaining` 0 meldet (höchstens `timeout`).
fn close_and_wait(
    close: impl Fn(),
    remaining: impl Fn() -> usize,
    timeout: Duration,
    step: Duration,
) -> Result<(), String> {
    if remaining() == 0 {
        return Ok(());
    }
    close();
    let deadline = Instant::now() + timeout;
    loop {
        let left = remaining();
        if left == 0 {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(if left == 1 {
                tr!(
                    "1 Notizfenster ließ sich nicht schließen. Bitte von Hand schließen und noch einmal versuchen; geändert wurde nichts.",
                    "1 note window could not be closed. Please close it by hand and try again; nothing was changed."
                )
            } else {
                tr!(
                    "{left} Notizfenster ließen sich nicht schließen. Bitte von Hand schließen und noch einmal versuchen; geändert wurde nichts.",
                    "{left} note windows could not be closed. Please close them by hand and try again; nothing was changed."
                )
            });
        }
        std::thread::sleep(step);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    #[test]
    fn waits_until_windows_are_gone() {
        let left = Cell::new(2usize);
        let closed = Cell::new(false);
        let polls = Cell::new(0);
        let r = super::close_and_wait(
            || closed.set(true),
            || {
                polls.set(polls.get() + 1);
                if closed.get() && polls.get() > 3 {
                    left.set(0);
                }
                left.get()
            },
            Duration::from_secs(5),
            Duration::from_millis(1),
        );
        assert!(r.is_ok());
        assert!(closed.get());
    }

    #[test]
    fn nothing_open_closes_nothing() {
        let closed = Cell::new(false);
        let r = super::close_and_wait(|| closed.set(true), || 0, Duration::ZERO, Duration::ZERO);
        assert!(r.is_ok());
        assert!(!closed.get());
    }

    #[test]
    fn gives_up_after_timeout() {
        let r = super::close_and_wait(
            || {},
            || 1,
            Duration::from_millis(20),
            Duration::from_millis(1),
        );
        let e = r.unwrap_err();
        assert!(
            e.starts_with("1 Notizfenster ließ sich nicht schließen"),
            "{e}"
        );
    }
    #[test]
    fn labels_only_for_plain_ids() {
        assert_eq!(super::label("0193a1b2-c3d4").unwrap(), "doc-0193a1b2-c3d4");
        assert!(super::label("../x").is_err());
        assert!(super::label("").is_err());
        assert!(super::label("a b").is_err());
    }
}
