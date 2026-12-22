//! Steuert den Knoten von `weile-sync`: ein- und ausschalten, pausieren, neu starten, anhalten.
//!
//! **Nie zwei Knoten, kein verlorener Aufruf.** Jeder Ablauf läuft für sich zu Ende, der Reihe nach
//! ([`Manager::op`]), in einer eigenen Aufgabe: Bricht der Aufrufer ab, bleibt nichts halb fertig.
//! Jeder richtet sich nach dem gespeicherten Wunsch ([`Inner::reconcile`]); was zuletzt gerufen
//! wurde, gilt. Wer anhalten will, wartet nicht auf einen Dialog des Schlüsselbunds: Er unterbricht
//! den Start davor ([`Inner::interrupt`]).
//!
//! **Sperren.** Reihenfolge: erst die Bibliothek, dann [`Inner::state`]. Keine der beiden wird über
//! ein `await` gehalten. Beim Anhalten des Knotens ist die Bibliothek nie gesperrt; auch ein
//! Aufrufer darf sie dabei nicht halten.
//!
//! **Fehler.** Ein `Err` heißt: Der Wunsch wurde nicht gespeichert. Ist er gespeichert und der Knoten
//! startet nicht (Port belegt, Schlüsselbund gesperrt), steht der Grund in [`SyncStatus::error`].

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError, Weak};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::{mpsc, watch, Mutex as AsyncMutex, Notify};
use tokio::task::{spawn_blocking, JoinHandle};
use weile_core::{tr, Store, SyncObject};
use weile_sync::{Announce, Discovery, Found, Identity, NodeEvent, PeerStatus, Running, SyncError};

use super::dial::{Dialer, EVERY};
use super::keys::{load_identity, KeyStore};
use super::{Paths, Sink, SyncEvent, SyncFound, SyncPeerView, SyncStatus};
use crate::env::Env;
use crate::SharedStore;

const ENABLED_SETTING: &str = "syncEnabled";
const PAUSED_SETTING: &str = "syncPaused";
const PORT_SETTING: &str = "syncPort";
const NAME_SETTING: &str = "syncName";

/// Höchstdauer von [`Manager::shutdown`]; etwas unter den zugesagten 2 s.
const SHUTDOWN_LIMIT: Duration = Duration::from_millis(1_900);
/// So lange wartet [`Manager::status`] höchstens auf die Bibliothek, dann gilt der letzte Stand.
const STATUS_WAIT: Duration = Duration::from_millis(50);
/// Kleinster Abstand zwischen zwei Blicken in die Bibliothek wegen gefundener Geräte.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Höchstlänge (Zeichen) des Gerätenamens, wie in `weile-sync`.
const MAX_NAME: usize = 64;

/// Gespeicherte Wünsche des Nutzers, je Bibliothek und Gerät.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub paused: bool,
    pub port: u16,
    /// Vorgabe: Name des Rechners.
    pub name: String,
}

/// Eine laufende Suche im Netz.
struct Finder {
    found: watch::Receiver<Vec<Found>>,
    /// Blockiert kurz.
    stop: Box<dyn FnOnce() + Send>,
}

/// Beginnt die Suche; blockiert kurz.
type Discover = Arc<dyn Fn(Announce) -> Result<Finder, String> + Send + Sync>;

/// Was Tests am Netz ändern.
struct Net {
    ip: IpAddr,
    /// Statt des eingestellten Ports.
    port: Option<u16>,
    /// `None`: keine Suche.
    discover: Option<Discover>,
}

/// Was der Start aus der Bibliothek braucht.
#[derive(Debug, Clone, PartialEq)]
struct Facts {
    settings: Settings,
    library: String,
    /// Leer: `device.json` war beim Öffnen nicht zu lesen.
    device: String,
    /// Es sind Gegenstellen eingetragen.
    paired: bool,
}

/// Der laufende Knoten und was zu ihm gehört.
struct Active {
    run: Running,
    /// Damit wurde er gestartet.
    facts: Facts,
    fingerprint: String,
    search: Option<Search>,
}

struct Search {
    /// Aus [`Finder::stop`].
    stop: Box<dyn FnOnce() + Send>,
    /// [`follow`]
    task: JoinHandle<()>,
}

impl Active {
    fn fits(&self, f: &Facts) -> bool {
        let own = &self.facts;
        (&own.library, &own.device) == (&f.library, &f.device)
            && (&own.settings.name, own.settings.port) == (&f.settings.name, f.settings.port)
    }
}

/// Teil des Zustands, der aus der Bibliothek kommt.
#[derive(Clone)]
struct View {
    settings: Settings,
    library: String,
    peers: Vec<SyncPeerView>,
    open_conflicts: usize,
    open_questions: usize,
    documents: usize,
    removed_here: bool,
}

struct State {
    active: Option<Active>,
    /// Die Bibliothek wird gerade gewechselt: Bis zu `start_if_enabled` startet nichts.
    suspended: bool,
    error: Option<String>,
    discovery_error: Option<String>,
    found: Vec<Found>,
    /// Zuletzt gelesen.
    view: View,
}

/// Warum ein Ablauf nicht zu Ende kam.
enum Halt {
    /// Jemand will anhalten; er bestimmt, wie es weitergeht.
    Interrupted,
    Failed(String),
}

impl From<String> for Halt {
    fn from(e: String) -> Self {
        Halt::Failed(e)
    }
}

struct Inner {
    store: SharedStore,
    keys: Arc<dyn KeyStore>,
    sink: Arc<dyn Sink>,
    paths: Box<dyn Fn() -> Paths + Send + Sync>,
    env: Env,
    net: Net,
    /// Vorgabe für den Gerätenamen.
    host: String,
    /// Ein Ablauf nach dem anderen, in der Reihenfolge der Aufrufe.
    ops: Arc<AsyncMutex<()>>,
    /// Ein Zugriff auf den Schlüssel nach dem anderen, auch wenn der Ablauf dazu schon aufgegeben
    /// ist: Sonst könnten zwei zugleich einen Schlüssel anlegen, und der gespeicherte wäre ein
    /// anderer als der benutzte.
    key_gate: Arc<AsyncMutex<()>>,
    /// Zähler: Wer vorher gerufen wurde und auf den Schlüsselbund wartet, gibt auf.
    interrupts: watch::Sender<u64>,
    /// Die App wird beendet; es startet nichts mehr.
    closed: AtomicBool,
    state: Mutex<State>,
}

/// Siehe Moduldoku. Alle Methoden brauchen eine Tokio-Laufzeit, außer [`Manager::status`].
pub struct Manager {
    inner: Arc<Inner>,
}

impl Manager {
    /// `paths` wird bei jedem Start gefragt. `mdns`: im Netz bekannt geben und suchen.
    pub fn new(
        store: SharedStore,
        keys: Arc<dyn KeyStore>,
        sink: Arc<dyn Sink>,
        paths: impl Fn() -> Paths + Send + Sync + 'static,
        env: Env,
        mdns: bool,
    ) -> Arc<Manager> {
        let net = Net {
            ip: Ipv4Addr::UNSPECIFIED.into(),
            port: None,
            discover: mdns.then(|| Arc::new(search) as Discover),
        };
        Self::with_net(store, keys, sink, Box::new(paths), env, net)
    }

