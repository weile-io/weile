//! Beitreten per Schnappschuss: Gerät B übernimmt die Bibliothek von Gerät A.
//!
//! Ablauf ([`join`], auf B):
//! 1. **Kopplung** mit A wie in `pairing`, beide Menschen bestätigen den Code. B schickt dabei
//!    keine Bibliothekskennung (Beitritt: B übernimmt die von A); eine normale Kopplung schickt
//!    sie immer. In Bs **alter** Bibliothek wird sie nicht eingetragen: Deren Gegenstellen bleiben,
//!    wie sie waren, auch wenn der Beitritt scheitert.
//! 2. **Schnappschuss** über eine neue, festgenagelte Sitzungsverbindung (Vorspann `S`; A nagelt
//!    B jetzt fest): `Hello { joining: true }`, dann `SnapshotReq`. A liefert Schnappschüsse nur
//!    so, an gekoppelte Geräte, nie über die Kopplungsverbindung. A erzeugt ihn mit
//!    `sync_snapshot(…, DEVICE_SETTINGS)` in einer Temporärdatei neben seiner Datenbank, schickt
//!    ihn in 1-MiB-Stücken (`SnapshotChunk`, base64) und löscht die Datei danach.
//! 3. B sammelt die Stücke in `<db_dir>/weile.db.sync-part` (höchstens 8 GiB), prüft die
//!    Vollständigkeit (`total`), schließt die bisherige Bibliothek in `config.store` und ruft
//!    `library::join_from_snapshot` (Sicherung „vor-sync“, Prüfung, eigene Geräteeinstellungen
//!    bleiben); dann steht die neue Bibliothek in `config.store`. Die Teildatei ist danach immer
//!    weg, auch bei Fehlern oder Abbruch. A liefert höchstens einen Schnappschuss zugleich
//!    (sonst `Error { code: "busy" }`).
//! 4. B trägt A in der **neuen** Bibliothek als Gegenstelle ein und holt über eine gewöhnliche
//!    Sitzung die Anhänge (was dabei nicht gelingt, holt später der laufende Knoten).
//!
//! **Tote Verbindung.** Beide Seiten geben auf, wenn die Übertragung `session::DEAD_AFTER` lang
//! nicht vorankommt; A gibt damit auch seinen Schnappschuss-Platz frei. Solange A den Schnappschuss
//! erst erzeugt (große Bibliothek), hält es die Leitung mit `Ping` am Leben.
//!
//! Die Geräteeinstellungen streicht immer A (`DEVICE_SETTINGS`); `join_from_snapshot` setzt die
//! des Beitretenden wieder ein. Deshalb gibt es keinen Parameter dafür.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use tokio::io::{AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::{mpsc, oneshot, watch};
use weile_core::attachments::PART_DIR;
use weile_core::in_use::InUse;
use weile_core::library::{self, JoinReport, DB_FILE, DEVICE_SETTINGS, JOIN_TMP_FILE};
use weile_core::sync::device;
use weile_core::sync::peers::write_snapshot;
use weile_core::{backup, tr, Store, SyncPeer};

use crate::attachments::{b64, blocking, blocking_result, remove_if_exists, CHUNK};
use crate::frame::{read_msg, read_small, write_msg};
use crate::hello::{check_hello, HelloOutcome};
use crate::leftovers::snapshot_name;
use crate::msg::{peer_error, Msg};
use crate::node::{
    connect_pinned, connect_session, lock, lock_plain, not_paired, now_ms, own_device_id, timed,
    with_store, Node, Work, LEAVE_WAIT,
};
use crate::session::{
    checked_hello, exchange_hello, farewell_early, unexpected, Alive, Io, Moving,
};
use crate::{Cancel, Config, PairingRequest, RejectCode, Result, SyncError};

/// Teildatei des Schnappschusses neben der Datenbank.
pub(crate) const PART_FILE: &str = "weile.db.sync-part";
/// Ordner der Anhänge neben der Datenbank (wie in `weile_core::library`).
const ATTACHMENTS: &str = "attachments";
/// Direkt nach der Kopplung kann A die Gegenstelle noch nicht eingetragen haben: so oft und in
/// diesem Abstand versucht B die festgenagelte Verbindung.
const CONNECT_TRIES: u32 = 10;
const CONNECT_PAUSE: Duration = Duration::from_millis(200);
/// Frist für alle Versuche zusammen.
const GREET_WAIT: Duration = Duration::from_secs(15);
/// Obergrenze für einen empfangenen Schnappschuss (8 GiB).
const MAX_SNAPSHOT: u64 = 8 << 30;
/// Anhänge nach dem Beitritt: Ohne Fortschritt so lange wird aufgegeben (der Knoten holt den Rest
/// später).
const FETCH_STALL: Duration = Duration::from_secs(30);
/// So oft wird höchstens nachgezählt, wie viele Anhänge noch fehlen.
const COUNT_EVERY: Duration = Duration::from_millis(250);

