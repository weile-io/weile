//! Zugang für KI-Agenten (MCP über HTTP auf 127.0.0.1), siehe `weile-mcp`.
//!
//! Standardmäßig aus. Eingeschaltet startet der Server mit der App und läuft, solange sie läuft
//! (auch im Hintergrund). Einstellungen: `agentAccess`, `agentAllowWrite` (Notizen und Themen
//! anlegen), `agentAllowPeople` (Personen anlegen; fehlt sie, gilt wie früher `agentAllowWrite`),
//! `agentAllowEdit` (bestehende Dokumente ändern, standardmäßig aus), `agentAllowTrash`,
//! `agentAllowPeopleEdit`, `agentAllowFilesRead`, `agentAllowFiles` (Papierkorb, Personen ändern,
//! Anhänge lesen, Dateien anhängen; alle standardmäßig aus), `agentImportDir` (Ordner, aus dem
//! Agenten Dateien per Pfad anhängen dürfen; standardmäßig keiner), `agentPeopleDetails`
//! (Kontaktdaten von Personen, standardmäßig aus), `agentPort`, `agentToken` (wird beim ersten
//! Einschalten erzeugt).

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use weile_core::tr;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use weile_core::Store;
use weile_mcp::endpoint::Endpoint;

pub const EVENT_CHANGED: &str = "documents-changed";
/// Ein Agent hat ein Werkzeug aufgerufen (Zugriffsprotokoll neu laden).
pub const EVENT_ACCESS: &str = "agent-activity";

const KEY_ACCESS: &str = "agentAccess";
const KEY_WRITE: &str = "agentAllowWrite";
const KEY_PEOPLE: &str = "agentAllowPeople";
const KEY_EDIT: &str = "agentAllowEdit";
const KEY_PEOPLE_DETAILS: &str = "agentPeopleDetails";
const KEY_TRASH: &str = "agentAllowTrash";
const KEY_PEOPLE_EDIT: &str = "agentAllowPeopleEdit";
const KEY_FILES_READ: &str = "agentAllowFilesRead";
const KEY_FILES: &str = "agentAllowFiles";
pub(crate) const KEY_IMPORT_DIR: &str = "agentImportDir";
const KEY_PORT: &str = "agentPort";
const KEY_TOKEN: &str = "agentToken";

#[derive(Debug, Clone, Default, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "AgentStatus"))]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub enabled: bool,
    pub running: bool,
    pub allow_write: bool,
    pub allow_people: bool,
    pub allow_edit: bool,
    pub people_details: bool,
    pub allow_trash: bool,
    pub allow_people_edit: bool,
    pub allow_files_read: bool,
    pub allow_files: bool,
    /// Ordner, aus dem Agenten Dateien per Pfad anhängen dürfen.
    pub import_dir: Option<String>,
    pub port: u16,
    /// Standardport dieser Umgebung (PROD 47321, TEST 47322, DEV 47323, siehe `env`).
    pub default_port: u16,
    pub url: Option<String>,
    pub token: Option<String>,
    /// Programm, das Claude Desktop startet (mit `--mcp-stdio`). `None`: macOS führt die App unter
    /// einem wechselnden Pfad aus, weil sie noch nicht verschoben wurde.
    pub program: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Agent {
    running: Option<weile_mcp::Running>,
    allow_write: Arc<AtomicBool>,
    allow_people: Arc<AtomicBool>,
    allow_edit: Arc<AtomicBool>,
    people_details: Arc<AtomicBool>,
    allow_trash: Arc<AtomicBool>,
    allow_people_edit: Arc<AtomicBool>,
    allow_files_read: Arc<AtomicBool>,
    allow_files: Arc<AtomicBool>,
    import_dir: Arc<Mutex<Option<PathBuf>>>,
    status: Status,
}

pub type State = Mutex<Agent>;
pub type SharedStore = Arc<Mutex<Store>>;

fn store_of<R: Runtime>(app: &AppHandle<R>) -> SharedStore {
    app.state::<SharedStore>().inner().clone()
}

fn setting(store: &SharedStore, key: &str) -> Option<Value> {
    store.lock().ok()?.get_setting(key).ok().flatten()
}

fn save(store: &SharedStore, key: &str, value: Value) -> Result<(), String> {
    store
        .lock()
        .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))?
        .set_setting(key, &value)
        .map_err(|e| e.to_string())
}