    fn with_net(
        store: SharedStore,
        keys: Arc<dyn KeyStore>,
        sink: Arc<dyn Sink>,
        paths: Box<dyn Fn() -> Paths + Send + Sync>,
        env: Env,
        net: Net,
    ) -> Arc<Manager> {
        let host = weile_core::library::hostname();
        let view = View {
            settings: Settings {
                enabled: false,
                paused: false,
                port: env.default_sync_port(),
                name: host.clone(),
            },
            library: String::new(),
            peers: Vec::new(),
            open_conflicts: 0,
            open_questions: 0,
            documents: 0,
            removed_here: false,
        };
        let inner = Inner {
            store,
            keys,
            sink,
            paths,
            env,
            net,
            host,
            ops: Arc::default(),
            key_gate: Arc::default(),
            interrupts: watch::channel(0).0,
            closed: AtomicBool::new(false),
            state: Mutex::new(State {
                active: None,
                suspended: false,
                error: None,
                discovery_error: None,
                found: Vec::new(),
                view,
            }),
        };
        if env.sync_available() {
            // Damit der erste `status` auch dann stimmt, wenn die Bibliothek gerade gesperrt ist.
            inner.refresh();
        }
        Arc::new(Manager {
            inner: Arc::new(inner),
        })
    }

    /// Startet den Knoten, falls der Abgleich eingeschaltet und nicht pausiert ist: beim Start der
    /// App und nach [`Manager::suspend`]. Läuft er schon, geschieht nichts. Was schiefgeht, steht im
    /// Zustand.
    pub async fn start_if_enabled(&self) {
        if !self.inner.env.sync_available() {
            return;
        }
        let start = |inner: Arc<Inner>, seen| async move {
            inner.state().suspended = false;
            inner.reconcile(seen, None).await;
        };
        let _ = self.op(start).await;
    }

    /// Schaltet den Abgleich ein. Nur hier entsteht ein Schlüssel, und nur, wenn der Schlüsselbund
    /// sicher keinen hat.
    pub async fn enable(&self) -> Result<(), String> {
        self.available()?;
        self.op(|inner, seen| async move {
            match inner.enable(seen).await {
                Ok(()) => Ok(()),
                Err(Halt::Failed(e)) => {
                    inner.state().error = Some(e.clone());
                    Err(e)
                }
                Err(Halt::Interrupted) => Err(tr!(
                    "Das Einschalten wurde unterbrochen. Bitte noch einmal versuchen.",
                    "Turning on sync was interrupted. Please try again."
                )),
            }
        })
        .await?
    }

