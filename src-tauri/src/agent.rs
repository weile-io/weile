//! Zugang für KI-Agenten (MCP über HTTP auf 127.0.0.1), siehe `weile-mcp`.
//!
//! Standardmäßig aus. Eingeschaltet startet der Server mit der App und läuft, solange sie läuft
//! (auch im Hintergrund). Einstellungen: `agentAccess`, `agentAllowWrite`,
//! `agentPeopleDetails` (Kontaktdaten von Personen, standardmäßig aus), `agentPort`,
//! `agentToken` (wird beim ersten Einschalten erzeugt).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use weile_core::tr;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use weile_core::Store;

pub const EVENT_CHANGED: &str = "documents-changed";
/// Ein Agent hat ein Werkzeug aufgerufen (Zugriffsprotokoll neu laden).
pub const EVENT_ACCESS: &str = "agent-activity";

const KEY_ACCESS: &str = "agentAccess";
const KEY_WRITE: &str = "agentAllowWrite";
const KEY_PEOPLE_DETAILS: &str = "agentPeopleDetails";
const KEY_PORT: &str = "agentPort";
const KEY_TOKEN: &str = "agentToken";

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub enabled: bool,
    pub running: bool,
    pub allow_write: bool,
    pub people_details: bool,
    pub port: u16,
    /// Standardport dieser Umgebung (PROD 47321, TEST 47322, DEV 47323, siehe `env`).
    pub default_port: u16,
    pub url: Option<String>,
    pub token: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Agent {
    running: Option<weile_mcp::Running>,
    allow_write: Arc<AtomicBool>,
    people_details: Arc<AtomicBool>,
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

/// Liest die Einstellungen und startet den Server, falls eingeschaltet. Aufruf beim Start.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    let store = store_of(app);
    let enabled = setting(&store, KEY_ACCESS)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let state = app.state::<State>();
    let mut agent = state.lock().expect("Agent-Status");
    agent.allow_write.store(
        setting(&store, KEY_WRITE)
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        Ordering::Relaxed,
    );
    agent.people_details.store(
        setting(&store, KEY_PEOPLE_DETAILS)
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        Ordering::Relaxed,
    );
    agent.status = Status {
        enabled,
        default_port: crate::env::Env::of(app.config()).default_agent_port(),
        ..Default::default()
    };
    if enabled {
        start(app, &mut agent);
    }
    refresh(&store, &mut agent);
}

/// Übernimmt Port, Token und Schreibrecht in den Status.
fn refresh(store: &SharedStore, agent: &mut Agent) {
    agent.status.port = port(store, agent.status.default_port);
    agent.status.token = setting(store, KEY_TOKEN).and_then(|v| v.as_str().map(String::from));
    agent.status.allow_write = agent.allow_write.load(Ordering::Relaxed);
    agent.status.people_details = agent.people_details.load(Ordering::Relaxed);
    agent.status.running = agent.running.is_some();
    agent.status.url = agent.running.as_ref().map(|r| r.url());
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
    agent.running = None;
    agent.status.error = None;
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
    let shared = weile_mcp::Shared {
        store,
        allow_write: agent.allow_write.clone(),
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
        Ok(running) => agent.running = Some(running),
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

fn stop(agent: &mut Agent) {
    if let Some(r) = agent.running.take() {
        r.stop();
    }
    agent.status.error = None;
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
            stop(&mut agent);
        }
    }
    status(app)
}

pub fn set_allow_write<R: Runtime>(app: &AppHandle<R>, allowed: bool) -> Result<Status, String> {
    save(&store_of(app), KEY_WRITE, Value::Bool(allowed))?;
    {
        let state = app.state::<State>();
        let agent = state.lock().map_err(|e| e.to_string())?;
        agent.allow_write.store(allowed, Ordering::Relaxed);
    }
    status(app)
}

pub fn set_people_details<R: Runtime>(app: &AppHandle<R>, allowed: bool) -> Result<Status, String> {
    save(&store_of(app), KEY_PEOPLE_DETAILS, Value::Bool(allowed))?;
    {
        let state = app.state::<State>();
        let agent = state.lock().map_err(|e| e.to_string())?;
        agent.people_details.store(allowed, Ordering::Relaxed);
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
            stop(&mut agent);
            start(app, &mut agent);
        }
    }
    status(app)
}

fn validate_port(port: u16) -> Result<(), String> {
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
            stop(&mut agent);
            start(app, &mut agent);
        }
    }
    status(app)
}

#[cfg(test)]
mod tests {
    use super::validate_port;

    #[test]
    fn port_below_1024_is_refused() {
        assert!(validate_port(80).is_err());
        assert!(validate_port(1023).is_err());
        assert!(validate_port(1024).is_ok());
        assert!(validate_port(65_535).is_ok());
    }
}
