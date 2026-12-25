//! Knoten: lauscht auf einem Port, baut Verbindungen auf und führt die Sitzungen.
//!
//! Ein Port für alles. Vor dem TLS-Handshake schickt die verbindende Seite ein Byte im Klartext:
//! `S` für eine Sitzung (Server prüft festgenagelt gegen `sync_peers`), `P` für eine Kopplung
//! (Server im Modus `Pairing` über [`PairingStream`]); alles andere wird geschlossen. Eine
//! Verbindung im Modus `Pairing` kann so nie in die Sitzung gelangen: Die Sitzung nimmt nur
//! Verbindungen, die mit `PeerCheck::Pinned` aufgebaut wurden. Jeder Handshake hat ein
//! Zeitlimit, und jede Verbindung läuft in einer eigenen Aufgabe, damit eine hängende
//! Gegenstelle den Port nicht blockiert.
//!
//! Je Gegenstelle gibt es höchstens eine Sitzung. Verbinden sich beide gleichzeitig, bleibt die
//! Verbindung, die das Gerät mit der kleineren Gerätekennung aufgebaut hat (beide Seiten
//! entscheiden gleich); die andere wird mit `Bye` geschlossen.
//!
//! **Verbindung halten.** Zu jeder gekoppelten Gegenstelle mit bekannter Adresse hält ein
//! Wächter (`keep`) die Verbindung: Endet die Sitzung oder scheitert ein Versuch, versucht er es
//! nach 1, 2, 4 … höchstens 60 s erneut; nach einer zustande gekommenen Sitzung beginnt die
//! Wartezeit wieder bei 1 s. Läuft schon eine Sitzung (auch eine eingehende), wartet er.
//! `Running::connect` verbindet sofort und startet den Wächter, falls es keinen gibt; eine
//! laufende Sitzung bleibt dabei bestehen.
//!
//! **Mehrere Adressen.** Ein Gerät mit Docker, WSL oder VPN nennt mehrere, und die meisten sind von
//! hier aus tot; aus mDNS können sie auch gefälscht sein. Jeder Versuch probiert alle zugleich
//! ([`dial`]) und baut die Sitzung unter der ersten auf, die mit dem richtigen Schlüssel antwortet.
//! Antwortet dort ein anderer Rechner (Docker-Adressen gibt es auf jedem Gerät) oder schweigt er,
//! kommen die übrigen dran. Die Adresse, unter der die Sitzung zustande kam, steht danach in der
//! Zeile der Gegenstelle und kommt beim nächsten Mal zuerst dran.
//!
//! **Ereignisse.** Mit [`Config::events`] meldet der Knoten Änderungen ([`NodeEvent`]). Sie sind nur
//! ein Hinweis für die Oberfläche; der Abgleich hängt nie daran.
//!
//! **Abgewiesene Versuche.** Verbindungen, die vor dem Datenaustausch abgewiesen werden
//! (unbekannter oder entfernter Schlüssel, falsche Kennung in der Begrüßung, zu viele
//! Verbindungen vor der Anmeldung), zählen nur: knotenweit in `Running::rejected_attempts`,
//! zusätzlich je Gegenstelle in `PeerStatus::rejected_attempts`, wenn der Versuch einer gekoppelten
//! Gegenstelle zuzuordnen ist. Es gibt keine Meldung je Versuch.
//!
//! **Grenzen.** Höchstens [`MAX_PRE_AUTH`] Verbindungen gleichzeitig vor dem Ende des
//! TLS-Handshakes; weitere werden sofort geschlossen (und gezählt). Kopplungen nimmt der Knoten
//! nur nach [`Running::allow_pairing`] an, sonst gibt es `PairingClosed`; so kann niemand im Netz
//! ungefragt einen Code auf den Bildschirm bringen. Höchstens eine Kopplung zugleich; eine
//! zweite bekommt `Busy`.
//!
//! **Verlassen.** [`Running::leave`] schickt `Leave` über alle laufenden Sitzungen. Der Empfänger
//! entfernt den Schlüssel dieser TLS-Sitzung und bestätigt danach mit `Left` ([`Node::peer_left`]); ein `Bye` ist keine
//! Bestätigung.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::pki_types::ServerName;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot, watch, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinHandle;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use weile_core::{tr, ImportReport, LibraryView, Store, SyncObject, SyncPeer};

use crate::attachments::{blocking, blocking_result};
use crate::check::{CheckReport, Job, JobKind, AUTO_REPAIR_INTERVAL};
use crate::hello::{clean, Hello, CLOCK_SKEW_WARN_MS, PROTOCOL_VERSION};
use crate::leftovers::sweep;
use crate::pairing::{
    pair_as_initiator, pair_as_responder, refuse_stream, PairingRequest, PairingStream,
};
use crate::session::{self, covers, Out, DEAD_AFTER, FAREWELL, PING_EVERY};
use crate::tls::{client_config, peer_fingerprint, server_config, PeerCheck};
use crate::{Cancel, Identity, RejectCode, Result, SyncError};

/// Vorgabe für [`Config::poll_ms`]: So oft prüft eine Sitzung den eigenen Versionsvektor.
pub const DEFAULT_POLL_MS: u64 = 250;
/// Zeitlimit für Verbindungsaufbau, Vorspann, TLS-Handshake und Begrüßung.
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Vorspann (Klartext, 1 Byte) vor dem TLS-Handshake.
const PREFACE_SYNC: u8 = b'S';
const PREFACE_PAIR: u8 = b'P';
/// Zeitgrenze für [`Running::check_now`]: so lange ohne Fortschritt (kein Anhang-Stück über die
/// Verbindung), dann `Err`.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(60);
/// So lange wartet `stop` auf das geordnete Ende der Verbindungen, dann wird abgebrochen.
const STOP_GRACE: Duration = Duration::from_secs(2);
/// So lange wartet `stop` höchstens auf Arbeit an Dateien, nachdem es sie abgebrochen hat. Meist
/// endet sie sofort; nicht abbrechen lässt sich nur, was SQLite oder das Dateisystem gerade tut.
const WORK_WAIT: Duration = Duration::from_secs(30);
/// So lange wartet eine Abmeldung (`Leave`) höchstens auf das `Left` der Gegenstellen.
pub(crate) const LEAVE_WAIT: Duration = Duration::from_secs(5);
/// So lange darf der letzte Blick in die Bibliothek am Ende von [`Running::leave`] dauern.
const LEAVE_RECHECK: Duration = Duration::from_secs(1);
/// Obergrenze für [`Running::allow_pairing`].
const MAX_PAIRING_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);
/// Höchstens so viele eingehende Verbindungen zugleich vor dem Ende des TLS-Handshakes.
pub const MAX_PRE_AUTH: usize = 16;
/// So lange wartet eine abgebrochene Kopplung noch auf die Antwort der Gegenstelle.
const CANCEL_WAIT: Duration = Duration::from_secs(3);
/// Höchstlänge (Zeichen) von `last_error`.
const MAX_ERROR_TEXT: usize = 400;
/// Wartezeit vor dem ersten erneuten Verbindungsversuch; sie verdoppelt sich je Fehlschlag.
const RETRY_FIRST: Duration = Duration::from_secs(1);
/// Längste Wartezeit zwischen zwei Verbindungsversuchen.
const RETRY_MAX: Duration = Duration::from_secs(60);
/// So lange darf eine von mehreren Adressen bis zur Verbindung brauchen.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// Abstand zwischen zwei Handshakes desselben Versuchs (siehe [`dial`]).
const STAGGER: Duration = Duration::from_millis(250);
/// Kommen während eines Versuchs Adressen dazu, höchstens bis zu so vielen.
const MAX_DIAL: usize = 64;
/// Kleinster Abstand zwischen zwei [`NodeEvent::StatusChanged`].
const STATUS_EVERY: Duration = Duration::from_millis(250);

/// Ereignis für die Oberfläche (siehe [`Config::events`]). Nur ein Hinweis, was neu zu lesen ist.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeEvent {
    /// Änderungen einer Gegenstelle sind gespeichert. Die Listen haben die Bedeutung wie in
    /// `ImportReport` und sind nie alle leer; ein Objekt kann auch ohne sichtbare Änderung
    /// genannt sein. `calendars`: Kalender-Abo oder Termin-Notiz, `settings`: geteilte
    /// Einstellung. Offene Konflikte und Fragen ([`PeerStatus`]) können sich damit auch geändert haben.
    Imported {
        documents: Vec<String>,
        people: Vec<String>,
        removed: Vec<SyncObject>,
        restored_from_trash: Vec<SyncObject>,
        calendars: bool,
        settings: bool,
    },
    /// Eine fehlende Anhangdatei liegt jetzt an ihrem Platz.
    AttachmentArrived { hash: String },
    /// [`Running::status`] liefert etwas Neues; höchstens alle 250 ms.
    StatusChanged,
}

/// Weg der Ereignisse nach außen. Ob jemand zuhört, ist für den Knoten gleich.
#[derive(Clone)]
pub(crate) struct Events(Option<mpsc::UnboundedSender<NodeEvent>>);

impl Events {
    pub(crate) fn send(&self, e: NodeEvent) {
        if let Some(tx) = &self.0 {
            let _ = tx.send(e);
        }
    }

    /// Nach dem Einspielen (die Transaktion ist abgeschlossen). Hat es nichts geändert, was die
    /// Oberfläche zeigt, geht nichts raus.
    pub(crate) fn imported(&self, r: &ImportReport) {
        let empty = r.documents.is_empty()
            && r.people.is_empty()
            && r.removed.is_empty()
            && r.restored_from_trash.is_empty()
            && !r.calendars
            && !r.settings;
        if r.applied == 0 || empty {
            return;
        }
        self.send(NodeEvent::Imported {
            documents: r.documents.clone(),
            people: r.people.clone(),
            removed: r.removed.clone(),
            restored_from_trash: r.restored_from_trash.clone(),
            calendars: r.calendars,
            settings: r.settings,
        });
    }
}

pub struct Config {
    pub store: Arc<Mutex<Store>>,
    pub identity: Identity,
    pub device_name: String,
    pub app_version: String,
    pub listen: SocketAddr,
    pub poll_ms: u64,
    /// Ordner der Bibliothek (`weile.db`): Ziel beim Beitritt, Ort für Schnappschüsse.
    pub db_dir: PathBuf,
    /// Sicherung „vor-sync“ beim Beitritt.
    pub backups_dir: PathBuf,
    /// Ereignisse für die Oberfläche (Vorgabe `None`). Der Kanal ist unbegrenzt; ist er zu, gehen
    /// sie verloren, sonst ändert sich nichts.
    pub events: Option<mpsc::UnboundedSender<NodeEvent>>,
    /// Nur für Tests; die Vorgabe greift nirgends ein.
    #[doc(hidden)]
    pub test: TestHooks,
}

impl Config {
    /// Konfiguration mit `poll_ms` = [`DEFAULT_POLL_MS`], ohne Ereignisse und Testhaken.
    pub fn new(
        store: Arc<Mutex<Store>>,
        identity: Identity,
        device_name: String,
        app_version: String,
        listen: SocketAddr,
        db_dir: PathBuf,
        backups_dir: PathBuf,
    ) -> Config {
        Config {
            store,
            identity,
            device_name,
            app_version,
            listen,
            poll_ms: DEFAULT_POLL_MS,
            db_dir,
            backups_dir,
            events: None,
            test: TestHooks::default(),
        }
    }

    /// Gleiche Einstellungen mit einer anderen Bibliothek (der Schlüssel wird kopiert).
    pub(crate) fn for_store(&self, store: Arc<Mutex<Store>>) -> Result<Config> {
        Ok(Config {
            store,
            identity: Identity::from_pkcs8(&self.identity.to_pkcs8())?,
            device_name: self.device_name.clone(),
            app_version: self.app_version.clone(),
            listen: self.listen,
            poll_ms: self.poll_ms,
            db_dir: self.db_dir.clone(),
            backups_dir: self.backups_dir.clone(),
            events: self.events.clone(),
            test: self.test.clone(),
        })
    }
}

/// Eingriffe für Integrationstests. Die Vorgabe (`Default`) ändert nichts am Verhalten; die
/// Zähler zählen nur.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct TestHooks {
    /// Reißt die Verbindung mitten im n-ten gesendeten Paket ab (halber Rahmen, kein `Bye`);
    /// einmal je Knoten.
    pub drop_in_package: Option<usize>,
    /// Andere Schema-Version in der Begrüßung (simuliert eine andere Weile-Version).
    pub schema_version: Option<i64>,
    /// Kleinere Rahmengrenze (Byte) für gesendete Pakete und Antworten.
    pub max_frame: Option<usize>,
    /// Reißt die Verbindung ab, statt das Anhang-Stück nach dem n-ten zu senden; einmal je Knoten.
    pub drop_after_chunks: Option<usize>,
    /// Verfälscht ein Byte im n-ten gesendeten Anhang-Stück; einmal je Knoten.
    pub corrupt_chunk: Option<usize>,
    /// Verfälscht jedes gesendete Anhang-Stück.
    pub corrupt_every_chunk: bool,
    /// Kleinere Obergrenze (Byte) für einen empfangenen Schnappschuss.
    pub max_snapshot: Option<u64>,
    /// Beim Beitritt direkt vor dem Ersetzen der Bibliothek aufgerufen (die alte ist dann
    /// geschlossen); `Err` lässt das Ersetzen scheitern.
    #[allow(clippy::type_complexity)]
    pub before_replace: Option<Arc<dyn Fn() -> std::result::Result<(), String> + Send + Sync>>,
    /// Solange gesetzt, schickt die Sitzung keine Pakete (hält den Paketstrom an).
    pub hold_packages: Option<Arc<AtomicBool>>,
    /// Andere Zeitgrenze (ms) für `check_now`.
    pub check_timeout_ms: Option<u64>,
    /// Verzögert jedes gesendete Anhang- und Schnappschuss-Stück um so viele ms (langsame
    /// Übertragung).
    pub chunk_delay_ms: Option<u64>,
    /// Solange gesetzt, bleiben Anfragen nach Anhang-Stücken unbeantwortet (Übertragung steht).
    pub stall_chunks: Option<Arc<AtomicBool>>,
    /// Solange gesetzt, wartet eine Sitzung nach der Begrüßung vor der Anmeldung
    /// (`TestStats::held_before_register` zählt die wartenden).
    pub hold_before_register: Option<Arc<AtomicBool>>,
    /// Solange gesetzt, wartet eine Sitzung mit beitretender Gegenstelle nach der Begrüßung,
    /// bevor sie den Schnappschuss liefert (`TestStats::held_before_snapshot` zählt die
    /// wartenden).
    pub hold_before_snapshot: Option<Arc<AtomicBool>>,
    /// Verschiebt die Uhrzeit in der eigenen Begrüßung um so viele ms (falsch gehende Uhr).
    pub clock_offset_ms: Option<i64>,
    /// Andere Ruhezeit (ms) vor der automatischen Prüfung (sonst `AUTO_CHECK_QUIET`).
    pub auto_check_quiet_ms: Option<u64>,
    /// Anderer Abstand (ms) zwischen automatischen Reparaturen (sonst `AUTO_REPAIR_INTERVAL`).
    pub auto_repair_ms: Option<u64>,
    /// Die laufende Sitzung zu dieser Gerätekennung bleibt vor ihrem nächsten Schritt stehen,
    /// solange sie hier steht (`TestStats::held_sessions` zählt die stehenden).
    pub hold_session: Option<Arc<Mutex<Option<String>>>>,
    /// Solange gesetzt, bleibt jedes Einspielen stehen (langes Einspielen; `TestStats::imports`
    /// zählt auch die stehenden).
    pub hold_import: Option<Arc<AtomicBool>>,
    /// Solange gesetzt, scheitert das Einspielen von Reparatur-Datensätzen.
    pub fail_repair: Option<Arc<AtomicBool>>,
    /// Anderer Abstand (ms) der Lebenszeichen (sonst `session::PING_EVERY`).
    pub ping_ms: Option<u64>,
    /// Andere Zeit (ms) ohne empfangenes Byte, nach der eine Verbindung tot ist (sonst
    /// `session::DEAD_AFTER`).
    pub dead_ms: Option<u64>,
    /// Solange gesetzt, wartet `Running::leave` nach dem Lesen der Gegenstellen, bevor es
    /// `Leave` schickt (`TestStats::held_leaves` zählt die wartenden).
    pub hold_leave: Option<Arc<AtomicBool>>,
    /// Beim Beitritt aufgerufen, nachdem die neue Bibliothek eingesetzt ist; `Err` lässt den
    /// Beitritt dann noch scheitern.
    #[allow(clippy::type_complexity)]
    pub after_replace: Option<Arc<dyn Fn() -> std::result::Result<(), String> + Send + Sync>>,
    /// Solange gesetzt, dauert das Erzeugen eines Schnappschusses an
    /// (`TestStats::held_snapshots` zählt die wartenden).
    pub hold_snapshot: Option<Arc<AtomicBool>>,
    /// Solange gesetzt, gilt ein vollständiger Anhang als noch nicht fertig geprüft
    /// (`TestStats::held_hashes` zählt die wartenden).
    pub hold_hash: Option<Arc<AtomicBool>>,
    /// Solange gesetzt, kommt das Hashen eines vollständigen Anhangs nicht voran; nur `stop`
    /// beendet es dann (`TestStats::held_hashes` zählt mit).
    pub stall_hash: Option<Arc<AtomicBool>>,
    /// Solange gesetzt, dauert das Berechnen der Prüfwerte an; ihr Stand steht dann schon fest
    /// (`TestStats::held_digests` zählt die wartenden).
    pub hold_digest: Option<Arc<AtomicBool>>,
    /// Solange gesetzt, dauert `integrity_check` an (`TestStats::held_integrity` zählt die
    /// wartenden).
    pub hold_integrity: Option<Arc<AtomicBool>>,
    /// Sammelt alle Phasen eines Beitritts (`watch` behält nur die letzte).
    pub join_phases: Option<Arc<Mutex<Vec<crate::JoinPhase>>>>,
    pub stats: Arc<TestStats>,
}

