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
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use weile_core::{tr, Store, SyncObject, SyncPeer};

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
/// So lange wartet `stop` auf das geordnete Ende der Verbindungen, dann wird abgebrochen.
const STOP_GRACE: Duration = Duration::from_secs(2);

pub struct Config {
    pub store: Arc<Mutex<Store>>,
    pub identity: Identity,
    pub device_name: String,
    pub app_version: String,
    pub listen: SocketAddr,
    pub poll_ms: u64,
    /// Für den Beitritt (Aufgabe 11).
    pub db_dir: PathBuf,
    /// Für den Beitritt (Aufgabe 11).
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
        self.node.shutdown();
        let mut handles = std::mem::take(&mut *lock_plain(&self.node.tasks));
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
        let node = self.node.clone();
        let mut tcp = timed(TcpStream::connect(address)).await??;
        timed(tcp.write_all(&[PREFACE_PAIR])).await??;
        let stream = timed(PairingStream::connect(&node.identity, tcp)).await??;
        let hello = node.hello(false).await?;
        pair_as_initiator(stream, &hello, &node.store, &node.pair_tx, now_ms()).await?;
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
    let device_id = lock(&config.store)?.device_id().to_string();
    if device_id.is_empty() {
        return Err(SyncError::Rejected(tr!(
            "Ohne Gerätekennung ist kein Abgleich möglich",
            "Sync needs a device ID"
        )));
    }
    let listener = TcpListener::bind(config.listen).await?;
    let addr = listener.local_addr()?;
    let (pair_tx, pair_rx) = mpsc::channel(4);
    let node = Arc::new(Node {
        store: config.store,
        identity: config.identity,
        device_name: config.device_name,
        app_version: config.app_version,
        poll_ms: config.poll_ms.max(1),
        hooks: config.test,
        device_id,
        stop: watch::channel(false).0,
        changed: watch::channel(0).0,
        sessions: Mutex::new(HashMap::new()),
        next_conn: AtomicU64::new(1),
        pair_tx,
        pair_rx: Mutex::new(Some(pair_rx)),
        dropped_once: AtomicBool::new(false),
        wants: Mutex::new(BTreeMap::new()),
        tasks: Mutex::new(Vec::new()),
    });
    let accept = node.clone();
    node.spawn(async move { accept_loop(accept, listener).await });
    Ok(Running { addr, node })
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
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

/// Eine registrierte Sitzung.
struct Slot {
    conn: u64,
    /// Gerätekennung der Seite, die die Verbindung aufgebaut hat.
    initiator: String,
    cancel: watch::Sender<bool>,
}

/// Anmeldung einer Sitzung; meldet sie beim Fallenlassen wieder ab.
pub(crate) struct Registration {
    node: Arc<Node>,
    peer: String,
    conn: u64,
    pub(crate) cancel: watch::Receiver<bool>,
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
    fn spawn<F>(&self, f: F)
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

    fn shutdown(&self) {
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
        })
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
        map.insert(
            peer.to_string(),
            Slot {
                conn,
                initiator: initiator.to_string(),
                cancel,
            },
        );
        Some(Registration {
            node: self.clone(),
            peer: peer.to_string(),
            conn,
            cancel: rx,
        })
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

async fn connect_session(node: Arc<Node>, device_id: &str, address: SocketAddr) -> Result<()> {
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
    let mut tcp = timed(TcpStream::connect(address)).await??;
    let _ = tcp.set_nodelay(true);
    timed(tcp.write_all(&[PREFACE_SYNC])).await??;
    let expected = peer.fingerprint.clone();
    let check = PeerCheck::Pinned(Arc::new(move |fp: &str| fp == expected));
    let name = ServerName::try_from("weile-sync").expect("gültiger Name");
    let tls = timed(TlsConnector::from(client_config(&node.identity, check)).connect(name, tcp))
        .await??;
    let fp = peer_fingerprint(tls.get_ref().1)?;
    session::run(node, tls.into(), fp, true, Some(address)).await
}

/// Mit dem Zeitlimit für Handshakes.
async fn timed<F: std::future::Future>(f: F) -> Result<F::Output> {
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

fn lock(store: &Arc<Mutex<Store>>) -> Result<std::sync::MutexGuard<'_, Store>> {
    store.lock().map_err(|_| {
        SyncError::Io(std::io::Error::other(tr!(
            "Bibliothek nicht verfügbar",
            "Library unavailable"
        )))
    })
}

/// Sperre für knoteneigene Verwaltungsdaten; eine vergiftete Sperre ist hier unkritisch.
fn lock_plain<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
