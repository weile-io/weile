//! Steuert den Knoten von `weile-sync`: ein- und ausschalten, pausieren, neu starten, anhalten.
//!
//! **Nie zwei Knoten, kein verlorener Aufruf.** Jeder Ablauf läuft für sich zu Ende, der Reihe nach
//! ([`Inner::enqueue`]), in einer eigenen Aufgabe: Bricht der Aufrufer ab, bleibt nichts halb fertig.
//! Jeder richtet sich nach dem gespeicherten Wunsch ([`Inner::reconcile`]); was zuletzt gerufen
//! wurde, gilt. Wer anhalten will, wartet nicht auf einen Dialog des Schlüsselbunds: Er unterbricht
//! alle vor ihm. Unterbrechen und Einreihen sind ein Schritt; ein Unterbrochener darf deshalb
//! einfach aufhören, denn hinter ihm steht immer einer, der den Knoten richtet. Jeder andere endet in
//! [`Inner::reconcile`], auch wenn er scheitert: Schon mit dem Einreihen hat er Versuche beendet, die
//! sonst von selbst weitergegangen wären.
//!
//! **Von selbst** versucht es der Manager nur bei belegtem Port noch einmal ([`Inner::retry_port`]), mit
//! dem schon geladenen Schlüssel. Den Schlüsselbund fragt er nie von selbst erneut: Jedes Mal könnte
//! ein Dialog aufgehen.
//!
//! **Sperren.** Reihenfolge: erst die Bibliothek, dann [`Inner::state`]. Keine der beiden wird über
//! ein `await` gehalten. Beim Anhalten des Knotens ist die Bibliothek nie gesperrt; auch ein
//! Aufrufer darf sie dabei nicht halten.
//!
//! **Was allein laufen muss** ([`Manager::exclusive`]): Beitreten, Wieder verbinden, Verlassen und jeder
//! Wechsel der Bibliothek. Solange eins davon läuft, bekommt alles andere sofort „beschäftigt“, statt
//! minutenlang zu warten. Ausgenommen sind Anhalten beim Beenden, Abbrechen und die Antwort auf einen
//! Code; laufende Prüfungen halten nichts auf, sondern enden mit dem Knoten. Die Abläufe dazu stehen
//! in `flows`.
//!
//! **Fehler.** Ein `Err` heißt: Der Wunsch wurde nicht gespeichert. Ist er gespeichert und der Knoten
//! startet nicht (Port belegt, Schlüsselbund gesperrt), steht der Grund in [`SyncStatus::error`] und
//! [`SyncStatus::problem`].

#[cfg(test)]
#[path = "app_tests.rs"]
mod app_tests;
#[cfg(test)]
#[path = "flow_tests.rs"]
mod flow_tests;
mod flows;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError, Weak};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch, Mutex as AsyncMutex, Notify};
use tokio::task::{spawn_blocking, JoinHandle};
use weile_core::sync::device;
use weile_core::{tr, Store, SyncObject};
use weile_sync::{
    Announce, Cancel, CheckReport, Discovery, Found, Identity, JoinPhase, NodeEvent, PeerProblem,
    PeerStatus, Running, SyncError,
};

pub use flows::Before;

use super::dial::{Dialer, EVERY};
use super::failure::{SyncFailure, SyncFailureKind};
use super::keys::{account, create_identity, load_identity, KeyError, KeyStore};
use super::{
    review, Paths, Sink, StartProblem, SyncCheckReport, SyncEvent, SyncFound, SyncNotice,
    SyncPeerView, SyncStatus, MAX_DOCUMENT_EVENTS,
};
use crate::attachments::Source;
use crate::env::Env;
use crate::SharedStore;

const ENABLED_SETTING: &str = "syncEnabled";
const PAUSED_SETTING: &str = "syncPaused";
const PORT_SETTING: &str = "syncPort";
const NAME_SETTING: &str = "syncName";

/// Einstellungen des Abgleichs ändern nur seine eigenen Befehle.
pub fn is_protected(key: &str) -> bool {
    [ENABLED_SETTING, PAUSED_SETTING, PORT_SETTING, NAME_SETTING].contains(&key)
}

/// Höchstdauer von [`Manager::shutdown`]; etwas unter den zugesagten 2 s.
const SHUTDOWN_LIMIT: Duration = Duration::from_millis(1_900);
/// So lange wartet [`Manager::status`] höchstens auf die Bibliothek, dann gilt der letzte Stand.
const STATUS_WAIT: Duration = Duration::from_millis(50);
/// Kleinster Abstand zwischen zwei Blicken in die Bibliothek wegen gefundener Geräte.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// Kleinster Abstand zwischen zwei Meldungen über Eingespieltes.
const CHANGES_EVERY: Duration = Duration::from_secs(1);
/// Waren die Hinweise nicht zu lesen, kommt der nächste Versuch spätestens nach dieser Zeit.
const NOTICES_RETRY: Duration = Duration::from_secs(5);
/// Belegter Port: erste und längste Wartezeit bis zum nächsten Versuch; dazwischen verdoppelt sie sich.
const PORT_RETRY: (Duration, Duration) = (Duration::from_secs(5), Duration::from_secs(60));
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
    /// So lange dauert es, sich in [`Inner::enqueue`] einzureihen.
    gap: Duration,
    /// Belegter Port: erste und längste Wartezeit bis zum nächsten Versuch.
    port_retry: (Duration, Duration),
    /// `weile_sync::Config::poll_ms`
    poll_ms: u64,
    /// Testhaken des Netzkerns, für Knoten und Beitritt.
    hooks: weile_sync::TestHooks,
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
    /// Geteilt mit Prüfungen und Kopplungen, die laufen dürfen, während er angehalten wird.
    run: Arc<Running>,
    /// Damit wurde er gestartet.
    facts: Facts,
    fingerprint: String,
    search: Option<Search>,
    /// Sagt [`forward`], dass der Knoten angehalten ist.
    halted: oneshot::Sender<Reported>,
}

/// Antwort von [`forward`]: Es ist alles gemeldet.
type Reported = oneshot::Sender<()>;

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
    error: Option<StartError>,
    /// Schlüssel für die weiteren Versuche, solange der Port belegt ist.
    waiting: Option<Loaded>,
    discovery_error: Option<String>,
    found: Vec<Found>,
    /// Zuletzt gelesen.
    view: View,
    /// Kopplung, deren Code der Nutzer vergleicht.
    pairing: Option<flows::Asked>,
    /// Laufender Beitritt.
    joining: Option<JoinPhase>,
    /// Bricht den laufenden Beitritt oder das laufende Wiederverbinden ab.
    cancel: Option<Cancel>,
    /// Letzter Prüfbericht je Gegenstelle, bis zum nächsten Wechsel der Bibliothek, und wie ihn die
    /// Oberfläche bekommt.
    reports: HashMap<String, (CheckReport, SyncCheckReport)>,
    /// Gegenstellen, mit denen gerade eine Prüfung von hier aus läuft; je Prüfung ein Eintrag.
    checking: Vec<String>,
}

impl State {
    /// Behält den neueren Bericht.
    fn note_report(&mut self, s: &Store, id: &str, report: CheckReport) {
        let known = self.reports.get(id);
        if known.is_none_or(|(r, _)| r.number < report.number) {
            let view = SyncCheckReport::new(s, &report);
            self.reports.insert(id.to_string(), (report, view));
        }
    }
}

/// Warum der Knoten nicht läuft: Art und Text.
#[derive(Debug, Clone, PartialEq)]
struct StartError {
    problem: StartProblem,
    text: String,
}

impl StartError {
    fn new(problem: StartProblem, text: String) -> Self {
        Self { problem, text }
    }
}

impl From<String> for StartError {
    fn from(text: String) -> Self {
        Self::new(StartProblem::Other, text)
    }
}

impl From<StartError> for SyncFailure {
    fn from(e: StartError) -> Self {
        let kind = match e.problem {
            StartProblem::KeychainUnavailable => SyncFailureKind::KeychainUnavailable,
            StartProblem::KeyMissing => SyncFailureKind::KeyMissing,
            StartProblem::KeyUnusable => SyncFailureKind::KeyUnusable,
            StartProblem::PortInUse => SyncFailureKind::PortInUse,
            StartProblem::NoDeviceId => SyncFailureKind::NoDeviceId,
            StartProblem::NoLibraryId => SyncFailureKind::NoLibraryId,
            StartProblem::Other => SyncFailureKind::Other,
        };
        SyncFailure::new(kind, e.text)
    }
}

impl From<KeyError> for StartError {
    fn from(e: KeyError) -> Self {
        match e {
            KeyError::Unavailable(text) => Self::new(StartProblem::KeychainUnavailable, text),
            KeyError::Unusable => Self::new(
                StartProblem::KeyUnusable,
                tr!(
                    "Der Sync-Schlüssel im Schlüsselbund ist unbrauchbar. Bitte „Neuen Schlüssel erzeugen“ wählen und die Geräte danach mit „Wieder verbinden“ neu koppeln.",
                    "The sync key in the keychain is unusable. Please choose “Create new key” and then pair the devices again with “Reconnect”."
                ),
            ),
        }
    }
}

/// Warum ein Ablauf nicht zu Ende kam.
enum Halt {
    /// Jemand will anhalten; er bestimmt, wie es weitergeht.
    Interrupted,
    Failed(StartError),
}

impl From<Halt> for SyncFailure {
    fn from(halt: Halt) -> Self {
        match halt {
            Halt::Failed(e) => e.into(),
            Halt::Interrupted => SyncFailure::interrupted(),
        }
    }
}

impl<E: Into<StartError>> From<E> for Halt {
    fn from(e: E) -> Self {
        Halt::Failed(e.into())
    }
}

/// Bibliothek und Gerätekennung: Dazu gehört ein Schlüssel.
#[derive(Debug, Clone, PartialEq)]
struct Pair {
    library: String,
    device: String,
}

impl Pair {
    fn of(facts: &Facts) -> Self {
        Self {
            library: facts.library.clone(),
            device: facts.device.clone(),
        }
    }

    /// Ist noch dieselbe Bibliothek offen wie beim Beginn des Ablaufs?
    fn check(&self, s: &Store) -> Result<(), String> {
        let library = s.library_id().map_err(|e| e.to_string())?;
        if library.as_ref() == Some(&self.library) && s.device_id() == self.device {
            return Ok(());
        }
        Err(tr!(
            "Die Bibliothek wurde inzwischen gewechselt. Bitte noch einmal versuchen.",
            "The library was switched in the meantime. Please try again."
        ))
    }
}

/// Ein geladener Schlüssel und wozu er gehört.
struct Loaded {
    pair: Pair,
    identity: Identity,
}

impl Loaded {
    fn new(facts: &Facts, identity: Identity) -> Self {
        Self {
            pair: Pair::of(facts),
            identity,
        }
    }

    fn fits(&self, facts: &Facts) -> bool {
        self.pair == Pair::of(facts)
    }
}

/// Was [`Inner::reconcile`] darf.
#[derive(Default)]
struct With {
    /// Schon geladener Schlüssel.
    loaded: Option<Loaded>,
    /// Ohne Schlüssel zur Hand nicht den Schlüsselbund fragen, sondern alles lassen, wie es ist, auch
    /// den Fehler: Der Versuch kommt von selbst, oder der Ablauf ist gerade gescheitert.
    no_dialog: bool,
    /// Versuch von selbst nach dieser Wartezeit ([`Inner::retry_port`]).
    waited: Option<Duration>,
}

