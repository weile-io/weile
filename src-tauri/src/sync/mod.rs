//! Abgleich mit anderen Geräten in der App (Spec 12): Schlüssel im Schlüsselbund, der Knoten aus
//! `weile-sync`, die Suche im Netz und der Zustand für die Oberfläche.
//!
//! Der [`Manager`] kennt Tauri nicht und ist ohne Fenster testbar; [`init`] und [`shutdown`] binden
//! ihn in die App ein. In PROD ist der Abgleich nicht verfügbar (`Env::sync_available`): Es wird
//! nie gelauscht, und der Zustand sagt nur das.
//!
//! Einstellungen je Bibliothek und Gerät: `syncEnabled`, `syncPaused`, `syncPort`, `syncName`
//! (`library::DEVICE_SETTINGS`). Der private Schlüssel steht nie dort.

mod addresses;
mod commands;
mod dial;
mod failure;
mod keys;
mod manager;
mod review;
mod target;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager as _, Runtime};
use weile_sync::{CheckReport, JoinPhase, PeerProblem, PeerStatus};

use crate::env::Env;
pub use commands::*;
pub use failure::{SyncFailure, SyncFailureKind};
use keys::SystemKeys;
pub use manager::{is_protected, Before, Exclusive, Manager};
pub use review::{mail_turned_off, SyncConflictView, SyncNotice, SyncQuestionView};
pub use target::Target;
use weile_core::tr;

/// Der Zustand (`Manager::status`) ist neu.
pub const EVENT_CHANGED: &str = "sync-changed";
/// Ein Code ist zu vergleichen ([`PairingView`]) oder nicht mehr (`null`).
pub const EVENT_PAIRING: &str = "sync-pairing";
pub const EVENT_PAIRING_ENDED: &str = "sync-pairing-ended";
/// Fortschritt eines Beitritts ([`JoinProgress`]).
pub const EVENT_JOIN: &str = "sync-join-progress";
/// Etwas ist dem Nutzer zu sagen ([`SyncNotice`]).
pub const EVENT_NOTICE: &str = "sync-notice";
/// Die Datei eines Anhangs ist da (ihr Hash).
pub const EVENT_ATTACHMENT: &str = "attachment-arrived";
/// Bis zu so viele geänderte Dokumente werden einzeln gemeldet, mehr auf einmal.
const MAX_DOCUMENT_EVENTS: usize = 20;

/// Ordner der offenen Bibliothek und der App.
#[derive(Debug, Clone)]
pub struct Paths {
    pub db_dir: PathBuf,
    /// Dort liegt `device.json`; der Beitritt braucht ihn.
    pub config_dir: PathBuf,
}

impl Paths {
    /// Wo die Sicherungen stehen, solange der Nutzer keinen anderen Ordner gewählt hat.
    pub fn default_backups(&self) -> PathBuf {
        self.db_dir.join("backups")
    }

    /// Wo die App alle Sicherungen dieser Bibliothek ablegt und sucht.
    pub fn backups(&self, s: &weile_core::Store) -> PathBuf {
        s.backup_dir(&self.default_backups())
    }

    /// Lässt sich in `dir` gerade sichern? Ein gewählter Ordner muss da sein: Ist seine Platte
    /// abgezogen, entstünde er sonst unbemerkt auf einer anderen.
    pub fn check_backups(&self, dir: &Path) -> Result<(), SyncFailure> {
        let probe = dir.join(".weile-test");
        let writable = || {
            std::fs::write(&probe, b"")?;
            std::fs::remove_file(&probe)
        };
        let ready = if dir == self.default_backups() {
            std::fs::create_dir_all(dir).and_then(|_| writable())
        } else {
            writable()
        };
        ready.map_err(|e| {
            let dir = dir.display();
            SyncFailure::new(
                SyncFailureKind::BackupUnavailable,
                tr!(
                    "Vor dem Ersetzen sichert Weile diese Bibliothek, aber der Ordner für Sicherungen ist nicht erreichbar oder nicht beschreibbar: {dir}. Bitte die Platte anschließen oder in den Backup-Einstellungen einen anderen Ordner wählen. ({e})",
                    "Weile backs up this library before replacing it, but the backup folder cannot be reached or written to: {dir}. Please connect the drive or choose another folder in the backup settings. ({e})"
                ),
            )
        })
    }
}

