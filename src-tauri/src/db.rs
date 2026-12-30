//! Zugriff der Befehle auf die Bibliothek.
//!
//! Beitreten, Zurückspielen einer Sicherung und jeder Wechsel setzen eine andere Bibliothek an die Stelle
//! der offenen. Ein Fenster, das noch den Stand von vorher zeigt, darf in die neue nichts schreiben: Es
//! würde dort still überschreiben, was es nie gesehen hat. Deshalb merkt sich die Oberfläche beim Laden,
//! welche Bibliothek sie zeigt ([`Store::generation`]), und schickt die Zahl mit jedem Befehl als
//! Kopfzeile [`HEADER`] mit (an einer Stelle, `src/api/tauri.ts`).
//!
//! Wer schreibt, nimmt [`WriteDb`]: Es vergleicht die Zahl unter der Sperre, bevor etwas geschrieben wird.
//! [`Db`] gibt nur lesenden Zugriff; ein schreibender Befehl damit übersetzt nicht. Befehle, die auf
//! anderem Weg an die Bibliothek kommen (Agent, Mail), nehmen dazu [`Checked`]. Dass jeder Befehl
//! eingeordnet ist, prüft der Test `every_command_is_guarded_or_reads`.

use std::ops::Deref;
use std::sync::MutexGuard;

use serde::Serialize;
use tauri::ipc::{CommandArg, CommandItem, Invoke, InvokeError};
use tauri::{Manager, Runtime, State};
use weile_core::{tr, Store};

use crate::sync::{SyncFailure, SyncFailureKind};
use crate::SharedStore;

/// Kopfzeile mit der Zahl der Bibliothek, die das Fenster zeigt.
pub const HEADER: &str = "x-library";

/// Fehler eines Befehls: meist nur Text, sonst mit Art für die Oberfläche.
#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum CmdError {
    Text(String),
    Typed(SyncFailure),
}

impl From<String> for CmdError {
    fn from(text: String) -> Self {
        CmdError::Text(text)
    }
}

impl From<SyncFailure> for CmdError {
    fn from(e: SyncFailure) -> Self {
        CmdError::Typed(e)
    }
}

/// Ergebnis eines schreibenden Befehls.
pub type WriteResult<T> = Result<T, CmdError>;

fn lock(store: &SharedStore) -> Result<MutexGuard<'_, Store>, String> {
    store
        .lock()
        .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))
}

fn replaced() -> SyncFailure {
    SyncFailure::new(
        SyncFailureKind::LibraryReplaced,
        tr!(
            "Die Bibliothek wurde inzwischen ersetzt, dieses Fenster zeigt noch die vorherige. Nichts wurde gespeichert. Bitte neu laden.",
            "The library has been replaced in the meantime, this window still shows the previous one. Nothing was saved. Please reload."
        ),
    )
}

/// Ist die Bibliothek offen? Beim Start fragt davor vielleicht noch ein Dialog.
pub fn is_open<R: Runtime>(app: &impl Manager<R>) -> bool {
    app.try_state::<SharedStore>().is_some()
}

/// Weist jeden Befehl ab, solange die Bibliothek nicht offen ist. Das verborgene Hauptfenster schickt schon welche, während
/// der Dialog beim Start fragt oder den Fehler meldet; griffe einer davon auf die Bibliothek zu, endete Weile ohne ein Wort.
/// Ist sie offen, lädt die Oberfläche neu (`open_and_start`).
pub fn when_open<R: Runtime>(
    handler: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static,
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        if is_open(invoke.message.webview_ref()) {
            return handler(invoke);
        }
        invoke.resolver.reject(tr!(
            "Die Bibliothek ist noch nicht geöffnet",
            "The library is not open yet"
        ));
        true
    }
}

/// Bibliothek zum Lesen.
pub struct Db<'a>(State<'a, SharedStore>);

/// Gesperrte Bibliothek, aus der nur gelesen wird.
pub struct Reading<'a>(MutexGuard<'a, Store>);

impl Deref for Reading<'_> {
    type Target = Store;
    fn deref(&self) -> &Store {
        &self.0
    }
}