impl With {
    fn after_failure() -> Self {
        Self {
            no_dialog: true,
            ..Self::default()
        }
    }
}

/// Platz eines Ablaufs in der Reihe.
#[derive(Clone, Copy)]
struct Turn {
    number: u64,
    /// Stand von [`Inner::interrupts`] beim Einreihen; ein späterer gilt ihm.
    seen: u64,
}

/// Reihe der Abläufe.
#[derive(Default)]
struct Queue {
    /// Nummer des letzten.
    last: u64,
    /// Schließt, wenn er fertig ist.
    tail: Option<oneshot::Receiver<()>>,
    /// Etwas läuft allein ([`Exclusive`]).
    exclusive: bool,
}

/// Solange es das gibt, läuft nichts anderes, siehe Moduldoku.
pub struct Exclusive {
    manager: Manager,
    /// Der Abgleich ruht und läuft beim Fallenlassen wieder an.
    resting: bool,
}

impl Exclusive {
    /// Hält den Abgleich an, bevor die Bibliothek gewechselt, verschoben oder ersetzt wird; der
    /// Aufrufer hält sie dabei nicht gesperrt. Er läuft wieder an, sobald dieser Wert fällt, auch
    /// nach einem Fehler, und dann mit der Bibliothek, die offen ist. Darauf wartet niemand: Der
    /// Schlüsselbund könnte erst fragen.
    pub async fn rest(&mut self) {
        self.resting = true;
        self.manager.suspend().await;
        self.manager.inner.state().reports.clear();
    }
}

impl Drop for Exclusive {
    fn drop(&mut self) {
        let inner = &self.manager.inner;
        if self.resting && inner.env.sync_available() {
            inner.resume();
        } else if inner.env.sync_available() {
            // Ein Versuch, den belegten Port zu öffnen, kann inzwischen ausgefallen sein.
            inner.enqueue(Entry::Wait, |inner, turn| async move {
                inner.reconcile(turn, With::after_failure()).await;
            });
        }
        inner.queue().exclusive = false;
    }
}

/// Wie sich ein Ablauf einreiht.
enum Entry {
    Wait,
    /// Unterbricht alle vor ihm.
    Interrupt,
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
    queue: Mutex<Queue>,
    /// Ein Zugriff auf den Schlüssel nach dem anderen, auch wenn der Ablauf dazu schon aufgegeben
    /// ist: Sonst könnten zwei zugleich einen Schlüssel anlegen, und der gespeicherte wäre ein
    /// anderer als der benutzte.
    key_gate: Arc<AsyncMutex<()>>,
    /// Zähler, nur unter der Sperre von `queue` geändert: Wer sich vorher eingereiht hat und auf den
    /// Schlüsselbund wartet, gibt auf.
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
            gap: Duration::ZERO,
            port_retry: PORT_RETRY,
            poll_ms: weile_sync::DEFAULT_POLL_MS,
            hooks: Default::default(),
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
        // Gekürzt wie ein selbst gewählter Name: Sonst hieße dieses Gerät hier anders als auf den anderen.
        let host = clean_name(&weile_core::library::hostname());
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
            queue: Mutex::default(),
            key_gate: Arc::default(),
            interrupts: watch::channel(0).0,
            closed: AtomicBool::new(false),
            state: Mutex::new(State {
                active: None,
                suspended: false,
                error: None,
                waiting: None,
                discovery_error: None,
                found: Vec::new(),
                view,
                pairing: None,
                joining: None,
                cancel: None,
                reports: HashMap::new(),
                checking: Vec::new(),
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
        let _ = self.inner.resume().await;
    }

    /// Beginnt etwas, das allein laufen muss, siehe Moduldoku.
    pub fn exclusive(&self) -> Result<Exclusive, SyncFailure> {
        let mut queue = self.inner.queue();
        if queue.exclusive {
            return Err(SyncFailure::busy());
        }
        queue.exclusive = true;
        let inner = self.inner.clone();
        Ok(Exclusive {
            manager: Manager { inner },
            resting: false,
        })
    }

    /// `Err`, solange etwas allein läuft.
    pub fn idle(&self) -> Result<(), SyncFailure> {
        if self.inner.queue().exclusive {
            return Err(SyncFailure::busy());
        }
        Ok(())
    }

    /// Versucht den Start noch einmal, auf Wunsch des Nutzers (Schlüsselbund entsperrt). Anders als
    /// [`Manager::start_if_enabled`] nicht, solange die Bibliothek gewechselt wird. Ist der Abgleich nicht
    /// eingeschaltet, hilft nur [`Manager::enable`].
    pub async fn retry(&self) -> Result<(), SyncFailure> {
        self.available()?;
        let start = |inner: Arc<Inner>, turn| async move {
            inner.reconcile(turn, With::default()).await;
        };
        self.op(Entry::Wait, start).await
    }

    /// Schaltet den Abgleich ein. Ein Schlüssel entsteht dabei nur, wenn der Schlüsselbund sicher
    /// keinen hat und keine Gegenstellen eingetragen sind: Die würden ihn abweisen.
    pub async fn enable(&self) -> Result<(), SyncFailure> {
        self.available()?;
        self.op(Entry::Wait, |inner, turn| async move {
            let done = inner.enable(turn).await;
            if let Err(Halt::Failed(e)) = &done {
                inner.reconcile(turn, With::after_failure()).await;
                let mut state = inner.state();
                // Läuft er trotzdem oder wartet auf den Port, gilt das.
                if state.active.is_none() && state.waiting.is_none() {
                    state.error = Some(e.clone());
                }
            }
            Ok(done?)
        })
        .await?
    }

    /// Neuer Anfang, wenn der Schlüssel fehlt, unbrauchbar ist oder die anderen Geräte ihn entfernt
    /// haben: neuer Schlüssel und neue Gerätekennung (unter der alten ist er drüben schon mit einem
    /// anderen Schlüssel bekannt), alle Gegenstellen vergessen, Abgleich an. Die Notizen bleiben;
    /// danach muss der Nutzer neu koppeln. Bei `Err` ist alles wie vorher, auch der Zustand
    /// (außer es ließ sich nur das Einschalten nicht mehr speichern).
    pub async fn new_key(&self) -> Result<(), SyncFailure> {
        self.available()?;
        self.op(Entry::Wait, |inner, turn| async move {
            Ok(inner.new_key(turn).await?)
        })
        .await?
    }

    /// Pause: kein Lauschen, kein Abgleich; die Kopplungen bleiben.
    pub async fn set_paused(&self, paused: bool) -> Result<(), SyncFailure> {
        self.available()?;
        let entry = if paused {
            Entry::Interrupt
        } else {
            Entry::Wait
        };
        self.change(entry, move |s| {
            s.set_setting(PAUSED_SETTING, &Value::Bool(paused))
        })
        .await
    }

    /// Anderer Port (1024–65535); ein laufender Knoten startet darauf neu.
    pub async fn set_port(&self, port: u16) -> Result<(), SyncFailure> {
        self.available()?;
        crate::agent::validate_port(port)?;
        self.change(Entry::Wait, move |s| {
            s.set_setting(PORT_SETTING, &Value::from(port))
        })
        .await
    }

    /// Anderer Gerätename; ein laufender Knoten startet damit neu.
    pub async fn set_name(&self, name: &str) -> Result<(), SyncFailure> {
        self.available()?;
        let name = clean_name(name);
        if name.is_empty() {
            return Err(tr!("Bitte einen Namen eingeben", "Please enter a name").into());
        }
        self.change(Entry::Wait, move |s| {
            s.set_setting(NAME_SETTING, &Value::String(name))
        })
        .await
    }

    /// Hält Knoten und Suche an, bevor die Bibliothek gewechselt, verschoben oder ersetzt wird. Bis zum
    /// nächsten [`Manager::start_if_enabled`] startet nichts, auch wenn der Nutzer inzwischen etwas
    /// ändert; die Einstellungen bleiben. Der Aufrufer hält die Bibliothek dabei nicht gesperrt.
    pub async fn suspend(&self) {
        if !self.inner.env.sync_available() {
            return;
        }
        let stop = |inner: Arc<Inner>, _| async move {
            inner.state().suspended = true;
            inner.stop().await;
            inner.state().error = None;
        };
        let _ = self.inner.enqueue(Entry::Interrupt, stop).await;
    }

    /// Beim Beenden der App: hält an, wartet darauf höchstens 2 s. Danach startet nichts mehr. Ein
    /// laufender Beitritt wird abgebrochen, wenn das noch geht.
    pub async fn shutdown(&self) {
        self.inner.closed.store(true, Ordering::SeqCst);
        if let Some(cancel) = &self.inner.state().cancel {
            cancel.cancel();
        }
        let stop = |inner: Arc<Inner>, _| async move { inner.stop().await };
        let stop = self.inner.enqueue(Entry::Interrupt, stop);
        let _ = tokio::time::timeout(SHUTDOWN_LIMIT, stop).await;
    }

    /// Zustand für die Oberfläche. Fragt nie den Schlüsselbund und wartet nur kurz auf die
    /// Bibliothek; ist sie länger gesperrt, gilt, was zuletzt darin stand.
    pub fn status(&self) -> SyncStatus {
        let inner = &self.inner;
        let available = inner.env.sync_available();
        let generation = if available { inner.refresh() } else { None };
        let busy = inner.queue().exclusive;
        let state = inner.state();
        let (view, run) = (&state.view, state.active.as_ref().map(|a| &a.run));
        let mut peers = view.peers.clone();
        for p in &mut peers {
            // Der letzte Stand kann von vor dem Anhalten sein.
            p.connected &= run.is_some();
            p.checking = state.checking.contains(&p.device_id);
            p.last_check = state
                .reports
                .get(&p.device_id)
                .map(|(_, view)| view.clone());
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
            error: state.error.as_ref().map(|e| e.text.clone()),
            problem: state.error.as_ref().map(|e| e.problem),
            discovery_error: state.discovery_error.clone(),
            removed_here: view.removed_here,
            rejected_attempts: run.map_or(0, |r| r.rejected_attempts()),
            pairing_until: run.and_then(|r| r.pairing_allowed_until()),
            pairing: state.pairing.as_ref().map(|p| p.view.clone()),
            joining: state.joining.map(Into::into),
            busy,
            generation,
            addresses: match run {
                Some(_) => {
                    super::addresses::own_addresses(state.found.iter().flat_map(|f| &f.addrs))
                }
                None => Vec::new(),
            },
            found: found.collect(),
            open_conflicts: view.open_conflicts,
            open_questions: view.open_questions,
            documents: view.documents,
            peers,
        }
    }

    /// Hier wurde über einen Konflikt oder eine Löschfrage zu `object` entschieden: alle Fenster laden neu, und die
    /// anderen Geräte erfahren es gleich. Die Bibliothek darf dabei nicht gesperrt sein (der Zustand liest sie).
    pub fn decided(&self, object: SyncObject) {
        let inner = &self.inner;
        inner.sink.emit(match object {
            SyncObject::Document(id) => SyncEvent::Documents(vec![id]),
            SyncObject::Person(_) => SyncEvent::People,
        });
        inner.sink.emit(SyncEvent::Status);
        if let Some(active) = &inner.state().active {
            active.run.notify_changed();
        }
    }

    /// Woher eine Datei kommen kann, die hier fehlt, und der Name des anderen Geräts, wenn es nur eines gibt.
    /// `None`: Keins ist gekoppelt, oder es gibt hier keinen Abgleich.
    pub fn file_source(&self, s: &Store) -> Option<(Source, Option<String>)> {
        let inner = &self.inner;
        if !inner.env.sync_available() {
            return None;
        }
        let state = inner.state();
        let Some(active) = &state.active else {
            let (_, device) = file_source(&resting_peers(s).ok()?)?;
            return Some((Source::Nowhere, device));
        };
        let (source, device) = file_source(&active.run.status_of(s).ok()?)?;
        let removed_here = s.peer_removed(&active.fingerprint).ok()?;
        Some((
            if removed_here {
                Source::Nowhere
            } else {
                source
            },
            device,
        ))
    }

    pub fn available(&self) -> Result<(), SyncFailure> {
        if self.inner.env.sync_available() {
            Ok(())
        } else {
            Err(SyncFailure::new(
                SyncFailureKind::NotAvailable,
                tr!(
                    "Sync gibt es in dieser Version noch nicht",
                    "Sync is not available in this version yet"
                ),
            ))
        }
    }

    /// Speichert einen Wunsch und richtet den Knoten danach.
    async fn change(
        &self,
        entry: Entry,
        save: impl FnOnce(&mut Store) -> weile_core::Result<()> + Send + 'static,
    ) -> Result<(), SyncFailure> {
        self.op(entry, |inner, turn| async move {
            let saved = inner
                .with_store(move |s| save(s).map_err(|e| e.to_string()))
                .await;
            inner.reconcile(turn, With::default()).await;
            Ok(saved?)
        })
        .await?
    }

    /// Reiht `f` ein und wartet auf das Ergebnis; `Err`, solange etwas anderes allein läuft.
    async fn op<T, F, Fut>(&self, entry: Entry, f: F) -> Result<T, SyncFailure>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Inner>, Turn) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = T> + Send + 'static,
    {
        let task = {
            // Prüfen und Einreihen sind ein Schritt.
            let mut queue = self.inner.queue();
            if queue.exclusive {
                return Err(SyncFailure::busy());
            }
            self.inner.push(&mut queue, entry, f)
        };
        Ok(task.await.map_err(|e| e.to_string())?)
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

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wie [`Inner::push`], auch während etwas allein läuft.
    fn enqueue<T, F, Fut>(self: &Arc<Self>, entry: Entry, f: F) -> JoinHandle<T>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Inner>, Turn) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = T> + Send + 'static,
    {
        self.push(&mut self.queue(), entry, f)
    }

