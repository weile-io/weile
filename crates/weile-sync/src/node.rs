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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::pki_types::ServerName;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use weile_core::{tr, Store, SyncObject, SyncPeer};

use crate::check::{CheckReport, Job, JobKind};
use crate::hello::{Hello, PROTOCOL_VERSION};
use crate::pairing::{pair_as_initiator, pair_as_responder, PairingRequest, PairingStream};
use crate::session;
use crate::tls::{client_config, peer_fingerprint, server_config, PeerCheck};
use crate::{Identity, Result, SyncError};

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
    /// Nur für Tests; die Vorgabe greift nirgends ein.
    #[doc(hidden)]
    pub test: TestHooks,
}

impl Config {
    /// Konfiguration mit `poll_ms` = [`DEFAULT_POLL_MS`] und ohne Testhaken.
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
    /// Verzögert jedes gesendete Anhang-Stück um so viele ms (langsame Übertragung).
    pub chunk_delay_ms: Option<u64>,
    /// Solange gesetzt, bleiben Anfragen nach Anhang-Stücken unbeantwortet (Übertragung steht).
    pub stall_chunks: Option<Arc<AtomicBool>>,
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
    /// Beendet Lauschen und Sitzungen (Sitzungen verabschieden sich mit `Bye`) und wartet kurz
    /// auf ihr Ende.
    pub async fn stop(self) {
        self.node.stop_and_wait().await;
    }