impl Db<'_> {
    pub fn lock(&self) -> Result<Reading<'_>, String> {
        lock(&self.0).map(Reading)
    }

    pub fn shared(&self) -> &SharedStore {
        &self.0
    }
}

impl<'de, R: Runtime> CommandArg<'de, R> for Db<'de> {
    fn from_command(command: CommandItem<'de, R>) -> Result<Self, InvokeError> {
        State::from_command(command).map(Db)
    }
}

/// Bibliothek zum Schreiben, siehe Moduldoku.
pub struct WriteDb<'a> {
    store: State<'a, SharedStore>,
    /// Was das Fenster zeigt; `None`: Es hat nichts mitgeschickt.
    generation: Option<u64>,
}

impl<'a> WriteDb<'a> {
    #[cfg(test)]
    pub fn new(store: State<'a, SharedStore>, generation: Option<u64>) -> Self {
        Self { store, generation }
    }

    /// Sperrt die Bibliothek, wenn es noch die ist, die das Fenster zeigt.
    pub fn lock(&self) -> WriteResult<MutexGuard<'_, Store>> {
        let store = lock(&self.store)?;
        if self.generation != Some(store.generation()) {
            return Err(replaced().into());
        }
        Ok(store)
    }
}

impl<'de, R: Runtime> CommandArg<'de, R> for WriteDb<'de> {
    fn from_command(command: CommandItem<'de, R>) -> Result<Self, InvokeError> {
        let sent = command.message.headers().get(HEADER);
        let generation = sent.and_then(|v| v.to_str().ok()?.parse().ok());
        let store = State::from_command(command)?;
        Ok(Self { store, generation })
    }
}

/// Prüft wie [`WriteDb`], aber nur einmal, bevor der Befehl beginnt.
pub struct Checked;

impl<'de, R: Runtime> CommandArg<'de, R> for Checked {
    fn from_command(command: CommandItem<'de, R>) -> Result<Self, InvokeError> {
        let db = WriteDb::from_command(command)?;
        let current = db.lock().map(|_| Checked);
        current.map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets};
    use tauri::webview::InvokeRequest;
    use tauri::{AppHandle, Manager, Runtime, WebviewWindowBuilder};

    use crate::SharedStore;

    const SOURCES: &[&str] = &[
        include_str!("lib.rs"),
        include_str!("links.rs"),
        include_str!("calendar.rs"),
        include_str!("mail.rs"),
        include_str!("language.rs"),
        include_str!("sync/commands.rs"),
    ];

    /// Befehle ohne [`super::WriteDb`] und ohne [`super::Checked`]. Wer neu dazukommt und schreibt, gehört
    /// nicht hierher.
    const UNGUARDED: &[&str] = &[
        // Lesen; `Db` gibt nichts anderes her.
        "agent_log",
        "all_tags",
        "attachment_state",
        "backlinks",
        "backup_is_other_library",
        "backup_now",
        "backup_status",
        "block_history",
        "companies",
        "departments",
        "document_at",
        "document_meta",
        "document_people",
        "event_note_siblings",
        "export_all",
        "get_document",
        "get_person",
        "get_setting",
        "graph",
        "history",
        "library_generation",
        "list_archived_tasks",
        "list_documents",
        "list_people",
        "list_links",
        "list_tasks",
        "list_topics",
        "list_trash",
        "list_trashed_people",
        "near",
        "parallel",
        "person_documents",
        "person_history",
        "reminder_settings",
        "shared_settings",
        "save_download",
        "search",
        "suggest_documents",
        "calendar_events",
        "list_calendars",
        "mail_inbox_info",
        "mail_inbox_test",
        "mail_inbox_turned_off",
        "agent_status",
        "autostart_status",
        "background_status",
        "quick_note_status",
        "quick_task_status",
        "library_status",
        "open_attachment",
        "sync_adopted_from",
        "sync_conflicts",
        "sync_questions",
        "sync_replaced",
        // Holt eine Seite aus dem Netz; gespeichert wird sie mit `edit_link`.
        "fetch_page",
        // Ohne Bibliothek: Fenster, Dateien, Sprache, Beenden.
        "clear_backup_warnings",
        "delete_previous_library",
        "doc_window_open",
        "document_closed",
        "document_opened",
        "focus_doc_window",
        "get_language",
        "open_doc_window",
        "open_link",
        "open_project_link",
        "cancel_quit",
        "quit_anyway",
        "quit_listening",
        "quit_question_shown",
        "quit_ready",
        "request_quit",
        "reveal_library",
        "set_language",
        "set_window_title",
        "show_in_main",
        "test_notification",
        // Speichert nur, ob Weile im Hintergrund weiterläuft. Das Fenster muss sich immer schließen
        // lassen.
        "answer_close",
        // Schreibt in die Konfiguration von Claude Desktop, nicht in die Bibliothek.
        "add_to_claude_desktop",
        // Einstellungen des Abgleichs und Kopplungen; nichts davon stammt aus dem Stand eines Fensters,
        // und der Manager reiht sie selbst.
        "sync_allow_pairing",
        "sync_answer_pairing",
        "sync_cancel_connect",
        "sync_check",
        "sync_connect",
        "sync_enable",
        "sync_leave",
        "sync_new_key",
        "sync_remove_peer",
        "sync_resync",
        "sync_retry",
        "sync_save_diagnostic",
        "sync_set_name",
        "sync_set_paused",
        "sync_set_port",
        "sync_status",
    ];