/// Fortschritt von [`join`], in dieser Reihenfolge. Scheitert der Beitritt, bleibt die letzte
/// Phase stehen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinPhase {
    /// Verbinden und koppeln. Den Code gibt es erst mit der [`PairingRequest`]; bis dahin ist das
    /// andere Gerät womöglich noch gar nicht erreicht.
    WaitingForCode,
    /// Der Schnappschuss wird geladen (Bytes). `total` 0: Das andere Gerät erzeugt ihn noch.
    Snapshot { done: u64, total: u64 },
    /// Die Bibliothek wird gesichert und ersetzt; das lässt sich nicht mehr abbrechen.
    Replacing,
    /// Die neue Bibliothek ist da, `left` Anhänge fehlen noch; `done` von `total` Byte aller Anhänge,
    /// die zu Beginn fehlten, sind da. Was hier nicht mehr ankommt, holt später der laufende Knoten.
    Attachments { left: usize, done: u64, total: u64 },
}

/// Wohin [`join`] seinen Fortschritt meldet.
#[derive(Clone, Copy)]
struct Progress<'a> {
    to: Option<&'a watch::Sender<JoinPhase>>,
    /// Testhaken `join_phases`.
    record: Option<&'a Mutex<Vec<JoinPhase>>>,
}

impl Progress<'_> {
    fn set(&self, phase: JoinPhase) {
        if let Some(record) = self.record {
            lock_plain(record).push(phase);
        }
        if let Some(to) = self.to {
            to.send_if_modified(|p| std::mem::replace(p, phase) != phase);
        }
    }
}

/// Ergebnis von [`join`].
#[derive(Debug, Clone)]
pub struct JoinOutcome {
    pub report: JoinReport,
    /// Das Gerät, dessen Bibliothek übernommen wurde, wie es in der neuen Bibliothek eingetragen
    /// ist.
    pub peer: SyncPeer,
    /// Neue Gerätekennung dieses Geräts (steht schon in `device.json` und im Store).
    pub device_id: String,
}

/// Gescheiterter Beitritt.
#[derive(Debug, thiserror::Error)]
#[error("{error}")]
pub struct JoinError {
    /// Woran es lag.
    pub error: SyncError,
    /// Beide Geräte waren schon gekoppelt, und das wurde zurückgenommen (oder es wurde versucht): Der
    /// Schlüssel aus `config.identity` ist verbraucht, denn Entfernen ist endgültig. Die App muss
    /// vor jedem weiteren Koppeln oder Beitreten einen neuen erzeugen (`Identity::generate`) und
    /// diesen wegwerfen, auch wenn `still_paired` gesetzt ist: Die Abmeldung kann angekommen und
    /// nur ihre Bestätigung verloren gegangen sein.
    pub key_given_up: bool,
    /// Name des anderen Geräts, wenn es die Abmeldung nicht bestätigt hat: Dort steht dieses
    /// Gerät womöglich noch in der Liste und ist von Hand zu entfernen.
    pub still_paired: Option<String>,
    /// Die Bibliothek des anderen Geräts liegt schon an Stelle der bisherigen (die steht in der
    /// Sicherung „vor-sync“); der Fehler kam erst danach. `false`: Es ist die bisherige.
    pub replaced: bool,
}

/// Aufgerufen, sobald der Schnappschuss da ist und bevor etwas ersetzt wird, mit der Kennung der neuen
/// Bibliothek und der neuen Gerätekennung; darf blockieren. Bei einem Fehler wird nichts ersetzt.
pub type BeforeReplace = Box<dyn FnOnce(String, String) -> std::result::Result<(), String> + Send>;

/// Zusätze für [`join_with`].
#[derive(Default)]
pub struct JoinOptions<'a> {
    pub progress: Option<&'a watch::Sender<JoinPhase>>,
    /// Abbrechen, bis [`JoinPhase::Replacing`] beginnt. Wie bei jedem Fehler nach der Kopplung meldet
    /// sich dieses Gerät dann beim anderen ab.
    pub cancel: Option<&'a Cancel>,
    /// Hier legt die App den Schlüssel ab: Nach einem Absturz soll die neue Bibliothek nie gekoppelt,
    /// aber ohne ihren Schlüssel dastehen.
    pub before_replace: Option<BeforeReplace>,
}