/// Die App aus Sicht des Managers: Empfänger der Ereignisse, und was sie um einen Beitritt herum tut.
pub trait Sink: Send + Sync {
    /// Darf nicht blockieren.
    fn emit(&self, e: SyncEvent);

    /// Gleich wird die Bibliothek ersetzt: anhalten, was dabei nicht laufen darf. Darf blockieren. Bei
    /// einem Fehler läuft alles weiter, und es wird nicht beigetreten.
    fn join_begins(&self) -> Result<(), String> {
        Ok(())
    }

    /// Der Beitritt ist zu Ende, die Bibliothek offen; `replaced`: Es ist die neue. Darf blockieren.
    /// Kommt nach jedem gelungenen [`Sink::join_begins`], außer nach [`Sink::library_unavailable`].
    fn join_ended(&self, _replaced: bool) {}

    /// Es ließ sich keine Bibliothek mehr öffnen.
    fn library_unavailable(&self, _reason: &str) {}
}

/// Hinweis, was neu zu lesen ist.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncEvent {
    /// [`Manager::status`] liefert etwas Neues.
    Status,
    /// Eine Kopplung wartet auf den Vergleich des Codes; `None`: nicht mehr.
    Pairing(Option<PairingView>),
    /// Wie eine Kopplung ausging, die ein anderes Gerät begonnen hat. Wer hier verbindet, erfährt es
    /// vom Befehl.
    PairingEnded(PairingEnd),
    /// Diese Dokumente kamen vom anderen Gerät oder wurden dort gelöscht.
    Documents(Vec<String>),
    People,
    Calendars,
    /// Geteilte Einstellungen kamen vom anderen Gerät.
    Settings,
    JoinProgress(JoinProgress),
    Notice(SyncNotice),
    AttachmentArrived(String),
}

/// Eine Kopplung, deren Code der Nutzer vergleicht.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SyncPairing"))]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
    pub code: String,
    pub name: String,
    /// Hier bestätigt; es fehlt nur noch die Antwort auf dem anderen Gerät.
    pub confirmed: bool,
    /// Das andere Gerät verbindet sich mit diesem, nicht umgekehrt.
    pub incoming: bool,
    /// Beitritt: Die Bibliothek des verbindenden Geräts wird ersetzt. Sonst wird zusammengeführt.
    pub joining: bool,
}

/// Ausgang einer Kopplung, die ein anderes Gerät begonnen hat.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SyncPairingEnd"))]
#[serde(rename_all = "camelCase")]
pub struct PairingEnd {
    pub name: String,
    pub result: PairingResult,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SyncPairingResult"))]
#[serde(rename_all = "snake_case")]
pub enum PairingResult {
    Paired,
    /// Hier abgelehnt.
    Declined,
    /// Dort abgelehnt oder abgebrochen, oder die Verbindung ist weg.
    Cancelled,
    TimedOut,
}

/// Stand eines Beitritts, siehe [`JoinPhase`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SyncJoinProgress"))]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum JoinProgress {
    /// Verbinden und Code vergleichen.
    WaitingForCode,
    /// Bytes; `total` 0: Das andere Gerät bereitet die Bibliothek noch vor.
    Snapshot { done: u64, total: u64 },
    /// Sichern und Ersetzen; ab hier lässt sich nicht mehr abbrechen.
    Replacing,
    /// `left` Anhänge fehlen noch; `done` von `total` Byte sind da.
    Attachments { left: usize, done: u64, total: u64 },
}

impl From<JoinPhase> for JoinProgress {
    fn from(p: JoinPhase) -> Self {
        match p {
            JoinPhase::WaitingForCode => Self::WaitingForCode,
            JoinPhase::Snapshot { done, total } => Self::Snapshot { done, total },
            JoinPhase::Replacing => Self::Replacing,
            JoinPhase::Attachments { left, done, total } => Self::Attachments { left, done, total },
        }
    }
}