    /// Führt `f` in einer eigenen Aufgabe aus, sobald alle früheren Abläufe fertig sind, und meldet
    /// danach den Zustand. Unterbrechen, Stand der Unterbrechungen merken und Einreihen sind ein
    /// Schritt: Schöbe sich ein anderer dazwischen, bliebe womöglich ein Unterbrochener als letzter
    /// übrig, und niemand richtete den Knoten.
    fn push<T, F, Fut>(self: &Arc<Self>, queue: &mut Queue, entry: Entry, f: F) -> JoinHandle<T>
    where
        T: Send + 'static,
        F: FnOnce(Arc<Inner>, Turn) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = T> + Send + 'static,
    {
        if matches!(entry, Entry::Interrupt) {
            self.interrupts.send_modify(|n| *n += 1);
        }
        let seen = *self.interrupts.borrow();
        if !self.net.gap.is_zero() {
            std::thread::sleep(self.net.gap);
        }
        queue.last += 1;
        let turn = Turn {
            number: queue.last,
            seen,
        };
        let (done, tail) = oneshot::channel::<()>();
        let before = queue.tail.replace(tail);
        let inner = self.clone();
        tokio::spawn(async move {
            // Fällt mit der Aufgabe, auch wenn `f` abstürzt; dann ist der Nächste dran.
            let done = done;
            if let Some(before) = before {
                let _ = before.await;
            }
            let out = f(inner.clone(), turn).await;
            drop(done);
            inner.sink.emit(SyncEvent::Status);
            out
        })
    }

    /// Siehe [`Manager::start_if_enabled`].
    fn resume(self: &Arc<Self>) -> JoinHandle<()> {
        self.enqueue(Entry::Wait, |inner, turn| async move {
            inner.state().suspended = false;
            inner.reconcile(turn, With::default()).await;
        })
    }

