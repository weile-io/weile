//! Notizen in eigenen Fenstern. Jede Notiz hat höchstens ein Fenster (Kennung `doc-<id>`); zwei
//! Editoren auf derselben Notiz würden sich gegenseitig überschreiben, denn jeder speichert seinen
//! ganzen Stand. Das Frontend erkennt ein Notizfenster an seiner Kennung.

use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

/// Ereignis an das Hauptfenster: dort etwas öffnen (Link aus einem Notizfenster).
pub const EVENT_OPEN_IN_MAIN: &str = "open-in-main";

/// Fensterkennung einer Notiz; nur IDs aus Buchstaben, Ziffern und `-` (UUIDs).
pub fn label(id: &str) -> Result<String, String> {
    if id.is_empty() || id.len() > 64 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(format!("Ungültige Dokument-ID: {id}"));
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

/// Im Hauptfenster etwas öffnen (`route` wie im Frontend, z. B. `{view: "doc", id}`).
pub fn show_in_main<R: Runtime>(
    app: &AppHandle<R>,
    route: serde_json::Value,
) -> Result<(), String> {
    crate::background::show_main(app);
    app.emit_to("main", EVENT_OPEN_IN_MAIN, route)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn labels_only_for_plain_ids() {
        assert_eq!(super::label("0193a1b2-c3d4").unwrap(), "doc-0193a1b2-c3d4");
        assert!(super::label("../x").is_err());
        assert!(super::label("").is_err());
        assert!(super::label("a b").is_err());
    }
}