    /// Pause: kein Lauschen, kein Abgleich; die Kopplungen bleiben.
    pub async fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.available()?;
        if paused {
            self.inner.interrupt();
        }
        self.change(move |s| s.set_setting(PAUSED_SETTING, &Value::Bool(paused)))
            .await
    }

    /// Anderer Port (1024–65535); ein laufender Knoten startet darauf neu.
    pub async fn set_port(&self, port: u16) -> Result<(), String> {
        self.available()?;
        crate::agent::validate_port(port)?;
        self.change(move |s| s.set_setting(PORT_SETTING, &Value::from(port)))
            .await
    }

    /// Anderer Gerätename; ein laufender Knoten startet damit neu.
    pub async fn set_name(&self, name: &str) -> Result<(), String> {
        self.available()?;
        let name = clean_name(name);
        if name.is_empty() {
            return Err(tr!("Bitte einen Namen eingeben", "Please enter a name"));
        }
        self.change(move |s| s.set_setting(NAME_SETTING, &Value::String(name)))
            .await
    }

    /// Hält Knoten und Suche an, bevor die Bibliothek gewechselt, verschoben oder ersetzt wird. Bis zum
    /// nächsten [`Manager::start_if_enabled`] startet nichts, auch wenn der Nutzer inzwischen etwas
    /// ändert; die Einstellungen bleiben. Der Aufrufer hält die Bibliothek dabei nicht gesperrt.
    pub async fn suspend(&self) {
        if !self.inner.env.sync_available() {
            return;
        }
        self.inner.interrupt();
        let stop = |inner: Arc<Inner>, _| async move {
            inner.state().suspended = true;
            inner.stop().await;
            inner.state().error = None;
        };
        let _ = self.op(stop).await;
    }

    /// Beim Beenden der App: hält an, wartet darauf höchstens 2 s. Danach startet nichts mehr.
    pub async fn shutdown(&self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        self.inner.interrupt();
        let stop = self.op(|inner, _| async move { inner.stop().await });
        let _ = tokio::time::timeout(SHUTDOWN_LIMIT, stop).await;
    }

    /// Zustand für die Oberfläche. Fragt nie den Schlüsselbund und wartet nur kurz auf die
    /// Bibliothek; ist sie länger gesperrt, gilt, was zuletzt darin stand.
    pub fn status(&self) -> SyncStatus {
        let inner = &self.inner;
        let available = inner.env.sync_available();
        if available {
            inner.refresh();
        }
        let state = inner.state();
        let (view, run) = (&state.view, state.active.as_ref().map(|a| &a.run));
        let mut peers = view.peers.clone();
        for p in &mut peers {
            // Der letzte Stand kann von vor dem Anhalten sein.
            p.connected &= run.is_some();
        }
        let paired: HashSet<&str> = peers.iter().map(|p| p.device_id.as_str()).collect();
        let own = weile_sync::library_hash(&view.library);
        let found = state.found.iter().map(|f| SyncFound {
            device_id: f.device_id.clone(),
            name: f.name.clone(),
            same_library: f.library_hash == own,
            paired: paired.contains(f.device_id.as_str()),
        });
        SyncStatus {
            available,
            enabled: view.settings.enabled,
            paused: view.settings.paused,
            running: run.is_some(),
            port: view.settings.port,
            default_port: inner.env.default_sync_port(),
            name: view.settings.name.clone(),
            error: state.error.clone(),
            discovery_error: state.discovery_error.clone(),
            removed_here: view.removed_here,
            rejected_attempts: run.map_or(0, Running::rejected_attempts),
            pairing_until: run.and_then(Running::pairing_allowed_until),
            found: found.collect(),
            open_conflicts: view.open_conflicts,
            open_questions: view.open_questions,
            documents: view.documents,
            peers,
        }
    }

    fn available(&self) -> Result<(), String> {
        if self.inner.env.sync_available() {
            Ok(())
        } else {
            Err(tr!(
                "Sync gibt es in dieser Version noch nicht",
                "Sync is not available in this version yet"
            ))
        }
    }

    /// Speichert einen Wunsch und richtet den Knoten danach.
    async fn change(
        &self,
        save: impl FnOnce(&mut Store) -> weile_core::Result<()> + Send + 'static,
    ) -> Result<(), String> {
        self.op(|inner, seen| async move {
            let saved = inner
                .with_store(move |s| save(s).map_err(|e| e.to_string()))
                .await;
            inner.reconcile(seen, None).await;
            saved
        })
        .await?
    }

    /// Führt `f` aus, sobald alle früheren Abläufe fertig sind, und meldet danach den Zustand. `f`
    /// bekommt den Stand der Unterbrechungen von jetzt: Eine spätere gilt ihm.
    async fn op<T, F, Fut>(&self, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Inner>, u64) -> Fut + Send,
        Fut: std::future::Future<Output = T> + Send + 'static,
    {
        let seen = *self.inner.interrupts.borrow();
        let turn = self.inner.ops.clone().lock_owned().await;
        let inner = self.inner.clone();
        let work = f(inner.clone(), seen);
        let task = tokio::spawn(async move {
            let out = work.await;
            drop(turn);
            inner.sink.emit(SyncEvent::Status);
            out
        });
        task.await.map_err(|e| e.to_string())
    }

    /// Adresse, auf der gelauscht wird.
    #[cfg(test)]
    fn addr(&self) -> Option<SocketAddr> {
        self.inner.state().active.as_ref().map(|a| a.run.addr)
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn interrupt(&self) {
        self.interrupts.send_modify(|n| *n += 1);
    }

    /// Wollte seit `seen` jemand anhalten?
    fn interrupted(&self, seen: u64) -> bool {
        *self.interrupts.borrow() != seen
    }

    /// Zugriff auf die Bibliothek; wartet in einem Blocking-Thread, bis sie frei ist.
    async fn with_store<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let store = self.store.clone();
        spawn_blocking(move || {
            let mut s = store
                .lock()
                .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))?;
            f(&mut s)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn facts(&self) -> Result<Facts, String> {
        let (env, host) = (self.env, self.host.clone());
        self.with_store(move |s| {
            let read = |s: &Store| -> weile_core::Result<Facts> {
                Ok(Facts {
                    settings: load_settings(s, env, &host)?,
                    library: s.library_id()?.unwrap_or_default(),
                    device: s.device_id().to_string(),
                    paired: !paired_rows(s)?.is_empty(),
                })
            };
            read(s).map_err(|e| e.to_string())
        })
        .await
    }

    /// Siehe [`Manager::enable`].
    async fn enable(self: &Arc<Self>, seen: u64) -> Result<(), Halt> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(Halt::Interrupted);
        }
        let facts = self.facts().await?;
        let runs = self.state().active.as_ref().is_some_and(|a| a.fits(&facts));
        if facts.settings.enabled && runs {
            return Ok(());
        }
        check_device(&facts)?;
        let identity = self.identity(&facts.library, true, seen).await?;
        let (library, first) = (facts.library.clone(), !facts.settings.enabled);
        self.with_store(move |s| {
            // Der Schlüssel gehört zu der Bibliothek von eben.
            if s.library_id().map_err(|e| e.to_string())?.as_ref() != Some(&library) {
                return Err(tr!(
                    "Die Bibliothek wurde inzwischen gewechselt. Bitte noch einmal versuchen.",
                    "The library was switched in the meantime. Please try again."
                ));
            }
            // Eine Pause von früher gilt beim Einschalten nicht mehr.
            if first {
                s.set_setting(PAUSED_SETTING, &Value::Bool(false))
                    .map_err(|e| e.to_string())?;
            }
            s.set_setting(ENABLED_SETTING, &Value::Bool(true))
                .map_err(|e| e.to_string())
        })
        .await?;
        self.reconcile(seen, identity.map(|i| (facts.library, i)))
            .await;
        Ok(())
    }

    /// Bringt den Knoten auf den gespeicherten Stand: starten, neu starten oder anhalten.
    /// `identity`: schon geladener Schlüssel mit seiner Bibliothek.
    async fn reconcile(self: &Arc<Self>, seen: u64, identity: Option<(String, Identity)>) {
        if self.interrupted(seen) {
            return;
        }
        let facts = match self.facts().await {
            Ok(facts) => facts,
            Err(e) => {
                self.stop().await;
                self.state().error = Some(e);
                return;
            }
        };
        let keep = {
            let state = self.state();
            let wanted = facts.settings.enabled && !facts.settings.paused;
            let allowed = !state.suspended && !self.closed.load(Ordering::SeqCst);
            (wanted && allowed).then(|| state.active.as_ref().is_some_and(|a| a.fits(&facts)))
        };
        if keep == Some(true) {
            return;
        }
        self.stop().await;
        self.state().error = None;
        if keep.is_none() {
            return;
        }
        let identity = identity
            .filter(|(library, _)| *library == facts.library)
            .map(|(_, i)| i);
        if let Err(Halt::Failed(e)) = self.start(facts, identity, seen).await {
            self.state().error = Some(e);
        }
    }

    /// Startet Knoten und Suche. Nur aus [`Inner::reconcile`], nachdem der alte Knoten steht.
    async fn start(
        self: &Arc<Self>,
        facts: Facts,
        identity: Option<Identity>,
        seen: u64,
    ) -> Result<(), Halt> {
        check_device(&facts)?;
        let identity = match identity {
            Some(identity) => Some(identity),
            None => self.identity(&facts.library, false, seen).await?,
        };
        let identity = identity.ok_or_else(|| missing_key(facts.paired))?;
        let fingerprint = identity.fingerprint();
        let (paths, port) = ((self.paths)(), facts.settings.port);
        let mut config = weile_sync::Config::new(
            self.store.clone(),
            identity,
            facts.settings.name.clone(),
            env!("CARGO_PKG_VERSION").into(),
            SocketAddr::new(self.net.ip, self.net.port.unwrap_or(port)),
            paths.db_dir,
            paths.backups_dir,
        );
        let (events, rx) = mpsc::unbounded_channel();
        config.events = Some(events);
        let started = weile_sync::start(config).await;
        let run = started.map_err(|e| start_error(port, &e))?;
        if self.interrupted(seen) {
            run.stop().await;
            return Err(Halt::Interrupted);
        }
        // Weckt `follow`: Vielleicht ist eine Sitzung zu Ende.
        let nudge = Arc::new(Notify::new());
        tokio::spawn(forward(rx, self.sink.clone(), nudge.clone()));
        let announce = Announce {
            device_id: facts.device.clone(),
            name: facts.settings.name.clone(),
            library_id: facts.library.clone(),
            port: run.addr.port(),
            env: match self.env {
                Env::Prod => "prod",
                Env::Test => "test",
                Env::Dev => "dev",
            },
        };
        self.state().active = Some(Active {
            run,
            facts,
            fingerprint,
            search: None,
        });
        if let Some(discover) = self.net.discover.clone() {
            let searching = spawn_blocking(move || discover(announce)).await;
            let searching = searching.map_err(|e| e.to_string()).and_then(|r| r);
            let mut state = self.state();
            match searching {
                Ok(finder) => {
                    let task = follow(Arc::downgrade(self), finder.found, nudge);
                    if let Some(active) = &mut state.active {
                        active.search = Some(Search {
                            stop: finder.stop,
                            task: tokio::spawn(task),
                        });
                    }
                }
                Err(e) => state.discovery_error = Some(e),
            }
        }
        Ok(())
    }

    /// Hält Knoten und Suche an und wartet auf beide. Nach [`Running::stop`] fasst der Knoten die
    /// Bibliothek nicht mehr an.
    async fn stop(&self) {
        let active = {
            let mut state = self.state();
            state.found.clear();
            state.discovery_error = None;
            state.active.take()
        };
        let Some(active) = active else {
            return;
        };
        let mut goodbye = None;
        if let Some(Search { stop, task }) = active.search {
            // Läuft neben dem Anhalten des Knotens; beide können 2 s brauchen.
            goodbye = Some(spawn_blocking(stop));
            task.abort();
            let _ = task.await;
        }
        active.run.stop().await;
        if let Some(goodbye) = goodbye {
            let _ = goodbye.await;
        }
    }

    /// Schlüssel der Bibliothek aus dem Schlüsselbund. Der Zugriff kann beliebig lange dauern (Dialog
    /// des Systems); eine Unterbrechung beendet das Warten, der Zugriff selbst läuft weiter.
    async fn identity(
        &self,
        library: &str,
        create: bool,
        seen: u64,
    ) -> Result<Option<Identity>, Halt> {
        let mut interrupts = self.interrupts.subscribe();
        let (keys, library) = (self.keys.clone(), library.to_string());
        let load = async {
            let turn = self.key_gate.clone().lock_owned().await;
            spawn_blocking(move || {
                let _turn = turn;
                load_identity(&*keys, &library, create)
            })
            .await
            .map_err(|e| e.to_string())?
        };
        tokio::select! {
            biased;
            _ = interrupts.wait_for(|n| *n != seen) => Err(Halt::Interrupted),
            r = load => Ok(r?),
        }
    }

    /// Liest den Teil des Zustands aus der Bibliothek neu, wenn sie bald frei ist.
    fn refresh(&self) {
        let until = Instant::now() + STATUS_WAIT;
        let store = loop {
            match self.store.try_lock() {
                Ok(store) => break store,
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return,
            }
        };
        let mut state = self.state();
        if let Ok(view) = self.read_view(&store, state.active.as_ref()) {
            state.view = view;
        }
    }

    fn read_view(&self, s: &Store, active: Option<&Active>) -> weile_sync::Result<View> {
        let (peers, removed_here) = match active {
            Some(a) => (a.run.status_of(s)?, s.peer_removed(&a.fingerprint)?),
            None => (resting_peers(s)?, false),
        };
        let (open_conflicts, open_questions) = match peers.first() {
            Some(p) => (p.open_conflicts, p.open_questions),
            None => (s.sync_conflicts()?.len(), s.purge_questions()?.len()),
        };
        Ok(View {
            settings: load_settings(s, self.env, &self.host)?,
            library: s.library_id()?.unwrap_or_default(),
            peers: peers.into_iter().map(Into::into).collect(),
            open_conflicts,
            open_questions,
            documents: s.document_count()?,
            removed_here,
        })
    }

    /// Gekoppelte Geräte und ob gerade eine Sitzung läuft.
    async fn connections(self: &Arc<Self>) -> Result<HashMap<String, bool>, String> {
        let inner = self.clone();
        self.with_store(move |s| {
            let state = inner.state();
            let Some(active) = &state.active else {
                return Ok(HashMap::new());
            };
            let peers = active.run.status_of(s).map_err(|e| e.to_string())?;
            Ok(peers
                .into_iter()
                .map(|p| (p.device_id, p.connected))
                .collect())
        })
        .await
    }
}