/// Tritt der Bibliothek des Geräts unter `address` bei (siehe Moduldoku). Die Kopplungsanfrage
/// dieses Geräts (Code zum Vergleichen) kommt über `requests`, der Fortschritt über `progress`
/// ([`JoinPhase`]; als `watch` sieht ein langsamer Empfänger nur den letzten Stand).
///
/// **Neue Gerätekennung** (R23): Das Gerät koppelt und arbeitet danach unter einer neuen
/// Kennung. Kennt der Verbund die bisherige schon (erneuter Beitritt), wüssten andere Geräte von
/// ihr womöglich mehr als der Schnappschuss, und neue Einträge stießen auf schon vergebene `seq`.
/// Ob das so ist, zeigt erst der Schnappschuss; die Kopplung davor muss aber schon die Kennung
/// tragen, mit der das Gerät später Sitzungen führt. Deshalb immer eine neue. Sie wird **vor**
/// dem Ersetzen in `device.json` unter `config_dir` gespeichert (scheitert das, wird nichts
/// ersetzt) und steht in [`JoinOutcome::device_id`]; scheitert danach das Ersetzen, läuft die
/// bisherige Bibliothek unter ihrer Kennung weiter und die neue bleibt ungenutzt. Nie läuft die
/// neue Bibliothek mit der alten Kennung.
///
/// `config.store` ist die bisherige Bibliothek unter `<db_dir>/weile.db`. Ist der Schnappschuss
/// vollständig da, geschieht alles Weitere in **einem** Blocking-Abschnitt unter der Sperre der
/// Bibliothek, den auch ein Abbruch des Futures nicht unterbricht: bisherige Bibliothek
/// schließen (im Mutex steht ein schreibgeschützter Platzhalter, `Store::placeholder`), Datei
/// ersetzen, neue Bibliothek öffnen, die Gegenstelle eintragen und
/// die neue Bibliothek in denselben Mutex setzen; `config.store` ist danach aktuell. Scheitert
/// das Ersetzen, wird die bisherige Bibliothek wieder geöffnet und eingesetzt (andere
/// Einstellungen des `Store` als Gerät und Anhangordner gehen dabei verloren). Lässt sich danach
/// keine Bibliothek öffnen, bleibt der Platzhalter und es kommt [`SyncError::Unavailable`]: Die
/// App muss die Bibliothek dann als nicht verfügbar behandeln.
///
/// Die App sorgt vorher dafür, dass sonst niemand die Bibliothek offen hält: kein Knoten für die
/// bisherige Bibliothek, keine anderen Verbindungen (etwa der MCP-Server), und dass niemand
/// während des Beitritts über `config.store` schreibt (Etappe 3b). Danach startet sie den Knoten
/// mit `config.store` neu.
///
/// Scheitert der Beitritt nach der Kopplung (Schnappschuss, Ersetzen), nimmt `join` sie zurück: Es
/// meldet dieses Gerät beim anderen ab (`Leave`, höchstens 5 s). Nur
/// wenn das andere nicht erreichbar ist, bleibt dort die Kopplung stehen
/// ([`JoinError::still_paired`]). Weil Entfernen endgültig ist, ist der Schlüssel danach
/// verbraucht ([`JoinError::key_given_up`]): Der nächste Versuch braucht einen neuen.
/// [`JoinError::error`] ist immer der ursprüngliche Fehler.
///
/// Wird das Future nach der Kopplung fallen gelassen, meldet niemand ab. Der Schlüssel gilt auch
/// dann als verbraucht (die Abmeldung kann gerade gelaufen sein), und auf dem anderen Gerät
/// bleibt der Eintrag stehen, bis ihn jemand entfernt. Zum Abbrechen gibt es
/// [`JoinOptions::cancel`].
pub async fn join(
    config: &Config,
    config_dir: &Path,
    address: SocketAddr,
    requests: &mpsc::Sender<PairingRequest>,
    progress: Option<&watch::Sender<JoinPhase>>,
) -> std::result::Result<JoinOutcome, JoinError> {
    let options = JoinOptions {
        progress,
        ..Default::default()
    };
    join_with(config, config_dir, address, requests, options).await
}

/// Wie [`join`], mit Zusätzen.
pub async fn join_with(
    config: &Config,
    config_dir: &Path,
    address: SocketAddr,
    requests: &mpsc::Sender<PairingRequest>,
    options: JoinOptions<'_>,
) -> std::result::Result<JoinOutcome, JoinError> {
    let never = Cancel::default();
    let cancel = options.cancel.unwrap_or(&never);
    let progress = Progress {
        to: options.progress,
        record: config.test.join_phases.as_deref(),
    };
    progress.set(JoinPhase::WaitingForCode);
    let not_paired_yet = |error| JoinError {
        error,
        key_given_up: false,
        still_paired: None,
        replaced: false,
    };
    let old_id = own_device_id(&config.store).map_err(not_paired_yet)?;
    let device_id = device::new_id();
    let node = join_node(config, &device_id, requests).map_err(not_paired_yet)?;
    let peer = node
        .pair(address, true, cancel)
        .await
        .map_err(|e| not_paired_yet(e.error))?;
    let replaced = Arc::new(AtomicBool::new(false));
    match take_over(
        config,
        config_dir,
        address,
        &node,
        old_id,
        peer.clone(),
        replaced.clone(),
        progress,
        cancel,
        options.before_replace,
    )
    .await
    {
        Ok(outcome) => Ok(outcome),
        Err(error) => {
            let replaced = replaced.load(Ordering::SeqCst);
            let confirmed = give_up(&node, &peer, address, replaced).await;
            Err(JoinError {
                error,
                key_given_up: true,
                still_paired: (!confirmed).then_some(peer.name),
                replaced,
            })
        }
    }
}

/// Nimmt die Kopplung eines gescheiterten Beitritts zurück: meldet dieses Gerät bei `peer` ab
/// (`Leave` über eine festgenagelte Verbindung mit `joining`, höchstens [`LEAVE_WAIT`]) und
/// vergisst sie in der neuen Bibliothek, falls die schon da ist (`replaced`). Nur hier, ohne
/// Entfernen-Datensatz: Der Schlüssel der Gegenstelle ist in Ordnung. `true`, wenn sie bestätigt hat.
async fn give_up(node: &Arc<Node>, peer: &SyncPeer, address: SocketAddr, replaced: bool) -> bool {
    let left = async {
        let (mut r, mut w) = greet(node, peer, address).await?;
        write_msg(&mut w, &Msg::Leave).await?;
        match read_small(&mut r).await? {
            Msg::Left => Ok(()),
            Msg::Error { code } => Err(peer_error(&code)),
            _ => Err(unexpected()),
        }
    };
    let confirmed = matches!(tokio::time::timeout(LEAVE_WAIT, left).await, Ok(Ok(())));
    if replaced {
        let id = peer.device_id.clone();
        // Scheitert, wenn keine Bibliothek offen ist (Platzhalter); dann gibt es nichts zu vergessen.
        let _ = with_store(&node.store, move |s| Ok(s.remove_sync_peer(&id)?)).await;
    }
    confirmed
}

