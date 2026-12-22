//! Abgleich mit anderen Geräten in der App (Spec 12): Schlüssel im Schlüsselbund, der Knoten aus
//! `weile-sync`, die Suche im Netz und der Zustand für die Oberfläche.
//!
//! Der [`Manager`] kennt Tauri nicht und ist ohne Fenster testbar; [`init`] und [`shutdown`] binden
//! ihn in die App ein. In PROD ist der Abgleich nicht verfügbar (`Env::sync_available`): Es wird
//! nie gelauscht, und der Zustand sagt nur das.
//!
//! Einstellungen je Bibliothek und Gerät: `syncEnabled`, `syncPaused`, `syncPort`, `syncName`
//! (`library::DEVICE_SETTINGS`). Der private Schlüssel steht nie dort.

mod dial;
mod keys;
mod manager;

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager as _, Runtime};
use weile_sync::{JoinPhase, PeerProblem, PeerStatus};

use crate::env::Env;
use keys::SystemKeys;
pub use manager::Manager;

/// Der Zustand (`Manager::status`) ist neu.
pub const EVENT_CHANGED: &str = "sync-changed";

/// Ordner der offenen Bibliothek und der App.
#[derive(Debug, Clone)]
pub struct Paths {
    pub db_dir: PathBuf,
    pub backups_dir: PathBuf,
    /// Dort liegt `device.json`; der Beitritt braucht ihn.
    pub config_dir: PathBuf,
}

/// Empfänger der Ereignisse des Managers. `emit` darf nicht blockieren.
pub trait Sink: Send + Sync {
    fn emit(&self, e: SyncEvent);
}

/// Hinweis, was neu zu lesen ist.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncEvent {
    /// [`Manager::status`] liefert etwas Neues.
    Status,
    /// Eine Kopplung wartet auf den Vergleich des Codes; `None`: nicht mehr.
    Pairing(Option<PairingView>),
    /// Diese Dokumente kamen vom anderen Gerät oder wurden dort gelöscht.
    Documents(Vec<String>),
    People,
    Calendars,
    JoinProgress(JoinPhase),
}

/// Eine Kopplung, deren Code der Nutzer vergleicht.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SyncPairing"))]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
    pub code: String,
    pub name: String,
}

/// Zustand für die Ansicht „Sync“.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    /// In dieser Umgebung vorhanden; sonst hat alles Übrige keine Bedeutung.
    pub available: bool,
    pub enabled: bool,
    pub paused: bool,
    /// Der Knoten lauscht.
    pub running: bool,
    pub port: u16,
    pub default_port: u16,
    /// Name, unter dem andere dieses Gerät sehen.
    pub name: String,
    /// Warum der Abgleich nicht läuft, obwohl er soll, oder nicht einzuschalten war.
    pub error: Option<String>,
    /// Art zu `error`, wird mit ihm gesetzt und gelöscht.
    pub problem: Option<StartProblem>,
    /// Der Abgleich läuft, aber Geräte finden sich hier nicht von selbst (mDNS geht nicht).
    pub discovery_error: Option<String>,
    /// Ein anderes Gerät hat dieses aus dem Verbund entfernt. Nur bei laufendem Knoten bekannt.
    pub removed_here: bool,
    /// Vor der Anmeldung abgewiesene Verbindungen seit dem Start des Knotens.
    pub rejected_attempts: u32,
    /// Bis dahin (ms seit 1970) werden Kopplungen angenommen.
    pub pairing_until: Option<i64>,
    pub peers: Vec<SyncPeerView>,
    /// Geräte, die sich im Netz melden. Ungeprüfte Angaben.
    pub found: Vec<SyncFound>,
    pub open_conflicts: usize,
    pub open_questions: usize,
    /// Dokumente in dieser Bibliothek (ohne Papierkorb).
    pub documents: usize,
}

/// Warum der Abgleich nicht läuft, damit die Oberfläche den passenden Ausweg anbieten kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SyncStartProblem"))]
#[serde(rename_all = "snake_case")]
pub enum StartProblem {
    /// Gesperrt oder nicht vorhanden: [`Manager::retry`].
    KeychainUnavailable,
    /// Kein Schlüssel, obwohl Gegenstellen eingetragen sind: [`Manager::new_key`]. Ohne Gegenstellen
    /// ist der Abgleich dann einfach aus.
    KeyMissing,
    /// Der Eintrag im Schlüsselbund ist kein Schlüssel: [`Manager::new_key`].
    KeyUnusable,
    /// Belegt oder vom System gesperrt. Weile versucht es von selbst weiter; oder [`Manager::set_port`].
    PortInUse,
    /// `device.json` war beim Öffnen nicht zu lesen.
    NoDeviceId,
    NoLibraryId,
    Other,
}