    /// Will seit `turn` jemand anhalten?
    fn interrupted(&self, turn: Turn) -> bool {
        *self.interrupts.borrow() != turn.seen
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
    async fn enable(self: &Arc<Self>, turn: Turn) -> Result<(), Halt> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(Halt::Interrupted);
        }
        let facts = self.facts().await?;
        let runs = self.state().active.as_ref().is_some_and(|a| a.fits(&facts));
        if facts.settings.enabled && runs {
            return Ok(());
        }
        check_ids(&facts)?;
        let waiting = self.state().waiting.take();
        let loaded = match waiting.filter(|l| l.fits(&facts)) {
            Some(loaded) => loaded,
            None => {
                let identity = self.load(&facts, !facts.paired, turn).await?;
                Loaded::new(&facts, identity.ok_or_else(missing_key)?)
            }
        };
        let (pair, first) = (Pair::of(&facts), !facts.settings.enabled);
        self.with_store(move |s| {
            pair.check(s)?;
            // Eine Pause von früher gilt beim Einschalten nicht mehr.
            switch_on(s, first)
        })
        .await?;
        let with = With {
            loaded: Some(loaded),
            ..With::default()
        };
        self.reconcile(turn, with).await;
        Ok(())
    }

    /// Siehe [`Manager::new_key`]. Zuerst steht der neue Schlüssel im Schlüsselbund, unter der neuen
    /// Gerätekennung; er gilt mit dem einen Schritt, in dem die Bibliothek sie bekommt und ihre
    /// Gegenstellen vergisst ([`device::renew`]). Danach ist der alte überflüssig.
    async fn new_key(self: &Arc<Self>, turn: Turn) -> Result<(), Halt> {
        let (old, id) = match self.prepare_key(turn).await {
            Ok(prepared) => prepared,
            Err(e) => {
                self.reconcile(turn, With::after_failure()).await;
                return Err(e);
            }
        };
        // Der Knoten kennt nur die alte Kennung.
        self.stop().await;
        let config_dir = (self.paths)().config_dir;
        let (pair, new) = (old.clone(), id.clone());
        let renewed = self
            .with_store(move |s| {
                pair.check(s)?;
                device::renew(&config_dir, s, &new).map_err(|e| e.to_string())?;
                // Ab hier gilt der neue Schlüssel, auch wenn das Einschalten scheitert.
                Ok(switch_on(s, true))
            })
            .await;
        self.reconcile(turn, With::default()).await;
        let device = if renewed.is_ok() { old.device } else { id };
        let unused = self.drop_key(Pair {
            library: old.library,
            device,
        });
        // Meist ist er sofort weg; auf einen Dialog wartet niemand.
        let mut interrupts = self.interrupts.subscribe();
        tokio::select! {
            _ = unused => {}
            _ = interrupts.wait_for(|n| *n != turn.seen) => {}
        }
        Ok(renewed??)
    }

    /// Löscht den Schlüssel zu `pair` im Hintergrund, nach jedem früheren Zugriff auf den
    /// Schlüsselbund. Gelingt das nicht, bleibt ein Eintrag liegen, den niemand mehr liest.
    fn drop_key(&self, pair: Pair) -> JoinHandle<()> {
        let (keys, gate) = (self.keys.clone(), self.key_gate.clone());
        tokio::spawn(async move {
            let gate = gate.lock_owned().await;
            let _ = spawn_blocking(move || {
                let _gate = gate;
                let _ = keys.delete(&account(&pair.library, &pair.device));
            })
            .await;
        })
    }

    /// Legt den Schlüssel für eine neue Gerätekennung ab. Liefert, wozu der bisherige gehört, und die
    /// neue Kennung.
    async fn prepare_key(&self, turn: Turn) -> Result<(Pair, String), Halt> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(Halt::Interrupted);
        }
        let facts = self.facts().await?;
        check_ids(&facts)?;
        let (pair, id) = (Pair::of(&facts), device::new_id());
        let account = account(&pair.library, &id);
        let interrupts = self.interrupts.subscribe();
        self.with_keys(turn, move |keys| {
            create_identity(keys, &account)?;
            // Niemand wartet mehr darauf.
            if *interrupts.borrow() != turn.seen {
                let _ = keys.delete(&account);
            }
            Ok(())
        })
        .await?;
        Ok((pair, id))
    }

    /// Bringt den Knoten auf den gespeicherten Stand: starten, neu starten oder anhalten.
    async fn reconcile(self: &Arc<Self>, turn: Turn, with: With) {
        if self.interrupted(turn) {
            return;
        }
        let facts = match self.facts().await {
            Ok(facts) => facts,
            Err(e) => {
                self.stop().await;
                self.state().error = Some(e.into());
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
        let waiting = self.state().waiting.take();
        let identity = with
            .loaded
            .or(waiting)
            .filter(|l| l.fits(&facts))
            .map(|l| l.identity);
        if with.no_dialog && keep.is_some() && identity.is_none() {
            return;
        }
        self.stop().await;
        if !with.no_dialog {
            self.state().error = None;
        }
        if keep.is_none() {
            return;
        }
        match self.start(facts, identity, turn, with.waited).await {
            Ok(()) => self.state().error = None,
            Err(Halt::Failed(e)) => self.state().error = Some(e),
            Err(Halt::Interrupted) => {}
        }
    }

    /// Eingeschaltet, aber weder Schlüssel noch Gegenstellen: Die Bibliothek ist unter dieser
    /// Gerätekennung neu (ältere Kopie, Sicherung, anderer Rechner) und brachte die Einstellung nur
    /// mit. Der Abgleich ist hier aus, bis der Nutzer ihn einschaltet.
    async fn switch_off(&self, facts: &Facts) -> Result<(), String> {
        let pair = Pair::of(facts);
        self.with_store(move |s| {
            pair.check(s)?;
            s.set_setting(ENABLED_SETTING, &Value::Bool(false))
                .map_err(|e| e.to_string())
        })
        .await
    }

    /// Der Port war belegt: Nach einer Wartezeit, die sich jedes Mal verdoppelt, noch einmal
    /// versuchen, außer inzwischen gab es irgendeinen anderen Ablauf.
    fn retry_port(self: &Arc<Self>, turn: Turn, waited: Option<Duration>) {
        let (first, longest) = self.net.port_retry;
        let wait = waited.map_or(first, |w| (w * 2).min(longest));
        let inner = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let Some(inner) = inner.upgrade() else {
                return;
            };
            let with = With {
                no_dialog: true,
                waited: Some(wait),
                ..With::default()
            };
            let mut queue = inner.queue();
            if queue.last == turn.number && !queue.exclusive {
                inner.push(&mut queue, Entry::Wait, move |inner, turn| async move {
                    inner.reconcile(turn, with).await;
                });
            }
        });
    }

    /// Startet Knoten und Suche. Nur aus [`Inner::reconcile`], nachdem der alte Knoten steht.
    async fn start(
        self: &Arc<Self>,
        facts: Facts,
        identity: Option<Identity>,
        turn: Turn,
        waited: Option<Duration>,
    ) -> Result<(), Halt> {
        check_ids(&facts)?;
        let identity = match identity {
            Some(identity) => Some(identity),
            None => self.load(&facts, false, turn).await?,
        };
        let identity = match identity {
            Some(identity) => identity,
            None if facts.paired => return Err(missing_key().into()),
            None => return Ok(self.switch_off(&facts).await?),
        };
        // Für weitere Versuche, falls der Port belegt ist: Der Knoten verbraucht den Schlüssel.
        let copy = Identity::from_pkcs8(&identity.to_pkcs8()).map_err(|_| KeyError::Unusable)?;
        let fingerprint = identity.fingerprint();
        let (paths, port) = ((self.paths)(), facts.settings.port);
        let mut config = weile_sync::Config::new(
            self.store.clone(),
            identity,
            facts.settings.name.clone(),
            env!("CARGO_PKG_VERSION").into(),
            SocketAddr::new(self.net.ip, self.net.port.unwrap_or(port)),
            paths.db_dir.clone(),
            // Braucht nur der Beitritt.
            paths.default_backups(),
        );
        let (events, rx) = mpsc::unbounded_channel();
        config.events = Some(events);
        config.poll_ms = self.net.poll_ms;
        config.test = self.net.hooks.clone();
        // Vor dem Start: Was danach dazukommt, ist neu und wird gemeldet.
        let read = |s: &mut Store| review::open_questions(s).map_err(|e| e.to_string());
        let asked = self.with_store(read).await?;
        let run = match weile_sync::start(config).await {
            Ok(run) => Arc::new(run),
            Err(e) => {
                let e = start_error(port, &e);
                if e.problem == StartProblem::PortInUse {
                    self.state().waiting = Some(Loaded::new(&facts, copy));
                    self.retry_port(turn, waited);
                }
                return Err(e.into());
            }
        };
        if self.interrupted(turn) {
            run.stop().await;
            return Err(Halt::Interrupted);
        }
        // Weckt `follow`: Vielleicht ist eine Sitzung zu Ende.
        let nudge = Arc::new(Notify::new());
        let changes = Changes::new(self.store.clone(), asked);
        let (halted, stopped) = oneshot::channel();
        let sink = self.sink.clone();
        tokio::spawn(forward(rx, stopped, changes, sink, nudge.clone()));
        tokio::spawn(flows::ask(Arc::downgrade(self), run.pairing_requests()));
        let announce = Announce {
            device_id: facts.device.clone(),
            name: facts.settings.name.clone(),
            library_id: facts.library.clone(),
            port: run.addr.port(),
            env: match self.env {
                Env::Prod => "prod",
                Env::Test => "test",
                Env::Dev => "dev",
                #[cfg(test)]
                Env::NoSync => "nosync",
            },
        };
        self.state().active = Some(Active {
            run,
            facts,
            fingerprint,
            search: None,
            halted,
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
    /// Wartet auch, bis [`forward`] alles gemeldet hat; das liest die Bibliothek: Der Aufrufer hält sie nicht gesperrt.
    async fn stop(&self) {
        let active = {
            let mut state = self.state();
            state.found.clear();
            state.discovery_error = None;
            state.waiting = None;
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
        // Erst dann darf der nächste Knoten starten: Sonst stellen beide dieselbe Löschfrage.
        let (reported, done) = oneshot::channel();
        if active.halted.send(reported).is_ok() {
            let _ = done.await;
        }
        if let Some(goodbye) = goodbye {
            let _ = goodbye.await;
        }
    }

    /// Schlüssel der Bibliothek aus dem Schlüsselbund, siehe [`load_identity`].
    async fn load(
        &self,
        facts: &Facts,
        create: bool,
        turn: Turn,
    ) -> Result<Option<Identity>, Halt> {
        let account = account(&facts.library, &facts.device);
        self.with_keys(turn, move |keys| load_identity(keys, &account, create))
            .await
    }

    /// Zugriff auf den Schlüsselbund. Er kann beliebig lange dauern (Dialog des Systems); eine
    /// Unterbrechung beendet das Warten, der Zugriff selbst läuft weiter.
    async fn with_keys<T: Send + 'static>(
        &self,
        turn: Turn,
        f: impl FnOnce(&dyn KeyStore) -> Result<T, KeyError> + Send + 'static,
    ) -> Result<T, Halt> {
        let mut interrupts = self.interrupts.subscribe();
        let keys = self.keys.clone();
        let access = async {
            let gate = self.key_gate.clone().lock_owned().await;
            spawn_blocking(move || {
                let _gate = gate;
                f(&*keys)
            })
            .await
        };
        tokio::select! {
            biased;
            _ = interrupts.wait_for(|n| *n != turn.seen) => Err(Halt::Interrupted),
            r = access => Ok(r.map_err(|e| e.to_string())??),
        }
    }

    /// Liest den Teil des Zustands aus der Bibliothek neu, wenn sie bald frei ist. Gelang das, kommt
    /// zurück, welche offen ist ([`Store::generation`]); sonst gilt der alte Stand weiter.
    fn refresh(&self) -> Option<u64> {
        let until = Instant::now() + STATUS_WAIT;
        let store = loop {
            match self.store.try_lock() {
                Ok(store) => break store,
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return None,
            }
        };
        let mut state = self.state();
        let view = self.read_view(&store, state.active.as_ref());
        let fresh = view.map(|view| state.view = view).is_ok();
        if let Some(run) = state.active.as_ref().map(|a| a.run.clone()) {
            let ids: Vec<String> = state
                .view
                .peers
                .iter()
                .map(|p| p.device_id.clone())
                .collect();
            for id in ids {
                if let Some(report) = run.last_report(&id) {
                    state.note_report(&store, &id, report);
                }
            }
        }
        fresh.then(|| store.generation())
    }

    fn read_view(&self, s: &Store, active: Option<&Active>) -> weile_sync::Result<View> {
        let (peers, removed_here) = match active {
            Some(a) => (a.run.status_of(s)?, s.peer_removed(&a.fingerprint)?),
            None => (resting_peers(s)?, false),
        };
        let (open_conflicts, open_questions) = match peers.first() {
            Some(p) => (p.open_conflicts, p.open_questions),
            None => (s.open_conflict_count()?, s.purge_questions()?.len()),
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

/// Siehe [`Manager::file_source`].
fn file_source(peers: &[PeerStatus]) -> Option<(Source, Option<String>)> {
    let coming = |p: &PeerStatus| {
        let gone = matches!(p.problem, None | Some(PeerProblem::Unreachable));
        !p.connected && p.paused.is_none() && gone
    };
    let source = if peers.iter().any(|p| p.connected && p.fetching_files) {
        Source::Loading
    } else if peers.iter().any(coming) {
        Source::Away
    } else {
        Source::Nowhere
    };
    let device = match peers {
        [] => return None,
        [only] => Some(only.name.trim().to_string()).filter(|n| !n.is_empty()),
        _ => None,
    };
    Some((source, device))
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
    let (open_conflicts, open_questions) = (s.open_conflict_count()?, s.purge_questions()?.len());
    let status = |p: weile_core::SyncPeer| PeerStatus {
        device_id: p.device_id,
        name: p.name,
        connected: false,
        sending_files: false,
        fetching_files: false,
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

/// Merkt sich, dass der Abgleich eingeschaltet ist, mit `resume` auch nicht pausiert.
fn switch_on(s: &mut Store, resume: bool) -> Result<(), String> {
    if resume {
        s.set_setting(PAUSED_SETTING, &Value::Bool(false))
            .map_err(|e| e.to_string())?;
    }
    s.set_setting(ENABLED_SETTING, &Value::Bool(true))
        .map_err(|e| e.to_string())
}

/// Ohne die Kennungen von Gerät und Bibliothek geht nichts.
fn check_ids(facts: &Facts) -> Result<(), StartError> {
    if facts.device.is_empty() {
        return Err(StartError::new(
            StartProblem::NoDeviceId,
            tr!(
                "Dieses Gerät hat keine Kennung, weil die Datei device.json im Einstellungsordner von Weile nicht zu lesen oder zu schreiben ist. Ohne sie ist kein Sync möglich. Bitte die Zugriffsrechte prüfen und Weile neu starten.",
                "This device has no ID because the file device.json in Weile's settings folder cannot be read or written. Sync is not possible without it. Please check the access rights and restart Weile."
            ),
        ));
    }
    if facts.library.is_empty() {
        return Err(StartError::new(
            StartProblem::NoLibraryId,
            tr!(
                "Diese Bibliothek hat keine Kennung, ohne sie ist kein Sync möglich. Sie bekommt beim Öffnen eine: Bitte Weile neu starten.",
                "This library has no ID, sync is not possible without it. It gets one when it is opened: please restart Weile."
            ),
        ));
    }
    Ok(())
}

/// Der Schlüssel fehlt, obwohl Gegenstellen eingetragen sind.
fn missing_key() -> StartError {
    StartError::new(
        StartProblem::KeyMissing,
        tr!(
            "Der Sync-Schlüssel dieses Geräts fehlt im Schlüsselbund, die gekoppelten Geräte erkennen es nicht mehr. Bitte „Neuen Schlüssel erzeugen“ wählen und die Geräte danach mit „Wieder verbinden“ neu koppeln.",
            "This device's sync key is missing from the keychain, the paired devices no longer recognise it. Please choose “Create new key” and then pair the devices again with “Reconnect”."
        ),
    )
}

fn start_error(port: u16, e: &SyncError) -> StartError {
    use std::io::ErrorKind::{AddrInUse, PermissionDenied};
    match e {
        // „Zugriff verweigert“ meldet Windows, wenn ein Programm den Port allein benutzt oder das System
        // ihn reserviert hat.
        SyncError::Io(e) if matches!(e.kind(), AddrInUse | PermissionDenied) => StartError::new(
            StartProblem::PortInUse,
            tr!(
                "Port {port} ist belegt oder vom System gesperrt. Weile versucht es weiter; hilft das nicht, bitte einen anderen Port wählen.",
                "Port {port} is in use or blocked by the system. Weile keeps trying; if that does not help, please choose another port."
            ),
        ),
        e => StartError::from(tr!(
            "Sync konnte auf Port {port} nicht starten: {e}",
            "Sync could not start on port {port}: {e}"
        )),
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

/// Reicht die Ereignisse des Knotens weiter; endet mit ihm. Eingespieltes wird gesammelt: das Erste
/// sofort, Weiteres höchstens alle [`CHANGES_EVERY`], das Letzte immer noch. Sonst lüde die Oberfläche
/// beim Aufholen nach jedem Paket ihre Listen neu.
///
/// Nach dem Anhalten kann der Knoten noch gehalten werden, etwa von einer Prüfung. Über `halted` kommt der Rest dann
/// sofort; Hinweise gibt danach nur noch der nächste.
async fn forward(
    mut events: mpsc::UnboundedReceiver<NodeEvent>,
    mut halted: oneshot::Receiver<Reported>,
    mut changes: Changes,
    sink: Arc<dyn Sink>,
    nudge: Arc<Notify>,
) {
    let mut next = tokio::time::Instant::now();
    let mut running = true;
    loop {
        let due = if changes.new.is_empty() {
            changes.retry
        } else {
            Some(next)
        };
        let event = tokio::select! {
            e = events.recv() => e,
            reported = &mut halted, if running => {
                running = false;
                if let Ok(reported) = reported {
                    while let Ok(e) = events.try_recv() {
                        changes.new.add(e);
                    }
                    changes.emit(&*sink).await;
                    changes.retry = None;
                    changes.read = |_, _, _| Ok(Vec::new());
                    let _ = reported.send(());
                }
                continue;
            }
            _ = tokio::time::sleep_until(due.unwrap_or(next)), if due.is_some() => {
                changes.emit(&*sink).await;
                next = tokio::time::Instant::now() + CHANGES_EVERY;
                continue;
            }
        };
        match event {
            None => return changes.emit(&*sink).await,
            Some(NodeEvent::StatusChanged) => sink.emit(SyncEvent::Status),
            Some(e) => changes.new.add(e),
        }
        nudge.notify_one();
    }
}

/// Eingespieltes, das die Oberfläche noch nicht weiß.
struct Changes {
    store: SharedStore,
    /// Löschungen, nach denen schon gefragt ist (`review::notices`).
    asked: BTreeSet<String>,
    /// Aus dem Papierkorb geholt und noch nicht gemeldet.
    restored: Vec<SyncObject>,
    /// Das Lesen der Hinweise scheiterte: Dann wird es noch einmal versucht.
    retry: Option<tokio::time::Instant>,
    /// [`review::notices`]
    read: ReadNotices,
    new: Imports,
}

type ReadNotices =
    fn(&Store, &[SyncObject], &mut BTreeSet<String>) -> weile_core::Result<Vec<SyncNotice>>;

#[derive(Default)]
struct Imports {
    documents: Vec<String>,
    restored: Vec<SyncObject>,
    attachments: BTreeSet<String>,
    people: bool,
    calendars: bool,
    settings: bool,
    /// Mehr als Einstellungen: Auch Konflikte, Löschabfragen und die Zahl der Dokumente können sich geändert haben.
    any: bool,
}

impl Imports {
    fn is_empty(&self) -> bool {
        !self.any && !self.settings && self.attachments.is_empty()
    }

    fn add(&mut self, e: NodeEvent) {
        let (documents, people, removed, restored_from_trash, calendars, settings) = match e {
            NodeEvent::Imported {
                documents,
                people,
                removed,
                restored_from_trash,
                calendars,
                settings,
            } => (
                documents,
                people,
                removed,
                restored_from_trash,
                calendars,
                settings,
            ),
            NodeEvent::AttachmentArrived { hash } => {
                self.attachments.insert(hash);
                return;
            }
            NodeEvent::StatusChanged => return,
        };
        self.settings |= settings;
        self.any |= calendars
            || !documents.is_empty()
            || !people.is_empty()
            || !removed.is_empty()
            || !restored_from_trash.is_empty();
        self.calendars |= calendars;
        self.people |= !people.is_empty();
        for o in &restored_from_trash {
            if !self.restored.contains(o) {
                self.restored.push(o.clone());
            }
        }
        let objects = removed.into_iter().chain(restored_from_trash);
        let documents = documents.into_iter().map(SyncObject::Document);
        for o in documents.chain(objects) {
            match o {
                SyncObject::Document(id) if self.documents.contains(&id) => {}
                // Mehr werden ohnehin nicht einzeln gemeldet.
                SyncObject::Document(_) if self.documents.len() > MAX_DOCUMENT_EVENTS => {}
                SyncObject::Document(id) => self.documents.push(id),
                SyncObject::Person(_) => self.people = true,
            }
        }
    }
}

impl Changes {
    fn new(store: SharedStore, asked: BTreeSet<String>) -> Self {
        Self {
            store,
            asked,
            restored: Vec::new(),
            retry: None,
            read: review::notices,
            new: Imports::default(),
        }
    }

    async fn emit(&mut self, sink: &dyn Sink) {
        let new = std::mem::take(&mut self.new);
        if !new.documents.is_empty() {
            sink.emit(SyncEvent::Documents(new.documents));
        }
        if new.people {
            sink.emit(SyncEvent::People);
        }
        if new.calendars {
            sink.emit(SyncEvent::Calendars);
        }
        if new.settings {
            sink.emit(SyncEvent::Settings);
        }
        for hash in new.attachments {
            sink.emit(SyncEvent::AttachmentArrived(hash));
        }
        if new.any {
            sink.emit(SyncEvent::Status);
        }
        for o in new.restored {
            if !self.restored.contains(&o) {
                self.restored.push(o);
            }
        }
        if new.any || self.retry.is_some() {
            for notice in self.notices().await {
                sink.emit(SyncEvent::Notice(notice));
            }
        }
    }

    /// Liest neben dem Knoten her; auf die Bibliothek wartet nur diese Aufgabe. Scheitert es, bleibt alles zu melden.
    async fn notices(&mut self) -> Vec<SyncNotice> {
        let (store, read) = (self.store.clone(), self.read);
        let (restored, mut asked) = (self.restored.clone(), self.asked.clone());
        let read = spawn_blocking(move || {
            let s = store
                .lock()
                .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))?;
            let found = read(&s, &restored, &mut asked).map_err(|e| e.to_string())?;
            Ok::<_, String>((found, asked))
        });
        match read.await.unwrap_or_else(|e| Err(e.to_string())) {
            Ok((found, asked)) => {
                self.asked = asked;
                self.restored.clear();
                self.retry = None;
                found
            }
            Err(e) => {
                eprintln!("Hinweise zum Abgleich nicht gelesen: {e}");
                self.retry = Some(tokio::time::Instant::now() + NOTICES_RETRY);
                Vec::new()
            }
        }
    }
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
    use weile_core::{Error, SyncPeer, LIBRARY_ID_SETTING};
    use weile_sync::library_hash;

    use super::super::keys::MemoryKeys;
    use super::super::SyncPeerProblem;
    use super::*;

    pub const LIMIT: Duration = Duration::from_secs(30);

    /// Merkt sich die Ereignisse und liest wie die Oberfläche bei jedem den Zustand.
    #[derive(Default)]
    pub struct Log {
        pub events: Mutex<Vec<SyncEvent>>,
        pub errors: Mutex<Vec<String>>,
        manager: Mutex<Weak<Manager>>,
        /// Was die App um einen Beitritt herum zu tun bekam.
        pub services: Mutex<Vec<String>>,
        /// Läuft am Ende von [`Sink::join_begins`].
        pub on_begin: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        /// Damit scheitert [`Sink::join_begins`].
        pub refuse: Mutex<Option<String>>,
    }

    impl Sink for Log {
        fn emit(&self, e: SyncEvent) {
            let manager = self.manager.lock().unwrap().upgrade();
            if let Some(e) = manager.and_then(|m| m.status().error) {
                self.errors.lock().unwrap().push(e);
            }
            self.events.lock().unwrap().push(e);
        }

        fn join_begins(&self) -> Result<(), String> {
            if let Some(e) = self.refuse.lock().unwrap().clone() {
                return Err(e);
            }
            self.services.lock().unwrap().push("ruht".into());
            if let Some(f) = self.on_begin.lock().unwrap().take() {
                f();
            }
            Ok(())
        }

        fn join_ended(&self, replaced: bool) {
            let text = if replaced { "neu" } else { "wie vorher" };
            self.services.lock().unwrap().push(text.into());
        }

        fn library_unavailable(&self, reason: &str) {
            let text = format!("weg: {reason}");
            self.services.lock().unwrap().push(text);
        }
    }

    pub struct Dir(pub PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub struct Rig {
        pub manager: Arc<Manager>,
        pub store: SharedStore,
        pub keys: Arc<MemoryKeys>,
        pub log: Arc<Log>,
        /// Kennung der Bibliothek vom Anfang.
        pub library: String,
        /// Damit stürzt der nächste Ablauf ab, der nach den Ordnern fragt.
        pub bad_paths: Arc<AtomicBool>,
        dir: Dir,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            // Sonst wartete die Laufzeit nach einem gescheiterten Test auf den Schlüsselbund.
            self.keys.hold.store(false, SeqCst);
        }
    }

    impl Rig {
        pub fn dir(&self) -> &Path {
            &self.dir.0
        }

        pub fn save(&self, key: &str, value: Value) {
            self.store.lock().unwrap().set_setting(key, &value).unwrap();
        }

        pub fn saved(&self, key: &str) -> Option<Value> {
            self.store.lock().unwrap().get_setting(key).unwrap()
        }

        fn key(&self) -> Option<Vec<u8>> {
            let account = account(&self.library, &self.device());
            let keys = self.keys.keys.lock().unwrap();
            keys.get(&account).cloned()
        }

        fn fingerprint(&self) -> String {
            let key = self.key().unwrap();
            Identity::from_pkcs8(&key).unwrap().fingerprint()
        }

        pub fn device(&self) -> String {
            self.store.lock().unwrap().device_id().to_string()
        }

        pub fn add_peer(&self, device_id: &str, fingerprint: &str) {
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
        pub fn listens(&self) -> bool {
            let addr = self.manager.addr();
            addr.is_some_and(|a| std::net::TcpStream::connect(a).is_ok())
        }
    }

    /// Wie in der App, aber nur auf `127.0.0.1`, ohne mDNS und mit einem Port vom System.
    pub fn local() -> Net {
        Net {
            ip: Ipv4Addr::LOCALHOST.into(),
            port: Some(0),
            discover: None,
            gap: Duration::ZERO,
            port_retry: PORT_RETRY,
            poll_ms: weile_sync::DEFAULT_POLL_MS,
            hooks: Default::default(),
        }
    }

    pub fn open(dir: &Path) -> Store {
        let lib = dir.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        let opened = device::open_library_store(&lib, &lib.join("backups"), &dir.join("cfg"), 0);
        opened
            .unwrap()
            .0
            .with_attachments_dir(lib.join("attachments"))
    }

    pub fn rig_with(env: Env, net: Net, prepare: impl FnOnce(&Path)) -> Rig {
        let dir = std::env::temp_dir().join(format!("weile-manager-{}", device::new_id()));
        prepare(&dir);
        let store = open(&dir);
        let library = store.library_id().unwrap().unwrap_or_default();
        let store = Arc::new(Mutex::new(store));
        let (keys, log) = (Arc::new(MemoryKeys::default()), Arc::new(Log::default()));
        let root = dir.clone();
        let bad_paths = Arc::new(AtomicBool::new(false));
        let bad = bad_paths.clone();
        let paths = move || {
            assert!(!bad.swap(false, SeqCst), "Testhaken");
            Paths {
                db_dir: root.join("lib"),
                config_dir: root.join("cfg"),
            }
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
            bad_paths,
            dir: Dir(dir),
        }
    }

    pub fn rig() -> Rig {
        rig_with(Env::Dev, local(), |_| {})
    }

    /// Port, den das System nicht von selbst vergibt. Jeder Testlauf nimmt sich einen eigenen Bereich
    /// von 500, belegt durch einen Port, den er bis zum Ende hält: Gleichzeitige Läufe kommen sich so
    /// nicht in die Quere. Er reicht für alle Tests, ohne von vorn zu beginnen: Sonst bekäme ein Test den
    /// Port, den ein anderer gerade frei macht.
    pub fn free_port() -> u16 {
        static RANGE: std::sync::OnceLock<(std::net::TcpListener, u16)> =
            std::sync::OnceLock::new();
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let bind = |port| std::net::TcpListener::bind(("127.0.0.1", port));
        let (_, first) = RANGE.get_or_init(|| {
            let mut ranges = (20_000..30_000).step_by(500);
            ranges.find_map(|p| Some((bind(p).ok()?, p))).unwrap()
        });
        loop {
            let port = first + 1 + (NEXT.fetch_add(1, SeqCst) % 499) as u16;
            if bind(port).is_ok() {
                return port;
            }
        }
    }

    pub async fn wait(what: &str, cond: impl FnMut() -> bool) {
        wait_or(what, cond, || ()).await;
    }

    /// Wie [`wait`]; wird es nicht wahr, steht `state` in der Meldung.
    pub async fn wait_or<T: std::fmt::Debug>(
        what: &str,
        mut cond: impl FnMut() -> bool,
        state: impl Fn() -> T,
    ) {
        let start = Instant::now();
        while !cond() {
            assert!(
                start.elapsed() < LIMIT,
                "Zeitlimit: {what}, Stand: {:?}",
                state()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// `f` ist in der (reichlichen) Zeit fertig.
    pub async fn ends<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(LIMIT, f).await.expect("hängt")
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn off_by_default_nothing_listens() {
        let r = rig();
        r.manager.start_if_enabled().await;
        let s = r.manager.status();
        assert!(s.available && !s.enabled && !s.paused && !s.running);
        assert_eq!((s.port, s.default_port), (47_333, 47_333));
        assert_eq!(s.name, clean_name(&weile_core::library::hostname()));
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
        assert_eq!(e.message, "Schlüsselbund gesperrt");
        assert_eq!(e.kind, SyncFailureKind::KeychainUnavailable);
        let s = r.manager.status();
        assert!(!s.enabled && !s.running);
        assert_eq!(s.error, Some(e.message));
        assert_eq!(s.problem, Some(StartProblem::KeychainUnavailable));
        // Eingeschaltet und beim nächsten Start gesperrt.
        r.save(ENABLED_SETTING, Value::Bool(true));
        r.manager.start_if_enabled().await;
        let s = r.manager.status();
        assert!(s.enabled && !s.running);
        assert_eq!(s.error.as_deref(), Some("Schlüsselbund gesperrt"));
        assert_eq!(r.keys.saves.load(SeqCst), 0);
        // Entsperrt: Den Schlüsselbund fragt Weile nie von selbst noch einmal, erst auf Wunsch.
        *r.keys.error.lock().unwrap() = None;
        let asked = r.keys.loads.load(SeqCst);
        create_identity(&*r.keys, &account(&r.library, &r.device())).unwrap();
        r.manager.retry().await.unwrap();
        assert!(r.keys.loads.load(SeqCst) > asked);
        assert!(r.listens());
        let s = r.manager.status();
        assert_eq!((s.error, s.problem), (None, None));
    }

    /// Der Start erzeugt nie einen Schlüssel, auch wenn keiner da ist.
    #[tokio::test(flavor = "multi_thread")]
    async fn missing_key_is_reported_at_start() {
        let r = rig();
        r.save(ENABLED_SETTING, Value::Bool(true));
        r.add_peer("dev-b", &"b".repeat(64));
        r.manager.start_if_enabled().await;
        let paired = r.manager.status().error.unwrap();
        assert_eq!(r.manager.status().problem, Some(StartProblem::KeyMissing));
        assert!(
            paired.contains("Wieder verbinden") || paired.contains("Reconnect"),
            "{paired}"
        );
        // Auch Einschalten legt dann keinen an: Die anderen wiesen dieses Gerät still ab.
        let e = r.manager.enable().await.unwrap_err();
        assert_eq!((e.kind, e.message), (SyncFailureKind::KeyMissing, paired));
        assert_eq!(r.manager.status().problem, Some(StartProblem::KeyMissing));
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
        assert_eq!(s.problem, Some(StartProblem::PortInUse));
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
        // Kein Port vom System: Den könnte nach der Pause schon ein anderer Test haben.
        let net = Net {
            port: None,
            ..local()
        };
        let r = rig_with(Env::Dev, net, |_| {});
        r.save(PORT_SETTING, Value::from(free_port()));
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

    /// Auch die normale App: Es gibt den Abgleich, aber ohne Einschalten lauscht nichts.
    #[tokio::test(flavor = "multi_thread")]
    async fn prod_has_sync_but_off() {
        let r = rig_with(Env::Prod, local(), |_| {});
        r.manager.start_if_enabled().await;
        let s = r.manager.status();
        assert!(s.available && !s.enabled && !s.running);
        assert_eq!(s.default_port, 47_331);
        assert!(r.manager.addr().is_none());
        assert_eq!(r.keys.loads.load(SeqCst), 0);
        r.manager.enable().await.unwrap();
        assert!(r.listens() && r.manager.status().running);
        r.manager.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn without_sync_nothing_is_available() {
        let r = rig_with(Env::NoSync, local(), |_| {});
        r.save(ENABLED_SETTING, Value::Bool(true));
        r.manager.start_if_enabled().await;
        assert!(r.manager.enable().await.is_err());
        assert!(r.manager.set_paused(true).await.is_err());
        assert!(r.manager.set_port(50_000).await.is_err());
        assert!(r.manager.set_name("X").await.is_err());
        assert!(r.manager.new_key().await.is_err());
        assert!(r.manager.retry().await.is_err());
        let s = r.manager.status();
        assert!(!s.available && !s.enabled && !s.running);
        r.add_peer("dev-b", &"b".repeat(64));
        let missing = r.manager.file_source(&r.store.lock().unwrap());
        assert_eq!(missing, None, "kein Wort vom Abgleich");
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
            "problem",
            "discoveryError",
            "removedHere",
            "rejectedAttempts",
            "pairingUntil",
            "pairing",
            "joining",
            "busy",
            "generation",
            "addresses",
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

    /// Wird der belegte Port frei, läuft der Abgleich ohne Zutun, ohne den Schlüsselbund noch einmal
    /// zu fragen.
    #[tokio::test(flavor = "multi_thread")]
    async fn busy_port_is_retried_until_free() {
        let net = Net {
            port: None,
            port_retry: (Duration::from_millis(5), Duration::from_millis(20)),
            ..local()
        };
        let r = rig_with(Env::Dev, net, |_| {});
        let port = free_port();
        let other = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        r.save(PORT_SETTING, Value::from(port));
        r.manager.enable().await.unwrap();
        let (asked, tries) = (
            r.keys.loads.load(SeqCst),
            r.log.errors.lock().unwrap().len(),
        );
        wait("mehrere Versuche", || {
            r.log.errors.lock().unwrap().len() > tries + 5
        })
        .await;
        assert_eq!(r.manager.status().problem, Some(StartProblem::PortInUse));
        drop(other);
        wait("läuft", || r.manager.status().running).await;
        let s = r.manager.status();
        assert_eq!((s.error, s.problem), (None, None));
        assert_eq!(r.keys.loads.load(SeqCst), asked);
    }

    /// Jeder andere Ablauf beendet die Versuche.
    #[tokio::test(flavor = "multi_thread")]
    async fn any_other_call_ends_the_retries() {
        let net = Net {
            port: None,
            port_retry: (Duration::from_millis(5), Duration::from_millis(5)),
            ..local()
        };
        let r = rig_with(Env::Dev, net, |_| {});
        let port = free_port();
        let other = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        r.save(PORT_SETTING, Value::from(port));
        r.manager.enable().await.unwrap();
        r.manager.suspend().await;
        drop(other);
        let events = r.log.events.lock().unwrap().len();
        // Gelegenheit für einen Versuch, der nicht mehr kommen darf.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(r.log.events.lock().unwrap().len(), events);
        assert!(!r.manager.status().running);
        r.manager.start_if_enabled().await;
        assert!(r.listens());
    }

    fn state_of(r: &Rig) -> (String, usize, Option<Vec<u8>>) {
        let peers = r.store.lock().unwrap().sync_peers().unwrap().len();
        (r.device(), peers, r.key())
    }

    /// Ausweg, wenn der Schlüssel fehlt, unbrauchbar ist oder die anderen ihn entfernt haben: neuer
    /// Schlüssel, neue Gerätekennung, keine Gegenstellen. Die Notizen bleiben.
    #[tokio::test(flavor = "multi_thread")]
    async fn new_key_makes_a_new_device() {
        for old in [None, Some(b"GEHEIM".to_vec())] {
            let r = rig();
            let doc = {
                let mut s = r.store.lock().unwrap();
                s.create_topic(crate::now(), "Europe/Berlin", "Bleibt")
                    .unwrap()
            };
            r.add_peer("dev-b", &"b".repeat(64));
            r.save(ENABLED_SETTING, Value::Bool(true));
            if let Some(old) = &old {
                let account = account(&r.library, &r.device());
                r.keys.save(&account, old).unwrap();
            }
            r.manager.start_if_enabled().await;
            let expected = match old {
                None => StartProblem::KeyMissing,
                Some(_) => StartProblem::KeyUnusable,
            };
            assert_eq!(r.manager.status().problem, Some(expected));
            let before = state_of(&r);
            // Schlüsselbund speichert nicht: alles beim Alten.
            *r.keys.save_error.lock().unwrap() = Some("voll".into());
            assert!(r
                .manager
                .new_key()
                .await
                .unwrap_err()
                .message
                .contains("voll"));
            assert_eq!(state_of(&r), before);
            assert_eq!(r.manager.status().problem, Some(expected));
            // Ebenso, wenn `device.json` nicht zu schreiben ist; der Schlüssel dazu verschwindet.
            *r.keys.save_error.lock().unwrap() = None;
            let tmp = r.dir().join("cfg/device.json.tmp");
            std::fs::create_dir(&tmp).unwrap();
            assert!(r.manager.new_key().await.is_err());
            std::fs::remove_dir(&tmp).unwrap();
            assert_eq!(state_of(&r), before);
            assert_eq!(r.manager.status().problem, Some(expected));
            assert_eq!(r.keys.keys.lock().unwrap().len(), old.iter().len());

            r.manager.new_key().await.unwrap();
            assert!(r.listens());
            let (device, peers, key) = state_of(&r);
            assert_ne!(device, before.0);
            assert_eq!(peers, 0);
            assert!(Identity::from_pkcs8(&key.unwrap()).is_ok());
            assert_eq!(
                r.keys.keys.lock().unwrap().len(),
                1,
                "Rest im Schlüsselbund"
            );
            assert!(r.store.lock().unwrap().get_document(&doc.id).is_ok());
            // Nach einem Neustart gilt beides weiter.
            let (id, fp) = (r.device(), r.fingerprint());
            r.manager.suspend().await;
            r.manager.start_if_enabled().await;
            assert_eq!((r.device(), r.fingerprint()), (id, fp));
        }
    }

    /// Haben die anderen dieses Gerät entfernt, kommt keine fehlende Datei mehr.
    #[tokio::test(flavor = "multi_thread")]
    async fn no_file_comes_to_a_removed_device() {
        let r = rig();
        r.manager.enable().await.unwrap();
        r.add_peer("dev-c", &"c".repeat(64));
        let source = || r.manager.file_source(&r.store.lock().unwrap()).unwrap().0;
        assert_eq!(source(), Source::Away);
        r.add_peer("ich", &r.fingerprint());
        let removed = |s: &mut Store| s.remove_paired_peer("ich", crate::now());
        removed(&mut r.store.lock().unwrap()).unwrap();
        assert!(r.manager.status().removed_here);
        assert_eq!(source(), Source::Nowhere);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn new_key_after_removal_by_the_others() {
        let r = rig();
        r.manager.enable().await.unwrap();
        let (old_id, old_fp) = (r.device(), r.fingerprint());
        r.add_peer("ich", &old_fp);
        r.store
            .lock()
            .unwrap()
            .remove_paired_peer("ich", crate::now())
            .unwrap();
        r.add_peer("dev-c", &"c".repeat(64));
        assert!(r.manager.status().removed_here);
        r.manager.new_key().await.unwrap();
        let s = r.manager.status();
        assert!(s.running && !s.removed_here && s.peers.is_empty());
        assert!(r.device() != old_id && r.fingerprint() != old_fp);
        assert_eq!(r.key().map(|_| ()), Some(()));
    }

    /// Eine Kopie bringt „eingeschaltet“ mit, aber weder Schlüssel noch Gegenstellen: Der Abgleich ist
    /// dort still aus.
    #[tokio::test(flavor = "multi_thread")]
    async fn enabled_without_key_and_peers_is_quietly_off() {
        let r = rig();
        r.save(ENABLED_SETTING, Value::Bool(true));
        r.manager.start_if_enabled().await;
        let s = r.manager.status();
        assert!(!s.enabled && !s.running);
        assert_eq!((s.error, s.problem), (None, None));
        assert_eq!(r.saved(ENABLED_SETTING), Some(Value::Bool(false)));
        assert_eq!(r.keys.saves.load(SeqCst), 0);
        r.manager.enable().await.unwrap();
        assert!(r.listens());
    }

    /// Zwei Kopien einer Bibliothek auf einem Rechner: Was die eine mit ihrem Schlüssel macht, geht die
    /// andere nichts an.
    #[tokio::test(flavor = "multi_thread")]
    async fn copies_of_a_library_have_their_own_keys() {
        let r = rig();
        r.manager.enable().await.unwrap();
        r.add_peer("dev-b", &"b".repeat(64));
        let (lib, copy, cfg) = (
            r.dir().join("lib"),
            r.dir().join("kopie"),
            r.dir().join("cfg"),
        );
        r.store.lock().unwrap().copy_library(&lib, &copy).unwrap();
        r.store
            .lock()
            .unwrap()
            .create_topic(crate::now(), "Europe/Berlin", "Später")
            .unwrap();
        let original = (state_of(&r), r.fingerprint());

        let switch = async |dir: &Path| {
            r.manager.suspend().await;
            {
                let mut open = r.store.lock().unwrap();
                device::record(&cfg, &open).unwrap();
                *open = device::open_library_store(dir, &dir.join("backups"), &cfg, 0)
                    .unwrap()
                    .0;
            }
            r.manager.start_if_enabled().await;
        };
        for step in 0..4 {
            switch(&copy).await;
            assert_ne!(r.device(), original.0 .0);
            assert_eq!(r.manager.status().error, None, "Schritt {step}");
            match step {
                0 => assert!(!r.manager.status().enabled),
                1 => r.manager.enable().await.unwrap(),
                2 => r.manager.new_key().await.unwrap(),
                _ => {
                    r.manager.suspend().await;
                    r.keys.delete(&account(&r.library, &r.device())).unwrap();
                }
            }
            if step == 1 || step == 2 {
                assert!(r.listens());
                assert_ne!(r.fingerprint(), original.1);
            }
            switch(&lib).await;
            assert_eq!((state_of(&r), r.fingerprint()), original, "Schritt {step}");
            assert!(r.listens());
            let s = r.manager.status();
            assert!(s.running && !s.removed_here && s.peers.len() == 1);
        }
        // Es bleibt nur der des Originals.
        assert_eq!(r.keys.keys.lock().unwrap().len(), 1);
    }

    /// Scheitert ein Ablauf vorzeitig, geht es mit dem belegten Port trotzdem weiter, ohne den
    /// Schlüsselbund dafür noch einmal zu fragen.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_call_does_not_end_the_retries() {
        let net = Net {
            port: None,
            port_retry: (Duration::from_millis(5), Duration::from_millis(5)),
            ..local()
        };
        let r = rig_with(Env::Dev, net, |_| {});
        let port = free_port();
        let other = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        r.save(PORT_SETTING, Value::from(port));
        r.manager.enable().await.unwrap();
        *r.keys.save_error.lock().unwrap() = Some("voll".into());
        *r.keys.error.lock().unwrap() = Some("gesperrt".into());
        let asked = r.keys.loads.load(SeqCst);
        assert!(r.manager.new_key().await.is_err());
        assert_eq!(r.manager.status().problem, Some(StartProblem::PortInUse));
        let tries = r.log.errors.lock().unwrap().len();
        wait("weitere Versuche", || {
            r.log.errors.lock().unwrap().len() > tries + 3
        })
        .await;
        // Noch einmal eingeschaltet: Der Schlüssel ist schon da.
        r.manager.enable().await.unwrap();
        drop(other);
        wait("läuft", || r.manager.status().running).await;
        assert_eq!(r.manager.status().error, None);
        assert_eq!(r.keys.loads.load(SeqCst), asked);
    }

    /// Windows meldet einen reservierten oder allein benutzten Port als „Zugriff verweigert“.
    #[test]
    fn denied_port_counts_as_in_use() {
        use std::io::ErrorKind::{AddrInUse, AddrNotAvailable, PermissionDenied};
        let problem = |kind: std::io::ErrorKind| {
            let e = start_error(47_333, &SyncError::Io(kind.into()));
            assert!(e.text.contains("47333"), "{}", e.text);
            let hint = e.text.contains("anderen Port") || e.text.contains("another port");
            (e.problem, hint)
        };
        assert_eq!(problem(AddrInUse), (StartProblem::PortInUse, true));
        assert_eq!(problem(PermissionDenied), (StartProblem::PortInUse, true));
        assert_eq!(problem(AddrNotAvailable), (StartProblem::Other, false));
    }

    /// Absturz mitten in `new_key`: Ein Schlüssel gilt nur zusammen mit seiner Gerätekennung.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_prepared_key_counts_only_with_its_device_id() {
        let r = rig();
        r.manager.enable().await.unwrap();
        r.manager.suspend().await;
        let old = r.fingerprint();
        let running = || {
            let state = r.manager.inner.state();
            state.active.as_ref().map(|a| a.fingerprint.clone())
        };
        let id = device::new_id();
        let new = create_identity(&*r.keys, &account(&r.library, &id)).unwrap();
        // Vor der neuen Kennung abgestürzt: alter Schlüssel.
        r.manager.start_if_enabled().await;
        assert_eq!(running(), Some(old));
        r.manager.suspend().await;
        // Danach abgestürzt: der neue.
        device::renew(&r.dir().join("cfg"), &mut r.store.lock().unwrap(), &id).unwrap();
        r.manager.start_if_enabled().await;
        assert_eq!(running(), Some(new.fingerprint()));
    }

    /// `device.json` ist nicht zu lesen: Die Bibliothek läuft ohne Gerätekennung.
    #[tokio::test(flavor = "multi_thread")]
    async fn library_without_a_device_says_so() {
        let r = rig_with(Env::Dev, local(), |dir| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("cfg"), "kein Ordner").unwrap();
        });
        let e = r.manager.enable().await.unwrap_err().message;
        assert!(e.contains("device.json"), "{e}");
        assert_eq!(r.manager.status().error, Some(e.clone()));
        assert_eq!(r.manager.status().problem, Some(StartProblem::NoDeviceId));
        r.save(ENABLED_SETTING, Value::Bool(true));
        r.manager.start_if_enabled().await;
        let s = r.manager.status();
        assert_eq!((s.running, s.error), (false, Some(e)));
        assert_eq!(r.keys.loads.load(SeqCst), 0);
    }

    /// Fehlt nur die Kennung der Bibliothek, ist nicht `device.json` schuld.
    #[tokio::test(flavor = "multi_thread")]
    async fn library_without_an_id_says_so() {
        let r = rig();
        r.save(LIBRARY_ID_SETTING, Value::String(String::new()));
        let e = r.manager.enable().await.unwrap_err().message;
        assert!(!e.contains("device.json"), "{e}");
        let s = r.manager.status();
        assert_eq!(
            (s.error, s.problem),
            (Some(e), Some(StartProblem::NoLibraryId))
        );
        assert!(r.manager.new_key().await.is_err());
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
        assert!(r
            .keys
            .keys
            .lock()
            .unwrap()
            .contains_key(&account(&other.library, &r.device())));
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

    /// Ließ sich der Zustand nicht lesen, sind auch die Zahlen darin alt.
    #[test]
    fn unreadable_library_has_no_generation() {
        let r = rig_with(Env::Dev, local(), |dir| {
            let mut s = open(dir);
            s.set_setting(NAME_SETTING, &Value::String("unleserlich".into()))
                .unwrap();
            drop(s);
            let file = dir.join("lib").join(weile_core::library::DB_FILE);
            let mut bytes = std::fs::read(&file).unwrap();
            let text = b"\"unleserlich\"";
            let at = bytes.windows(text.len()).position(|w| w == text).unwrap();
            bytes[at] = b'?';
            std::fs::write(&file, bytes).unwrap();
        });
        assert!(r.store.lock().unwrap().get_setting(NAME_SETTING).is_err());
        assert_eq!(r.manager.status().generation, None);
    }

    /// Ist die Bibliothek gerade gesperrt (Sicherung, langes Einspielen), kommt der letzte Stand.
    #[tokio::test(flavor = "multi_thread")]
    async fn status_does_not_wait_for_the_library() {
        let r = rig();
        r.manager.enable().await.unwrap();
        r.add_peer("dev-b", &"b".repeat(64));
        let before = r.manager.status();
        assert_eq!(before.peers.len(), 1);
        let generation = r.store.lock().unwrap().generation();
        let locked = lock_store(&r.store);
        let m = r.manager.clone();
        let status = tokio::task::spawn_blocking(move || {
            let start = Instant::now();
            (m.status(), start.elapsed())
        });
        let (s, took) = ends(status).await.unwrap();
        // Welche Bibliothek offen ist, weiß dann niemand: lieber nichts als eine veraltete Zahl.
        assert_eq!(before.generation, Some(generation));
        assert_eq!(s.generation, None);
        let expected = SyncStatus {
            generation: None,
            ..before
        };
        assert_eq!(s, expected);
        assert!(took < Duration::from_secs(1), "{took:?}");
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

    impl Rig {
        /// Läuft der Knoten genau dann, wenn er soll, und fehlt sonst ein Grund?
        fn settled(&self) -> Result<(), String> {
            let suspended = self.manager.inner.state().suspended;
            let s = self.manager.status();
            let wanted = s.enabled && !s.paused && !suspended;
            if s.running == wanted && s.error.is_none() {
                return Ok(());
            }
            Err(format!("angehalten: {suspended}, {s:?}"))
        }
    }

    /// Start und Halt zugleich: Direkt danach läuft der Knoten genau dann, wenn er soll. `gap` gibt
    /// dem anderen Aufruf Gelegenheit, sich dazwischenzuschieben.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn parallel_start_and_stop_agree_with_the_settings() {
        let net = Net {
            gap: Duration::from_millis(2),
            ..local()
        };
        let r = rig_with(Env::Dev, net, |_| {});
        r.manager.enable().await.unwrap();
        for i in 0..150 {
            let calls = [i % 2, 2 + i % 3].map(|call| {
                let m = r.manager.clone();
                tokio::spawn(async move {
                    match call {
                        0 => m.set_paused(false).await.unwrap(),
                        1 => m.start_if_enabled().await,
                        2 | 4 => m.set_paused(true).await.unwrap(),
                        _ => m.suspend().await,
                    }
                })
            });
            for c in calls {
                ends(c).await.unwrap();
            }
            r.settled().unwrap_or_else(|e| panic!("Runde {i}: {e}"));
            r.manager.set_paused(i % 4 == 0).await.unwrap();
            r.manager.start_if_enabled().await;
            r.settled()
                .unwrap_or_else(|e| panic!("nach Runde {i}: {e}"));
        }
    }

    /// Wer anhalten will und dann abbricht, während er noch wartet, hat den Start davor schon
    /// unterbrochen: Der Halt gilt trotzdem.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_abandoned_stop_still_counts() {
        let r = rig();
        r.manager.enable().await.unwrap();
        r.manager.set_paused(true).await.unwrap();
        let before = *r.manager.inner.interrupts.borrow();
        let locked = lock_store(&r.store);
        let m = r.manager.clone();
        let turns = || r.manager.inner.queue.lock().unwrap().last;
        let first = turns();
        let start = tokio::spawn(async move { m.set_paused(false).await });
        wait("eingereiht", || turns() > first).await;
        let m = r.manager.clone();
        let stop = tokio::spawn(async move { m.set_paused(true).await });
        wait("unterbrochen", || {
            *r.manager.inner.interrupts.borrow() > before
        })
        .await;
        stop.abort();
        let _ = stop.await;
        drop(locked);
        ends(start).await.unwrap().unwrap();
        wait("pausiert", || r.manager.status().paused).await;
        r.manager.start_if_enabled().await;
        r.settled().unwrap();
        assert!(!r.manager.status().running);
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
        let b_key = b.keys.keys.lock().unwrap()[&account(&a.library, &b.device())].clone();
        let b_fp = Identity::from_pkcs8(&b_key).unwrap().fingerprint();
        a.add_peer(&b.device(), &b_fp);
        b.add_peer(&a.device(), &a.fingerprint());
        let addr = b.manager.addr().unwrap();
        lists.send_replace(vec![found(&b.device(), &a.library, vec![addr])]);
        for r in [&a, &b] {
            // Ist die Bibliothek gerade belegt, gilt der alte Stand weiter, noch ohne das Gerät.
            wait("verbunden", || {
                let peers = r.manager.status().peers;
                peers.first().is_some_and(|p| p.connected)
            })
            .await;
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

    fn imported(documents: &[&str]) -> NodeEvent {
        NodeEvent::Imported {
            documents: documents.iter().map(|d| d.to_string()).collect(),
            people: vec![],
            removed: vec![],
            restored_from_trash: vec![],
            calendars: false,
            settings: false,
        }
    }

    /// Aus einem Ereignis des Knotens werden die Hinweise für die Oberfläche.
    #[tokio::test]
    async fn imports_name_everything_that_changed() {
        use weile_core::SyncObject::{Document, Person};
        let mut changes = Changes::new(memory(), BTreeSet::new());
        // Zweimal dieselbe Datei ist eine Meldung.
        for _ in 0..2 {
            let hash = "h".into();
            changes.new.add(NodeEvent::AttachmentArrived { hash });
        }
        assert!(!changes.new.is_empty());
        changes.new.add(NodeEvent::Imported {
            documents: vec!["a".into()],
            people: vec![],
            removed: vec![Document("b".into()), Person("p".into())],
            restored_from_trash: vec![Document("a".into())],
            calendars: true,
            settings: true,
        });
        let log = Log::default();
        changes.emit(&log).await;
        assert_eq!(
            *log.events.lock().unwrap(),
            [
                SyncEvent::Documents(vec!["a".into(), "b".into()]),
                SyncEvent::People,
                SyncEvent::Calendars,
                SyncEvent::Settings,
                SyncEvent::AttachmentArrived("h".into()),
                SyncEvent::Status,
            ]
        );
        assert!(changes.new.is_empty());
    }

    /// Kamen nur Einstellungen, gibt es sonst nichts neu zu lesen.
    #[tokio::test]
    async fn settings_are_reported_alone() {
        let mut changes = Changes::new(memory(), BTreeSet::new());
        for _ in 0..2 {
            changes.new.add(NodeEvent::Imported {
                documents: vec![],
                people: vec![],
                removed: vec![],
                restored_from_trash: vec![],
                calendars: false,
                settings: true,
            });
        }
        assert!(!changes.new.is_empty());
        let log = Log::default();
        changes.emit(&log).await;
        assert_eq!(*log.events.lock().unwrap(), [SyncEvent::Settings]);
        assert!(changes.new.is_empty());
    }

    /// Ein Anhang ändert nichts am Zustand.
    #[tokio::test]
    async fn an_attachment_is_reported_alone() {
        let mut changes = Changes::new(memory(), BTreeSet::new());
        let hash = "h".into();
        changes.new.add(NodeEvent::AttachmentArrived { hash });
        let log = Log::default();
        changes.emit(&log).await;
        let want = [SyncEvent::AttachmentArrived("h".into())];
        assert_eq!(*log.events.lock().unwrap(), want);
    }

    /// Eine offene Löschfrage und eine Notiz, die aus dem Papierkorb kam.
    fn to_report(s: &mut Store) -> NodeEvent {
        let new = |s: &mut Store, title| s.create_topic(1, "UTC", title).unwrap().id;
        let (purged, restored) = (new(s, "weg"), new(s, "zurück"));
        s.ensure_library_id().unwrap();
        let library = s.library_id().unwrap().unwrap();
        let mut b = Store::open_in_memory().unwrap().with_device("b").unwrap();
        b.set_setting(LIBRARY_ID_SETTING, &library.into()).unwrap();
        let pull = |from: &Store, to: &mut Store| {
            let pkg = from.export_changes(&to.version_vector().unwrap(), usize::MAX);
            to.import_changes(&pkg.unwrap(), 10).unwrap();
        };
        pull(s, &mut b);
        s.trash(&purged, 20).unwrap();
        s.purge(&purged, 21).unwrap();
        b.set_title(&purged, "geändert", 22).unwrap();
        pull(&b, s);
        NodeEvent::Imported {
            documents: vec![],
            people: vec![],
            removed: vec![],
            restored_from_trash: vec![SyncObject::Document(restored)],
            calendars: false,
            settings: false,
        }
    }

    fn reported(log: &Log) -> Vec<review::SyncNoticeKind> {
        let events = log.events.lock().unwrap();
        let kinds = events.iter().filter_map(|e| match e {
            SyncEvent::Notice(n) => Some(n.kind),
            _ => None,
        });
        kinds.collect()
    }

    /// Scheitert das Lesen oder stürzt es ab, kommt jeder Hinweis später, und keiner zweimal.
    #[tokio::test(start_paused = true)]
    async fn unread_notices_are_reported_later() {
        use review::SyncNoticeKind::{Question, RestoredFromTrash};
        let fails: ReadNotices = |s, restored, asked| {
            review::notices(s, restored, asked)?;
            Err(Error::Invalid("Testhaken".into()))
        };
        let panics: ReadNotices = |_, _, _| panic!("Testhaken");
        for read in [fails, panics] {
            // Schon gefragt: Nur, was aus dem Papierkorb kam, ist neu.
            for asked in [true, false] {
                let s = Store::open_in_memory().unwrap().with_device("a");
                let store = Arc::new(Mutex::new(s.unwrap()));
                let event = to_report(&mut store.lock().unwrap());
                let known = if asked {
                    review::open_questions(&store.lock().unwrap()).unwrap()
                } else {
                    BTreeSet::new()
                };
                let mut changes = Changes::new(store.clone(), known);
                changes.read = read;
                let log = Arc::new(Log::default());
                changes.new.add(event);
                changes.emit(&*log).await;
                assert_eq!(reported(&log), []);
                changes.read = review::notices;
                store.clear_poison();
                // Es kommt auch, wenn nichts mehr eingespielt wird.
                let (tx, rx) = mpsc::unbounded_channel();
                let halted = oneshot::channel().1;
                let forwarding = forward(rx, halted, changes, log.clone(), Arc::default());
                let forwarding = tokio::spawn(forwarding);
                tokio::time::sleep(NOTICES_RETRY * 2).await;
                let mut want = vec![RestoredFromTrash];
                want.extend((!asked).then_some(Question));
                assert_eq!(reported(&log), want);
                tx.send(imported(&["x"])).unwrap();
                drop(tx);
                forwarding.await.unwrap();
                assert_eq!(reported(&log), want);
            }
        }
    }

    /// Scheitert erst ein späteres Lesen, gilt die Frage nicht als gemeldet.
    #[test]
    fn a_question_is_not_asked_until_everything_is_read() {
        let r = rig();
        let mut s = r.store.lock().unwrap();
        to_report(&mut s);
        let mut asked = BTreeSet::new();
        let db = rusqlite::Connection::open(r.dir().join("lib/weile.db")).unwrap();
        db.execute_batch("ALTER TABLE sync_peers RENAME TO weg")
            .unwrap();
        assert!(review::notices(&s, &[], &mut asked).is_err());
        assert_eq!(asked, BTreeSet::new());
    }

    /// Was bis zur Meldung wieder im Papierkorb liegt oder endgültig gelöscht ist, wird nicht gemeldet.
    #[test]
    fn a_note_trashed_again_is_not_reported() {
        let mut s = Store::open_in_memory().unwrap().with_device("a").unwrap();
        let id = s.create_topic(1, "UTC", "zurück").unwrap().id;
        let notices = |s: &Store| {
            let object = SyncObject::Document(id.clone());
            review::notices(s, &[object], &mut BTreeSet::new()).unwrap()
        };
        assert_eq!(notices(&s).len(), 1);
        s.trash(&id, 2).unwrap();
        assert_eq!(notices(&s), []);
        s.purge(&id, 3).unwrap();
        assert_eq!(notices(&s), []);
    }

    fn memory() -> SharedStore {
        Arc::new(Mutex::new(Store::open_in_memory().unwrap()))
    }

    /// Beim Aufholen höchstens eine Meldung je Sekunde; nichts geht verloren, auch das Letzte nicht.
    #[tokio::test(start_paused = true)]
    async fn imports_are_reported_at_most_once_a_second() {
        let log = Arc::new(Log::default());
        let (tx, rx) = mpsc::unbounded_channel();
        let changes = Changes::new(memory(), BTreeSet::new());
        let halted = oneshot::channel().1;
        let forwarding = forward(rx, halted, changes, log.clone(), Arc::default());
        let forwarding = tokio::spawn(forwarding);
        let reported = || {
            let events = log.events.lock().unwrap();
            let lists = events.iter().filter_map(|e| match e {
                SyncEvent::Documents(ids) => Some(ids.clone()),
                _ => None,
            });
            lists.collect::<Vec<_>>()
        };
        tx.send(imported(&["0"])).unwrap();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(reported(), [["0"]], "das Erste sofort");
        // 5 s lang alle 100 ms ein Paket.
        for i in 1..=50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            tx.send(imported(&[&i.to_string()])).unwrap();
        }
        assert!((5..=7).contains(&reported().len()), "{:?}", reported());
        tokio::time::sleep(Duration::from_secs(2)).await;
        let all: Vec<String> = reported().concat();
        assert_eq!(all, (0..=50).map(|i| i.to_string()).collect::<Vec<_>>());
        // Hört der Knoten auf, kommt der Rest gleich.
        tx.send(imported(&["x"])).unwrap();
        tx.send(imported(&["y"])).unwrap();
        drop(tx);
        forwarding.await.unwrap();
        assert!(reported().concat().ends_with(&["x".into(), "y".into()]));
    }
}