/// Knoten ohne Port unter der neuen Kennung.
fn join_node(
    config: &Config,
    device_id: &str,
    requests: &mpsc::Sender<PairingRequest>,
) -> Result<Arc<Node>> {
    Ok(Node::new(
        config.for_store(config.store.clone())?,
        device_id.to_string(),
        requests.clone(),
    ))
}

/// Alles nach der Kopplung: Schnappschuss holen, Bibliothek ersetzen, Anhänge holen. `replaced`
/// sagt auch bei einem Fehler, ob die Bibliothek schon ersetzt ist.
#[allow(clippy::too_many_arguments)]
async fn take_over(
    config: &Config,
    config_dir: &Path,
    address: SocketAddr,
    node: &Arc<Node>,
    old_id: String,
    peer: SyncPeer,
    replaced: Arc<AtomicBool>,
    progress: Progress<'_>,
    cancel: &Cancel,
    before_replace: Option<BeforeReplace>,
) -> Result<JoinOutcome> {
    let part = config.db_dir.join(PART_FILE);
    // Auch bei Abbruch (Future fallen gelassen) bleibt keine Teildatei liegen. Ab dem Ersetzen
    // gehört sie dem Blocking-Abschnitt, damit sie nicht verschwindet, während er sie liest.
    let part_guard = PartFile {
        path: RemoveOnDrop(part.clone()),
        _in_use: [part.clone(), config.db_dir.join(JOIN_TMP_FILE)].map(InUse::new),
    };
    let max = config.test.max_snapshot.unwrap_or(MAX_SNAPSHOT);
    let receive = receive_snapshot(node, &peer, address, &part, max, progress);
    cancel.or(receive).await?;
    if let Some(prepare) = before_replace {
        let (p, device_id) = (part.clone(), node.device_id.clone());
        let prepare = blocking_result(move || {
            let library = backup::library_id_of(&p).ok_or_else(bad_snapshot)?;
            prepare(library, device_id).map_err(|e| weile_core::Error::Invalid(e).into())
        });
        cancel.or(prepare).await?;
    }
    if !cancel.close() {
        return Err(SyncError::Cancelled);
    }
    progress.set(JoinPhase::Replacing);

    // Der Schnappschuss enthält keine Gegenstellen.
    let peer_id = peer.device_id.clone();
    let fresh = SyncPeer {
        address: address.to_string(),
        acked: Default::default(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        paired_at: now_ms(),
        last_check: None,
        ..peer
    };
    let swap = Swap {
        store: config.store.clone(),
        part: part_guard,
        db_dir: config.db_dir.clone(),
        backups_dir: config.backups_dir.clone(),
        config_dir: config_dir.to_path_buf(),
        old_id,
        device_id: node.device_id.clone(),
        peer: fresh,
        hook: config.test.before_replace.clone(),
        after: config.test.after_replace.clone(),
        replaced,
    };
    let report = blocking_result(move || swap.run()).await?;
    let device_id = report.device_id.clone();

    fetch_attachments(config, &device_id, &peer_id, address, progress).await?;
    let id = peer_id.clone();
    let peer = with_store(&config.store, move |s| {
        Ok(s.sync_peers()?.into_iter().find(|p| p.device_id == id))
    })
    .await?
    .ok_or_else(not_paired)?;
    Ok(JoinOutcome {
        report,
        peer,
        device_id,
    })
}

/// Testhaken vor und nach dem Ersetzen.
type ReplaceHook = Arc<dyn Fn() -> std::result::Result<(), String> + Send + Sync>;

/// Tauschen, Ersetzen und Wiederöffnen der Bibliothek in einem Blocking-Abschnitt.
struct Swap {
    store: Arc<Mutex<Store>>,
    /// Teildatei; wird am Ende des Abschnitts gelöscht.
    part: PartFile,
    db_dir: PathBuf,
    backups_dir: PathBuf,
    config_dir: PathBuf,
    /// Bisherige Gerätekennung (zum Wiederöffnen der bisherigen Bibliothek).
    old_id: String,
    /// Gerätekennung, unter der gekoppelt wurde.
    device_id: String,
    /// Gegenstelle für die neue Bibliothek.
    peer: SyncPeer,
    hook: Option<ReplaceHook>,
    after: Option<ReplaceHook>,
    /// Wird gesetzt, sobald die Datei ersetzt ist (auch wenn danach noch etwas scheitert).
    replaced: Arc<AtomicBool>,
}

impl Swap {
    fn run(self) -> Result<JoinReport> {
        let mut guard = lock(&self.store)?;
        // Neue Kennung zuerst speichern (N2), samt Höchststand der bisherigen: Scheitert das,
        // bleibt alles beim Alten; nie die neue Bibliothek mit der alten Kennung.
        let library = backup::library_id_of(&self.part.path.0).unwrap_or_default();
        let new = &self.device_id;
        device::assign_new(&self.config_dir, &guard, &library, new).map_err(|e| {
            SyncError::Io(std::io::Error::other(tr!(
                "Die neue Gerätekennung ließ sich nicht speichern, nicht beigetreten: {e}",
                "The new device ID could not be saved, not joined: {e}"
            )))
        })?;
        let generation = guard.generation();
        let old_attachments = guard.attachments_dir().ok().map(Path::to_path_buf);
        // Bisherige Bibliothek schließen, bevor die Datei ersetzt wird.
        *guard = Store::placeholder()?;
        let replaced = (|| {
            if let Some(hook) = &self.hook {
                hook().map_err(|e| SyncError::Io(std::io::Error::other(e)))?;
            }
            Ok(library::join_from_snapshot(
                &self.part.path.0,
                None,
                &self.db_dir,
                &self.backups_dir,
                &self.device_id,
                now_ms(),
            )?)
        })();
        let report = match replaced {
            Ok(r) => r,
            Err(e) => {
                // Die Datei ist unverändert: bisherige Bibliothek mit ihrer Kennung wieder
                // einsetzen.
                let att = old_attachments.unwrap_or_else(|| self.db_dir.join(ATTACHMENTS));
                return match open_library(&self.db_dir, &self.config_dir, &self.old_id, att) {
                    Ok(s) => {
                        if let Err(e) = device::record(&self.config_dir, &s) {
                            eprintln!("weile: Stand der Gerätekennung nicht gespeichert: {e}");
                        }
                        // Dieselbe Bibliothek, kein anderer Inhalt.
                        *guard = s.continuing(generation);
                        Err(e)
                    }
                    Err(again) => Err(unavailable(&e, &again)),
                };
            }
        };
        self.replaced.store(true, Ordering::SeqCst);
        // Ab hier ist die Datei ersetzt.
        let opened = open_library(
            &self.db_dir,
            &self.config_dir,
            &report.device_id,
            self.db_dir.join(ATTACHMENTS),
        );
        let mut s = match opened {
            Ok(s) => s,
            Err(e) => return Err(SyncError::Unavailable(e.to_string())),
        };
        if let Err(e) = device::record(&self.config_dir, &s) {
            eprintln!("weile: Stand der Gerätekennung nicht gespeichert: {e}");
        }
        if report.device_id != self.device_id {
            // Der Schnappschuss kannte die frisch erzeugte Kennung schon. Gekoppelt und der Schlüssel
            // abgelegt ist unter ihr, also gilt die Kopplung nicht.
            *guard = s;
            return Err(SyncError::Protocol(tr!(
                "Die neue Gerätekennung war schon vergeben",
                "The new device ID was already taken"
            )));
        }
        let paired = s.save_paired_peer(&self.peer);
        *guard = s;
        paired?;
        if let Some(after) = &self.after {
            after().map_err(|e| SyncError::Io(std::io::Error::other(e)))?;
        }
        Ok(report)
    }
}

/// Bibliothek nicht verfügbar: erster Fehler und der beim Wiederöffnen.
fn unavailable(first: &SyncError, again: &SyncError) -> SyncError {
    SyncError::Unavailable(tr!(
        "{first}; Wiederöffnen gescheitert: {again}",
        "{first}; reopening failed: {again}"
    ))
}

fn open_library(
    db_dir: &Path,
    config_dir: &Path,
    device_id: &str,
    attachments: PathBuf,
) -> Result<Store> {
    let mut store = Store::open(&db_dir.join(DB_FILE))?.with_device(device_id)?;
    let library = store.ensure_library_id()?;
    Ok(store
        .with_former_devices(device::known_ids(config_dir, &library))
        .with_attachments_dir(attachments))
}

/// Festgenagelte Verbindung zu `peer` samt Begrüßung zum Beitreten. Kennt A dieses Gerät noch
/// nicht, bricht es den Handshake ab; bei TLS 1.3 zeigt sich das hier erst beim Lesen der
/// Begrüßung. Deshalb wird beides zusammen wiederholt.
pub(crate) async fn greet(
    node: &Arc<Node>,
    peer: &SyncPeer,
    address: SocketAddr,
) -> Result<(ReadHalf<Io>, WriteHalf<Io>)> {
    let attempt = || async {
        let (tls, _) = connect_pinned(node.identity(), &peer.fingerprint, address).await?;
        let (mut r, mut w) = tokio::io::split(tls);
        let own = node.hello_joining();
        let theirs = checked_hello(exchange_hello(&mut r, &mut w, &own).await?, peer)?;
        if let HelloOutcome::Paused(text) = check_hello(&own, &theirs)? {
            return Err(SyncError::Paused(text));
        }
        Ok((r, w))
    };
    retry(GREET_WAIT, attempt).await
}

/// Führt `attempt` bei Netz- und TLS-Fehlern und bei abgewiesenem Schlüssel erneut aus, höchstens
/// [`CONNECT_TRIES`]-mal und zusammen höchstens `limit` lang.
async fn retry<T, F: std::future::Future<Output = Result<T>>>(
    limit: Duration,
    mut attempt: impl FnMut() -> F,
) -> Result<T> {
    let deadline = tokio::time::Instant::now() + limit;
    let mut tries = 1;
    let mut last = None;
    loop {
        let Ok(r) = tokio::time::timeout_at(deadline, attempt()).await else {
            return Err(last.unwrap_or_else(|| {
                SyncError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    tr!("Zeitüberschreitung beim Verbinden", "Connection timed out"),
                ))
            }));
        };
        match r {
            Err(
                e @ (SyncError::Io(_)
                | SyncError::Tls(_)
                | SyncError::Rejected {
                    code: Some(RejectCode::UnknownThere),
                    ..
                }),
            ) if tries < CONNECT_TRIES => {
                last = Some(e);
                tries += 1;
                tokio::time::sleep(CONNECT_PAUSE).await;
            }
            r => return r,
        }
    }
}