/// Zähler für Tests.
#[doc(hidden)]
#[derive(Default)]
pub struct TestStats {
    /// Gesendete `Package`-Nachrichten.
    pub packages_sent: AtomicUsize,
    /// Aufrufe von `import_changes` (Pakete und Objekte).
    pub imports: AtomicUsize,
    /// Gesendete `Want`-Nachrichten.
    pub wants_sent: AtomicUsize,
    /// Suchen nach Wünschen (`Store::objects_to_request` über die ganze Bibliothek).
    pub want_scans: AtomicUsize,
    /// Gesendete `Objects`-Rahmen mit Einträgen (Teile von Antworten).
    pub objects_sent: AtomicUsize,
    /// Vollständig gesendete Anhang-Stücke.
    pub chunks_sent: AtomicUsize,
    /// Empfangene `AttMissing`.
    pub att_missing: AtomicUsize,
    /// Vollständig empfangene Anhänge, deren Hash nicht stimmte.
    pub att_rejected: AtomicUsize,
    /// Gesendete `AttReq`.
    pub att_requests: AtomicUsize,
    /// Abfragen von `missing_attachments`.
    pub att_checks: AtomicUsize,
    /// Abgeschlossene Prüfungen, die dieser Knoten begonnen hat (auch die automatischen).
    pub checks_done: AtomicUsize,
    /// Sitzungen, die wegen `hold_before_register` vor der Anmeldung gewartet haben.
    pub held_before_register: AtomicUsize,
    /// Sitzungen, die wegen `hold_before_snapshot` vor dem Schnappschuss gewartet haben.
    pub held_before_snapshot: AtomicUsize,
    /// Gesendete Schnappschuss-Stücke.
    pub snapshot_chunks: AtomicUsize,
    /// Sitzungen, die wegen `hold_session` stehen geblieben sind.
    pub held_sessions: AtomicUsize,
    /// Aufrufe von `leave`, die wegen `hold_leave` gewartet haben.
    pub held_leaves: AtomicUsize,
    /// Entscheidungen, ob Anhänge aufgeräumt werden dürfen (gleich mit welchem Ergebnis).
    pub gc_checks: AtomicUsize,
    /// Aufräumläufe für Anhänge, nachdem alle Gegenstellen abgeglichen waren.
    pub gc_runs: AtomicUsize,
    /// Schnappschüsse, deren Erzeugen wegen `hold_snapshot` gewartet hat.
    pub held_snapshots: AtomicUsize,
    /// Anhänge, deren Prüfung wegen `hold_hash` oder `stall_hash` gewartet hat.
    pub held_hashes: AtomicUsize,
    /// Berechnungen der Prüfwerte, die wegen `hold_digest` gewartet haben.
    pub held_digests: AtomicUsize,
    /// `integrity_check`, die wegen `hold_integrity` gewartet haben.
    pub held_integrity: AtomicUsize,
    /// Vergleiche, die nicht zählten, weil die Prüfwerte für verschiedene Vektoren standen.
    pub uneven_checks: AtomicUsize,
    /// Gesendete Nachrichten je Art (`t`).
    pub sent: Mutex<BTreeMap<String, usize>>,
}

impl TestStats {
    /// Gesendete Nachrichten je Art.
    pub fn sent_counts(&self) -> BTreeMap<String, usize> {
        lock_plain(&self.sent).clone()
    }

    pub(crate) fn count_sent(&self, kind: &str) {
        *lock_plain(&self.sent).entry(kind.to_string()).or_default() += 1;
    }
}

/// Ein laufender Knoten. `stop` beendet ihn; beim Fallenlassen hört er ebenfalls auf.
pub struct Running {
    pub addr: SocketAddr,
    node: Arc<Node>,
}

impl Running {
    /// Beendet Lauschen und Sitzungen und wartet auf ihr Ende: Sitzungen verabschieden sich mit
    /// `Bye` (höchstens 2 s, dann werden sie abgebrochen). Arbeit an Dateien der Bibliothek ohne
    /// ihre Sperre (Hashen, Schnappschuss, Prüfung) wird abgebrochen und meist sofort fertig;
    /// gewartet wird darauf höchstens 30 s. Danach fasst der Knoten die Bibliothek nicht mehr an.
    /// Nur wenn diese Zeit nicht reicht (Datenträger antwortet nicht), kann noch Arbeit laufen; das
    /// meldet `stop` nicht.
    ///
    /// Der Aufrufer darf die Bibliothek (`Config::store`) dabei nicht gesperrt halten: Die
    /// Sitzungen brauchen sie, um zu enden, und `stop` liefe in seine Zeitgrenzen.
    ///
    /// Andere Aufrufe dürfen dabei laufen; sie enden dann mit einem Fehler.
    pub async fn stop(&self) {
        self.node.stop_and_wait().await;
    }

    /// Lokale Änderung: Sitzungen prüfen sofort, statt auf die nächste Abfrage zu warten.
    pub fn notify_changed(&self) {
        self.node.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Baut im Hintergrund sofort eine Sitzung zur gekoppelten Gegenstelle `device_id` auf und
    /// hält die Verbindung danach (siehe Moduldoku). Probiert werden alle `addrs` und die
    /// gespeicherte Adresse; die Liste gilt bis zum nächsten Aufruf. Eine laufende Sitzung bleibt
    /// bestehen, dann gilt die Liste für den nächsten Aufbau. Darf beliebig oft gerufen werden,
    /// etwa bei jeder Meldung aus dem Netz. Fehler landen in `last_error` der Gegenstelle.
    pub fn connect(&self, device_id: &str, addrs: Vec<SocketAddr>) {
        lock_plain(&self.node.dial).insert(device_id.to_string(), addrs);
        self.node.keep(device_id, true);
    }

    /// Koppelt mit dem Gerät unter `address` (dieses Gerät verbindet sich). Der Code erscheint
    /// auf beiden Seiten als [`PairingRequest`].
    pub async fn pair(&self, address: SocketAddr) -> Result<()> {
        let paired = self.pair_with(address, &Cancel::default()).await;
        paired.map(|_| ()).map_err(|e| e.error)
    }

    /// Wie [`Running::pair`], lässt sich mit `cancel` abbrechen, solange nicht beide bestätigt
    /// haben; sonst ist die Kopplung gelungen (`Ok`). Liefert die neue Gegenstelle; abgeglichen wird
    /// erst nach [`Running::connect`].
    pub async fn pair_with(
        &self,
        address: SocketAddr,
        cancel: &Cancel,
    ) -> std::result::Result<SyncPeer, PairError> {
        self.node.pair(address, false, cancel).await
    }

    /// Kopplungsanfragen zum Bestätigen. Nur einmal abholbar; jeder weitere Aufruf liefert einen
    /// leeren, geschlossenen Empfänger.
    pub fn pairing_requests(&self) -> mpsc::Receiver<PairingRequest> {
        lock_plain(&self.node.pair_rx).take().unwrap_or_else(|| {
            let (_, rx) = mpsc::channel(1);
            rx
        })
    }

    /// Prüft die Bibliothek gegen die Gegenstelle `device_id` über die laufende Sitzung und
    /// repariert Abweichungen (Stufe 1 und 2, siehe `check`).
    /// Braucht eine laufende Sitzung zu `device_id` (sonst `Err`); sie beginnt, sobald die
    /// Sitzung abgeglichen ist. Wird währenddessen auf einer Seite etwas geändert, vergleicht sie
    /// erneut, sobald beide wieder denselben Stand haben. Vergehen [`CHECK_TIMEOUT`] ohne Fortschritt → `Err`; die Prüfung
    /// wird dann nicht mehr begonnen. Fortschritt ist jedes Anhang-Stück, das über diese
    /// Verbindung geht (etwa beim erneuten Anfordern in Stufe 2): Eine lange, aber laufende
    /// Übertragung bricht die Prüfung nicht ab, eine hängende schon. Zählte bis dahin zuletzt kein
    /// Vergleich, weil auf einer Seite geschrieben wurde, ist es [`SyncError::StillEditing`].
    pub async fn check_now(&self, device_id: &str) -> Result<CheckReport> {
        let limit = self
            .node
            .hooks
            .check_timeout_ms
            .map_or(CHECK_TIMEOUT, Duration::from_millis);
        let Started {
            mut reply,
            progress,
            discarded,
        } = self.node.start_job(
            device_id,
            JobKind::Check {
                integrity: true,
                repair: true,
            },
        )?;
        let tick = (limit / 10).max(Duration::from_millis(1));
        let mut seen = progress.load(Ordering::SeqCst);
        let mut last = tokio::time::Instant::now();
        loop {
            tokio::select! {
                r = &mut reply => return r.map_err(|_| job_ended())?,
                _ = tokio::time::sleep(tick) => {
                    let now = progress.load(Ordering::SeqCst);
                    if now != seen {
                        seen = now;
                        last = tokio::time::Instant::now();
                    } else if last.elapsed() >= limit {
                        if discarded.load(Ordering::SeqCst) {
                            return Err(SyncError::StillEditing);
                        }
                        return Err(SyncError::Io(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            tr!(
                                "Die Prüfung kommt nicht voran",
                                "The check is making no progress"
                            ),
                        )));
                    }
                }
            }
        }
    }

    /// Schickt alle Datensätze in beide Richtungen erneut und prüft danach.
    /// Wie [`Running::check_now`] über die laufende Sitzung; geschickt wird in begrenzten
    /// Paketen.
    pub async fn resync_all(&self, device_id: &str) -> Result<CheckReport> {
        self.node.run_job(device_id, JobKind::Resync).await
    }

    /// Ergebnis der letzten Prüfung mit dieser Gegenstelle seit dem Start, gleich wer sie begonnen hat.
    /// Von einer Prüfung der Gegenstelle ist hier nur die Zahl der Abweichungen bekannt.
    pub fn last_report(&self, device_id: &str) -> Option<CheckReport> {
        lock_plain(&self.node.reports).get(device_id).cloned()
    }

    /// Gerätekennungen der Gegenstellen mit laufender Sitzung (sortiert). Nur für Tests.
    #[doc(hidden)]
    pub fn sessions(&self) -> Vec<String> {
        let mut v: Vec<String> = lock_plain(&self.node.sessions).keys().cloned().collect();
        v.sort();
        v
    }

    /// Zahl der bisher zustande gekommenen Sitzungen zu `device_id`. Nur für Tests.
    #[doc(hidden)]
    pub fn session_epoch(&self, device_id: &str) -> u64 {
        self.node.epoch(device_id)
    }
}

/// Gescheiterte Kopplung.
#[derive(Debug, thiserror::Error)]
#[error("{error}")]
pub struct PairError {
    pub error: SyncError,
    /// Mit wem: Fingerabdruck des Schlüssels, den das andere Gerät im Handshake bewiesen hat. `None`:
    /// Es kam nicht so weit.
    pub peer_fingerprint: Option<String>,
}

impl From<SyncError> for PairError {
    fn from(error: SyncError) -> Self {
        Self {
            error,
            peer_fingerprint: None,
        }
    }
}

/// Art des letzten Problems mit einer Gegenstelle, damit die Oberfläche keinen Text zerlegen
/// muss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerProblem {
    /// Keine Verbindung oder sie ist abgerissen: Das Gerät ist aus oder nicht im selben Netz.
    Unreachable,
    /// Das andere Gerät ist da, hat dieses hier aber nicht (mehr) gekoppelt.
    RefusedThere,
    /// Eines der Geräte hat eine neue Gerätekennung (ältere Kopie, Sicherung): neu koppeln.
    DeviceIdChanged,
    /// Verschiedene Weile-Versionen.
    Paused,
    /// Pausiert, weil eine Seite hinter ihrem eigenen Stand ist (alte Kopie der Bibliothek).
    BehindOwnHistory,
    /// Alles andere; Einzelheiten nur in `last_error`.
    Other,
}

impl PeerProblem {
    fn of(e: &SyncError) -> PeerProblem {
        use std::io::ErrorKind as K;
        match e {
            // Auch Dateifehler sind `Io`; hierher gehören nur die der Verbindung.
            SyncError::Io(e) => match e.kind() {
                K::ConnectionRefused
                | K::ConnectionReset
                | K::ConnectionAborted
                | K::NotConnected
                | K::BrokenPipe
                | K::TimedOut
                | K::UnexpectedEof
                | K::HostUnreachable
                | K::NetworkUnreachable
                | K::NetworkDown
                | K::AddrNotAvailable => PeerProblem::Unreachable,
                _ => PeerProblem::Other,
            },
            SyncError::Rejected {
                code: Some(RejectCode::UnknownThere | RejectCode::NotPaired | RejectCode::Removed),
                ..
            } => PeerProblem::RefusedThere,
            SyncError::Rejected {
                code: Some(RejectCode::DeviceIdChanged),
                ..
            } => PeerProblem::DeviceIdChanged,
            SyncError::Paused(_) => PeerProblem::Paused,
            SyncError::BehindOwnHistory { .. } => PeerProblem::BehindOwnHistory,
            _ => PeerProblem::Other,
        }
    }
}