/// Liest die Einstellungen und startet den Server, falls eingeschaltet. Aufruf beim Start und nach
/// [`pause`].
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    let store = store_of(app);
    let enabled = setting(&store, KEY_ACCESS)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let state = app.state::<State>();
    let mut agent = state.lock().expect("Agent-Status");
    let flag = |key: &str| setting(&store, key).and_then(|v| v.as_bool());
    let write = flag(KEY_WRITE).unwrap_or(false);
    agent.allow_write.store(write, Ordering::Relaxed);
    // Vor 0.2.0 galt eine Freigabe für Notizen und Personen.
    agent
        .allow_people
        .store(flag(KEY_PEOPLE).unwrap_or(write), Ordering::Relaxed);
    agent
        .allow_edit
        .store(flag(KEY_EDIT).unwrap_or(false), Ordering::Relaxed);
    agent
        .people_details
        .store(flag(KEY_PEOPLE_DETAILS).unwrap_or(false), Ordering::Relaxed);
    for (allowed, f) in [
        (flag(KEY_TRASH), &agent.allow_trash),
        (flag(KEY_PEOPLE_EDIT), &agent.allow_people_edit),
        (flag(KEY_FILES_READ), &agent.allow_files_read),
        (flag(KEY_FILES), &agent.allow_files),
    ] {
        f.store(allowed.unwrap_or(false), Ordering::Relaxed);
    }
    if let Ok(mut d) = agent.import_dir.lock() {
        *d = setting(&store, KEY_IMPORT_DIR).and_then(|v| v.as_str().map(PathBuf::from));
    }
    agent.status = Status {
        enabled,
        default_port: crate::env::Env::of(app.config()).default_agent_port(),
        ..Default::default()
    };
    if enabled {
        start(app, &mut agent);
    } else {
        // Rest nach einem Absturz.
        Endpoint::remove(&crate::library::config_dir(app));
    }
    refresh(&store, &mut agent);
}

/// Übernimmt Port, Token und Schreibrecht in den Status.
fn refresh(store: &SharedStore, agent: &mut Agent) {
    agent.status.port = port(store, agent.status.default_port);
    agent.status.token = setting(store, KEY_TOKEN).and_then(|v| v.as_str().map(String::from));
    agent.status.allow_write = agent.allow_write.load(Ordering::Relaxed);
    agent.status.allow_people = agent.allow_people.load(Ordering::Relaxed);
    agent.status.allow_edit = agent.allow_edit.load(Ordering::Relaxed);
    agent.status.people_details = agent.people_details.load(Ordering::Relaxed);
    agent.status.allow_trash = agent.allow_trash.load(Ordering::Relaxed);
    agent.status.allow_people_edit = agent.allow_people_edit.load(Ordering::Relaxed);
    agent.status.allow_files_read = agent.allow_files_read.load(Ordering::Relaxed);
    agent.status.allow_files = agent.allow_files.load(Ordering::Relaxed);
    agent.status.import_dir = agent
        .import_dir
        .lock()
        .ok()
        .and_then(|d| d.as_ref().map(|p| p.display().to_string()));
    agent.status.running = agent.running.is_some();
    agent.status.url = agent.running.as_ref().map(|r| r.url());
    agent.status.program = std::env::current_exe()
        .ok()
        .and_then(|exe| program_from(std::env::var_os("APPIMAGE"), exe));
}

/// Pfad zu Weile, der auch beim nächsten Start noch gilt. Ein AppImage hängt sich bei jedem Start
/// woanders ein und nennt seine Datei in `APPIMAGE`; macOS startet eine App aus dem Download-Ordner
/// aus einer Kopie an zufälliger Stelle („App Translocation“).
fn program_from(appimage: Option<OsString>, exe: PathBuf) -> Option<String> {
    let path = appimage.map(PathBuf::from).unwrap_or(exe);
    let moved = path.iter().any(|part| part == "AppTranslocation");
    (!moved).then(|| path.display().to_string())
}

fn port(store: &SharedStore, default: u16) -> u16 {
    setting(store, KEY_PORT)
        .and_then(|v| v.as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p >= 1024)
        .unwrap_or(default)
}

fn token(store: &SharedStore) -> Result<String, String> {
    if let Some(t) = setting(store, KEY_TOKEN).and_then(|v| v.as_str().map(String::from)) {
        if t.len() >= 32 {
            return Ok(t);
        }
    }
    let t = weile_mcp::new_token();
    save(store, KEY_TOKEN, Value::String(t.clone()))?;
    Ok(t)
}