/// Holt den Schnappschuss nach `part` (höchstens `max` Byte; bei Fehlern bleibt eine
/// unvollständige Datei, die der Aufrufer löscht). Kommt [`Node::dead_after`] lang kein Byte,
/// gibt es `Io(TimedOut)`.
async fn receive_snapshot(
    node: &Arc<Node>,
    peer: &SyncPeer,
    address: SocketAddr,
    part: &Path,
    max: u64,
    progress: Progress<'_>,
) -> Result<()> {
    progress.set(JoinPhase::Snapshot { done: 0, total: 0 });
    let (r, mut w) = greet(node, peer, address).await?;
    let mut r = Alive::new(r, node.dead_after());
    write_msg(&mut w, &Msg::SnapshotReq).await?;

    let p = part.to_path_buf();
    let mut file = blocking(move || {
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::File::create(&p)
    })
    .await?;
    let (mut written, mut expected) = (0u64, None);
    loop {
        // Während das vorige Stück geschrieben wurde, hat niemand gelesen.
        r.restart();
        let (offset, total, data) = match read_msg(&mut r).await? {
            // A erzeugt den Schnappschuss noch.
            Msg::Ping => continue,
            Msg::SnapshotChunk {
                offset,
                total,
                data,
            } => (offset, total, data),
            Msg::Error { code } => return Err(peer_error(&code)),
            _ => return Err(bad_snapshot()),
        };
        let bytes = b64().decode(data.as_bytes()).map_err(|_| bad_snapshot())?;
        let end = written + bytes.len() as u64;
        if total > max {
            return Err(SyncError::Protocol(tr!(
                "Der Schnappschuss ist zu groß ({total} Byte)",
                "The snapshot is too large ({total} bytes)"
            )));
        }
        if offset != written
            || expected.is_some_and(|t| t != total)
            || bytes.len() > CHUNK
            || end > total
            || bytes.is_empty()
        {
            return Err(bad_snapshot());
        }
        expected = Some(total);
        file = blocking(move || {
            use std::io::Write as _;
            file.write_all(&bytes)?;
            Ok(file)
        })
        .await?;
        written = end;
        progress.set(JoinPhase::Snapshot {
            done: written,
            total,
        });
        if written == total {
            break;
        }
    }
    blocking(move || file.sync_all()).await?;
    let _ = write_msg(&mut w, &Msg::Bye).await;
    let _ = w.shutdown().await;
    Ok(())
}