/// Zustand einer Gegenstelle für die Anzeige.
///
/// - `sending_files`, `fetching_files`: Die Gegenstelle holt gerade Anhangdateien von hier, dieses Gerät
///   welche von dort. `last_sync` sagt dazu nichts;
/// - `problem`: Art zu `last_error`, wird mit ihm gesetzt und gelöscht. Anders als der Text
///   übersteht sie keinen Neustart: `None` bis zum nächsten Versuch;
/// - `paused`: Text, wenn die letzte Begrüßung verschiedene Versionen ergab (bis zur nächsten
///   zustande gekommenen Sitzung);
/// - `clock_skew_ms`: Uhrenunterschied laut letzter Begrüßung, nur ab 5 min (Hinweis);
/// - `rejected_attempts`: abgewiesene Verbindungsversuche mit dem Schlüssel dieser Gegenstelle
///   (etwa falsche Kennung in der Begrüßung). Unbekannte und entfernte Schlüssel zählt nur
///   `Running::rejected_attempts`.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PeerStatus {
    pub device_id: String,
    pub name: String,
    pub connected: bool,
    pub sending_files: bool,
    pub fetching_files: bool,
    pub last_sync: Option<i64>,
    pub last_seen: Option<i64>,
    pub paused: Option<String>,
    pub last_error: String,
    pub problem: Option<PeerProblem>,
    pub clock_skew_ms: Option<i64>,
    pub open_conflicts: usize,
    pub open_questions: usize,
    pub rejected_attempts: u32,
}

impl Running {
    /// Zustand aller gekoppelten Gegenstellen (Reihenfolge wie `sync_peers`). `open_conflicts`
    /// und `open_questions` gelten für die ganze Bibliothek, stehen also bei jeder Gegenstelle
    /// gleich. Ist die Bibliothek nicht lesbar, ist die Liste leer. Wartet, bis sie frei ist; wer
    /// das nicht darf, sperrt sie selbst und ruft [`Running::status_of`].
    pub fn status(&self) -> Vec<PeerStatus> {
        let read = || self.status_of(&*lock(&self.node.store)?);
        read().unwrap_or_default()
    }

    /// Wie [`Running::status`] für Aufrufer, die die Bibliothek dieses Knotens (`Config::store`)
    /// schon gesperrt haben.
    pub fn status_of(&self, s: &Store) -> Result<Vec<PeerStatus>> {
        let mut peers = Vec::new();
        for p in s.sync_peers()? {
            if !s.peer_removed(&p.fingerprint)? {
                peers.push(p);
            }
        }
        let (conflicts, questions) = (s.open_conflict_count()?, s.purge_questions()?.len());
        let connected: HashMap<String, Files> = lock_plain(&self.node.sessions)
            .iter()
            .map(|(id, slot)| (id.clone(), slot.files))
            .collect();
        let paused = lock_plain(&self.node.paused).clone();
        let problems = lock_plain(&self.node.problems).clone();
        let skew = lock_plain(&self.node.skew).clone();
        let rejected = lock_plain(&self.node.rejected_by).clone();
        Ok(peers
            .into_iter()
            .map(|p| PeerStatus {
                connected: connected.contains_key(&p.device_id),
                sending_files: connected.get(&p.device_id).is_some_and(|f| f.sending),
                fetching_files: connected.get(&p.device_id).is_some_and(|f| f.fetching),
                paused: paused.get(&p.device_id).cloned(),
                problem: problems.get(&p.device_id).copied(),
                clock_skew_ms: skew.get(&p.device_id).copied(),
                rejected_attempts: rejected.get(&p.device_id).copied().unwrap_or(0),
                open_conflicts: conflicts,
                open_questions: questions,
                last_sync: p.last_sync,
                last_seen: p.last_seen,
                last_error: p.last_error,
                name: p.name,
                device_id: p.device_id,
            })
            .collect())
    }

    /// Nimmt für die Zeit `for_` Kopplungen anderer Geräte an (höchstens einen Tag; `None` =
    /// sofort nicht mehr). Nach dem Start ist das aus; es endet auch nach der ersten
    /// erfolgreichen Kopplung, gleich welche Seite sie begonnen hat. Sonst bekommen Kopplungen
    /// `PairingClosed`, ohne Code und ohne dass dieses Gerät etwas über sich verrät. Eine schon
    /// laufende Kopplung bricht das Ende der Zeit nicht ab. [`Running::pair`] braucht das nicht.
    pub fn allow_pairing(&self, for_: Option<Duration>) {
        let window = for_.map(|d| {
            let d = d.min(MAX_PAIRING_WINDOW);
            let until = now_ms() + d.as_millis() as i64;
            (tokio::time::Instant::now() + d, until)
        });
        *lock_plain(&self.node.pairing_window) = window;
    }

    /// Bis wann (ms seit 1970) Kopplungen angenommen werden; `None` = gerade nicht.
    pub fn pairing_allowed_until(&self) -> Option<i64> {
        self.node.pairing_allowed_until()
    }

    /// Meldet dieses Gerät bei allen gekoppelten Geräten ab (`Leave`): Wer verbunden ist, entfernt
    /// seinen Schlüssel sofort und endgültig und gibt das an die übrigen weiter. Wartet
    /// insgesamt höchstens 5 s (bei gesperrter Bibliothek 1 s mehr). Liefert die Namen der Geräte, die
    /// nicht bestätigt haben (auch der nicht verbundenen): Dort steht dieses Gerät womöglich noch
    /// in der Liste. Nicht genannt wird, wer sich selbst gerade abgemeldet hat.
    ///
    /// Der eigene Schlüssel ist danach in jedem Fall verbraucht. Hier ändert sich nichts: Die App
    /// hält den Knoten an, ruft `Store::leave_sync` auf und wirft den Schlüssel weg.
    pub async fn leave(&self) -> Vec<String> {
        let deadline = tokio::time::Instant::now() + LEAVE_WAIT;
        let read = with_store(&self.node.store, |s| {
            let mut peers = Vec::new();
            for p in s.sync_peers()? {
                if !s.peer_removed(&p.fingerprint)? {
                    peers.push(p);
                }
            }
            Ok(peers)
        });
        let peers = tokio::time::timeout_at(deadline, read).await;
        if let Some(hold) = self.node.hooks.hold_leave.as_ref() {
            let stats = &self.node.hooks.stats;
            stats.held_leaves.fetch_add(1, Ordering::SeqCst);
            while hold.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        let mut waiting = self.node.send_leave();
        let Ok(Ok(peers)) = peers else {
            // Bibliothek nicht lesbar: `Leave` ist unterwegs, bestätigt hat niemand. Wenigstens
            // die verbundenen Geräte nennen, mit ihrer Kennung.
            let mut ids: Vec<String> = waiting.into_keys().collect();
            ids.sort();
            return ids;
        };
        let mut missing = Vec::new();
        for p in peers {
            let confirmed = match waiting.remove(&p.device_id) {
                Some(left) => matches!(tokio::time::timeout_at(deadline, left).await, Ok(Ok(()))),
                None => false,
            };
            if !confirmed {
                missing.push(p);
            }
        }
        if missing.is_empty() {
            return Vec::new();
        }
        // Wer inzwischen hier entfernt ist (er hat zugleich verlassen), braucht nichts mehr. Die
        // Entfernung ist gespeichert, bevor seine Sitzung endet.
        let fps: Vec<String> = missing.iter().map(|p| p.fingerprint.clone()).collect();
        let check = with_store(&self.node.store, move |s| {
            let mut still = Vec::new();
            for fp in &fps {
                still.push(s.peer_by_fingerprint(fp)?.is_some());
            }
            Ok(still)
        });
        let still = match tokio::time::timeout(LEAVE_RECHECK, check).await {
            Ok(Ok(still)) => still,
            _ => vec![true; missing.len()],
        };
        missing
            .into_iter()
            .zip(still)
            .filter(|(_, still)| *still)
            .map(|(p, _)| p.name)
            .collect()
    }

    /// Entfernt die Gegenstelle `device_id` auf allen Geräten: Sie wird hier sofort getrennt und
    /// vergessen, ihr Schlüssel danach abgewiesen; der Entfernen-Datensatz geht mit dem nächsten
    /// Paket an die anderen Gegenstellen, die sie ebenso vergessen. Unbekannte Kennung ist kein
    /// Fehler.
    pub fn remove_peer(&self, device_id: &str) -> Result<()> {
        lock(&self.node.store)?.remove_paired_peer(device_id, now_ms())?;
        self.node.forget_peer(device_id);
        self.notify_changed();
        Ok(())
    }

    /// Ist der Entfernen-Datensatz für den eigenen Schlüssel hier angekommen? Dann ist dieses
    /// Gerät im Verbund entfernt; zurück geht es nur mit „Neuen Schlüssel erzeugen“ (siehe
    /// `Identity::generate`). Ist die Bibliothek nicht lesbar: `false`.
    pub fn removed_here(&self) -> bool {
        let fp = self.node.identity.fingerprint();
        lock(&self.node.store)
            .ok()
            .and_then(|s| s.peer_removed(&fp).ok())
            .unwrap_or(false)
    }

    /// Verbindungen, die vor dem Datenaustausch abgewiesen wurden (seit dem Start, alle
    /// zusammen, auch von unbekannten Geräten).
    pub fn rejected_attempts(&self) -> u32 {
        self.node.rejected.load(Ordering::Relaxed)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.node.shutdown();
    }
}

/// Startet den Knoten: lauscht auf `config.listen` und nimmt Verbindungen an. Räumt vorher weg,
/// was von abgebrochener Arbeit liegen geblieben ist und niemand mehr braucht (siehe `leftovers`);
/// lässt sich die Bibliothek nicht lesen, bleibt alles liegen.
pub async fn start(config: Config) -> Result<Running> {
    let store = config.store.clone();
    let device_id = blocking_result(move || own_device_id(&store)).await?;
    let listener = TcpListener::bind(config.listen).await?;
    let addr = listener.local_addr()?;
    let db_dir = config.db_dir.clone();
    let library = with_store(&config.store, |s| {
        let needed: BTreeSet<String> = s.missing_attachments()?.into_iter().collect();
        Ok((s.attachments_dir().map(Path::to_path_buf).ok(), needed))
    });
    if let Ok((attachments, needed)) = library.await {
        let _ = blocking(move || {
            sweep(&db_dir, attachments.as_deref(), &needed);
            Ok(())
        })
        .await;
    }
    let (pair_tx, pair_rx) = mpsc::channel(4);
    let node = Node::new(config, device_id, pair_tx);
    *lock_plain(&node.pair_rx) = Some(pair_rx);
    if node.events.0.is_some() {
        let (n, dirty) = (node.clone(), node.status_dirty.subscribe());
        node.spawn(async move { announce_status(n, dirty).await });
    }
    let accept = node.clone();
    node.spawn(async move { accept_loop(accept, listener).await });
    // Schon hier: Scheitert der Rest oder wird der Start abgebrochen, hört der Knoten auf.
    let running = Running { addr, node };
    let node = &running.node;
    let known: Vec<String> = with_store(&node.store, |s| {
        Ok(s.sync_peers()?
            .into_iter()
            .filter(|p| p.address.parse::<SocketAddr>().is_ok())
            .map(|p| p.device_id)
            .collect())
    })
    .await?;
    for id in known {
        node.keep(&id, false);
    }
    Ok(running)
}

/// Eigene Gerätekennung; ohne sie kein Abgleich.
pub(crate) fn own_device_id(store: &Arc<Mutex<Store>>) -> Result<String> {
    let device_id = lock(store)?.device_id().to_string();
    if device_id.is_empty() {
        return Err(SyncError::rejected(tr!(
            "Ohne Gerätekennung ist kein Abgleich möglich",
            "Sync needs a device ID"
        )));
    }
    Ok(device_id)
}

/// Ende des Fensters, in dem Kopplungen angenommen werden: monotone Uhr und ms seit 1970.
type PairingWindow = (tokio::time::Instant, i64);

/// Gemeinsamer Zustand aller Verbindungen eines Knotens.
pub(crate) struct Node {
    pub(crate) store: Arc<Mutex<Store>>,
    identity: Identity,
    device_name: String,
    app_version: String,
    pub(crate) poll_ms: u64,
    pub(crate) hooks: TestHooks,
    pub(crate) events: Events,
    /// Zähler: `Running::status` liefert etwas Neues (siehe `announce_status`).
    status_dirty: watch::Sender<u64>,
    pub(crate) device_id: String,
    /// Ordner der Bibliothek; dort entstehen Schnappschüsse für Beitretende.
    pub(crate) db_dir: PathBuf,
    /// `true` = Knoten hält an.
    stop: watch::Sender<bool>,
    /// Zähler für `notify_changed`.
    changed: watch::Sender<u64>,
    /// Laufende Sitzungen je Gegenstelle.
    sessions: Mutex<HashMap<String, Slot>>,
    next_conn: AtomicU64,
    pair_tx: mpsc::Sender<PairingRequest>,
    pair_rx: Mutex<Option<mpsc::Receiver<PairingRequest>>>,
    /// Testhaken `drop_in_package` schon ausgelöst.
    pub(crate) dropped_once: AtomicBool,
    /// Gewünschte Objekte und die verbundenen Gegenstellen, die dazu nichts liefern konnten.
    wants: Mutex<BTreeMap<SyncObject, BTreeSet<String>>>,
    /// Anhänge, die gerade eine Sitzung holt (je Hash höchstens eine, wegen der Teildatei).
    att_busy: Mutex<HashSet<String>>,
    /// Zähler: Ein Anhang ist wieder frei (z. B. nach `AttMissing`); andere Sitzungen prüfen neu.
    att_wake: watch::Sender<u64>,
    /// Testhaken `drop_after_chunks` / `corrupt_chunk` schon ausgelöst.
    pub(crate) chunk_dropped: AtomicBool,
    pub(crate) chunk_corrupted: AtomicBool,
    /// Hashes der Anhangdateien, die Sitzungen dieses Knotens abgelegt haben, der Reihe nach.
    att_arrived: Mutex<Vec<String>>,
    /// Zähler für Fortschritt beim Holen (empfangene Stücke und Einspielungen).
    pub(crate) progress: AtomicU64,
    /// Es wird gerade ein Schnappschuss geliefert (höchstens einer je Knoten).
    pub(crate) snapshot_busy: AtomicBool,
    /// Laufende Arbeit an Dateien der Bibliothek ohne ihre Sperre, siehe [`Node::begin_work`].
    work: Arc<Works>,
    /// Die eigene Datenbank ist beschädigt (Text von `integrity_check`): kein Abgleich mehr, bis
    /// der Knoten neu startet.
    damaged: Mutex<Option<String>>,
    /// Ergebnis der letzten Prüfung je Gegenstelle (für die Statusanzeige).
    pub(crate) reports: Mutex<HashMap<String, CheckReport>>,
    /// Letzte Reparatur je Gegenstelle.
    repairs: Mutex<HashMap<String, LastRepair>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// Abgewiesene Verbindungen insgesamt und je gekoppelter Gegenstelle.
    rejected: AtomicU32,
    rejected_by: Mutex<HashMap<String, u32>>,
    /// Plätze für Verbindungen vor dem Ende des TLS-Handshakes.
    pre_auth: Arc<Semaphore>,
    /// Es läuft eine Kopplung (höchstens eine je Knoten).
    pairing: AtomicBool,
    /// Kopplungen werden angenommen bis: monoton und als Uhrzeit (ms), siehe
    /// [`Node::pairing_allowed_until`].
    pairing_window: Mutex<Option<PairingWindow>>,
    /// Je Gegenstelle: Pausiert-Text und Uhrenunterschied der letzten Begrüßung.
    paused: Mutex<HashMap<String, String>>,
    /// Je Gegenstelle die Art zu `last_error`. Nur unter der Sperre der Bibliothek geändert,
    /// zusammen mit dem Text ([`Node::set_error`]); `forget_peer` räumt danach auf.
    pub(crate) problems: Arc<Mutex<HashMap<String, PeerProblem>>>,
    skew: Mutex<HashMap<String, i64>>,
    /// Wächter je Gegenstelle (Weckruf = sofort verbinden).
    keepers: Mutex<HashMap<String, watch::Sender<u64>>>,
    /// Adressen aus `Running::connect` (dazu kommt die gespeicherte).
    dial: Mutex<HashMap<String, Vec<SocketAddr>>>,
    /// Zähler: Eine Sitzung wurde an- oder abgemeldet.
    session_events: watch::Sender<u64>,
    /// Zustande gekommene Sitzungen je Gegenstelle.
    epochs: Mutex<HashMap<String, u64>>,
    /// Vergessene (entfernte) Gegenstellen: Zähler und je Kennung der Zählerstand beim
    /// Vergessen. Nur unter der Sperre von `sessions` geändert und gelesen; so verpasst keine
    /// Sitzung, die vor dem Vergessen nachgeschlagen, aber noch nicht angemeldet war, die
    /// Entfernung (siehe `register`).
    forgotten: Mutex<(u64, HashMap<String, u64>)>,
}

/// Anhangdateien, die gerade über eine Sitzung gehen.
#[derive(Clone, Copy, Default)]
pub(crate) struct Files {
    /// Die Gegenstelle holt welche von hier.
    pub(crate) sending: bool,
    /// Dieses Gerät holt welche von dort.
    pub(crate) fetching: bool,
}

/// Eine registrierte Sitzung.
struct Slot {
    conn: u64,
    /// Gerätekennung der Seite, die die Verbindung aufgebaut hat.
    initiator: String,
    cancel: watch::Sender<bool>,
    /// Aufträge (Prüfung, Neuabgleich) an die Sitzung.
    jobs: mpsc::UnboundedSender<Job>,
    /// Zähler: Anhang-Stücke dieser Verbindung (gesendet oder empfangen).
    att_progress: Arc<AtomicU64>,
    /// Stand der Gegenstelle, als die Sitzung zuletzt „abgeglichen“ meldete (beide Richtungen
    /// bestätigt); `None`, solange sie es nicht ist.
    synced: Option<PeerState>,
    /// Zur Schreibaufgabe, am Ablauf der Sitzung vorbei: `Leave` geht auch raus, während sie
    /// beschäftigt ist.
    out: mpsc::UnboundedSender<Out>,
    files: Files,
    /// `Leave` ist unterwegs: Das `Left` der Gegenstelle bestätigt es.
    leaving: Option<oneshot::Sender<()>>,
}

struct LastRepair {
    begun: tokio::time::Instant,
    /// Ihr Ergebnis steht fest und ist gemeldet.
    settled: bool,
}

/// Ein angenommener Auftrag ([`Node::start_job`]).
struct Started {
    reply: oneshot::Receiver<Result<CheckReport>>,
    /// Fortschrittszähler der Verbindung (Anhang-Stücke).
    progress: Arc<AtomicU64>,
    /// Siehe [`Job::discarded`].
    discarded: Arc<AtomicBool>,
}

/// Laufende Arbeiten je Nummer, mit dem Weg, sie abzubrechen (falls es einen gibt).
#[derive(Default)]
struct Works {
    next: AtomicU64,
    running: Mutex<HashMap<u64, Option<Interrupt>>>,
}

type Interrupt = Box<dyn Fn() + Send>;

/// Eine laufende Arbeit, siehe [`Node::begin_work`].
pub(crate) struct Work {
    works: Arc<Works>,
    id: u64,
}

impl Work {
    /// `stop` darf die Arbeit abbrechen; sie endet dann mit einem Fehler, für den
    /// `weile_core::Error::is_interrupted` gilt. `interrupt` wird mehrmals gerufen und darf auch ins
    /// Leere gehen.
    pub(crate) fn interruptible(&self, interrupt: impl Fn() + Send + 'static) {
        lock_plain(&self.works.running).insert(self.id, Some(Box::new(interrupt)));
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        lock_plain(&self.works.running).remove(&self.id);
    }
}

/// Was die Sitzung über den Stand der Gegenstelle weiß.
#[derive(Clone)]
pub(crate) struct PeerState {
    /// Hat sie nachweislich (Begrüßung, `Ack`s, `covers` ihrer Pakete).
    pub(crate) confirmed: BTreeMap<String, i64>,
    /// Ihr zuletzt gemeldeter eigener Versionsvektor.
    pub(crate) reported: BTreeMap<String, i64>,
}

/// Anmeldung einer Sitzung; meldet sie beim Fallenlassen wieder ab.
pub(crate) struct Registration {
    node: Arc<Node>,
    peer: String,
    pub(crate) conn: u64,
    pub(crate) cancel: watch::Receiver<bool>,
    pub(crate) jobs: Option<mpsc::UnboundedReceiver<Job>>,
    pub(crate) att_progress: Arc<AtomicU64>,
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut map = lock_plain(&self.node.sessions);
        if map.get(&self.peer).is_some_and(|s| s.conn == self.conn) {
            map.remove(&self.peer);
        }
        drop(map);
        self.node
            .session_events
            .send_modify(|n| *n = n.wrapping_add(1));
        self.node.status_changed();
    }
}