fn start<R: Runtime>(app: &AppHandle<R>, agent: &mut Agent) {
    stop(app, agent);
    let store = store_of(app);
    let token = match token(&store) {
        Ok(t) => t,
        Err(e) => {
            agent.status.error = Some(e);
            return;
        }
    };
    let port = port(&store, agent.status.default_port);
    let emitter = app.clone();
    let access_emitter = app.clone();
    let open = app.state::<crate::open_docs::OpenDocs>().inner().clone();
    let shared = weile_mcp::Shared {
        store,
        allow_write: agent.allow_write.clone(),
        allow_people: agent.allow_people.clone(),
        allow_edit: agent.allow_edit.clone(),
        allow_trash: agent.allow_trash.clone(),
        allow_people_edit: agent.allow_people_edit.clone(),
        allow_files_read: agent.allow_files_read.clone(),
        allow_files: agent.allow_files.clone(),
        import_dir: agent.import_dir.clone(),
        is_open: Arc::new(move |id: &str| open.is_open(id)),
        people_details: agent.people_details.clone(),
        on_change: Arc::new(move |id: &str| {
            let _ = emitter.emit(EVENT_CHANGED, id.to_string());
        }),
        on_access: Arc::new(move || {
            let _ = access_emitter.emit(EVENT_ACCESS, ());
        }),
    };
    // Nach einem Neustart (neues Token) gibt der alte Server den Port erst kurz danach frei;
    // deshalb bis zu 1 s erneut versuchen.
    let mut result =
        tauri::async_runtime::block_on(weile_mcp::start(shared.clone(), port, token.clone()));
    for _ in 0..20 {
        match &result {
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                std::thread::sleep(std::time::Duration::from_millis(50));
                result = tauri::async_runtime::block_on(weile_mcp::start(
                    shared.clone(),
                    port,
                    token.clone(),
                ));
            }
            _ => break,
        }
    }
    match result {
        Ok(running) => {
            // Für die Brücke (`mcp_stdio`). Ohne die Datei geht nur Claude Desktop nicht.
            let url = running.url();
            let endpoint = Endpoint { url, token };
            if let Err(e) = endpoint.write(&crate::library::config_dir(app)) {
                eprintln!("agent.json: {e}");
            }
            agent.running = Some(running);
        }
        Err(e) => {
            agent.status.error = Some(if e.kind() == std::io::ErrorKind::AddrInUse {
                tr!(
                    "Port {port} ist schon belegt (anderes Programm?).",
                    "Port {port} is already in use (another program?)."
                )
            } else {
                tr!(
                    "Server konnte nicht starten: {e}",
                    "Server could not start: {e}"
                )
            })
        }
    }
}

fn stop<R: Runtime>(app: &AppHandle<R>, agent: &mut Agent) {
    Endpoint::remove(&crate::library::config_dir(app));
    if let Some(r) = agent.running.take() {
        r.stop();
    }
    agent.status.error = None;
}

/// Hält den Server an, ohne die Einstellung zu ändern: Gleich wird die Bibliothek ersetzt (Beitritt).
/// [`init`] startet ihn danach wieder, falls er eingeschaltet ist.
pub fn pause<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let state = app.state::<State>();
    stop(app, &mut *state.lock().map_err(|e| e.to_string())?);
    Ok(())
}

/// Beim Beenden der App, auch wenn sie wegen eines Fehlers beim Öffnen nie so weit kam.
pub fn shutdown<R: Runtime>(app: &AppHandle<R>) {
    if app.try_state::<State>().is_some() {
        let _ = pause(app);
    }
}

pub fn status<R: Runtime>(app: &AppHandle<R>) -> Result<Status, String> {
    let state = app.state::<State>();
    let mut agent = state.lock().map_err(|e| e.to_string())?;
    refresh(&store_of(app), &mut agent);
    Ok(agent.status.clone())
}

pub fn set_enabled<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> Result<Status, String> {
    let store = store_of(app);
    save(&store, KEY_ACCESS, Value::Bool(enabled))?;
    {
        let state = app.state::<State>();
        let mut agent = state.lock().map_err(|e| e.to_string())?;
        agent.status.enabled = enabled;
        if enabled {
            start(app, &mut agent);
        } else {
            stop(app, &mut agent);
        }
    }
    status(app)
}

/// Speichert eine Freigabe und setzt sie sofort (ohne Neustart des Servers).
fn set_flag<R: Runtime>(
    app: &AppHandle<R>,
    key: &str,
    allowed: bool,
    field: fn(&Agent) -> &Arc<AtomicBool>,
) -> Result<Status, String> {
    save(&store_of(app), key, Value::Bool(allowed))?;
    {
        let state = app.state::<State>();
        let agent = state.lock().map_err(|e| e.to_string())?;
        field(&agent).store(allowed, Ordering::Relaxed);
    }
    status(app)
}

pub fn set_allow_write<R: Runtime>(app: &AppHandle<R>, allowed: bool) -> Result<Status, String> {
    set_flag(app, KEY_WRITE, allowed, |a| &a.allow_write)
}