/// Zahl der fehlenden Anhänge und wie viele Byte davon noch nicht da sind.
fn missing_bytes(s: &mut Store) -> Result<(usize, u64)> {
    let (missing, dir) = (s.missing_attachments()?, s.attachments_dir()?);
    let open = missing.iter().filter_map(|hash| {
        let size = u64::try_from(s.attachment(hash).ok()?.size).ok()?;
        let part = std::fs::metadata(dir.join(PART_DIR).join(hash));
        Some(size.saturating_sub(part.map_or(0, |m| m.len())))
    });
    Ok((missing.len(), open.sum()))
}

fn bad_snapshot() -> SyncError {
    SyncError::Protocol(tr!(
        "Ungültiges Stück des Schnappschusses",
        "Invalid snapshot chunk"
    ))
}

/// Anhänge über eine gewöhnliche Sitzung zur neuen Bibliothek holen, bis die Sitzung abgeglichen
/// ist, endet oder nichts mehr vorangeht. Fehler landen in `last_error` der Gegenstelle.
async fn fetch_attachments(
    config: &Config,
    device_id: &str,
    peer_id: &str,
    address: SocketAddr,
    progress: Progress<'_>,
) -> Result<()> {
    // (Byte insgesamt, davon da)
    let bytes = Mutex::new((0u64, 0u64));
    let count = async || {
        // Nur Anzeige: Ein Lesefehler hält den Beitritt nicht auf.
        let Ok((left, open)) = with_store(&config.store, missing_bytes).await else {
            return;
        };
        let mut bytes = lock_plain(&bytes);
        bytes.0 = bytes.0.max(open);
        // Nie zurück: Während der Prüfung heißt eine vollständige Teildatei anders.
        bytes.1 = bytes.1.max(bytes.0 - open);
        progress.set(JoinPhase::Attachments {
            left,
            done: bytes.1,
            total: bytes.0,
        });
    };
    count().await;
    let (tx, _rx) = mpsc::channel(1);
    let store = config.store.clone();
    let node = Node::new(config.for_store(store.clone())?, device_id.to_string(), tx);
    let (done_tx, mut done) = oneshot::channel::<()>();
    let (n, id) = (node.clone(), peer_id.to_string());
    node.spawn(async move {
        if let Err(e) = connect_session(n.clone(), &id, address).await {
            n.record_error(&id, &e).await;
        }
        let _ = done_tx.send(());
    });
    let (mut last, mut since) = (u64::MAX, tokio::time::Instant::now());
    let (mut counted, mut counted_at) = (0, tokio::time::Instant::now());
    loop {
        tokio::select! {
            _ = &mut done => break,
            _ = tokio::time::sleep(Duration::from_millis(50)) => {}
        }
        let id = peer_id.to_string();
        let synced = with_store(&store, move |s| {
            Ok(s.sync_peers()?
                .into_iter()
                .any(|p| p.device_id == id && p.last_sync.is_some()))
        })
        .await?;
        if synced {
            break;
        }
        let now = node.progress.load(Ordering::SeqCst);
        if now != last {
            (last, since) = (now, tokio::time::Instant::now());
        } else if since.elapsed() > FETCH_STALL {
            break;
        }
        if now != counted && counted_at.elapsed() >= COUNT_EVERY {
            count().await;
            (counted, counted_at) = (now, tokio::time::Instant::now());
        }
    }
    node.stop_and_wait().await;
    count().await;
    Ok(())
}