fn load_settings(s: &Store, env: Env, host: &str) -> weile_core::Result<Settings> {
    let on = |v: Option<Value>| v.and_then(|v| v.as_bool()).unwrap_or(false);
    let port = s.get_setting(PORT_SETTING)?.and_then(|v| v.as_u64());
    let name = s.get_setting(NAME_SETTING)?;
    let name = name.and_then(|v| v.as_str().map(clean_name));
    Ok(Settings {
        enabled: on(s.get_setting(ENABLED_SETTING)?),
        paused: on(s.get_setting(PAUSED_SETTING)?),
        port: port
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p >= 1024)
            .unwrap_or(env.default_sync_port()),
        name: name
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| host.to_string()),
    })
}

/// Ohne Steuerzeichen und unsichtbare Zeichen, höchstens [`MAX_NAME`]; so zeigen ihn auch die
/// anderen Geräte.
fn clean_name(name: &str) -> String {
    let bad = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    let name: String = name.chars().filter(|c| !bad(*c)).collect();
    let name: String = name.trim().chars().take(MAX_NAME).collect();
    name.trim_end().to_string()
}

/// Eingetragene Gegenstellen, deren Schlüssel nicht entfernt ist.
fn paired_rows(s: &Store) -> weile_core::Result<Vec<weile_core::SyncPeer>> {
    let mut rows = Vec::new();
    for p in s.sync_peers()? {
        if !s.peer_removed(&p.fingerprint)? {
            rows.push(p);
        }
    }
    Ok(rows)
}

/// Gegenstellen, während kein Knoten läuft.
fn resting_peers(s: &Store) -> weile_core::Result<Vec<PeerStatus>> {
    let rows = paired_rows(s)?;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let (open_conflicts, open_questions) = (s.sync_conflicts()?.len(), s.purge_questions()?.len());
    let status = |p: weile_core::SyncPeer| PeerStatus {
        device_id: p.device_id,
        name: p.name,
        connected: false,
        last_sync: p.last_sync,
        last_seen: p.last_seen,
        paused: None,
        last_error: p.last_error,
        problem: None,
        clock_skew_ms: None,
        open_conflicts,
        open_questions,
        rejected_attempts: 0,
    };
    Ok(rows.into_iter().map(status).collect())
}

fn check_device(facts: &Facts) -> Result<(), String> {
    if facts.device.is_empty() || facts.library.is_empty() {
        return Err(tr!(
            "Dieses Gerät hat keine Kennung, weil die Datei device.json im Einstellungsordner von Weile nicht zu lesen oder zu schreiben ist. Ohne sie ist kein Sync möglich. Bitte die Zugriffsrechte prüfen und Weile neu starten.",
            "This device has no ID because the file device.json in Weile's settings folder cannot be read or written. Sync is not possible without it. Please check the access rights and restart Weile."
        ));
    }
    Ok(())
}

fn missing_key(paired: bool) -> String {
    if paired {
        tr!(
            "Der Sync-Schlüssel dieses Geräts fehlt im Schlüsselbund, die gekoppelten Geräte erkennen es nicht mehr. Bitte mit „Wieder verbinden“ neu koppeln.",
            "This device's sync key is missing from the keychain, the paired devices no longer recognise it. Please pair again with “Reconnect”."
        )
    } else {
        tr!(
            "Der Sync-Schlüssel dieses Geräts fehlt im Schlüsselbund. Bitte Sync noch einmal einschalten.",
            "This device's sync key is missing from the keychain. Please turn on sync again."
        )
    }
}

fn start_error(port: u16, e: &SyncError) -> String {
    match e {
        SyncError::Io(e) if e.kind() == std::io::ErrorKind::AddrInUse => tr!(
            "Port {port} ist schon belegt (anderes Programm?). Bitte einen anderen Port wählen.",
            "Port {port} is already in use (another program?). Please choose another port."
        ),
        e => tr!(
            "Sync konnte auf Port {port} nicht starten: {e}",
            "Sync could not start on port {port}: {e}"
        ),
    }
}

/// Suche über mDNS.
fn search(announce: Announce) -> Result<Finder, String> {
    let discovery = Discovery::start(announce).map_err(|e| e.to_string())?;
    Ok(Finder {
        found: discovery.found(),
        stop: Box::new(move || discovery.stop()),
    })
}

/// Reicht die Ereignisse des Knotens weiter; endet mit ihm.
async fn forward(
    mut events: mpsc::UnboundedReceiver<NodeEvent>,
    sink: Arc<dyn Sink>,
    nudge: Arc<Notify>,
) {
    while let Some(e) = events.recv().await {
        for e in translate(e) {
            sink.emit(e);
        }
        nudge.notify_one();
    }
}

/// Hinweise für die Oberfläche zu einem Ereignis des Knotens.
fn translate(e: NodeEvent) -> Vec<SyncEvent> {
    let NodeEvent::Imported {
        mut documents,
        people,
        removed,
        restored_from_trash,
        calendars,
    } = e
    else {
        // Ein angekommener Anhang ändert nichts am Zustand.
        let status = matches!(e, NodeEvent::StatusChanged);
        return status.then_some(SyncEvent::Status).into_iter().collect();
    };
    let mut person = !people.is_empty();
    for o in removed.into_iter().chain(restored_from_trash) {
        match o {
            SyncObject::Document(id) if !documents.contains(&id) => documents.push(id),
            SyncObject::Document(_) => {}
            SyncObject::Person(_) => person = true,
        }
    }
    let mut out = Vec::new();
    if !documents.is_empty() {
        out.push(SyncEvent::Documents(documents));
    }
    if person {
        out.push(SyncEvent::People);
    }
    if calendars {
        out.push(SyncEvent::Calendars);
    }
    // Konflikte, Löschabfragen und die Zahl der Dokumente können sich geändert haben.
    out.push(SyncEvent::Status);
    out
}