pub fn set_allow_people<R: Runtime>(app: &AppHandle<R>, allowed: bool) -> Result<Status, String> {
    set_flag(app, KEY_PEOPLE, allowed, |a| &a.allow_people)
}

pub fn set_allow_edit<R: Runtime>(app: &AppHandle<R>, allowed: bool) -> Result<Status, String> {
    set_flag(app, KEY_EDIT, allowed, |a| &a.allow_edit)
}

pub fn set_people_details<R: Runtime>(app: &AppHandle<R>, allowed: bool) -> Result<Status, String> {
    set_flag(app, KEY_PEOPLE_DETAILS, allowed, |a| &a.people_details)
}

/// Weitere Freigaben, nach Namen (wie `AgentPermission` im Frontend).
pub fn set_permission<R: Runtime>(
    app: &AppHandle<R>,
    name: &str,
    allowed: bool,
) -> Result<Status, String> {
    match name {
        "trash" => set_flag(app, KEY_TRASH, allowed, |a| &a.allow_trash),
        "peopleEdit" => set_flag(app, KEY_PEOPLE_EDIT, allowed, |a| &a.allow_people_edit),
        "filesRead" => set_flag(app, KEY_FILES_READ, allowed, |a| &a.allow_files_read),
        "files" => set_flag(app, KEY_FILES, allowed, |a| &a.allow_files),
        _ => Err(format!("Unknown permission: {name}")),
    }
}

/// Ordner, aus dem Agenten Dateien per Pfad anhängen dürfen (`None`: keiner). Wirkt sofort.
pub fn set_import_dir<R: Runtime>(
    app: &AppHandle<R>,
    dir: Option<PathBuf>,
) -> Result<Status, String> {
    let value = dir
        .as_ref()
        .map(|d| Value::String(d.display().to_string()))
        .unwrap_or(Value::Null);
    save(&store_of(app), KEY_IMPORT_DIR, value)?;
    {
        let state = app.state::<State>();
        let agent = state.lock().map_err(|e| e.to_string())?;
        *agent.import_dir.lock().map_err(|e| e.to_string())? = dir;
    }
    status(app)
}

/// Anderer Port (1024–65535, wie beim Lesen in [`port`]); ein laufender Server startet darauf neu.
/// Ist der Port belegt, bleibt die Wahl gespeichert und der Status nennt den Fehler.
pub fn set_port<R: Runtime>(app: &AppHandle<R>, port: u16) -> Result<Status, String> {
    validate_port(port)?;
    save(&store_of(app), KEY_PORT, Value::from(port))?;
    {
        let state = app.state::<State>();
        let mut agent = state.lock().map_err(|e| e.to_string())?;
        if agent.status.enabled {
            stop(app, &mut agent);
            start(app, &mut agent);
        }
    }
    status(app)
}

pub(crate) fn validate_port(port: u16) -> Result<(), String> {
    if port < 1024 {
        return Err(tr!(
            "Der Port muss zwischen 1024 und 65535 liegen.",
            "The port must be between 1024 and 65535."
        ));
    }
    Ok(())
}

/// Neues Token; ein laufender Server wird damit neu gestartet (alte Verbindungen enden).
pub fn renew_token<R: Runtime>(app: &AppHandle<R>) -> Result<Status, String> {
    let store = store_of(app);
    save(&store, KEY_TOKEN, Value::String(weile_mcp::new_token()))?;
    {
        let state = app.state::<State>();
        let mut agent = state.lock().map_err(|e| e.to_string())?;
        if agent.status.enabled {
            stop(app, &mut agent);
            start(app, &mut agent);
        }
    }
    status(app)
}

#[cfg(test)]
mod tests {
    use super::{program_from, validate_port};

    #[test]
    fn program_for_claude_desktop_has_a_lasting_path() {
        let from =
            |appimage: Option<&str>, exe: &str| program_from(appimage.map(Into::into), exe.into());
        let mounted = "/tmp/.mount_W/usr/bin/weile";
        assert_eq!(
            from(Some("/home/x/Weile.AppImage"), mounted).as_deref(),
            Some("/home/x/Weile.AppImage")
        );
        assert_eq!(
            from(None, "/usr/bin/weile").as_deref(),
            Some("/usr/bin/weile")
        );
        let moved = "/private/var/folders/a/AppTranslocation/B/d/Weile.app/Contents/MacOS/weile";
        assert_eq!(from(None, moved), None);
    }

    #[test]
    fn port_below_1024_is_refused() {
        assert!(validate_port(80).is_err());
        assert!(validate_port(1023).is_err());
        assert!(validate_port(1024).is_ok());
        assert!(validate_port(65_535).is_ok());
    }
}