impl Node {
    /// Knoten ohne Port (lauscht erst über `start`).
    pub(crate) fn new(
        config: Config,
        device_id: String,
        pair_tx: mpsc::Sender<PairingRequest>,
    ) -> Arc<Node> {
        Arc::new(Node {
            store: config.store,
            identity: config.identity,
            device_name: config.device_name,
            app_version: config.app_version,
            poll_ms: config.poll_ms.max(1),
            hooks: config.test,
            events: Events(config.events),
            status_dirty: watch::channel(0).0,
            device_id,
            db_dir: config.db_dir,
            stop: watch::channel(false).0,
            changed: watch::channel(0).0,
            sessions: Mutex::new(HashMap::new()),
            next_conn: AtomicU64::new(1),
            pair_tx,
            pair_rx: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            wants: Mutex::new(BTreeMap::new()),
            att_busy: Mutex::new(HashSet::new()),
            att_wake: watch::channel(0).0,
            chunk_dropped: AtomicBool::new(false),
            chunk_corrupted: AtomicBool::new(false),
            att_arrived: Mutex::default(),
            progress: AtomicU64::new(0),
            snapshot_busy: AtomicBool::new(false),
            work: Arc::default(),
            damaged: Mutex::new(None),
            reports: Mutex::new(HashMap::new()),
            repairs: Mutex::default(),
            tasks: Mutex::new(Vec::new()),
            rejected: AtomicU32::new(0),
            rejected_by: Mutex::new(HashMap::new()),
            pre_auth: Arc::new(Semaphore::new(MAX_PRE_AUTH)),
            pairing: AtomicBool::new(false),
            pairing_window: Mutex::new(None),
            paused: Mutex::new(HashMap::new()),
            problems: Arc::default(),
            skew: Mutex::new(HashMap::new()),
            keepers: Mutex::new(HashMap::new()),
            dial: Mutex::new(HashMap::new()),
            session_events: watch::channel(0).0,
            epochs: Mutex::new(HashMap::new()),
            forgotten: Mutex::new((0, HashMap::new())),
        })
    }

    pub(crate) fn identity(&self) -> &Identity {
        &self.identity
    }

    /// Abstand der Lebenszeichen.
    pub(crate) fn ping_every(&self) -> Duration {
        self.hooks.ping_ms.map_or(PING_EVERY, Duration::from_millis)
    }

    /// So lange ohne Fortschritt, dann gilt eine Verbindung als tot.
    pub(crate) fn dead_after(&self) -> Duration {
        self.hooks.dead_ms.map_or(DEAD_AFTER, Duration::from_millis)
    }