/// Weg, auf dem sich dieses Gerät mit einem anderen verbindet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SyncConnectMode"))]
#[serde(rename_all = "snake_case")]
pub enum ConnectMode {
    /// Die Bibliothek des anderen Geräts übernehmen; die hiesige wird ersetzt.
    Join,
    /// Gleiche Bibliothek: koppeln und zusammenführen.
    Reconnect,
}

/// Ergebnis des Verbindens.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SyncConnected {
    /// Die Bibliothek wurde ersetzt; die Oberfläche lädt neu.
    pub joined: bool,
    /// Nach einem Beitritt: Namen der Geräte, mit denen die bisherige Bibliothek gekoppelt war. Dort
    /// steht dieses Gerät noch unter seiner alten Kennung und ist von Hand zu entfernen.
    pub former_peers: Vec<String>,
    /// Die Bibliothek ist ersetzt, aber danach ging etwas schief. Weile zeigt es auch als Meldung nach
    /// dem Neuladen.
    pub warning: Option<SyncFailure>,
}

/// Ergebnis einer Prüfung, siehe [`CheckReport`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SyncCheckReport {
    /// Laufende Nummer seit dem Start der App: Die größere ist das neuere Ergebnis.
    pub number: u64,
    /// Beide Geräte haben (nach der Reparatur) denselben Stand.
    pub equal: bool,
    pub documents: usize,
    pub people: usize,
    pub attachments: usize,
    pub repaired: usize,
    /// So viele Einträge weichen weiter ab.
    pub differing: usize,
    /// Bis zu [`MAX_TITLES`] davon, die Notizen oder Themen sind: Titel, sonst Anfang des Textes. Leer,
    /// wenn das andere Gerät geprüft hat: Es nennt nur die Zahl.
    pub titles: Vec<String>,
    pub checked_at: i64,
    /// Warum erneutes Abgleichen nicht hilft und was stattdessen zu tun ist (ein Gerät benutzt eine
    /// ältere Kopie seiner Bibliothek); fertiger Text.
    pub advice: Option<String>,
}

impl SyncCheckReport {
    fn new(s: &weile_core::Store, r: &CheckReport) -> Self {
        Self {
            number: r.number,
            equal: r.equal,
            documents: r.documents,
            people: r.people,
            attachments: r.attachments,
            repaired: r.repaired,
            differing: r.open,
            titles: titles(s, &r.differing),
            checked_at: r.checked_at,
            advice: r.advice.clone(),
        }
    }
}

pub const MAX_TITLES: usize = 5;
/// So viele Zeichen vom Text einer Notiz ohne Titel.
const TITLE_CHARS: usize = 60;