    /// Namen aus `generate_handler!` in lib.rs.
    fn commands() -> BTreeSet<String> {
        let (_, list) = SOURCES[0].split_once("generate_handler![").unwrap();
        let (list, _) = list.split_once("])").unwrap();
        list.lines()
            .map(|l| l.trim().trim_end_matches(','))
            .filter(|l| !l.is_empty() && !l.starts_with("#["))
            .map(|l| l.rsplit("::").next().unwrap().to_string())
            .collect()
    }

    /// Parameter des Befehls `name`.
    fn parameters(name: &str) -> &'static str {
        let starts = [format!("fn {name}("), format!("fn {name}<")];
        let found = SOURCES.iter().find_map(|text| {
            let at = starts.iter().find_map(|s| text.find(s.as_str()))?;
            let (parameters, _) = text[at..].split_once(") ").unwrap();
            Some(parameters)
        });
        found.unwrap_or_else(|| panic!("{name}: Quelltext nicht gefunden"))
    }

    /// Ein neuer Befehl, der schreibt, fällt hier auf, wenn er veraltete Fenster nicht abweist.
    #[test]
    fn every_command_is_guarded_or_reads() {
        let commands = commands();
        assert!(commands.len() > 100, "{commands:?}");
        let guarded = |name: &String| {
            let p = parameters(name);
            p.contains("WriteDb") || p.contains("Checked")
        };
        let open: BTreeSet<&str> = commands
            .iter()
            .filter(|n| !guarded(n))
            .map(String::as_str)
            .collect();
        let listed: BTreeSet<&str> = UNGUARDED.iter().copied().collect();
        assert_eq!(open, listed);
        assert!(guarded(&"save_document".to_string()));
    }

    /// Nimmt die Bibliothek wie `list_calendars`: Ist sie nicht da, bricht Tauri ab.
    #[tauri::command]
    fn reads_store<R: Runtime>(app: AppHandle<R>) -> bool {
        app.state::<SharedStore>().lock().is_ok()
    }

    #[test]
    fn commands_before_the_library_is_open_are_refused() {
        let app = mock_builder()
            .invoke_handler(super::when_open(tauri::generate_handler![reads_store]))
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let call = || {
            let url = if cfg!(any(windows, target_os = "android")) {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            };
            let request = InvokeRequest {
                cmd: "reads_store".into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: url.parse().unwrap(),
                body: InvokeBody::default(),
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.into(),
            };
            get_ipc_response(&window, request).map(|b| b.deserialize::<bool>().unwrap())
        };
        assert!(call().is_err());
        let store = weile_core::Store::open_in_memory().unwrap();
        app.manage::<SharedStore>(Arc::new(Mutex::new(store)));
        assert_eq!(call(), Ok(true));
    }

    /// Ohne [`super::when_open`] im echten Programm hülfe der Test davor nichts.
    #[test]
    fn the_app_uses_when_open() {
        assert!(SOURCES[0].contains(".invoke_handler(db::when_open(tauri::generate_handler!["));
    }
}