/// Gibt den Schnappschuss-Platz des Knotens beim Fallenlassen frei.
struct SnapshotSlot(Arc<Node>);
impl Drop for SnapshotSlot {
    fn drop(&mut self) {
        self.0.snapshot_busy.store(false, Ordering::SeqCst);
    }
}

/// Löscht die Datei beim Fallenlassen. Anlegen, bevor sie entsteht.
struct RemoveOnDrop(PathBuf);
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = remove_if_exists(&self.0);
    }
}

/// Teildatei des Beitretenden. Solange es sie gibt, sind sie und die Arbeitskopie
/// ([`JOIN_TMP_FILE`]) als benutzt gemeldet. Die Reihenfolge der Felder zählt beim Fallenlassen: erst
/// löschen, dann freigeben.
struct PartFile {
    path: RemoveOnDrop,
    _in_use: [InUse; 2],
}

/// Seite A: Auf `SnapshotReq` den Schnappschuss liefern, dann verabschieden; auf `Leave` die
/// Kopplung zurücknehmen und mit `Left` bestätigen. Nur über eine
/// festgenagelte Sitzungsverbindung zu einem gekoppelten Gerät erreichbar.
///
/// `peer` ist die beitretende Gegenstelle, `since` der Vergessens-Zähler von vor ihrem
/// Nachschlagen: Ist sie vor dem Erzeugen nicht mehr gekoppelt oder wird sie währenddessen oder
/// während der Übertragung entfernt, gibt es `Err(not_paired)`. Erzeugt wird über eine eigene
/// Leseverbindung, die Bibliothek bleibt dabei frei. Nimmt
/// sie [`Node::dead_after`] lang nichts mehr ab, endet die Übertragung mit `Io(TimedOut)`.
pub(crate) async fn serve_snapshot(
    node: &Arc<Node>,
    w: WriteHalf<Io>,
    mut r: ReadHalf<Io>,
    peer: &SyncPeer,
    since: u64,
) -> Result<()> {
    let mut w = Moving::new(w, node.dead_after());
    match timed(read_small(&mut r)).await?? {
        Msg::SnapshotReq => {}
        // Der Beitritt ist drüben gescheitert: Kopplung zurücknehmen (siehe `give_up`).
        Msg::Leave => {
            let mut done = node.peer_left(&peer.fingerprint).await;
            if done.is_ok() {
                done = write_msg(&mut w, &Msg::Left).await;
            }
            farewell_early(&mut w, &mut r, done.as_ref().err()).await;
            return done;
        }
        _ => {
            let e = bad_snapshot();
            farewell_early(&mut w, &mut r, Some(&e)).await;
            return Err(e);
        }
    }
    if node.snapshot_busy.swap(true, Ordering::SeqCst) {
        let busy = Msg::Error {
            code: RejectCode::Busy.wire().into(),
        };
        let _ = write_msg(&mut w, &busy).await;
        farewell_early(&mut w, &mut r, None).await;
        return Ok(());
    }
    let _busy = SnapshotSlot(node.clone());
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd).map_err(|e| SyncError::Io(std::io::Error::other(e.to_string())))?;
    let name: String = rnd.iter().map(|b| format!("{b:02x}")).collect();
    let tmp = node.db_dir.join(snapshot_name(&name));
    let file = SnapshotFile {
        _in_use: InUse::new(tmp.clone()),
        path: RemoveOnDrop(tmp.clone()),
        work: node.begin_work(),
    };
    let dir = node.db_dir.clone();
    blocking(move || std::fs::create_dir_all(dir)).await?;
    let build = write_snapshot_file(node, file, peer.fingerprint.clone());
    let _file = match keep_alive(&mut w, node.ping_every(), build).await {
        Ok(file) => file,
        Err(e) => {
            farewell_early(&mut w, &mut r, Some(&e)).await;
            return Err(e);
        }
    };
    let t = tmp.clone();
    let (mut file, total) = blocking(move || {
        let f = std::fs::File::open(&t)?;
        let len = f.metadata()?.len();
        Ok((f, len))
    })
    .await?;
    let mut offset = 0u64;
    while offset < total {
        if node.forgotten_since(&peer.device_id, since) {
            let e = not_paired();
            farewell_early(&mut w, &mut r, Some(&e)).await;
            return Err(e);
        }
        let len = (total - offset).min(CHUNK as u64) as usize;
        let (f, buf) = blocking(move || {
            use std::io::Read as _;
            let mut buf = vec![0u8; len];
            file.read_exact(&mut buf)?;
            Ok((file, buf))
        })
        .await?;
        file = f;
        let msg = Msg::SnapshotChunk {
            offset,
            total,
            data: b64().encode(&buf),
        };
        write_msg(&mut w, &msg).await?;
        node.hooks
            .stats
            .snapshot_chunks
            .fetch_add(1, Ordering::SeqCst);
        offset += len as u64;
        if let Some(ms) = node.hooks.chunk_delay_ms {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        }
    }
    drop(file);
    farewell_early(&mut w, &mut r, None).await;
    Ok(())
}