/// Woran der Nutzer die Notizen unter den Objektschlüsseln `keys` erkennt. Was es hier nicht gibt oder
/// weder Titel noch Text hat, fehlt.
fn titles(s: &weile_core::Store, keys: &[String]) -> Vec<String> {
    let ids = keys.iter().filter_map(|k| k.strip_prefix("doc:"));
    let name = |id: &str| {
        let meta = s.get_meta(id).ok()?;
        let title = [&meta.title, &meta.snippet].map(|t| t.trim());
        let title = title.into_iter().find(|t| !t.is_empty())?;
        let mut short: String = title.chars().take(TITLE_CHARS).collect();
        if short.len() < title.len() {
            short.push('…');
        }
        Some(short)
    };
    ids.filter_map(name).take(MAX_TITLES).collect()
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
    /// Ein Code ist zu vergleichen, wie im Ereignis `sync-pairing`.
    pub pairing: Option<PairingView>,
    /// Ein Beitritt läuft, wie im Ereignis `sync-join-progress`.
    pub joining: Option<JoinProgress>,
    /// Beitreten, Wieder verbinden, Verlassen oder ein Wechsel der Bibliothek läuft; alles andere
    /// scheitert so lange mit `busy`.
    pub busy: bool,
    /// Welche Bibliothek offen ist; `None`, wenn das gerade nicht zu erfahren ist (sie ist gesperrt). Ist
    /// die Zahl größer als `libraryGeneration()` dieses Fensters, wurde sie ersetzt, seit es geladen hat:
    /// neu laden.
    pub generation: Option<u64>,
    /// Adressen dieses Geräts im eigenen Netz (IPv4), die wahrscheinlichste zuerst; leer, solange der
    /// Knoten nicht läuft. Bei jedem Lesen neu bestimmt.
    pub addresses: Vec<String>,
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
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SyncPeerView {
    pub device_id: String,
    pub name: String,
    pub connected: bool,
    /// Es holt gerade Anhänge von hier. Der Abgleich selbst kann dabei schon fertig sein.
    pub sending_files: bool,
    /// Dieses Gerät holt gerade Anhänge von dort.
    pub fetching_files: bool,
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
    /// Eine Prüfung von hier aus läuft.
    pub checking: bool,
    /// Letztes Ergebnis seit dem Start der App, auch von einer automatischen Prüfung.
    pub last_check: Option<SyncCheckReport>,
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
            sending_files: p.sending_files,
            fetching_files: p.fetching_files,
            last_sync: p.last_sync,
            last_seen: p.last_seen,
            paused: p.paused,
            last_error: p.last_error,
            problem: p.problem.map(Into::into),
            clock_skew_ms: p.clock_skew_ms,
            open_conflicts: p.open_conflicts,
            open_questions: p.open_questions,
            rejected_attempts: p.rejected_attempts,
            checking: false,
            last_check: None,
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

/// Bindet den Manager an die App.
struct AppSink<R: Runtime> {
    app: AppHandle<R>,
    /// Was während eines Beitritts ruht.
    resting: Mutex<Option<Resting>>,
}

struct Resting {
    /// Solange es das gibt, holt niemand Mail ab.
    _mail: crate::mail::Pause,
    /// Zweiter Sicherungsort der bisherigen Bibliothek.
    second: crate::second_backup::Paths,
}

/// Payloads von `documents-changed` für diese Dokumente; `""` heißt: alles neu laden.
fn document_events(ids: Vec<String>) -> Vec<String> {
    if ids.len() > MAX_DOCUMENT_EVENTS {
        vec![String::new()]
    } else {
        ids
    }
}

impl<R: Runtime> Sink for AppSink<R> {
    fn emit(&self, e: SyncEvent) {
        let app = &self.app;
        let _ = match e {
            SyncEvent::Status => app.emit(EVENT_CHANGED, ()),
            SyncEvent::Pairing(view) => {
                // Der Code ist nur zwei Minuten gültig, und das Hauptfenster ist vielleicht versteckt
                // oder hinter einem Notizfenster. Fragen kommen nur, solange „Gerät hinzufügen“ offen ist,
                // oder zu einer Verbindung, die hier begann.
                if view.as_ref().is_some_and(|v| !v.confirmed) {
                    crate::background::show_main(app);
                }
                app.emit(EVENT_PAIRING, view)
            }
            SyncEvent::PairingEnded(end) => app.emit(EVENT_PAIRING_ENDED, end),
            SyncEvent::JoinProgress(progress) => app.emit(EVENT_JOIN, progress),
            SyncEvent::Notice(notice) => app.emit(EVENT_NOTICE, notice),
            SyncEvent::AttachmentArrived(hash) => app.emit(EVENT_ATTACHMENT, hash),
            SyncEvent::Documents(ids) => document_events(ids)
                .into_iter()
                .try_for_each(|id| app.emit(crate::agent::EVENT_CHANGED, id)),
            // Dafür gibt es kein eigenes Ereignis; auch die Personen laden darauf neu.
            SyncEvent::People => app.emit(crate::agent::EVENT_CHANGED, ""),
            SyncEvent::Calendars => app.emit(crate::calendar::EVENT_CHANGED, ()),
            SyncEvent::Settings => {
                // In einer eigenen Aufgabe: Ein laufender Abruf hielte sonst den Abgleich auf.
                tauri::async_runtime::spawn(crate::mail::settings_arrived(app.clone()));
                app.emit(crate::SETTINGS_CHANGED, ())
            }
        };
    }

    fn join_begins(&self) -> Result<(), String> {
        let app = &self.app;
        crate::windows::close_all_blocking(app)?;
        // Eine Mail, die noch in die alte Bibliothek käme, wäre im Postfach schon wegsortiert.
        let mail = crate::mail::pause_blocking()?;
        let second = {
            let db = app.state::<crate::SharedStore>();
            let mut store = db
                .lock()
                .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))?;
            crate::second_backup::paths(app, &mut store)
        };
        // Zuletzt: Danach scheitert nichts mehr.
        crate::agent::pause(app)?;
        *self.resting() = Some(Resting {
            _mail: mail,
            second,
        });
        Ok(())
    }

    fn join_ended(&self, replaced: bool) {
        let app = &self.app;
        crate::library::lock_current(app);
        crate::agent::init(app);
        let resting = self.resting().take();
        if replaced {
            // Die Sicherung „vor Sync“ gehört noch zur alten Bibliothek.
            crate::second_backup::sync_closed(app, resting.and_then(|r| r.second));
            crate::second_backup::kick(app);
        }
    }

    fn library_unavailable(&self, reason: &str) {
        crate::fatal(&self.app, reason);
    }
}