/// Folgt der Suche: hält die gefundenen Geräte für den Zustand fest und verbindet sich mit
/// gekoppelten, wenn sich ihre Adressen geändert haben (siehe [`Dialer`]).
async fn follow(inner: Weak<Inner>, mut found: watch::Receiver<Vec<Found>>, nudge: Arc<Notify>) {
    let mut dialer = Dialer::default();
    // Nächster Blick nach den Gegenstellen, falls einer aussteht, und der letzte.
    let (mut due, mut looked): (Option<Instant>, Option<Instant>) = (None, None);
    // Auch, was schon vor dem ersten Warten gefunden war.
    found.mark_changed();
    loop {
        tokio::select! {
            r = found.changed() => {
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                let list = match r {
                    Ok(()) => found.borrow_and_update().clone(),
                    Err(_) => Vec::new(),
                };
                dialer.list_changed(&list);
                {
                    let mut state = inner.state();
                    state.found = list;
                    if r.is_err() {
                        state.discovery_error = Some(tr!(
                            "Die Suche nach Geräten im Netz wurde unerwartet beendet",
                            "The search for devices on the network ended unexpectedly"
                        ));
                    }
                }
                inner.sink.emit(SyncEvent::Status);
                if r.is_err() {
                    return;
                }
            }
            _ = nudge.notified() => {}
            _ = async { tokio::time::sleep_until(due.expect("Frist").into()).await }, if due.is_some() => {}
        }
        let list = found.borrow().clone();
        if !dialer.has_news(&list) {
            due = None;
            continue;
        }
        let now = Instant::now();
        let next = looked.map(|at| at + LOOK_EVERY);
        if let Some(at) = next.filter(|at| *at > now) {
            due = Some(at);
            continue;
        }
        looked = Some(now);
        let Some(inner) = inner.upgrade() else {
            return;
        };
        let Ok(peers) = inner.connections().await else {
            due = Some(now + EVERY);
            continue;
        };
        let (calls, later) = dialer.due(&list, &peers, Instant::now());
        if let Some(active) = &inner.state().active {
            for (device_id, addrs) in calls {
                active.run.connect(&device_id, addrs);
            }
        }
        due = later;
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicU64;
    use std::sync::atomic::Ordering::SeqCst;
    use std::sync::Weak;
    use std::time::Instant;

    use weile_core::sync::device;
    use weile_core::{SyncPeer, LIBRARY_ID_SETTING};
    use weile_sync::library_hash;

    use super::super::keys::MemoryKeys;
    use super::super::SyncPeerProblem;
    use super::*;

    const LIMIT: Duration = Duration::from_secs(30);

    /// Merkt sich die Ereignisse und liest wie die Oberfläche bei jedem den Zustand.
    #[derive(Default)]
    struct Log {
        events: Mutex<Vec<SyncEvent>>,
        errors: Mutex<Vec<String>>,
        manager: Mutex<Weak<Manager>>,
    }

    impl Sink for Log {
        fn emit(&self, e: SyncEvent) {
            let manager = self.manager.lock().unwrap().upgrade();
            if let Some(e) = manager.and_then(|m| m.status().error) {
                self.errors.lock().unwrap().push(e);
            }
            self.events.lock().unwrap().push(e);
        }
    }

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct Rig {
        manager: Arc<Manager>,
        store: SharedStore,
        keys: Arc<MemoryKeys>,
        log: Arc<Log>,
        library: String,
        _dir: Dir,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            // Sonst wartete die Laufzeit nach einem gescheiterten Test auf den Schlüsselbund.
            self.keys.hold.store(false, SeqCst);
        }
    }

    impl Rig {
        fn save(&self, key: &str, value: Value) {
            self.store.lock().unwrap().set_setting(key, &value).unwrap();
        }

        fn saved(&self, key: &str) -> Option<Value> {
            self.store.lock().unwrap().get_setting(key).unwrap()
        }

        fn key(&self) -> Option<Vec<u8>> {
            self.keys.keys.lock().unwrap().get(&self.library).cloned()
        }

        fn fingerprint(&self) -> String {
            let key = self.key().unwrap();
            Identity::from_pkcs8(&key).unwrap().fingerprint()
        }

        fn device(&self) -> String {
            self.store.lock().unwrap().device_id().to_string()
        }

        fn add_peer(&self, device_id: &str, fingerprint: &str) {
            let peer = SyncPeer {
                device_id: device_id.into(),
                name: "Mac".into(),
                fingerprint: fingerprint.into(),
                address: String::new(),
                acked: Default::default(),
                last_seen: Some(7),
                last_sync: Some(6),
                last_error: "irgendetwas".into(),
                app_version: "0.2.0".into(),
                schema_version: 18,
                paired_at: 1,
                last_check: None,
            };
            let mut s = self.store.lock().unwrap();
            s.add_sync_peer(&peer).unwrap();
        }

        /// Es läuft ein Knoten und er nimmt Verbindungen an.
        fn listens(&self) -> bool {
            let addr = self.manager.addr();
            addr.is_some_and(|a| std::net::TcpStream::connect(a).is_ok())
        }
    }

    /// Wie in der App, aber nur auf `127.0.0.1`, ohne mDNS und mit einem Port vom System.
    fn local() -> Net {
        Net {
            ip: Ipv4Addr::LOCALHOST.into(),
            port: Some(0),
            discover: None,
        }
    }

    fn open(dir: &Path) -> Store {
        let lib = dir.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        let opened = device::open_library_store(&lib, &lib.join("backups"), &dir.join("cfg"), 0);
        opened
            .unwrap()
            .0
            .with_attachments_dir(lib.join("attachments"))
    }

    fn rig_with(env: Env, net: Net, prepare: impl FnOnce(&Path)) -> Rig {
        let dir = std::env::temp_dir().join(format!("weile-manager-{}", device::new_id()));
        prepare(&dir);
        let store = open(&dir);
        let library = store.library_id().unwrap().unwrap_or_default();
        let store = Arc::new(Mutex::new(store));
        let (keys, log) = (Arc::new(MemoryKeys::default()), Arc::new(Log::default()));
        let root = dir.clone();
        let paths = move || Paths {
            db_dir: root.join("lib"),
            backups_dir: root.join("lib/backups"),
            config_dir: root.join("cfg"),
        };
        let manager = Manager::with_net(
            store.clone(),
            keys.clone(),
            log.clone(),
            Box::new(paths),
            env,
            net,
        );
        *log.manager.lock().unwrap() = Arc::downgrade(&manager);
        Rig {
            manager,
            store,
            keys,
            log,
            library,
            _dir: Dir(dir),
        }
    }

    fn rig() -> Rig {
        rig_with(Env::Dev, local(), |_| {})
    }

    /// Port, den das System nicht von selbst vergibt; andere Tests kommen so nicht dazwischen.
    fn free_port() -> u16 {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        loop {
            let n = std::process::id() as u64 * 37 + NEXT.fetch_add(1, SeqCst);
            let port = 20_000 + (n % 10_000) as u16;
            if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
                return port;
            }
        }
    }

    async fn wait(what: &str, mut cond: impl FnMut() -> bool) {
        let start = Instant::now();
        while !cond() {
            assert!(start.elapsed() < LIMIT, "Zeitlimit: {what}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// `f` ist in der (reichlichen) Zeit fertig.
    async fn ends<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(LIMIT, f).await.expect("hängt")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn off_by_default_nothing_listens() {
        let r = rig();
        r.manager.start_if_enabled().await;
        let s = r.manager.status();
        assert!(s.available && !s.enabled && !s.paused && !s.running);
        assert_eq!((s.port, s.default_port), (47_333, 47_333));
        assert_eq!(s.name, weile_core::library::hostname());
        assert_eq!((s.error, s.discovery_error, s.documents), (None, None, 0));
        assert!(r.manager.addr().is_none());
        assert_eq!(
            r.keys.loads.load(SeqCst),
            0,
            "Schlüsselbund ungefragt gelesen"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn enable_creates_one_key_and_reuses_it() {
        let r = rig();
        r.manager.enable().await.unwrap();
        assert!(r.listens() && r.manager.status().running);
        assert_eq!(r.saved(ENABLED_SETTING), Some(Value::Bool(true)));
        let key = r.key().unwrap();
        // Noch einmal gedrückt, und nach einem Neustart der App.
        r.manager.enable().await.unwrap();
        r.manager.suspend().await;
        assert!(r.manager.addr().is_none());
        r.manager.start_if_enabled().await;
        assert!(r.listens());
        assert_eq!(r.key().unwrap(), key);
        assert_eq!(r.keys.saves.load(SeqCst), 1);
        let events = r.log.events.lock().unwrap();
        assert!(events.contains(&SyncEvent::Status));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locked_keychain_never_replaces_the_key() {
        let r = rig();
        *r.keys.error.lock().unwrap() = Some("Schlüsselbund gesperrt".into());
        let e = r.manager.enable().await.unwrap_err();
        assert_eq!(e, "Schlüsselbund gesperrt");
        let s = r.manager.status();
        assert!(!s.enabled && !s.running);
        assert_eq!(s.error, Some(e));
        // Eingeschaltet und beim nächsten Start gesperrt.
        r.save(ENABLED_SETTING, Value::Bool(true));
        r.manager.start_if_enabled().await;
        let s = r.manager.status();
        assert!(s.enabled && !s.running);
        assert_eq!(s.error.as_deref(), Some("Schlüsselbund gesperrt"));
        assert_eq!(r.keys.saves.load(SeqCst), 0);
        // Entsperrt: Der Fehler ist weg.
        *r.keys.error.lock().unwrap() = None;
        r.manager.enable().await.unwrap();
        assert!(r.listens());
        assert_eq!(r.manager.status().error, None);
    }

    /// Der Start erzeugt nie einen Schlüssel, auch wenn keiner da ist.
    #[tokio::test(flavor = "multi_thread")]
    async fn missing_key_is_reported_at_start() {
        let r = rig();
        r.save(ENABLED_SETTING, Value::Bool(true));
        r.manager.start_if_enabled().await;
        let alone = r.manager.status().error.unwrap();
        r.add_peer("dev-b", &"b".repeat(64));
        r.manager.start_if_enabled().await;
        let paired = r.manager.status().error.unwrap();
        assert_ne!(alone, paired);
        assert!(
            paired.contains("Wieder verbinden") || paired.contains("Reconnect"),
            "{paired}"
        );
        assert!(r.manager.addr().is_none());
        assert_eq!(r.keys.saves.load(SeqCst), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn port_in_use_is_reported() {
        let port = free_port();
        let r = rig_with(
            Env::Dev,
            Net {
                port: None,
                ..local()
            },
            |_| {},
        );
        let other = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        r.save(PORT_SETTING, Value::from(port));
        r.manager.enable().await.unwrap();
        let s = r.manager.status();
        assert!(s.enabled && !s.running);
        assert_eq!(s.port, port);
        let e = s.error.unwrap();
        assert!(e.contains(&port.to_string()), "{e}");
        // Ein anderer Port hilft.
        let better = free_port();
        r.manager.set_port(better).await.unwrap();
        let s = r.manager.status();
        assert_eq!((s.running, s.port, s.error), (true, better, None));
        assert_eq!(r.manager.addr().unwrap().port(), better);
        drop(other);
        // Im laufenden Betrieb gewechselt: Der alte ist frei.
        r.manager.set_port(port).await.unwrap();
        assert!(r.listens());
        assert!(std::net::TcpListener::bind(("127.0.0.1", better)).is_ok());
        assert!(r.manager.set_port(80).await.is_err());
        assert_eq!(r.manager.status().port, port);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pause_stops_listening_and_keeps_peers() {
        let r = rig();
        r.manager.enable().await.unwrap();
        r.add_peer("dev-b", &"b".repeat(64));
        let addr = r.manager.addr().unwrap();
        r.manager.set_paused(true).await.unwrap();
        assert!(std::net::TcpStream::connect(addr).is_err());
        let s = r.manager.status();
        assert!(s.enabled && s.paused && !s.running);
        assert_eq!((s.peers.len(), s.error), (1, None));
        assert_eq!(s.peers[0].device_id, "dev-b");
        assert_eq!(s.peers[0].last_sync, Some(6));
        assert!(!s.peers[0].connected);
        // Auch nach einem Neustart der App.
        r.manager.start_if_enabled().await;
        assert!(r.manager.addr().is_none());
        r.manager.set_paused(false).await.unwrap();
        assert!(r.listens());
        assert_eq!(r.manager.status().peers.len(), 1);
        assert_eq!(r.keys.saves.load(SeqCst), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn prod_is_unavailable() {
        let r = rig_with(Env::Prod, local(), |_| {});
        r.save(ENABLED_SETTING, Value::Bool(true));
        r.manager.start_if_enabled().await;
        assert!(r.manager.enable().await.is_err());
        assert!(r.manager.set_paused(true).await.is_err());
        assert!(r.manager.set_port(50_000).await.is_err());
        assert!(r.manager.set_name("X").await.is_err());
        let s = r.manager.status();
        assert!(!s.available && !s.enabled && !s.running);
        assert!(r.manager.addr().is_none());
        for key in [PAUSED_SETTING, PORT_SETTING, NAME_SETTING] {
            assert_eq!(r.saved(key), None);
        }
        assert_eq!(r.keys.loads.load(SeqCst), 0);
        r.manager.suspend().await;
        r.manager.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn status_never_contains_the_key() {
        let r = rig();
        r.manager.enable().await.unwrap();
        r.add_peer("dev-b", &"b".repeat(64));
        let key = r.key().unwrap();
        let s = r.manager.status();
        let text = format!("{}{s:?}", serde_json::to_string(&s).unwrap());
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        let list = format!("{key:?}");
        // Der geheime Teil sind die letzten 32 Byte; davor steht die feste Kennung des Verfahrens.
        assert!(!text.contains(&hex[hex.len() - 16..]));
        assert!(!text.contains(list.trim_matches(['[', ']'])));
        let r2 = r.store.lock().unwrap();
        for k in [ENABLED_SETTING, PAUSED_SETTING, PORT_SETTING, NAME_SETTING] {
            let v = r2.get_setting(k).unwrap().unwrap_or_default().to_string();
            assert!(!v.contains(&hex[hex.len() - 16..]));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn status_json_shape() {
        let r = rig();
        r.add_peer("dev-b", &"b".repeat(64));
        let v = serde_json::to_value(r.manager.status()).unwrap();
        let keys: Vec<&String> = v.as_object().unwrap().keys().collect();
        let mut expected = [
            "available",
            "enabled",
            "paused",
            "running",
            "port",
            "defaultPort",
            "name",
            "error",
            "discoveryError",
            "removedHere",
            "rejectedAttempts",
            "pairingUntil",
            "peers",
            "found",
            "openConflicts",
            "openQuestions",
            "documents",
        ];
        expected.sort();
        let mut keys: Vec<&str> = keys.into_iter().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, expected);
        assert_eq!(v["peers"][0]["lastError"], "irgendetwas");
        assert_eq!(v["peers"][0]["problem"], Value::Null);
        let p = serde_json::to_value(SyncPeerProblem::DeviceIdChanged).unwrap();
        assert_eq!(p, "device_id_changed");
    }

    /// `device.json` ist nicht zu lesen: Die Bibliothek läuft ohne Gerätekennung.
    #[tokio::test(flavor = "multi_thread")]
    async fn library_without_a_device_says_so() {
        let r = rig_with(Env::Dev, local(), |dir| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("cfg"), "kein Ordner").unwrap();
        });
        let e = r.manager.enable().await.unwrap_err();
        assert!(e.contains("device.json"), "{e}");
        assert_eq!(r.manager.status().error, Some(e.clone()));
        r.save(ENABLED_SETTING, Value::Bool(true));
        r.manager.start_if_enabled().await;
        let s = r.manager.status();
        assert_eq!((s.running, s.error), (false, Some(e)));
        assert_eq!(r.keys.loads.load(SeqCst), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn name_is_cleaned_and_restarts_the_node() {
        let r = rig();
        r.manager.enable().await.unwrap();
        let first = r.manager.addr();
        r.manager.set_name("  Büro\n\u{202E}Mac ").await.unwrap();
        assert_eq!(r.manager.status().name, "BüroMac");
        assert!(r.listens());
        assert_ne!(r.manager.addr(), first);
        // Gleicher Name: kein Neustart.
        let second = r.manager.addr();
        r.manager.set_name("BüroMac").await.unwrap();
        assert_eq!(r.manager.addr(), second);
        assert!(r.manager.set_name(" \n ").await.is_err());
        r.manager.set_name(&"ä".repeat(200)).await.unwrap();
        assert_eq!(r.manager.status().name.chars().count(), 64);
    }

    /// Solange die Bibliothek gewechselt wird, startet nichts, auch wenn der Nutzer etwas ändert.
    #[tokio::test(flavor = "multi_thread")]
    async fn nothing_starts_while_suspended() {
        let r = rig();
        r.manager.suspend().await;
        r.manager.enable().await.unwrap();
        r.manager.set_name("Neu").await.unwrap();
        r.manager.set_paused(true).await.unwrap();
        r.manager.set_paused(false).await.unwrap();
        assert!(r.manager.addr().is_none());
        assert!(r.manager.status().enabled);
        r.manager.start_if_enabled().await;
        assert!(r.listens());
        assert_eq!(r.manager.status().name, "Neu");
    }

    /// Nach einem Wechsel gelten Einstellungen und Schlüssel der neuen Bibliothek.
    #[tokio::test(flavor = "multi_thread")]
    async fn another_library_brings_its_own_settings_and_key() {
        let (r, other) = (rig(), rig());
        r.manager.enable().await.unwrap();
        r.manager.suspend().await;
        std::mem::swap(
            &mut *r.store.lock().unwrap(),
            &mut *other.store.lock().unwrap(),
        );
        r.manager.start_if_enabled().await;
        assert!(!r.manager.status().enabled && r.manager.addr().is_none());
        r.manager.enable().await.unwrap();
        assert_eq!(r.keys.keys.lock().unwrap().len(), 2);
        assert!(r.keys.keys.lock().unwrap().contains_key(&other.library));
    }

    /// Der Dialog des Schlüsselbunds steht offen: Anhalten und Beenden warten nicht darauf, und was
    /// danach kommt, geht nicht verloren.
    #[tokio::test(flavor = "multi_thread")]
    async fn open_keychain_dialog_blocks_neither_stop_nor_exit() {
        let r = rig();
        r.keys.hold.store(true, SeqCst);
        let m = r.manager.clone();
        let enabling = tokio::spawn(async move { m.enable().await });
        wait("Schlüsselbund gefragt", || r.keys.loads.load(SeqCst) == 1).await;
        ends(r.manager.suspend()).await;
        assert!(ends(enabling).await.unwrap().is_err(), "abgebrochen");
        assert_eq!(r.manager.status().error, None);
        assert!(!r.manager.status().enabled);
        // Noch einmal, während der erste Dialog offen ist.
        let m = r.manager.clone();
        let enabling = tokio::spawn(async move { m.enable().await });
        // Er fragt erst, wenn der erste durch ist; sonst fänden beide keinen Schlüssel vor. (Die
        // Wartezeit gibt einem Fehler nur Gelegenheit, sich zu zeigen.)
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(r.keys.loads.load(SeqCst), 1);
        r.keys.hold.store(false, SeqCst);
        ends(enabling).await.unwrap().unwrap();
        ends(r.manager.start_if_enabled()).await;
        assert!(r.listens());
        // Der abgebrochene Versuch hat keinen zweiten Schlüssel hinterlassen.
        assert_eq!(r.keys.saves.load(SeqCst), 1);
        // Beenden bei offenem Dialog.
        r.manager.suspend().await;
        r.keys.hold.store(true, SeqCst);
        let before = r.keys.loads.load(SeqCst);
        let m = r.manager.clone();
        let starting = tokio::spawn(async move { m.start_if_enabled().await });
        wait("noch einmal gefragt", || r.keys.loads.load(SeqCst) > before).await;
        ends(r.manager.shutdown()).await;
        ends(starting).await.unwrap();
        r.keys.hold.store(false, SeqCst);
        // Danach startet nichts mehr.
        r.manager.start_if_enabled().await;
        assert!(r.manager.enable().await.is_err());
        assert!(r.manager.addr().is_none());
    }

    /// Hält die Bibliothek gesperrt, bis der Wert fallen gelassen wird.
    struct Locked(
        Option<std::sync::mpsc::Sender<()>>,
        Option<std::thread::JoinHandle<()>>,
    );
    impl Drop for Locked {
        fn drop(&mut self) {
            self.0.take();
            let _ = self.1.take().unwrap().join();
        }
    }
    fn lock_store(store: &SharedStore) -> Locked {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let (ready, is_ready) = std::sync::mpsc::channel();
        let store = store.clone();
        let t = std::thread::spawn(move || {
            let _guard = store.lock().unwrap();
            ready.send(()).unwrap();
            let _ = rx.recv();
        });
        is_ready.recv().unwrap();
        Locked(Some(tx), Some(t))
    }

    /// Ist die Bibliothek gerade gesperrt (Sicherung, langes Einspielen), kommt der letzte Stand.
    #[tokio::test(flavor = "multi_thread")]
    async fn status_does_not_wait_for_the_library() {
        let r = rig();
        r.manager.enable().await.unwrap();
        r.add_peer("dev-b", &"b".repeat(64));
        let before = r.manager.status();
        assert_eq!(before.peers.len(), 1);
        let locked = lock_store(&r.store);
        let m = r.manager.clone();
        let status = tokio::task::spawn_blocking(move || m.status());
        assert_eq!(ends(status).await.unwrap(), before);
        // Anhalten kommt ohne die Bibliothek aus, und der alte Stand gilt nicht als verbunden.
        ends(r.manager.suspend()).await;
        let m = r.manager.clone();
        let s = tokio::task::spawn_blocking(move || m.status());
        let s = ends(s).await.unwrap();
        assert!(!s.running && s.enabled && s.peers.len() == 1);
        // Beenden, während ein Start auf die Bibliothek wartet.
        let m = r.manager.clone();
        let starting = tokio::spawn(async move { m.start_if_enabled().await });
        ends(r.manager.shutdown()).await;
        drop(locked);
        ends(starting).await.unwrap();
        assert!(r.manager.addr().is_none());
    }

    /// Alles durcheinander und zugleich: Es läuft nie mehr als ein Knoten (ein zweiter fände den
    /// Port belegt), und am Ende gilt der letzte Aufruf.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn parallel_calls_never_run_two_nodes() {
        let r = rig_with(
            Env::Dev,
            Net {
                port: None,
                ..local()
            },
            |_| {},
        );
        r.save(PORT_SETTING, Value::from(free_port()));
        let mut tasks = Vec::new();
        for i in 0..60 {
            let m = r.manager.clone();
            tasks.push(tokio::spawn(async move {
                match i % 6 {
                    0 | 1 => drop(m.enable().await),
                    2 => m.set_paused(i % 4 == 0).await.unwrap(),
                    3 => m.set_name(&format!("Gerät {i}")).await.unwrap(),
                    4 => m.suspend().await,
                    _ => m.start_if_enabled().await,
                }
            }));
        }
        for t in tasks {
            ends(t).await.unwrap();
        }
        ends(r.manager.set_paused(false)).await.unwrap();
        ends(r.manager.enable()).await.unwrap();
        ends(r.manager.start_if_enabled()).await;
        assert!(r.listens() && r.manager.status().running);
        assert_eq!(*r.log.errors.lock().unwrap(), Vec::<String>::new());
        assert_eq!(r.keys.saves.load(SeqCst), 1);
        ends(r.manager.suspend()).await;
        assert!(!r.manager.status().running);
        let port = r.manager.status().port;
        assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
    }

    /// Bricht der Aufrufer ab, läuft das Angefangene trotzdem zu Ende.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_call_leaves_nothing_half_done() {
        let r = rig();
        r.keys.hold.store(true, SeqCst);
        let m = r.manager.clone();
        let enabling = tokio::spawn(async move { m.enable().await });
        wait("Schlüsselbund gefragt", || r.keys.loads.load(SeqCst) == 1).await;
        enabling.abort();
        r.keys.hold.store(false, SeqCst);
        wait("läuft", || r.manager.status().running).await;
        assert!(r.listens());
        ends(r.manager.suspend()).await;
        assert!(r.manager.addr().is_none());
    }

    type Lists = watch::Sender<Vec<Found>>;

    /// Suche im Netz, deren Liste der Test bestimmt.
    fn searching() -> (Net, Lists, Arc<Mutex<Vec<Announce>>>, Arc<AtomicU64>) {
        let (tx, rx) = watch::channel(Vec::new());
        let (announced, stopped) = (Arc::new(Mutex::new(Vec::new())), Arc::default());
        let (a, s): (_, Arc<AtomicU64>) = (announced.clone(), Arc::clone(&stopped));
        let discover: Discover = Arc::new(move |announce| {
            a.lock().unwrap().push(announce);
            let s = s.clone();
            Ok(Finder {
                found: rx.clone(),
                stop: Box::new(move || {
                    s.fetch_add(1, SeqCst);
                }),
            })
        });
        let net = Net {
            discover: Some(discover),
            ..local()
        };
        (net, tx, announced, stopped)
    }

    fn found(id: &str, library: &str, addrs: Vec<SocketAddr>) -> Found {
        Found {
            device_id: id.into(),
            name: "Mac".into(),
            library_hash: library_hash(library),
            addrs,
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn found_devices_are_compared_with_library_and_peers() {
        let (net, lists, announced, stopped) = searching();
        let r = rig_with(Env::Test, net, |_| {});
        r.manager.enable().await.unwrap();
        r.add_peer("dev-b", &"b".repeat(64));
        {
            let a = announced.lock().unwrap();
            assert_eq!(a.len(), 1);
            assert_eq!((a[0].env, &a[0].library_id), ("test", &r.library));
            assert_eq!(a[0].device_id, r.device());
            assert_eq!(a[0].port, r.manager.addr().unwrap().port());
        }
        let nowhere = vec![SocketAddr::from(([127, 0, 0, 1], 1))];
        lists.send_replace(vec![
            found("dev-b", &r.library, nowhere.clone()),
            found("dev-c", "andere", nowhere),
        ]);
        wait("Liste", || r.manager.status().found.len() == 2).await;
        let f = r.manager.status().found;
        assert_eq!((f[0].same_library, f[0].paired), (true, true));
        assert_eq!((f[1].same_library, f[1].paired), (false, false));
        r.manager.suspend().await;
        assert_eq!(stopped.load(SeqCst), 1);
        assert_eq!(r.manager.status().found, []);
    }

    /// Ohne mDNS läuft der Abgleich trotzdem; der Grund steht an eigener Stelle.
    #[tokio::test(flavor = "multi_thread")]
    async fn failed_discovery_keeps_sync_running() {
        let net = Net {
            discover: Some(Arc::new(|_| Err("Port 5353 belegt".into()))),
            ..local()
        };
        let r = rig_with(Env::Dev, net, |_| {});
        r.manager.enable().await.unwrap();
        let s = r.manager.status();
        assert!(s.running && r.listens());
        assert_eq!(s.error, None);
        assert_eq!(s.discovery_error.as_deref(), Some("Port 5353 belegt"));
        r.manager.set_paused(true).await.unwrap();
        assert_eq!(r.manager.status().discovery_error, None);
    }

    /// Endet die Suche von selbst, steht das im Zustand.
    #[tokio::test(flavor = "multi_thread")]
    async fn ended_discovery_is_reported() {
        let (net, lists, ..) = searching();
        let r = rig_with(Env::Dev, net, |_| {});
        r.manager.enable().await.unwrap();
        // Den Empfänger hält auch die Attrappe; geschlossen ist der Kanal ohne Sender.
        drop(lists);
        wait("Hinweis", || r.manager.status().discovery_error.is_some()).await;
        assert!(r.manager.status().running);
    }

    /// Zwei gekoppelte Geräte finden sich, gleichen sich ab und melden, was sich geändert hat.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn paired_devices_connect_when_found() {
        let (net, lists, ..) = searching();
        let (a, b) = (rig_with(Env::Dev, net, |_| {}), rig());
        let library = Value::String(a.library.clone());
        b.save(LIBRARY_ID_SETTING, library);
        a.manager.enable().await.unwrap();
        b.manager.enable().await.unwrap();
        let b_key = b.keys.keys.lock().unwrap()[&a.library].clone();
        let b_fp = Identity::from_pkcs8(&b_key).unwrap().fingerprint();
        a.add_peer(&b.device(), &b_fp);
        b.add_peer(&a.device(), &a.fingerprint());
        let addr = b.manager.addr().unwrap();
        lists.send_replace(vec![found(&b.device(), &a.library, vec![addr])]);
        for r in [&a, &b] {
            wait("verbunden", || r.manager.status().peers[0].connected).await;
        }
        let doc = {
            let mut s = a.store.lock().unwrap();
            s.create_topic(crate::now(), "Europe/Berlin", "Thema")
                .unwrap()
        };
        wait("angekommen", || b.manager.status().documents == 1).await;
        wait("gemeldet", || {
            let events = b.log.events.lock().unwrap();
            events
                .iter()
                .any(|e| matches!(e, SyncEvent::Documents(ids) if ids.contains(&doc.id)))
        })
        .await;
        // Angehalten gilt niemand mehr als verbunden.
        a.manager.suspend().await;
        assert!(!a.manager.status().peers[0].connected);
        wait("getrennt", || !b.manager.status().peers[0].connected).await;
    }

    /// Aus einem Ereignis des Knotens werden die Hinweise für die Oberfläche.
    #[test]
    fn imports_name_everything_that_changed() {
        use weile_core::SyncObject::{Document, Person};
        let e = NodeEvent::Imported {
            documents: vec!["a".into()],
            people: vec![],
            removed: vec![Document("b".into()), Person("p".into())],
            restored_from_trash: vec![Document("a".into())],
            calendars: true,
        };
        assert_eq!(
            translate(e),
            [
                SyncEvent::Documents(vec!["a".into(), "b".into()]),
                SyncEvent::People,
                SyncEvent::Calendars,
                SyncEvent::Status,
            ]
        );
        assert_eq!(translate(NodeEvent::StatusChanged), [SyncEvent::Status]);
        let arrived = NodeEvent::AttachmentArrived { hash: "h".into() };
        assert_eq!(translate(arrived), []);
    }
}