    /// Lokale Änderung: Sitzungen prüfen sofort, statt auf die nächste Abfrage zu warten.
    pub fn notify_changed(&self) {
        self.node.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Baut im Hintergrund eine Sitzung zur gekoppelten Gegenstelle `device_id` auf. Fehler
    /// landen in deren `last_error`.
    pub fn connect(&self, device_id: &str, address: SocketAddr) {
        let node = self.node.clone();
        let device_id = device_id.to_string();
        self.node.spawn(async move {
            if let Err(e) = connect_session(node.clone(), &device_id, address).await {
                node.record_error(&device_id, &e).await;
            }
        });
    }

    /// Koppelt mit dem Gerät unter `address` (dieses Gerät verbindet sich). Der Code erscheint
    /// auf beiden Seiten als [`PairingRequest`].
    pub async fn pair(&self, address: SocketAddr) -> Result<()> {
        self.node.pair(address, false).await?;
        Ok(())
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
    /// Sitzung abgeglichen ist. Vergehen [`CHECK_TIMEOUT`] ohne Fortschritt → `Err`; die Prüfung
    /// wird dann nicht mehr begonnen. Fortschritt ist jedes Anhang-Stück, das über diese
    /// Verbindung geht (etwa beim erneuten Anfordern in Stufe 2): Eine lange, aber laufende
    /// Übertragung bricht die Prüfung nicht ab, eine hängende schon.
    pub async fn check_now(&self, device_id: &str) -> Result<CheckReport> {
        let limit = self
            .node
            .hooks
            .check_timeout_ms
            .map_or(CHECK_TIMEOUT, Duration::from_millis);
        let (mut reply, progress) = self.node.start_job(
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

    /// Gerätekennungen der Gegenstellen mit laufender Sitzung (sortiert). Nur für Tests, bis
    /// Aufgabe 13 den Status liefert.
    #[doc(hidden)]
    pub fn sessions(&self) -> Vec<String> {
        let mut v: Vec<String> = lock_plain(&self.node.sessions).keys().cloned().collect();
        v.sort();
        v
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.node.shutdown();
    }
}

/// Startet den Knoten: lauscht auf `config.listen` und nimmt Verbindungen an.
pub async fn start(config: Config) -> Result<Running> {
    let device_id = own_device_id(&config.store)?;
    let listener = TcpListener::bind(config.listen).await?;
    let addr = listener.local_addr()?;
    let (pair_tx, pair_rx) = mpsc::channel(4);
    let node = Node::new(config, device_id, pair_tx);
    *lock_plain(&node.pair_rx) = Some(pair_rx);
    let accept = node.clone();
    node.spawn(async move { accept_loop(accept, listener).await });
    Ok(Running { addr, node })
}

/// Eigene Gerätekennung; ohne sie kein Abgleich.
pub(crate) fn own_device_id(store: &Arc<Mutex<Store>>) -> Result<String> {
    let device_id = lock(store)?.device_id().to_string();
    if device_id.is_empty() {
        return Err(SyncError::Rejected(tr!(
            "Ohne Gerätekennung ist kein Abgleich möglich",
            "Sync needs a device ID"
        )));
    }
    Ok(device_id)
}

/// Gemeinsamer Zustand aller Verbindungen eines Knotens.
pub(crate) struct Node {
    pub(crate) store: Arc<Mutex<Store>>,
    identity: Identity,
    device_name: String,
    app_version: String,
    pub(crate) poll_ms: u64,
    pub(crate) hooks: TestHooks,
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
    /// Zähler für Fortschritt beim Holen (empfangene Stücke und Einspielungen).
    pub(crate) progress: AtomicU64,
    /// Es wird gerade ein Schnappschuss geliefert (höchstens einer je Knoten).
    pub(crate) snapshot_busy: AtomicBool,
    /// Die eigene Datenbank ist beschädigt (Text von `integrity_check`): kein Abgleich mehr, bis
    /// der Knoten neu startet.
    damaged: Mutex<Option<String>>,
    /// Ergebnis der letzten automatischen Prüfung je Gegenstelle (für die Statusanzeige).
    pub(crate) reports: Mutex<HashMap<String, CheckReport>>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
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
}

/// Anmeldung einer Sitzung; meldet sie beim Fallenlassen wieder ab.
pub(crate) struct Registration {
    node: Arc<Node>,
    peer: String,
    conn: u64,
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
            progress: AtomicU64::new(0),
            snapshot_busy: AtomicBool::new(false),
            damaged: Mutex::new(None),
            reports: Mutex::new(HashMap::new()),
            tasks: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn identity(&self) -> &Identity {
        &self.identity
    }

    /// Hält den Knoten an und wartet kurz auf das Ende seiner Aufgaben.
    pub(crate) async fn stop_and_wait(&self) {
        self.shutdown();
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
        }
    }

    /// Koppelt mit dem Gerät unter `address` (dieses Gerät verbindet sich). `joining`: Dieses
    /// Gerät will die Bibliothek der Gegenstelle übernehmen; die Begrüßung trägt dann keine
    /// eigene Bibliothekskennung. Eine normale Kopplung schickt sie immer mit.
    pub(crate) async fn pair(&self, address: SocketAddr, joining: bool) -> Result<SyncPeer> {
        let mut tcp = timed(TcpStream::connect(address)).await??;
        timed(tcp.write_all(&[PREFACE_PAIR])).await??;
        let stream = timed(PairingStream::connect(&self.identity, tcp)).await??;
        let hello = if joining {
            self.hello_joining()
        } else {
            self.hello(false).await?
        };
        pair_as_initiator(stream, &hello, &self.store, &self.pair_tx, now_ms()).await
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
            wall_ms: now_ms(),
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
            wall_ms: now_ms(),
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

    /// Meldet eine Sitzung an. Läuft schon eine zur selben Gegenstelle: Haben beide Verbindungen
    /// verschiedene Initiatoren, bleibt die des Geräts mit der kleineren Kennung (beide Seiten
    /// entscheiden gleich); bei gleichem Initiator ersetzt die neue die alte (die alte ist dann
    /// eine abgerissene Verbindung, die diese Seite noch nicht bemerkt hat). `None` = verloren.
    pub(crate) fn register(self: &Arc<Self>, peer: &str, initiator: &str) -> Option<Registration> {
        let mut map = lock_plain(&self.sessions);
        if let Some(old) = map.get(peer) {
            let winner = self.device_id.as_str().min(peer);
            if old.initiator != initiator && old.initiator == winner {
                return None;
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
            },
        );
        Some(Registration {
            node: self.clone(),
            peer: peer.to_string(),
            conn,
            cancel: rx,
            jobs: Some(jobs_rx),
            att_progress,
        })
    }

    /// Gibt der laufenden Sitzung zu `device_id` einen Auftrag und wartet auf das Ergebnis.
    async fn run_job(&self, device_id: &str, kind: JobKind) -> Result<CheckReport> {
        let (reply, _) = self.start_job(device_id, kind)?;
        reply.await.map_err(|_| job_ended())?
    }

    /// Gibt der laufenden Sitzung zu `device_id` einen Auftrag. Liefert den Empfänger des
    /// Ergebnisses und den Fortschrittszähler der Verbindung (Anhang-Stücke).
    #[allow(clippy::type_complexity)]
    fn start_job(
        &self,
        device_id: &str,
        kind: JobKind,
    ) -> Result<(oneshot::Receiver<Result<CheckReport>>, Arc<AtomicU64>)> {
        self.check_damaged()?;
        let (tx, rx) = oneshot::channel();
        let map = lock_plain(&self.sessions);
        let slot = map.get(device_id).filter(|slot| {
            slot.jobs
                .send(Job {
                    kind,
                    reply: Some(tx),
                })
                .is_ok()
        });
        match slot {
            Some(slot) => Ok((rx, slot.att_progress.clone())),
            None => Err(SyncError::Rejected(tr!(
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

    /// `integrity_check` der eigenen Datenbank. Bei Problemen ist der Knoten von nun an
    /// beschädigt (kein Abgleich mehr) und es kommt `Err(Damaged)`.
    pub(crate) async fn check_integrity(&self) -> Result<()> {
        self.check_damaged()?;
        let problems = with_store(&self.store, |s| Ok(s.integrity_problems()?)).await?;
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
        with_store(&self.store, move |s| {
            if let Some(mut p) = s.sync_peers()?.into_iter().find(|p| p.device_id == id) {
                f(&mut p);
                s.update_sync_peer(&p)?;
            }
            Ok(())
        })
        .await
    }

    /// Fehler einer Verbindung bei der Gegenstelle vermerken (bei „pausiert“ nur der Hinweis).
    pub(crate) async fn record_error(&self, device_id: &str, e: &SyncError) {
        let text = match e {
            SyncError::Paused(text) => text.clone(),
            e => e.to_string(),
        };
        let _ = self
            .update_peer(device_id, move |p| p.last_error = text)
            .await;
    }
}

async fn accept_loop(node: Arc<Node>, listener: TcpListener) {
    let mut stop = node.stop_signal();
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            r = listener.accept() => match r {
                Ok((tcp, _)) => {
                    let n = node.clone();
                    node.spawn(async move {
                        // Fehler eingehender Verbindungen: Bei bekannter Gegenstelle vermerkt die
                        // Sitzung sie selbst; Unbekannte bekommen keinen Eintrag.
                        let _ = incoming(n, tcp).await;
                    });
                }
                // Etwa zu viele offene Dateien: kurz warten statt heiß zu laufen.
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            },
        }
    }
}

async fn incoming(node: Arc<Node>, mut tcp: TcpStream) -> Result<()> {
    let _ = tcp.set_nodelay(true);
    let mut preface = [0u8; 1];
    timed(tcp.read_exact(&mut preface)).await??;
    match preface[0] {
        PREFACE_SYNC => {
            // Die gekoppelten Fingerabdrücke vorher lesen: Der Prüfer läuft mitten im Handshake
            // und soll nicht auf die Bibliothek warten.
            let known: HashSet<String> = with_store(&node.store, |s| {
                Ok(s.sync_peers()?.into_iter().map(|p| p.fingerprint).collect())
            })
            .await?;
            let check = PeerCheck::Pinned(Arc::new(move |fp: &str| known.contains(fp)));
            let tls = timed(TlsAcceptor::from(server_config(&node.identity, check)).accept(tcp))
                .await??;
            let fp = peer_fingerprint(tls.get_ref().1)?;
            session::run(node, tls.into(), fp, false, None).await
        }
        PREFACE_PAIR => {
            let stream = timed(PairingStream::accept(&node.identity, tcp)).await??;
            let hello = node.hello(false).await?;
            pair_as_responder(stream, &hello, &node.store, &node.pair_tx, now_ms()).await?;
            Ok(())
        }
        _ => Ok(()),
    }
}

pub(crate) async fn connect_session(
    node: Arc<Node>,
    device_id: &str,
    address: SocketAddr,
) -> Result<()> {
    let id = device_id.to_string();
    let peer = with_store(&node.store, move |s| {
        Ok(s.sync_peers()?.into_iter().find(|p| p.device_id == id))
    })
    .await?
    .ok_or_else(|| {
        SyncError::Rejected(tr!(
            "Das Gerät ist nicht gekoppelt",
            "The device is not paired"
        ))
    })?;
    let (tls, fp) = connect_pinned(&node.identity, &peer.fingerprint, address).await?;
    session::run(node, tls, fp, true, Some(address)).await
}

/// Festgenagelte Sitzungsverbindung (Vorspann `S`) zu `address`; nur der Schlüssel
/// `fingerprint` wird angenommen. Liefert den Fingerabdruck aus dem Handshake.
pub(crate) async fn connect_pinned(
    identity: &Identity,
    fingerprint: &str,
    address: SocketAddr,
) -> Result<(tokio_rustls::TlsStream<TcpStream>, String)> {
    let mut tcp = timed(TcpStream::connect(address)).await??;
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