/// Schnappschuss in Arbeit. Die Reihenfolge der Felder zählt beim Fallenlassen: erst löschen, dann
/// freigeben.
struct SnapshotFile {
    path: RemoveOnDrop,
    _in_use: InUse,
    work: Work,
}

/// Schreibt den Schnappschuss für das Gerät mit dem Schlüssel `fingerprint`. Unter der Sperre der
/// Bibliothek wird nur geprüft, ob es noch gekoppelt ist. `file` geht an den schreibenden Thread
/// und kommt mit dem Ergebnis zurück: Wartet niemand mehr darauf, verschwindet die Datei trotzdem,
/// und erst nach dem Schreiben.
async fn write_snapshot_file(
    node: &Arc<Node>,
    file: SnapshotFile,
    fingerprint: String,
) -> Result<SnapshotFile> {
    let hooks = node.hooks.clone();
    let hold = move || {
        if let Some(hold) = hooks.hold_snapshot.as_ref() {
            hooks.stats.held_snapshots.fetch_add(1, Ordering::SeqCst);
            while hold.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    };
    let late = hold.clone();
    let (reader, file) = with_store(&node.store, move |s| {
        if s.peer_by_fingerprint(&fingerprint)?.is_none() {
            return Err(not_paired());
        }
        // Ohne Kennung bekäme der Beitretende keine; mit ihr erkennen sich beide später wieder.
        s.ensure_library_id()?;
        let reader = s.open_reader();
        if reader.is_err() {
            // Ohne zweite Verbindung (kein WAL) geht es nur unter der Sperre.
            late();
            s.sync_snapshot(&file.path.0, DEVICE_SETTINGS)?;
        }
        Ok((reader.ok(), file))
    })
    .await?;
    let Some(reader) = reader else {
        return Ok(file);
    };
    let interrupt = reader.get_interrupt_handle();
    file.work.interruptible(move || interrupt.interrupt());
    blocking_result(move || {
        // Bei einem Fehler zuerst die Verbindung schließen, dann `file` fallen lassen.
        let (file, reader) = (file, reader);
        hold();
        write_snapshot(&reader, &file.path.0, DEVICE_SETTINGS)?;
        drop(reader);
        Ok(file)
    })
    .await
}

/// Wartet auf `work` und schickt währenddessen Lebenszeichen. Reißt die Verbindung ab, kommt der
/// Fehler erst nach `work`: So belegt ein Schnappschuss seinen Platz, bis er wirklich fertig ist.
async fn keep_alive<W: AsyncWrite + Unpin, T>(
    w: &mut W,
    every: Duration,
    work: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::pin!(work);
    loop {
        match tokio::time::timeout(every, &mut work).await {
            Ok(done) => return done,
            Err(_) => {
                if let Err(e) = write_msg(w, &Msg::Ping).await {
                    work.await?;
                    return Err(e);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lebenszeichen gehen raus, solange gearbeitet wird; ist die Verbindung weg, wird die Arbeit
    /// trotzdem abgewartet.
    #[tokio::test]
    async fn keep_alive_pings_and_waits_for_the_work() {
        let every = Duration::from_millis(20);
        let (mut a, mut b) = tokio::io::duplex(1024);
        let (go, wait) = oneshot::channel();
        let read = async {
            for _ in 0..3 {
                assert_eq!(read_msg(&mut b).await.unwrap(), Msg::Ping);
            }
            go.send(()).unwrap();
        };
        let work = async {
            wait.await.unwrap();
            Ok(7)
        };
        let (r, ()) = tokio::join!(keep_alive(&mut a, every, work), read);
        assert_eq!(r.unwrap(), 7);

        drop(b);
        let mut done = false;
        let work = async {
            tokio::time::sleep(every * 5).await;
            done = true;
            Ok(())
        };
        assert!(keep_alive(&mut a, every, work).await.is_err());
        assert!(done);
    }

    /// Eine Gesamtfrist über alle Versuche; ein hängender zählt mit.
    #[tokio::test]
    async fn retry_has_one_overall_deadline() {
        let limit = Duration::from_millis(500);
        let start = std::time::Instant::now();
        let r: Result<()> = retry(limit, std::future::pending).await;
        assert!(matches!(&r, Err(SyncError::Io(e)) if e.kind() == std::io::ErrorKind::TimedOut));
        // Der letzte echte Fehler ist aussagekräftiger als „Zeitüberschreitung“.
        let mut n = 0;
        let r: Result<()> = retry(limit, || {
            n += 1;
            let hang = n > 1;
            async move {
                if hang {
                    std::future::pending::<()>().await;
                }
                Err(SyncError::Io(std::io::ErrorKind::ConnectionRefused.into()))
            }
        })
        .await;
        assert!(
            matches!(&r, Err(SyncError::Io(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused),
            "{r:?}"
        );
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}