/// Eine gekoppelte Gegenstelle, siehe [`PeerStatus`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SyncPeerView {
    pub device_id: String,
    pub name: String,
    pub connected: bool,
    pub last_sync: Option<i64>,
    pub last_seen: Option<i64>,
    /// Text, wenn die Versionen nicht zusammenpassen.
    pub paused: Option<String>,
    /// Rohtext für „Einzelheiten“; was los ist, sagt `problem`. Er bleibt nach einem Neustart
    /// stehen, `problem` nicht.
    pub last_error: String,
    pub problem: Option<SyncPeerProblem>,
    pub clock_skew_ms: Option<i64>,
    pub open_conflicts: usize,
    pub open_questions: usize,
    pub rejected_attempts: u32,
}

/// Wie [`PeerProblem`], mit Typ für die Oberfläche.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SyncPeerProblem {
    Unreachable,
    RefusedThere,
    DeviceIdChanged,
    Paused,
    BehindOwnHistory,
    Other,
}

impl From<PeerProblem> for SyncPeerProblem {
    fn from(p: PeerProblem) -> Self {
        match p {
            PeerProblem::Unreachable => Self::Unreachable,
            PeerProblem::RefusedThere => Self::RefusedThere,
            PeerProblem::DeviceIdChanged => Self::DeviceIdChanged,
            PeerProblem::Paused => Self::Paused,
            PeerProblem::BehindOwnHistory => Self::BehindOwnHistory,
            PeerProblem::Other => Self::Other,
        }
    }
}

impl From<PeerStatus> for SyncPeerView {
    fn from(p: PeerStatus) -> Self {
        Self {
            device_id: p.device_id,
            name: p.name,
            connected: p.connected,
            last_sync: p.last_sync,
            last_seen: p.last_seen,
            paused: p.paused,
            last_error: p.last_error,
            problem: p.problem.map(Into::into),
            clock_skew_ms: p.clock_skew_ms,
            open_conflicts: p.open_conflicts,
            open_questions: p.open_questions,
            rejected_attempts: p.rejected_attempts,
        }
    }
}

/// Ein Gerät im Netz.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SyncFound {
    pub device_id: String,
    pub name: String,
    /// Es hat (nach eigenen Angaben) dieselbe Bibliothek.
    pub same_library: bool,
    pub paired: bool,
}

// ------------------------------------------------------------------------------ Einbindung

pub type State = Arc<Manager>;

/// Reicht Ereignisse an die Oberfläche. Eingespieltes, Kopplung und Beitritt folgen mit den
/// Befehlen (Aufgabe 7); vorher lässt sich der Abgleich nicht einschalten.
struct AppSink<R: Runtime>(AppHandle<R>);

impl<R: Runtime> Sink for AppSink<R> {
    fn emit(&self, e: SyncEvent) {
        if e == SyncEvent::Status {
            let _ = self.0.emit(EVENT_CHANGED, ());
        }
    }
}

/// Legt den Manager an (die Bibliothek ist offen) und startet den Abgleich im Hintergrund, falls er
/// eingeschaltet ist.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    let env = Env::of(app.config());
    let keys = SystemKeys {
        service: format!("{}.sync", app.config().identifier),
    };
    let handle = app.clone();
    let paths = move || {
        let db_dir = crate::library::dir(&handle);
        Paths {
            backups_dir: db_dir.join("backups"),
            config_dir: crate::library::config_dir(&handle),
            db_dir,
        }
    };
    let manager = Manager::new(
        app.state::<crate::SharedStore>().inner().clone(),
        Arc::new(keys),
        Arc::new(AppSink(app.clone())),
        paths,
        env,
        true,
    );
    app.manage::<State>(manager.clone());
    if env.sync_available() {
        tauri::async_runtime::spawn(async move { manager.start_if_enabled().await });
    }
}

/// Beim Beenden: Knoten und Suche anhalten, höchstens 2 s.
pub fn shutdown<R: Runtime>(app: &AppHandle<R>) {
    if let Some(manager) = app.try_state::<State>() {
        tauri::async_runtime::block_on(manager.shutdown());
    }
}