    /// Der Zustand für die Anzeige ist neu; aufrufen, nachdem er zu lesen ist.
    pub(crate) fn status_changed(&self) {
        self.status_dirty.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Meldet Arbeit an Dateien der Bibliothek an, die ohne ihre Sperre in einem Blocking-Thread
    /// läuft. Gehört in diesen Thread: Er läuft weiter, auch wenn seine Aufgabe abgebrochen wird.
    /// [`Node::stop_and_wait`] wartet darauf; danach darf die App die Bibliothek verschieben
    /// oder ersetzen.
    pub(crate) fn begin_work(&self) -> Work {
        let id = self.work.next.fetch_add(1, Ordering::Relaxed);
        lock_plain(&self.work.running).insert(id, None);
        Work {
            works: self.work.clone(),
            id,
        }
    }

    /// Hält den Knoten an und wartet auf das Ende seiner Aufgaben und der Arbeit an Dateien
    /// ([`Node::begin_work`]), siehe [`Running::stop`]. Die Arbeit wird von Anfang an abgebrochen:
    /// Sitzungen warten auf sie.
    pub(crate) async fn stop_and_wait(&self) {
        self.shutdown();
        tokio::select! {
            _ = self.end_tasks() => {}
            _ = self.interrupt_work(false) => {}
        }
        let _ = tokio::time::timeout(WORK_WAIT, self.interrupt_work(true)).await;
    }

    /// Wartet kurz auf die Aufgaben, dann werden sie abgebrochen.
    async fn end_tasks(&self) {
        let mut handles = std::mem::take(&mut *lock_plain(&self.tasks));
        let all = async {
            for h in &mut handles {
                let _ = h.await;
            }
        };
        if tokio::time::timeout(STOP_GRACE, all).await.is_err() {
            for h in &handles {
                h.abort();
            }
            // Abgebrochene Aufgaben geben ihre Verbindungen (und den Port) frei, sobald sie
            // fallen gelassen sind. Schon beendete nicht noch einmal abfragen (das wäre ein
            // Absturz).
            for h in handles.into_iter().filter(|h| !h.is_finished()) {
                let _ = tokio::time::timeout(Duration::from_millis(500), h).await;
            }
        }
    }

    /// Bricht laufende Arbeit an Dateien immer wieder ab; endet mit `until_done`, wenn keine mehr
    /// läuft, sonst nie.
    async fn interrupt_work(&self, until_done: bool) {
        loop {
            {
                let running = lock_plain(&self.work.running);
                if until_done && running.is_empty() {
                    return;
                }
                running.values().flatten().for_each(|interrupt| interrupt());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Hat `stop` die Arbeit abgebrochen, an der `e` scheiterte? Dann ist das kein Fehler.
    pub(crate) fn stopped_by(&self, e: &SyncError) -> bool {
        *self.stop.borrow() && matches!(e, SyncError::Core(c) if c.is_interrupted())
    }

    /// Koppelt mit dem Gerät unter `address` (dieses Gerät verbindet sich). `joining`: Dieses
    /// Gerät will die Bibliothek der Gegenstelle übernehmen; die Begrüßung trägt dann keine
    /// eigene Bibliothekskennung. Eine normale Kopplung schickt sie immer mit.
    pub(crate) async fn pair(
        &self,
        address: SocketAddr,
        joining: bool,
        cancel: &Cancel,
    ) -> std::result::Result<SyncPeer, PairError> {
        let _slot = self.pairing_slot().ok_or_else(pairing_busy)?;
        let window = *lock_plain(&self.pairing_window);
        let connect = async {
            let mut tcp = timed(TcpStream::connect(address)).await??;
            timed(tcp.write_all(&[PREFACE_PAIR])).await??;
            let stream = timed(PairingStream::connect(&self.identity, tcp)).await??;
            let hello = if joining {
                self.hello_joining()
            } else {
                self.hello(false).await?
            };
            Ok((stream, hello))
        };
        // Bis hierher weiß das andere Gerät von nichts.
        let (stream, hello) = cancel.or(connect).await?;
        let (store, requests) = (&self.store, &self.pair_tx);
        let peer_fingerprint = Some(stream.peer_fingerprint().to_string());
        let failed = |error| PairError {
            error,
            peer_fingerprint,
        };
        let pairing = pair_as_initiator(stream, &hello, store, requests, now_ms(), cancel);
        // Der Abbruch soll geordnet enden; antwortet niemand mehr, dann eben so.
        let too_long = async {
            cancel.cancelled().await;
            tokio::time::sleep(CANCEL_WAIT).await;
        };
        let peer = tokio::select! {
            r = pairing => r,
            _ = too_long => Err(SyncError::Cancelled),
        };
        let peer = peer.map_err(|e| {
            failed(if cancel.is_cancelled() {
                SyncError::Cancelled
            } else {
                e
            })
        })?;
        self.close_pairing(window);
        Ok(peer)
    }

    pub(crate) fn spawn<F>(&self, f: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let mut tasks = lock_plain(&self.tasks);
        tasks.retain(|t| !t.is_finished());
        if *self.stop.borrow() {
            return;
        }
        tasks.push(tokio::spawn(f));
    }

    pub(crate) fn shutdown(&self) {
        self.stop.send_replace(true);
    }

    pub(crate) fn stop_signal(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }

    pub(crate) fn changed_signal(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Eigene Begrüßung; mit `vector` den aktuellen Versionsvektor (für die Sitzung).
    pub(crate) async fn hello(&self, vector: bool) -> Result<Hello> {
        let (library_id, vector) = with_store(&self.store, move |s| {
            let v = if vector {
                s.version_vector()?
            } else {
                BTreeMap::new()
            };
            Ok((s.library_id()?, v))
        })
        .await?;
        Ok(Hello {
            protocol: PROTOCOL_VERSION,
            schema_version: self
                .hooks
                .schema_version
                .unwrap_or(weile_core::db::SCHEMA_VERSION),
            app_version: self.app_version.clone(),
            library_id,
            device_id: self.device_id.clone(),
            name: self.device_name.clone(),
            wall_ms: now_ms() + self.hooks.clock_offset_ms.unwrap_or(0),
            vector,
            joining: false,
        })
    }

    /// Begrüßung zum Beitreten: ohne Bibliothekskennung und Versionsvektor.
    pub(crate) fn hello_joining(&self) -> Hello {
        Hello {
            protocol: PROTOCOL_VERSION,
            schema_version: self
                .hooks
                .schema_version
                .unwrap_or(weile_core::db::SCHEMA_VERSION),
            app_version: self.app_version.clone(),
            library_id: None,
            device_id: self.device_id.clone(),
            name: self.device_name.clone(),
            wall_ms: now_ms() + self.hooks.clock_offset_ms.unwrap_or(0),
            vector: BTreeMap::new(),
            joining: true,
        }
    }

    pub(crate) fn att_wake_signal(&self) -> watch::Receiver<u64> {
        self.att_wake.subscribe()
    }

    /// Belegt den Anhang `hash` für eine Sitzung; `false`, wenn ihn schon eine andere holt.
    pub(crate) fn att_claim(&self, hash: &str) -> bool {
        lock_plain(&self.att_busy).insert(hash.to_string())
    }

    /// Gibt den Anhang wieder frei; andere Sitzungen prüfen neu.
    pub(crate) fn att_release(&self, hash: &str) {
        lock_plain(&self.att_busy).remove(hash);
        self.att_wake.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Eine Sitzung hat die Anhangdatei `hash` abgelegt.
    pub(crate) fn file_arrived(&self, hash: String) {
        lock_plain(&self.att_arrived).push(hash);
    }

    /// So viele Anhangdateien sind bisher angekommen.
    pub(crate) fn files_arrived(&self) -> usize {
        lock_plain(&self.att_arrived).len()
    }

    /// Von den Dateien, die nach den ersten `seen` ankamen, die aus `among`.
    pub(crate) fn arrived_among(&self, seen: usize, among: &BTreeSet<String>) -> Vec<String> {
        let arrived = lock_plain(&self.att_arrived);
        let new = arrived.iter().skip(seen);
        new.filter(|h| among.contains(*h)).cloned().collect()
    }

    /// Meldet eine Sitzung an. Läuft schon eine zur selben Gegenstelle: Haben beide Verbindungen
    /// verschiedene Initiatoren, bleibt die des Geräts mit der kleineren Kennung (beide Seiten
    /// entscheiden gleich); bei gleichem Initiator ersetzt die neue die alte (die alte ist dann
    /// eine abgerissene Verbindung, die diese Seite noch nicht bemerkt hat). `None` = verloren.
    ///
    /// `since` ist [`Node::forget_mark`] von vor dem Nachschlagen der Gegenstelle. Wurde sie
    /// seither vergessen (entfernt), → `Err(Rejected)`.
    pub(crate) fn register(
        self: &Arc<Self>,
        peer: &str,
        initiator: &str,
        since: u64,
        out: mpsc::UnboundedSender<Out>,
    ) -> Result<Option<Registration>> {
        let mut map = lock_plain(&self.sessions);
        if lock_plain(&self.forgotten)
            .1
            .get(peer)
            .is_some_and(|&at| at > since)
        {
            return Err(not_paired());
        }
        if let Some(old) = map.get(peer) {
            let winner = self.device_id.as_str().min(peer);
            if old.initiator != initiator && old.initiator == winner {
                return Ok(None);
            }
            old.cancel.send_replace(true);
        }
        let conn = self.next_conn.fetch_add(1, Ordering::Relaxed);
        let (cancel, rx) = watch::channel(false);
        let (jobs, jobs_rx) = mpsc::unbounded_channel();
        let att_progress = Arc::new(AtomicU64::new(0));
        map.insert(
            peer.to_string(),
            Slot {
                conn,
                initiator: initiator.to_string(),
                cancel,
                jobs,
                att_progress: att_progress.clone(),
                synced: None,
                out,
                files: Files::default(),
                leaving: None,
            },
        );
        drop(map);
        *lock_plain(&self.epochs)
            .entry(peer.to_string())
            .or_default() += 1;
        lock_plain(&self.paused).remove(peer);
        self.session_events.send_modify(|n| *n = n.wrapping_add(1));
        self.status_changed();
        Ok(Some(Registration {
            node: self.clone(),
            peer: peer.to_string(),
            conn,
            cancel: rx,
            jobs: Some(jobs_rx),
            att_progress,
        }))
    }

    /// Schickt `Leave` über alle laufenden Sitzungen. Je Gegenstelle ein Empfänger, der bei ihrem
    /// `Left` auslöst; endet die Sitzung ohne, bekommt er einen Fehler.
    fn send_leave(&self) -> HashMap<String, oneshot::Receiver<()>> {
        let mut waiting = HashMap::new();
        for (id, slot) in lock_plain(&self.sessions).iter_mut() {
            if slot.out.send(Out::Leave).is_ok() {
                let (tx, rx) = oneshot::channel();
                slot.leaving = Some(tx);
                self.hooks.stats.count_sent("leave");
                waiting.insert(id.clone(), rx);
            }
        }
        waiting
    }

    /// Hält fest, ob über die Sitzung `conn` Anhangdateien unterwegs sind.
    pub(crate) fn note_files(&self, peer: &str, conn: u64, change: impl FnOnce(&mut Files)) {
        let mut map = lock_plain(&self.sessions);
        if let Some(slot) = map.get_mut(peer).filter(|s| s.conn == conn) {
            change(&mut slot.files);
        }
        drop(map);
        self.status_changed();
    }

    /// `Left` der Gegenstelle über die Sitzung `conn`: Sie hat dieses Gerät entfernt.
    pub(crate) fn left_received(&self, peer: &str, conn: u64) {
        let mut map = lock_plain(&self.sessions);
        if let Some(tx) = map
            .get_mut(peer)
            .filter(|s| s.conn == conn)
            .and_then(|s| s.leaving.take())
        {
            let _ = tx.send(());
        }
    }

    /// Wartet über die Sitzung `conn` noch ein `Leave` auf seine Bestätigung?
    pub(crate) fn leave_pending(&self, peer: &str, conn: u64) -> bool {
        lock_plain(&self.sessions)
            .get(peer)
            .is_some_and(|s| s.conn == conn && s.leaving.is_some())
    }

    /// Das Gerät mit dem Schlüssel `fingerprint` hat sich abgemeldet (`Leave`): entfernen wie
    /// `Running::remove_peer`. `fingerprint` ist immer der aus dem TLS-Handshake dieser
    /// Verbindung. Gesucht wird nach ihm, nicht nach der Gerätekennung: Ist sie inzwischen mit
    /// einem neuen Schlüssel gekoppelt, bleibt die neue Kopplung.
    pub(crate) async fn peer_left(&self, fingerprint: &str) -> Result<()> {
        let fp = fingerprint.to_string();
        let removed = with_store(&self.store, move |s| {
            let Some(p) = s.peer_by_fingerprint(&fp)? else {
                return Ok(None);
            };
            Ok(s.remove_paired_peer(&p.device_id, now_ms())?)
        })
        .await?;
        if let Some(p) = removed {
            self.forget_peer(&p.device_id);
            self.changed.send_modify(|n| *n = n.wrapping_add(1));
        }
        Ok(())
    }

    /// Siehe [`Running::pairing_allowed_until`]. Beide Uhren müssen passen: Die monotone steht im
    /// Ruhezustand still (ein zugeklappter Laptop nähme sonst später noch an), die Uhrzeit lässt
    /// sich verstellen.
    fn pairing_allowed_until(&self) -> Option<i64> {
        lock_plain(&self.pairing_window)
            .filter(|(end, until)| tokio::time::Instant::now() < *end && now_ms() < *until)
            .map(|(_, until)| until)
    }

    /// Eine Kopplung ist gelungen (neue Gegenstelle): keine weitere annehmen. Aufrufen, bevor der
    /// Platz der Kopplung frei wird, damit keine zweite dazwischenkommt. Geschlossen wird nur
    /// `window`, das zu Beginn der Kopplung galt: Hat der Nutzer inzwischen erneut „Gerät hinzufügen“
    /// gedrückt, bleibt das neue offen.
    fn close_pairing(&self, window: Option<PairingWindow>) {
        let mut current = lock_plain(&self.pairing_window);
        if *current == window {
            *current = None;
        }
        drop(current);
        self.status_changed();
    }

    /// Die Sitzung `conn` zu `peer` ist mit diesem Stand der Gegenstelle abgeglichen (`None` =
    /// nicht mehr). Danach prüft der Knoten, ob er Anhangdateien endgültig gelöschter Notizen
    /// aufräumen darf. Die Sitzung meldet jede Änderung des Standes; so löst die letzte noch
    /// fehlende Bestätigung das Aufräumen aus.
    pub(crate) async fn set_synced(&self, peer: &str, conn: u64, state: Option<PeerState>) {
        let synced = state.is_some();
        if let Some(slot) = lock_plain(&self.sessions)
            .get_mut(peer)
            .filter(|s| s.conn == conn)
        {
            slot.synced = state;
        }
        if synced {
            self.gc_if_all_synced().await;
        }
    }

    /// `gc_attachments_synced(true)`, wenn jede gekoppelte (nicht entfernte) Gegenstelle alles
    /// bestätigt hat, was dieses Gerät **jetzt** hat, und nichts gemeldet hat, was hier noch
    /// fehlt (U7, Spec 4.8). „Abgeglichen“ allein genügt nicht: Andere Sitzungen bemerken ein
    /// eben eingespieltes Paket erst bei ihrem nächsten Schritt. Verglichen wird deshalb mit dem
    /// Versionsvektor unter derselben Sperre, unter der aufgeräumt wird. Sonst geschieht nichts;
    /// das Aufräumen bleibt vorgemerkt (`Store::gc_pending`). Fehler werden nur protokolliert.
    async fn gc_if_all_synced(&self) {
        let states: HashMap<String, PeerState> = lock_plain(&self.sessions)
            .iter()
            .filter_map(|(id, slot)| Some((id.clone(), slot.synced.clone()?)))
            .collect();
        let done = with_store(&self.store, move |s| {
            let own = s.version_vector()?;
            for p in s.sync_peers()? {
                let ready = states
                    .get(&p.device_id)
                    .is_some_and(|st| covers(&st.confirmed, &own) && covers(&own, &st.reported));
                if !ready && !s.peer_removed(&p.fingerprint)? {
                    return Ok(None);
                }
            }
            Ok(Some(s.gc_attachments_synced(true)?))
        })
        .await;
        self.hooks.stats.gc_checks.fetch_add(1, Ordering::SeqCst);
        match done {
            Ok(Some(_)) => {
                self.hooks.stats.gc_runs.fetch_add(1, Ordering::SeqCst);
            }
            Ok(None) => {}
            Err(e) => eprintln!("weile-sync: Anhänge nicht aufgeräumt: {e}"),
        }
    }

    /// Gibt der laufenden Sitzung zu `device_id` einen Auftrag und wartet auf das Ergebnis.
    async fn run_job(&self, device_id: &str, kind: JobKind) -> Result<CheckReport> {
        self.start_job(device_id, kind)?
            .reply
            .await
            .map_err(|_| job_ended())?
    }

    /// Gibt der laufenden Sitzung zu `device_id` einen Auftrag.
    fn start_job(&self, device_id: &str, kind: JobKind) -> Result<Started> {
        self.check_damaged()?;
        let (tx, reply) = oneshot::channel();
        let discarded = Arc::new(AtomicBool::new(false));
        let map = lock_plain(&self.sessions);
        let slot = map.get(device_id).filter(|slot| {
            slot.jobs
                .send(Job {
                    kind,
                    reply: Some(tx),
                    discarded: discarded.clone(),
                })
                .is_ok()
        });
        match slot {
            Some(slot) => Ok(Started {
                reply,
                progress: slot.att_progress.clone(),
                discarded,
            }),
            None => Err(SyncError::rejected(tr!(
                "Keine Verbindung zu diesem Gerät",
                "No connection to this device"
            ))),
        }
    }

    /// `Err(Damaged)`, wenn die eigene Datenbank als beschädigt erkannt wurde.
    pub(crate) fn check_damaged(&self) -> Result<()> {
        match lock_plain(&self.damaged).as_ref() {
            Some(text) => Err(SyncError::Damaged(text.clone())),
            None => Ok(()),
        }
    }

    /// Führt eine lange Abfrage in einem Blocking-Thread über eine eigene Leseverbindung aus: Die
    /// Bibliothek ist nur gesperrt, während die Verbindung entsteht. `stop` bricht die Abfrage ab
    /// und wartet, bis die Verbindung zu ist. Ohne zweite Verbindung (kein WAL) läuft sie unter der
    /// Sperre und lässt sich nicht abbrechen.
    pub(crate) async fn read_library<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(LibraryView<'_>) -> Result<T> + Send + 'static,
    {
        let work = self.begin_work();
        let store = self.store.clone();
        blocking_result(move || {
            // Zuerst angelegt, zuletzt fallen gelassen: Danach ist die Verbindung zu.
            let work = work;
            let (reader, attachments) = {
                let s = lock(&store)?;
                let Ok(reader) = s.open_reader() else {
                    return f(s.view());
                };
                (reader, s.attachments_dir().map(Path::to_path_buf).ok())
            };
            let interrupt = reader.get_interrupt_handle();
            work.interruptible(move || interrupt.interrupt());
            f(LibraryView::new(&reader, attachments.as_deref()))
        })
        .await
    }

    /// `integrity_check` der eigenen Datenbank. Bei Problemen ist der Knoten von nun an
    /// beschädigt (kein Abgleich mehr) und es kommt `Err(Damaged)`.
    pub(crate) async fn check_integrity(&self) -> Result<()> {
        self.check_damaged()?;
        let hooks = self.hooks.clone();
        let problems = self
            .read_library(move |library| {
                if let Some(hold) = hooks.hold_integrity.as_ref() {
                    hooks.stats.held_integrity.fetch_add(1, Ordering::SeqCst);
                    while hold.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                Ok(library.integrity_problems()?)
            })
            .await?;
        if problems.is_empty() {
            return Ok(());
        }
        let text: Vec<String> = problems.into_iter().take(3).collect();
        let text = text.join("; ");
        *lock_plain(&self.damaged) = Some(text.clone());
        Err(SyncError::Damaged(text))
    }

    /// Eine Gegenstelle konnte zu `obj` nichts Neues liefern. Haben alle verbundenen
    /// Gegenstellen versagt, wird `obj` als unerfüllbar gemerkt (`mark_unservable`).
    pub(crate) async fn want_failed(&self, obj: SyncObject, peer: &str) -> Result<()> {
        let all_failed = {
            let connected: HashSet<String> = lock_plain(&self.sessions).keys().cloned().collect();
            let mut wants = lock_plain(&self.wants);
            let failed = wants.entry(obj.clone()).or_default();
            failed.insert(peer.to_string());
            let done = connected.iter().all(|p| failed.contains(p));
            if done {
                wants.remove(&obj);
            }
            done
        };
        if all_failed {
            with_store(&self.store, move |s| Ok(s.mark_unservable(&[obj])?)).await?;
        }
        Ok(())
    }

    /// Eine Sitzung ist zu Ende. Wünsche, die nur noch auf ihre Gegenstelle warteten, sind jetzt
    /// entschieden: Haben alle noch verbundenen versagt, gilt der Wunsch als unerfüllbar. Ist keine
    /// mehr verbunden, wird später neu gefragt.
    pub(crate) async fn settle_wants(&self) -> Result<()> {
        let decided: Vec<SyncObject> = {
            let connected: HashSet<String> = lock_plain(&self.sessions).keys().cloned().collect();
            let mut wants = lock_plain(&self.wants);
            if connected.is_empty() {
                wants.clear();
                return Ok(());
            }
            let decided: Vec<SyncObject> = wants
                .iter()
                .filter(|(_, failed)| connected.iter().all(|p| failed.contains(p)))
                .map(|(o, _)| o.clone())
                .collect();
            for o in &decided {
                wants.remove(o);
            }
            decided
        };
        if !decided.is_empty() {
            with_store(&self.store, move |s| Ok(s.mark_unservable(&decided)?)).await?;
        }
        Ok(())
    }

    /// `obj` ist nicht mehr gewünscht (geliefert).
    pub(crate) fn want_served(&self, obj: &SyncObject) {
        lock_plain(&self.wants).remove(obj);
    }

    /// Hat eine andere Gegenstelle zu `obj` schon nichts liefern können?
    pub(crate) fn want_failed_by(&self, obj: &SyncObject, peer: &str) -> bool {
        lock_plain(&self.wants)
            .get(obj)
            .is_some_and(|f| f.contains(peer))
    }

    /// Ändert die Zeile der Gegenstelle (gelesen und geschrieben unter einer Sperre).
    pub(crate) async fn update_peer(
        &self,
        device_id: &str,
        f: impl FnOnce(&mut SyncPeer) + Send + 'static,
    ) -> Result<()> {
        let id = device_id.to_string();
        let problems = self.problems.clone();
        let shown = move |p: &SyncPeer| {
            (
                lock_plain(&problems).get(&p.device_id).copied(),
                p.name.clone(),
                p.last_sync,
                p.last_seen,
                p.last_error.clone(),
            )
        };
        let news = with_store(&self.store, move |s| {
            let Some(mut p) = s.sync_peers()?.into_iter().find(|p| p.device_id == id) else {
                return Ok(false);
            };
            let before = shown(&p);
            f(&mut p);
            s.update_sync_peer(&p)?;
            Ok(shown(&p) != before)
        })
        .await?;
        if news {
            self.status_changed();
        }
        Ok(())
    }

    /// Zählt eine vor dem Datenaustausch abgewiesene Verbindung; mit `peer` auch bei dieser
    /// gekoppelten Gegenstelle.
    pub(crate) fn count_rejected(&self, peer: Option<&str>) {
        self.rejected.fetch_add(1, Ordering::Relaxed);
        if let Some(p) = peer {
            *lock_plain(&self.rejected_by)
                .entry(p.to_string())
                .or_default() += 1;
            self.status_changed();
        }
    }

    /// Ergebnis der Begrüßung für den Status: Pausiert-Text (`None` = nicht pausiert) und
    /// Uhrenunterschied (gemerkt nur ab dem Hinweis-Schwellwert).
    pub(crate) fn note_hello(&self, peer: &str, paused: Option<String>, skew_ms: Option<i64>) {
        match paused {
            Some(text) => lock_plain(&self.paused).insert(peer.to_string(), text),
            None => lock_plain(&self.paused).remove(peer),
        };
        match skew_ms.filter(|s| *s >= CLOCK_SKEW_WARN_MS) {
            Some(s) => lock_plain(&self.skew).insert(peer.to_string(), s),
            None => lock_plain(&self.skew).remove(peer),
        };
        self.status_changed();
    }

    /// Belegt die einzige Kopplung dieses Knotens; `None`, wenn schon eine läuft.
    fn pairing_slot(&self) -> Option<PairingSlot<'_>> {
        (!self.pairing.swap(true, Ordering::SeqCst)).then_some(PairingSlot(&self.pairing))
    }

    /// Eine Reparatur mit dieser Gegenstelle beginnt.
    pub(crate) fn repair_started(&self, device_id: &str) {
        let repair = LastRepair {
            begun: tokio::time::Instant::now(),
            settled: false,
        };
        lock_plain(&self.repairs).insert(device_id.to_string(), repair);
    }

    /// Das Ergebnis der letzten Reparatur mit dieser Gegenstelle ist gemeldet.
    pub(crate) fn repair_settled(&self, device_id: &str) {
        if let Some(repair) = lock_plain(&self.repairs).get_mut(device_id) {
            repair.settled = true;
        }
    }

    /// Weicht nach allem, was bekannt ist, etwas ab, das die letzte Reparatur nicht behoben hat?
    pub(crate) fn unrepaired(&self, device_id: &str) -> bool {
        let differs = lock_plain(&self.reports)
            .get(device_id)
            .is_some_and(|r| !r.equal);
        differs
            || lock_plain(&self.repairs)
                .get(device_id)
                .is_some_and(|r| !r.settled)
    }

    /// Text dazu, dass die Bibliothek von `device` auf einem älteren Stand war, für den Abgleich mit
    /// `peer`; `None`, wenn `peer` nicht mehr gekoppelt ist.
    pub(crate) async fn older_copy_text(&self, device: &str, peer: &str) -> Result<Option<String>> {
        let peers = with_store(&self.store, |s| Ok(s.sync_peers()?)).await?;
        let name = |id: &str| peers.iter().find(|p| p.device_id == id).map(|p| &p.name);
        let Some(peer_name) = name(peer) else {
            return Ok(None);
        };
        Ok(Some(if device == self.device_id {
            older_copy_here(peer_name)
        } else if device == peer {
            older_copy_there(peer_name)
        } else {
            older_copy_elsewhere(name(device).map(String::as_str), peer_name)
        }))
    }

    /// Wie lange die nächste automatische Reparatur mit dieser Gegenstelle noch warten muss; `None`: sie
    /// darf sofort.
    pub(crate) fn auto_repair_in(&self, device_id: &str) -> Option<Duration> {
        let every = self
            .hooks
            .auto_repair_ms
            .map_or(AUTO_REPAIR_INTERVAL, Duration::from_millis);
        let last = lock_plain(&self.repairs).get(device_id)?.begun.elapsed();
        every.checked_sub(last).filter(|left| !left.is_zero())
    }

    /// Die Gegenstelle ist entfernt (hier oder im Verbund): Sitzung beenden, Wächter wecken (er
    /// endet dann), Statusangaben vergessen.
    pub(crate) fn forget_peer(&self, device_id: &str) {
        {
            let map = lock_plain(&self.sessions);
            let mut forgotten = lock_plain(&self.forgotten);
            forgotten.0 += 1;
            let mark = forgotten.0;
            forgotten.1.insert(device_id.to_string(), mark);
            if let Some(slot) = map.get(device_id) {
                slot.cancel.send_replace(true);
            }
        }
        lock_plain(&self.epochs).remove(device_id);
        lock_plain(&self.reports).remove(device_id);
        lock_plain(&self.repairs).remove(device_id);
        for failed in lock_plain(&self.wants).values_mut() {
            failed.remove(device_id);
        }
        lock_plain(&self.dial).remove(device_id);
        lock_plain(&self.paused).remove(device_id);
        lock_plain(&self.problems).remove(device_id);
        lock_plain(&self.skew).remove(device_id);
        lock_plain(&self.rejected_by).remove(device_id);
        self.status_changed();
        if let Some(wake) = lock_plain(&self.keepers).get(device_id) {
            wake.send_modify(|n| *n = n.wrapping_add(1));
        }
    }

    /// Wurde `device_id` nach dem Stand `since` ([`Node::forget_mark`]) vergessen (entfernt)?
    /// Gelesen unter der Sperre von `sessions`, wie in `register`.
    pub(crate) fn forgotten_since(&self, device_id: &str, since: u64) -> bool {
        let _map = lock_plain(&self.sessions);
        lock_plain(&self.forgotten)
            .1
            .get(device_id)
            .is_some_and(|&at| at > since)
    }

    /// Stand des Vergessens-Zählers; vor dem Nachschlagen einer Gegenstelle lesen und an
    /// `register` geben.
    pub(crate) fn forget_mark(&self) -> u64 {
        let _map = lock_plain(&self.sessions);
        lock_plain(&self.forgotten).0
    }

    fn has_session(&self, device_id: &str) -> bool {
        lock_plain(&self.sessions).contains_key(device_id)
    }

    fn epoch(&self, device_id: &str) -> u64 {
        lock_plain(&self.epochs)
            .get(device_id)
            .copied()
            .unwrap_or(0)
    }

    /// Startet den Wächter für `device_id`, falls es keinen gibt; `now` = sofort verbinden, falls
    /// keine Sitzung läuft.
    pub(crate) fn keep(self: &Arc<Self>, device_id: &str, now: bool) {
        let mut keepers = lock_plain(&self.keepers);
        if let Some(wake) = keepers.get(device_id) {
            if now {
                wake.send_modify(|n| *n = n.wrapping_add(1));
            }
            return;
        }
        if *self.stop.borrow() {
            return;
        }
        let (wake, rx) = watch::channel(0);
        keepers.insert(device_id.to_string(), wake);
        drop(keepers);
        let (node, id) = (self.clone(), device_id.to_string());
        self.spawn(async move { keep(node, id, rx, now).await });
    }

    /// Wächter beenden, außer er wurde inzwischen geweckt (dann `false`).
    fn retire_keeper(&self, device_id: &str, wake: &watch::Receiver<u64>) -> bool {
        let mut keepers = lock_plain(&self.keepers);
        if wake.has_changed().unwrap_or(false) {
            return false;
        }
        keepers.remove(device_id);
        true
    }

    /// Adressen für die Gegenstelle: zuerst die gespeicherte (unter ihr kam schon eine Sitzung
    /// zustande), dann die aus `connect`. Leer, wenn sie nicht (mehr) gekoppelt ist oder keine
    /// Adresse hat.
    async fn dial_targets(&self, device_id: &str) -> Result<Vec<SocketAddr>> {
        let id = device_id.to_string();
        let stored = with_store(&self.store, move |s| {
            let Some(p) = s.sync_peers()?.into_iter().find(|p| p.device_id == id) else {
                return Ok(None);
            };
            if s.peer_removed(&p.fingerprint)? {
                return Ok(None);
            }
            Ok(Some(p.address))
        })
        .await?;
        let Some(stored) = stored else {
            return Ok(Vec::new());
        };
        let mut addrs: Vec<SocketAddr> = stored.parse().into_iter().collect();
        if let Some(more) = lock_plain(&self.dial).get(device_id) {
            addrs.extend(more);
        }
        Ok(addrs)
    }

    /// Fehler einer Verbindung bei der Gegenstelle vermerken (bei „pausiert“ nur der Hinweis).
    /// Reißt eine überzählige Verbindung ab, während eine Sitzung läuft, ist das keiner: Die
    /// Gegenstelle gibt ihren Versuch auf, sobald sie die Sitzung sieht (`attempt_session`).
    pub(crate) async fn record_error(&self, device_id: &str, e: &SyncError) {
        if matches!(e, SyncError::Io(_)) && self.has_session(device_id) {
            return;
        }
        let text = match e {
            SyncError::Paused(text) | SyncError::BehindOwnHistory { text, .. } => text.clone(),
            e => e.to_string(),
        };
        // Texte des Kerns nennen Kennungen aus dem Paket der Gegenstelle.
        let text = clean(&text, MAX_ERROR_TEXT);
        let _ = self.set_error(device_id, text, PeerProblem::of(e)).await;
    }

    /// Setzt `last_error` und die Art dazu.
    pub(crate) async fn set_error(
        &self,
        device_id: &str,
        text: String,
        problem: PeerProblem,
    ) -> Result<()> {
        let problems = self.problems.clone();
        self.update_peer(device_id, move |p| {
            p.last_error = text;
            lock_plain(&problems).insert(p.device_id.clone(), problem);
        })
        .await
    }
}

/// Die eigene Bibliothek ist auf einem älteren Stand; `peer` ist der Name der Gegenstelle.
pub(crate) fn older_copy_here(peer: &str) -> String {
    tr!(
        "Dieses Gerät benutzt eine ältere Kopie der Bibliothek, etwa aus einer von Hand zurückgespielten Sicherung. Bitte auf diesem Gerät der Bibliothek von {peer} neu beitreten.",
        "This device is using an older copy of the library, for example from a backup restored by hand. Please join the library of {peer} again on this device."
    )
}

/// Die Bibliothek der Gegenstelle ist auf einem älteren Stand.
pub(crate) fn older_copy_there(peer: &str) -> String {
    tr!(
        "{peer} benutzt eine ältere Kopie der Bibliothek, etwa aus einer von Hand zurückgespielten Sicherung. Bitte auf {peer} der Bibliothek neu beitreten.",
        "{peer} is using an older copy of the library, for example from a backup restored by hand. Please join the library again on {peer}."
    )
}

/// Die Bibliothek eines dritten Geräts war auf einem älteren Stand (`name`, falls es hier gekoppelt
/// ist). Dieses Gerät und die Gegenstelle haben von ihm Verschiedenes bekommen; das behebt erst, wenn
/// auch eines von ihnen neu beitritt.
fn older_copy_elsewhere(name: Option<&str>, peer: &str) -> String {
    match name {
        Some(name) => tr!(
            "{name} benutzte eine ältere Kopie der Bibliothek, etwa aus einer von Hand zurückgespielten Sicherung. Bitte auf {name} der Bibliothek neu beitreten, danach auch auf diesem Gerät oder auf {peer}.",
            "{name} was using an older copy of the library, for example from a backup restored by hand. Please join the library again on {name}, then also on this device or on {peer}."
        ),
        None => tr!(
            "Ein weiteres Gerät benutzte eine ältere Kopie der Bibliothek, etwa aus einer von Hand zurückgespielten Sicherung. Bitte dort der Bibliothek neu beitreten, danach auch auf diesem Gerät oder auf {peer}.",
            "Another device was using an older copy of the library, for example from a backup restored by hand. Please join the library again there, then also on this device or on {peer}."
        ),
    }
}

/// Die Gegenstelle ist nicht (mehr) gekoppelt.
pub(crate) fn not_paired() -> SyncError {
    SyncError::rejected_as(
        RejectCode::NotPaired,
        tr!(
            "Die Gegenstelle ist nicht (mehr) gekoppelt",
            "The peer is not paired (any more)"
        ),
    )
}

/// Belegte Kopplung; gibt sie beim Fallenlassen frei.
struct PairingSlot<'a>(&'a AtomicBool);

impl Drop for PairingSlot<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Auf diesem Gerät läuft schon eine Kopplung.
fn pairing_busy() -> SyncError {
    SyncError::rejected_as(
        RejectCode::Busy,
        tr!(
            "Es läuft schon eine Kopplung, bitte später erneut versuchen",
            "Another pairing is in progress, please try again later"
        ),
    )
}

/// Hält die Verbindung zur Gegenstelle `id` (siehe Moduldoku). Endet mit dem Knoten oder wenn
/// die Gegenstelle nicht mehr gekoppelt ist oder keine Adresse hat.
async fn keep(node: Arc<Node>, id: String, mut wake: watch::Receiver<u64>, mut now: bool) {
    let mut stop = node.stop_signal();
    let mut sessions = node.session_events.subscribe();
    // Laufender Versuch (samt Sitzung): Ende-Signal und Stand der Sitzungen beim Start.
    let mut attempt: Option<(oneshot::Receiver<()>, u64)> = None;
    let mut delay = Duration::ZERO;
    let mut next = tokio::time::Instant::now();
    let mut was_connected = false;
    loop {
        if *stop.borrow() {
            return;
        }
        // Weckruf (auch während der letzten Runde eingetroffen): sofort verbinden.
        if wake.has_changed().unwrap_or(false) {
            wake.borrow_and_update();
            now = true;
        }
        let addrs = match node.dial_targets(&id).await {
            Ok(a) if !a.is_empty() => a,
            Ok(_) => {
                if node.retire_keeper(&id, &wake) {
                    return;
                }
                continue;
            }
            // Bibliothek gerade nicht lesbar: später erneut.
            Err(_) => {
                tokio::time::sleep(RETRY_FIRST).await;
                continue;
            }
        };
        sessions.borrow_and_update();
        let connected = node.has_session(&id);
        if connected {
            was_connected = true;
            // Eine laufende Sitzung bleibt.
            now = false;
        } else if was_connected {
            // Eine Sitzung ist zu Ende: nach 1 s erneut versuchen.
            was_connected = false;
            delay = RETRY_FIRST;
            next = tokio::time::Instant::now() + delay;
        }
        // Ein laufender Versuch nimmt neue Adressen selbst auf (`attempt_session`).
        if attempt.is_none() && !connected && (now || tokio::time::Instant::now() >= next) {
            now = false;
            let (done, ended) = oneshot::channel();
            let (n, i, w) = (node.clone(), id.clone(), wake.clone());
            node.spawn(async move {
                if let Err(e) = attempt_session(n.clone(), &i, addrs, w).await {
                    n.record_error(&i, &e).await;
                }
                let _ = done.send(());
            });
            attempt = Some((ended, node.epoch(&id)));
            continue;
        }
        let idle = attempt.is_none() && !connected;
        tokio::select! {
            _ = stop.changed() => {}
            r = wake.changed() => {
                if r.is_err() {
                    return;
                }
                now = true;
            }
            _ = sessions.changed() => {}
            _ = async { (&mut attempt.as_mut().expect("Versuch").0).await }, if attempt.is_some() => {
                let (_, before) = attempt.take().expect("Versuch");
                delay = if node.epoch(&id) != before {
                    // Die Sitzung kam zustande (und ist schon wieder vorbei): von vorn.
                    RETRY_FIRST
                } else {
                    backoff(delay)
                };
                next = tokio::time::Instant::now() + delay;
            }
            _ = tokio::time::sleep_until(next), if idle => {}
        }
    }
}

/// Ein Versuch des Wächters: verbinden und die Sitzung führen. Kommen vorher neue Adressen
/// (`wake`), kommen sie zu den laufenden dazu. Läuft inzwischen eine (eingehende) Sitzung, endet
/// der Versuch still: `register` hielte ihn sonst für den Ersatz einer abgerissenen und beendete
/// sie. Verbinden sich beide wirklich gleichzeitig, entscheidet weiterhin `register`.
async fn attempt_session(
    node: Arc<Node>,
    id: &str,
    addrs: Vec<SocketAddr>,
    mut wake: watch::Receiver<u64>,
) -> Result<()> {
    let peer = paired_peer(&node, id).await?;
    let mut stop = node.stop_signal();
    let mut sessions = node.session_events.subscribe();
    if node.has_session(id) {
        return Ok(());
    }
    let (more, added) = mpsc::unbounded_channel();
    let dialing = dial(&node, &peer.fingerprint, addrs, added);
    tokio::pin!(dialing);
    let (tls, fp, address) = loop {
        tokio::select! {
            _ = stop.changed() => return Ok(()),
            _ = sessions.changed() => {
                if node.has_session(id) {
                    return Ok(());
                }
            }
            r = &mut dialing => match r {
                Ok(connected) => break connected,
                Err(_) if node.has_session(id) => return Ok(()),
                Err(e) => return Err(e),
            },
            r = wake.changed() => {
                let latest = node.dial_targets(id).await?;
                // Entfernt: Der Wächter endet auch.
                if r.is_err() || latest.is_empty() {
                    return Ok(());
                }
                let _ = more.send(latest);
            }
        }
    };
    if node.has_session(id) {
        return Ok(());
    }
    session::run(node.clone(), tls, fp, true, Some(address)).await
}

type Dialed = (tokio_rustls::TlsStream<TcpStream>, String, SocketAddr);

/// Festgenagelte Verbindung unter einer von `addrs`; `added` bringt weitere, während es läuft.
///
/// Verbunden wird mit allen zugleich, tote kosten also keine Zeit. Wer annimmt, bekommt einen
/// Handshake, in der Reihenfolge der Verbindungen und um [`STAGGER`] versetzt: Schweigt einer,
/// läuft seiner weiter, hält die übrigen aber nicht auf. Die erste Adresse in `addrs` hat so lange
/// Vorsprung. Antwortet jemand nicht mit dem richtigen Schlüssel, scheidet er aus; sein Fehler
/// sagt nichts über die Gegenstelle und wird nicht gemeldet.
///
/// Neue Adressen zählen nur in den ersten [`HANDSHAKE_TIMEOUT`] und bis [`MAX_DIAL`]: So endet der
/// Versuch auch dann, wenn ständig welche dazukommen, und der nächste beginnt wieder mit allen.
async fn dial(
    node: &Arc<Node>,
    fingerprint: &str,
    addrs: Vec<SocketAddr>,
    mut added: mpsc::UnboundedReceiver<Vec<SocketAddr>>,
) -> Result<Dialed> {
    let start = tokio::time::Instant::now();
    // Beim Fallenlassen brechen beide ab und schließen ihre Verbindungen.
    let mut connects = tokio::task::JoinSet::new();
    let mut shakes = tokio::task::JoinSet::new();
    let mut ready: VecDeque<(SocketAddr, TcpStream)> = VecDeque::new();
    let first = addrs.first().copied();
    let mut seen: HashSet<SocketAddr> = HashSet::new();
    let (addrs, limit) = distinct(addrs);
    let connect = |a: SocketAddr, limit| async move {
        let tcp = match tokio::time::timeout(limit, TcpStream::connect(a)).await {
            Ok(r) => r.map_err(SyncError::from),
            Err(_) => Err(unreachable_anywhere()),
        };
        (a, tcp)
    };
    for a in addrs {
        seen.insert(a);
        connects.spawn(connect(a, limit));
    }
    // Ab wann der nächste Handshake beginnen darf.
    let mut gate = start + STAGGER;
    let mut last = None;
    loop {
        if tokio::time::Instant::now() >= gate {
            if let Some((a, tcp)) = ready.pop_front() {
                let (n, fp) = (node.clone(), fingerprint.to_string());
                shakes.spawn(async move {
                    let (tls, fp) = handshake_pinned(&n.identity, &fp, tcp).await?;
                    Ok::<Dialed, SyncError>((tls, fp, a))
                });
                gate = tokio::time::Instant::now() + STAGGER;
            }
        }
        if connects.is_empty() && shakes.is_empty() && ready.is_empty() {
            break;
        }
        tokio::select! {
            Some(r) = connects.join_next() => {
                let Ok((a, r)) = r else { continue };
                if Some(a) == first {
                    gate = tokio::time::Instant::now();
                }
                match r {
                    Ok(tcp) if Some(a) == first => ready.push_front((a, tcp)),
                    Ok(tcp) => ready.push_back((a, tcp)),
                    Err(e) => last = Some(e),
                }
            }
            Some(r) = shakes.join_next() => match r {
                Ok(Ok(connected)) => return Ok(connected),
                _ => {
                    last = None;
                    gate = tokio::time::Instant::now();
                }
            },
            Some(more) = added.recv(), if start.elapsed() < HANDSHAKE_TIMEOUT => {
                for a in more {
                    if seen.len() < MAX_DIAL && seen.insert(a) {
                        connects.spawn(connect(a, PROBE_TIMEOUT));
                    }
                }
            }
            _ = tokio::time::sleep_until(gate), if !ready.is_empty() => {}
        }
    }
    // Der Fehler einer einzelnen Adresse sagt mehr, bei mehreren ist er beliebig.
    Err(last
        .filter(|_| seen.len() == 1)
        .unwrap_or_else(unreachable_anywhere))
}

/// `addrs` ohne Wiederholungen (die gespeicherte Adresse ist meist auch gemeldet) und die Frist je
/// Adresse: Ohne Auswahl gilt die volle.
fn distinct(mut addrs: Vec<SocketAddr>) -> (Vec<SocketAddr>, Duration) {
    let mut seen = HashSet::new();
    addrs.retain(|a| seen.insert(*a));
    let limit = match addrs[..] {
        [_] => HANDSHAKE_TIMEOUT,
        _ => PROBE_TIMEOUT,
    };
    (addrs, limit)
}

fn unreachable_anywhere() -> SyncError {
    SyncError::Io(std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        tr!(
            "Das Gerät ist unter keiner Adresse erreichbar",
            "The device cannot be reached at any address"
        ),
    ))
}

/// Die erste der Adressen, unter der eine TCP-Verbindung gelingt; `None`, wenn keine in 2 s
/// antwortet (oder `addrs` leer ist). Alle werden gleichzeitig probiert, tote kosten also keine
/// Zeit. Jede Verbindung wird ohne ein gesendetes Byte wieder geschlossen; ein Weile-Knoten zählt
/// das nicht als abgewiesenen Versuch.
pub async fn first_reachable(addrs: &[SocketAddr]) -> Option<SocketAddr> {
    first_of(addrs, TcpStream::connect).await
}

/// Wettlauf hinter [`first_reachable`] mit austauschbarem Verbindungsaufbau: alle zugleich, je
/// höchstens [`PROBE_TIMEOUT`].
async fn first_of<T, F>(
    addrs: &[SocketAddr],
    connect: impl Fn(SocketAddr) -> F,
) -> Option<SocketAddr>
where
    F: std::future::Future<Output = std::io::Result<T>> + Send + 'static,
{
    let mut probes = tokio::task::JoinSet::new();
    for &a in addrs {
        let probe = tokio::time::timeout(PROBE_TIMEOUT, connect(a));
        probes.spawn(async move { matches!(probe.await, Ok(Ok(_))).then_some(a) });
    }
    while let Some(r) = probes.join_next().await {
        if let Ok(Some(a)) = r {
            // Beim Fallenlassen brechen die übrigen Proben ab und schließen ihre Verbindung.
            return Some(a);
        }
    }
    None
}

/// Meldet Zustandsänderungen gebündelt: die erste sofort, weitere nach [`STATUS_EVERY`]. Auf die
/// letzte Änderung folgt immer noch eine Meldung.
async fn announce_status(node: Arc<Node>, mut dirty: watch::Receiver<u64>) {
    let mut stop = node.stop_signal();
    while !*stop.borrow() {
        tokio::select! {
            _ = stop.changed() => return,
            _ = dirty.changed() => node.events.send(NodeEvent::StatusChanged),
        }
        tokio::select! {
            _ = stop.changed() => return,
            _ = tokio::time::sleep(STATUS_EVERY) => {}
        }
    }
}

/// Wartezeit nach einem weiteren Fehlschlag: 1, 2, 4 … höchstens 60 s.
fn backoff(previous: Duration) -> Duration {
    (previous * 2).clamp(RETRY_FIRST, RETRY_MAX)
}

async fn accept_loop(node: Arc<Node>, listener: TcpListener) {
    let mut stop = node.stop_signal();
    // Der Knoten kann schon angehalten sein, bevor diese Aufgabe das erste Mal läuft.
    while !*stop.borrow() {
        tokio::select! {
            _ = stop.changed() => break,
            r = listener.accept() => match r {
                Ok((tcp, _)) => {
                    // Zu viele Verbindungen vor der Anmeldung: sofort schließen.
                    let Ok(permit) = node.pre_auth.clone().try_acquire_owned() else {
                        drop(tcp);
                        node.count_rejected(None);
                        continue;
                    };
                    let n = node.clone();
                    node.spawn(async move {
                        // Fehler eingehender Verbindungen: Bei bekannter Gegenstelle vermerkt die
                        // Sitzung sie selbst; Unbekannte bekommen keinen Eintrag.
                        let _ = incoming(n, tcp, permit).await;
                    });
                }
                // Etwa zu viele offene Dateien: kurz warten statt heiß zu laufen.
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            },
        }
    }
}

/// Eine eingehende Verbindung. `permit` ist der Platz vor der Anmeldung; er wird nach dem
/// TLS-Handshake frei.
async fn incoming(node: Arc<Node>, mut tcp: TcpStream, permit: OwnedSemaphorePermit) -> Result<()> {
    let _ = tcp.set_nodelay(true);
    let mut preface = [0u8; 1];
    // Schließt sie ohne ein Byte, war es eine Probe (`first_reachable`): zählt nicht.
    timed(tcp.read_exact(&mut preface)).await??;
    match preface[0] {
        PREFACE_SYNC => {
            // Die gekoppelten Fingerabdrücke vorher lesen: Der Prüfer läuft mitten im Handshake
            // und soll nicht auf die Bibliothek warten. Im Verbund entfernte Schlüssel gelten
            // nie als gekoppelt, auch wenn noch eine Zeile steht (deren Kennung merkt sich
            // `stale` für die Zählung).
            let (known, stale) = with_store(&node.store, |s| {
                let mut known = HashSet::new();
                let mut stale = HashMap::new();
                for p in s.sync_peers()? {
                    if s.peer_removed(&p.fingerprint)? {
                        stale.insert(p.fingerprint, p.device_id);
                    } else {
                        known.insert(p.fingerprint);
                    }
                }
                Ok((known, stale))
            })
            .await?;
            let refused: Arc<Mutex<Option<String>>> = Arc::default();
            let seen = refused.clone();
            let check = PeerCheck::Pinned(Arc::new(move |fp: &str| {
                let ok = known.contains(fp);
                if !ok {
                    *lock_plain(&seen) = Some(fp.to_string());
                }
                ok
            }));
            let acceptor = TlsAcceptor::from(server_config(&node.identity, check));
            let tls = match timed(acceptor.accept(tcp).into_fallible()).await? {
                Ok(tls) => tls,
                Err((e, tcp)) => {
                    let fp = lock_plain(&refused).take();
                    if let Some(fp) = fp {
                        node.count_rejected(stale.get(&fp).map(String::as_str));
                        linger(tcp).await;
                    }
                    return Err(e.into());
                }
            };
            drop(permit);
            let fp = peer_fingerprint(tls.get_ref().1)?;
            session::run(node, tls.into(), fp, false, None).await
        }
        PREFACE_PAIR => {
            // Die Kopplung erst nach dem Handshake belegen: Ein hängender Fremder blockiert so
            // keine echte Kopplung bis zum Zeitlimit.
            let stream = timed(PairingStream::accept(&node.identity, tcp)).await??;
            drop(permit);
            // Abweisen, ohne den Platz zu belegen: Sonst störten Fremde eigene Kopplungen.
            if node.pairing_allowed_until().is_none() {
                refuse_stream(stream, RejectCode::PairingClosed).await;
                return Ok(());
            }
            let slot = node.pairing_slot();
            if slot.is_none() {
                refuse_stream(stream, RejectCode::Busy).await;
                return Err(pairing_busy());
            }
            // Erneut, jetzt mit dem Platz: Eben kann eine andere Kopplung gelungen sein.
            if node.pairing_allowed_until().is_none() {
                drop(slot);
                refuse_stream(stream, RejectCode::PairingClosed).await;
                return Ok(());
            }
            let window = *lock_plain(&node.pairing_window);
            let hello = node.hello(false).await?;
            pair_as_responder(stream, &hello, &node.store, &node.pair_tx, now_ms()).await?;
            node.close_pairing(window);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Schließt nach einer Abweisung im Handshake, ohne die Verbindung zurückzusetzen: Die Gegenstelle
/// schickt gerade noch ihre Begrüßung, und ein Zurücksetzen könnte ihr den Grund nehmen. Wartet
/// höchstens [`FAREWELL`]; so lange bleibt der Platz vor der Anmeldung belegt.
async fn linger(mut tcp: TcpStream) {
    let _ = tcp.shutdown().await;
    let mut rest = [0u8; 4096];
    let _ = tokio::time::timeout(FAREWELL, async {
        while matches!(tcp.read(&mut rest).await, Ok(1..)) {}
    })
    .await;
}

pub(crate) async fn connect_session(
    node: Arc<Node>,
    device_id: &str,
    address: SocketAddr,
) -> Result<()> {
    let peer = paired_peer(&node, device_id).await?;
    let (tls, fp) = connect_pinned(&node.identity, &peer.fingerprint, address).await?;
    session::run(node, tls, fp, true, Some(address)).await
}

/// Die gekoppelte (nicht entfernte) Gegenstelle `device_id`.
async fn paired_peer(node: &Node, device_id: &str) -> Result<SyncPeer> {
    let id = device_id.to_string();
    with_store(&node.store, move |s| {
        match s.sync_peers()?.into_iter().find(|p| p.device_id == id) {
            Some(p) if !s.peer_removed(&p.fingerprint)? => Ok(Some(p)),
            _ => Ok(None),
        }
    })
    .await?
    .ok_or_else(not_paired)
}

/// Festgenagelte Sitzungsverbindung (Vorspann `S`) zu `address`; nur der Schlüssel
/// `fingerprint` wird angenommen. Liefert den Fingerabdruck aus dem Handshake.
pub(crate) async fn connect_pinned(
    identity: &Identity,
    fingerprint: &str,
    address: SocketAddr,
) -> Result<(tokio_rustls::TlsStream<TcpStream>, String)> {
    handshake_pinned(identity, fingerprint, connect_tcp(address).await?).await
}

async fn connect_tcp(address: SocketAddr) -> Result<TcpStream> {
    Ok(timed(TcpStream::connect(address)).await??)
}

/// Zweiter Teil von [`connect_pinned`]: Vorspann und TLS.
async fn handshake_pinned(
    identity: &Identity,
    fingerprint: &str,
    mut tcp: TcpStream,
) -> Result<(tokio_rustls::TlsStream<TcpStream>, String)> {
    let _ = tcp.set_nodelay(true);
    timed(tcp.write_all(&[PREFACE_SYNC])).await??;
    let expected = fingerprint.to_string();
    let check = PeerCheck::Pinned(Arc::new(move |fp: &str| fp == expected));
    let name = ServerName::try_from("weile-sync").expect("gültiger Name");
    let tls =
        timed(TlsConnector::from(client_config(identity, check)).connect(name, tcp)).await??;
    let fp = peer_fingerprint(tls.get_ref().1)?;
    Ok((tls.into(), fp))
}

/// Mit dem Zeitlimit für Handshakes.
pub(crate) async fn timed<F: std::future::Future>(f: F) -> Result<F::Output> {
    tokio::time::timeout(HANDSHAKE_TIMEOUT, f)
        .await
        .map_err(|_| {
            SyncError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                tr!("Zeitüberschreitung beim Verbinden", "Connection timed out"),
            ))
        })
}

/// Führt `f` mit gesperrter Bibliothek in einem Blocking-Thread aus (die Sperre wird nie über
/// ein `.await` gehalten).
pub(crate) async fn with_store<T, F>(store: &Arc<Mutex<Store>>, f: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce(&mut Store) -> Result<T> + Send + 'static,
{
    let store = store.clone();
    tokio::task::spawn_blocking(move || {
        let mut s = lock(&store)?;
        f(&mut s)
    })
    .await
    .map_err(|e| SyncError::Io(std::io::Error::other(e.to_string())))?
}

pub(crate) fn lock(store: &Arc<Mutex<Store>>) -> Result<std::sync::MutexGuard<'_, Store>> {
    store.lock().map_err(|_| {
        SyncError::Io(std::io::Error::other(tr!(
            "Bibliothek nicht verfügbar",
            "Library unavailable"
        )))
    })
}

/// Sperre für knoteneigene Verwaltungsdaten; eine vergiftete Sperre ist hier unkritisch.
pub(crate) fn lock_plain<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Die Sitzung endete, bevor der Auftrag fertig war.
fn job_ended() -> SyncError {
    SyncError::Io(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        tr!(
            "Verbindung vor dem Ende der Prüfung beendet",
            "Connection ended before the check finished"
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Knoten „dev-a“ ohne Port, gekoppelt mit „dev-b“ (Schlüssel `bbb…`).
    fn node_with_peer() -> (Arc<Node>, SyncPeer) {
        let store = Store::open_in_memory()
            .unwrap()
            .with_device("dev-a")
            .unwrap();
        let config = Config::new(
            Arc::new(Mutex::new(store)),
            Identity::generate().unwrap(),
            "A".into(),
            "0.2.0".into(),
            "127.0.0.1:0".parse().unwrap(),
            PathBuf::new(),
            PathBuf::new(),
        );
        let node = Node::new(config, "dev-a".into(), mpsc::channel(1).0);
        let peer = SyncPeer {
            device_id: "dev-b".into(),
            name: "B".into(),
            fingerprint: "b".repeat(64),
            address: String::new(),
            acked: Default::default(),
            last_seen: None,
            last_sync: None,
            last_error: String::new(),
            app_version: "0.2.0".into(),
            schema_version: 18,
            paired_at: 1,
            last_check: None,
        };
        lock(&node.store).unwrap().add_sync_peer(&peer).unwrap();
        (node, peer)
    }

    /// Eine Abmeldung gilt nur dem Schlüssel ihrer Verbindung: Ist die Gerätekennung inzwischen
    /// mit einem neuen Schlüssel gekoppelt, bleibt sie.
    #[tokio::test]
    async fn leave_affects_only_the_key_of_the_session() {
        let (node, peer) = node_with_peer();
        let (old, new) = ("a".repeat(64), peer.fingerprint.clone());
        node.peer_left(&old).await.unwrap();
        assert_eq!(lock(&node.store).unwrap().sync_peers().unwrap(), [peer]);
        node.peer_left(&new).await.unwrap();
        let s = lock(&node.store).unwrap();
        assert!(s.sync_peers().unwrap().is_empty() && s.peer_removed(&new).unwrap());
    }

    /// Laufender Knoten „dev-b“ und ein Knoten „dev-a“, der ihn gekoppelt hat, aber nicht
    /// umgekehrt: So steht es, nachdem „dev-b“ das andere Gerät entfernt hat.
    async fn unknown_to_peer() -> (Running, Arc<Node>, SyncPeer) {
        let store = Store::open_in_memory()
            .unwrap()
            .with_device("dev-b")
            .unwrap();
        let config = Config::new(
            Arc::new(Mutex::new(store)),
            Identity::generate().unwrap(),
            "B".into(),
            "0.2.0".into(),
            "127.0.0.1:0".parse().unwrap(),
            PathBuf::new(),
            PathBuf::new(),
        );
        let fingerprint = config.identity.fingerprint();
        let there = start(config).await.unwrap();
        let (node, mut peer) = node_with_peer();
        peer.fingerprint = fingerprint;
        let mut s = lock(&node.store).unwrap();
        s.remove_sync_peer(&peer.device_id).unwrap();
        s.add_sync_peer(&peer).unwrap();
        drop(s);
        (there, node, peer)
    }

    /// Vermittler vor `target`, der jedes Stück in beide Richtungen `delay` aufhält.
    async fn slow_relay(target: SocketAddr, delay: Duration) -> SocketAddr {
        async fn pump(
            mut r: tokio::net::tcp::OwnedReadHalf,
            mut w: tokio::net::tcp::OwnedWriteHalf,
            delay: Duration,
        ) {
            let mut buf = vec![0; 16 * 1024];
            while let Ok(n @ 1..) = r.read(&mut buf).await {
                tokio::time::sleep(delay).await;
                if w.write_all(&buf[..n]).await.is_err() {
                    break;
                }
            }
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((from, _)) = listener.accept().await {
                let to = TcpStream::connect(target).await.unwrap();
                let ((fr, fw), (tr, tw)) = (from.into_split(), to.into_split());
                tokio::spawn(pump(fr, tw, delay));
                tokio::spawn(pump(tr, fw, delay));
            }
        });
        addr
    }

    /// Kennt das andere Gerät diesen Schlüssel nicht (mehr), ist das jedes Mal zu erkennen, auch
    /// wenn es die Verbindung schon vor unserer Begrüßung schließt oder das Netz träge ist.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn refused_key_is_recognised_every_time() {
        let (there, node, peer) = unknown_to_peer().await;
        let relay = slow_relay(there.addr, Duration::from_millis(3)).await;
        let mut wrong = Vec::new();
        for (address, times) in [(there.addr, 200), (relay, 50)] {
            for i in 0..times {
                lock_plain(&node.problems).clear();
                let e = connect_session(node.clone(), &peer.device_id, address)
                    .await
                    .unwrap_err();
                let code = match &e {
                    SyncError::Rejected { code, .. } => *code,
                    _ => None,
                };
                let problem = lock_plain(&node.problems).get(&peer.device_id).copied();
                if code != Some(RejectCode::UnknownThere)
                    || problem != Some(PeerProblem::RefusedThere)
                {
                    wrong.push(format!("{address} {i}: {e} ({problem:?})"));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{} mal: {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(5)]
        );
        there.stop().await;
    }

    /// Der Abweisende schließt nicht, solange unsere Begrüßung noch unterwegs ist: Das setzte die
    /// Verbindung zurück, und etwa Windows verwirft dabei auch den schon empfangenen Grund.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn refusal_waits_for_the_other_side() {
        let (there, node, peer) = unknown_to_peer().await;
        let (tls, _) = connect_pinned(node.identity(), &peer.fingerprint, there.addr)
            .await
            .unwrap();
        let (tcp, _) = tls.get_ref();
        // Die Abweisung ist da.
        tcp.peek(&mut [0]).await.unwrap();
        for _ in 0..3 {
            tcp.writable().await.unwrap();
            tcp.try_write(b"x").unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        drop(tls);
        there.stop().await;
    }

    /// Dasselbe in der Begrüßung zum Beitreten (nach allen Wiederholungen).
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn refused_key_is_recognised_when_joining() {
        let (there, node, peer) = unknown_to_peer().await;
        let e = crate::join::greet(&node, &peer, there.addr)
            .await
            .map(|_| ())
            .unwrap_err();
        assert!(
            matches!(
                e,
                SyncError::Rejected {
                    code: Some(RejectCode::UnknownThere),
                    ..
                }
            ),
            "{e}"
        );
        // Direkt nach der Kopplung kennt das andere Gerät dieses womöglich noch nicht: Es blieb
        // nicht beim ersten Versuch.
        assert!(there.rejected_attempts() > 1);
        there.stop().await;
    }

    /// Dateifehler sind auch `Io`, sagen aber nichts über die Gegenstelle.
    #[test]
    fn problems_by_error() {
        use std::io::ErrorKind as K;
        let io = |k: K| PeerProblem::of(&SyncError::Io(k.into()));
        for k in [
            K::ConnectionRefused,
            K::BrokenPipe,
            K::TimedOut,
            K::UnexpectedEof,
        ] {
            assert_eq!(io(k), PeerProblem::Unreachable, "{k:?}");
        }
        for k in [K::StorageFull, K::PermissionDenied, K::Other] {
            assert_eq!(io(k), PeerProblem::Other, "{k:?}");
        }
        for c in [RejectCode::OtherLibrary, RejectCode::Busy] {
            let e = SyncError::rejected_as(c, String::new());
            assert_eq!(PeerProblem::of(&e), PeerProblem::Other, "{c:?}");
        }
        let json = serde_json::to_string(&PeerProblem::BehindOwnHistory).unwrap();
        assert_eq!(json, "\"behind_own_history\"");
    }

    /// Texte aus Einspielfehlern nennen Kennungen aus dem Paket: ungeprüfter Text.
    #[tokio::test]
    async fn recorded_errors_are_cleaned_and_capped() {
        let (node, peer) = node_with_peer();
        let evil = format!("Eintrag \u{202E}b\n\u{200B}{}", "x".repeat(5000));
        let e = SyncError::Core(weile_core::Error::Invalid(evil));
        node.record_error(&peer.device_id, &e).await;
        let text = lock(&node.store).unwrap().sync_peers().unwrap()[0]
            .last_error
            .clone();
        assert!(text.contains("Eintrag bx"), "{text}");
        assert_eq!(text.chars().count(), MAX_ERROR_TEXT);
    }

    /// Tote Adressen kosten keine Zeit: Die letzte gewinnt sofort; sind alle tot, dauert es einmal
    /// die Zeitgrenze, nicht je Adresse. Angehaltene Uhr, also ohne echte Wartezeit.
    #[tokio::test(start_paused = true)]
    async fn dead_addresses_cost_no_time() {
        let addrs: Vec<SocketAddr> = (1..=8)
            .map(|p| SocketAddr::from(([192, 0, 2, 1], p)))
            .collect();
        let alive = addrs[7];
        let start = tokio::time::Instant::now();
        let connect = move |a| async move {
            if a != alive {
                std::future::pending::<()>().await;
            }
            Ok(())
        };
        assert_eq!(first_of(&addrs, connect).await, Some(alive));
        assert!(start.elapsed() < PROBE_TIMEOUT / 10);

        let start = tokio::time::Instant::now();
        assert_eq!(first_of(&addrs[..7], connect).await, None);
        let took = start.elapsed();
        assert!(took >= PROBE_TIMEOUT && took < PROBE_TIMEOUT * 3 / 2);
    }

    /// Nur wer eine Auswahl hat, gibt eine Adresse schon nach 2 s auf. Dieselbe Adresse
    /// gespeichert und gemeldet ist keine.
    #[test]
    fn repeated_address_keeps_the_full_limit() {
        let [a, b]: [SocketAddr; 2] = [([10, 0, 0, 1], 1).into(), ([10, 0, 0, 2], 1).into()];
        assert_eq!(distinct(vec![a, a]), (vec![a], HANDSHAKE_TIMEOUT));
        assert_eq!(distinct(vec![a]), (vec![a], HANDSHAKE_TIMEOUT));
        // Die Reihenfolge bleibt: Die erste hat Vorsprung.
        assert_eq!(distinct(vec![b, a, b]), (vec![b, a], PROBE_TIMEOUT));
    }

    /// Ein abgewiesener Versuch einer Gegenstelle steht im Status, also gibt es ein Ereignis.
    #[tokio::test]
    async fn rejected_peer_attempt_is_announced() {
        let (node, peer) = node_with_peer();
        let dirty = node.status_dirty.subscribe();
        node.count_rejected(None);
        assert!(!dirty.has_changed().unwrap());
        node.count_rejected(Some(&peer.device_id));
        assert!(dirty.has_changed().unwrap());
    }

    /// Viele Änderungen kurz hintereinander: höchstens alle 250 ms eine Meldung, und nach der
    /// letzten Änderung kommt noch eine.
    #[tokio::test]
    async fn status_events_are_throttled() {
        let (mut node, _) = node_with_peer();
        let (tx, mut rx) = mpsc::unbounded_channel();
        Arc::get_mut(&mut node).unwrap().events = Events(Some(tx));
        let task = tokio::spawn(announce_status(node.clone(), node.status_dirty.subscribe()));
        let start = std::time::Instant::now();
        while start.elapsed() < STATUS_EVERY * 4 {
            node.status_changed();
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let mut seen = 0;
        while rx.try_recv().is_ok() {
            seen += 1;
        }
        let most = start.elapsed().as_millis() / STATUS_EVERY.as_millis() + 1;
        assert!(seen >= 1 && seen <= most, "{seen} von höchstens {most}");
        node.status_changed();
        let last = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await;
        assert_eq!(last.unwrap(), Some(NodeEvent::StatusChanged));
        node.shutdown();
        task.await.unwrap();
    }

    #[test]
    fn backoff_doubles_up_to_a_minute() {
        let mut d = Duration::ZERO;
        let mut seen = Vec::new();
        for _ in 0..9 {
            d = backoff(d);
            seen.push(d.as_secs());
        }
        assert_eq!(seen, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }
}