impl<R: Runtime> AppSink<R> {
    fn new(app: &AppHandle<R>) -> Self {
        Self {
            app: app.clone(),
            resting: Mutex::new(None),
        }
    }

    fn resting(&self) -> std::sync::MutexGuard<'_, Option<Resting>> {
        self.resting
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Beginnt einen Wechsel der Bibliothek, siehe [`Exclusive`].
pub fn exclusive<R: Runtime>(app: &AppHandle<R>) -> Result<Exclusive, SyncFailure> {
    app.state::<State>().exclusive()
}

/// `Err`, solange etwas läuft, das die Bibliothek ersetzen kann.
pub fn idle<R: Runtime>(app: &AppHandle<R>) -> Result<(), SyncFailure> {
    app.state::<State>().idle()
}

fn paths<R: Runtime>(app: &AppHandle<R>) -> Paths {
    Paths {
        db_dir: crate::library::dir(app),
        config_dir: crate::library::config_dir(app),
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
    let paths = move || paths(&handle);
    let manager = Manager::new(
        app.state::<crate::SharedStore>().inner().clone(),
        Arc::new(keys),
        Arc::new(AppSink::new(app)),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Beides verlangt Apple für Programme, die Geräte im lokalen Netz suchen (TN3179). Tauri führt die
    /// Datei mit der erzeugten zusammen.
    #[test]
    fn info_plist_names_the_service() {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Info.plist");
        let text = std::fs::read_to_string(file).unwrap();
        let text: String = text.split_whitespace().collect();
        let service = weile_sync::SERVICE.trim_end_matches(".local.");
        let services =
            format!("<key>NSBonjourServices</key><array><string>{service}</string></array>");
        assert!(text.contains(&services), "{text}");
        assert!(text.contains("<key>NSLocalNetworkUsageDescription</key><string>Weilegleicht"));
        assert_eq!(text.matches("<key>").count(), 2);
    }

    #[test]
    fn many_documents_are_one_event() {
        let ids = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        assert_eq!(document_events(ids(20)), ids(20));
        assert_eq!(document_events(ids(21)), [""]);
        assert!(document_events(Vec::new()).is_empty());
    }

    #[test]
    fn views_as_json() {
        let json = |v: JoinProgress| serde_json::to_value(v).unwrap();
        let snapshot = JoinPhase::Snapshot { done: 1, total: 2 };
        assert_eq!(
            json(snapshot.into()),
            serde_json::json!({"phase": "snapshot", "done": 1, "total": 2})
        );
        assert_eq!(
            json(JoinProgress::WaitingForCode),
            serde_json::json!({"phase": "waiting_for_code"})
        );
        let mode: ConnectMode = serde_json::from_str("\"reconnect\"").unwrap();
        assert_eq!(mode, ConnectMode::Reconnect);
    }
}
