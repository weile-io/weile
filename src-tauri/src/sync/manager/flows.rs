//! Koppeln, Beitreten, Wieder verbinden, Verlassen, Prüfen und was beim Zurückspielen einer Sicherung
//! dazugehört.
//!
//! **Beitritt, Reihenfolge** (was ein Absturz jeweils hinterlässt):
//! 1. Nach dem bisherigen Schlüssel fragen und die Adresse suchen: Antwortet der Schlüsselbund oder das
//!    andere Gerät nicht, fällt das auf, bevor etwas geschieht.
//! 2. Notizfenster zu, Agent und Mail-Eingang ruhen ([`Sink::join_begins`]), der Knoten steht.
//! 3. Koppeln mit einem frischen Schlüssel, den es nur im Speicher gibt, und den Schnappschuss laden.
//!    Absturz: hier alles wie vorher; das andere Gerät führt nach der Kopplung einen Eintrag, den man
//!    dort von Hand entfernt.
//! 4. Den Schlüssel unter der Kennung der neuen Bibliothek und der neuen Gerätekennung ablegen. Geht das
//!    nicht, wird nichts ersetzt. Absturz: dazu ein Eintrag im Schlüsselbund, den niemand liest.
//! 5. Ersetzen: Sicherung „vor Sync“ in den Ordner aller Sicherungen (ist er nicht erreichbar, beginnt
//!    der Beitritt nicht), dann in einem Schritt die Datei; sie nennt schon die neue
//!    Gerätekennung. Absturz davor: die alte Bibliothek mit ihrem Schlüssel; danach: die neue mit ihrem.
//!    Zwischen Datei und Eintrag der Gegenstelle fehlt nur diese: Dann hilft „Wieder verbinden“.
//! 6. Einschalten (sobald die neue Bibliothek offen ist), Anhänge holen. Absturz: Der Knoten holt beim
//!    nächsten Start den Rest.
//! 7. Leere Notizen verwerfen, Dienste und Knoten starten, den Schlüssel der alten Bibliothek löschen.

use std::net::SocketAddr;
use std::path::PathBuf;

use weile_sync::{BeforeReplace, JoinError, JoinOptions, PairingRequest, RejectCode};

use super::super::failure::SyncFailureKind as Kind;
use super::super::target::{parse_address, Address, Target};
use super::super::{
    ConnectMode, PairingEnd, PairingResult, PairingView, SyncCheckReport, SyncConnected,
};
use super::*;

/// So lange nimmt „Gerät hinzufügen“ Kopplungen an.
const PAIRING_WINDOW: Duration = Duration::from_secs(5 * 60);
/// So lange darf ein gewähltes Gerät brauchen, um sich im Netz zu melden, wenn die Suche eben erst
/// begonnen hat.
const FIND: Duration = Duration::from_secs(10);
/// Kleinster Abstand zwischen zwei Fortschrittsmeldungen.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// Eine Kopplung wartet auf den Nutzer.
pub(super) struct Asked {
    pub(super) view: PairingView,
    /// `None`: schon beantwortet.
    answer: Option<oneshot::Sender<bool>>,
    /// Welche Frage: Wer fertig ist, räumt nur seine eigene weg.
    mark: Arc<()>,
}

/// Bibliothek und Gerätekennung vor dem Zurückspielen einer Sicherung.
pub struct Before(Option<Pair>);

impl Before {
    pub fn of(s: &Store) -> Self {
        let library = s.library_id().ok().flatten();
        Self(library.map(|library| Pair {
            library,
            device: s.device_id().to_string(),
        }))
    }
}

impl Exclusive {
    /// Nach dem Zurückspielen einer Sicherung: Die Bibliothek ist ein neues Gerät außerhalb jedes
    /// Verbunds. Der Abgleich ist aus, bis der Nutzer ihn wieder will, und der bisherige Schlüssel
    /// wird gelöscht.
    pub fn restored(&self, s: &mut Store, before: Before) {
        let inner = &self.manager.inner;
        if !inner.env.sync_available() {
            return;
        }
        if let Err(e) = switch_off(s) {
            // Ohne Schlüssel und Gegenstellen schaltet ihn auch der nächste Start aus.
            eprintln!("weile: Sync nach dem Zurückspielen nicht ausgeschaltet: {e}");
        }
        if let Before(Some(pair)) = before {
            if !pair.device.is_empty() && pair.device != s.device_id() {
                inner.drop_key(pair);
            }
        }
    }
}

/// Womit verbunden wird.
enum Place {
    Known {
        addrs: Vec<SocketAddr>,
        hash: String,
    },
    /// Noch nicht gefunden: Gerätekennung.
    Unseen(String),
    Typed(Address),
}

/// Hält einen Beitritt oder ein Wiederverbinden zusammen. Räumt beim Fallenlassen auf, auch nach einem
/// Absturz mittendrin.
struct Connecting {
    inner: Arc<Inner>,
    /// Die Dienste der App ruhen; Zahl der Bibliothek von vorher ([`Store::generation`]).
    resting: Option<u64>,
    /// Fällt zuletzt.
    _exclusive: Exclusive,
}

impl Connecting {
    /// Die Dienste der App laufen wieder.
    async fn finish(&mut self, replaced: bool) {
        self.resting = None;
        let sink = self.inner.sink.clone();
        let _ = spawn_blocking(move || sink.join_ended(replaced)).await;
    }
}

impl Drop for Connecting {
    fn drop(&mut self) {
        {
            let mut state = self.inner.state();
            state.cancel = None;
            state.joining = None;
        }
        if let Some(before) = self.resting.take() {
            let inner = self.inner.clone();
            spawn_blocking(move || {
                let now = inner.store.lock().unwrap_or_else(PoisonError::into_inner);
                let replaced = now.generation() != before;
                drop(now);
                inner.sink.join_ended(replaced);
            });
            // Der Knoten stand vielleicht schon.
            self.inner.enqueue(Entry::Wait, |inner, turn| async move {
                inner.reconcile(turn, With::default()).await;
            });
        }
    }
}

/// Ein Beitritt kann beginnen.
struct JoinReady {
    facts: Facts,
    address: SocketAddr,
    /// Hierhin kommt die Sicherung „vor Sync“.
    backups: PathBuf,
    /// Namen der bisherigen Gegenstellen.
    former: Vec<String>,
    /// Bisheriger Schlüssel, falls es einen gibt.
    old: Option<Loaded>,
}

/// Schlüssel für „Wieder verbinden“.
enum Key {
    /// Der bisherige taugt; geladen, falls der Knoten nicht läuft.
    Keep(Option<Loaded>),
    /// Er fehlt, ist unbrauchbar oder im Verbund entfernt, wie diese Bibliothek schon weiß.
    Renew,
}

impl Manager {
    /// „Gerät hinzufügen“: nimmt 5 min lang Kopplungen anderer Geräte an, oder sofort keine mehr.
    pub async fn allow_pairing(&self, on: bool) -> Result<(), SyncFailure> {
        self.available()?;
        self.idle()?;
        self.inner
            .running()?
            .allow_pairing(on.then_some(PAIRING_WINDOW));
        self.inner.sink.emit(SyncEvent::Status);
        Ok(())
    }

    /// Verbindet dieses Gerät mit einem anderen; dort muss „Gerät hinzufügen“ offen sein.
    ///
    /// - [`ConnectMode::Join`]: übernimmt die Bibliothek des anderen Geräts. Die bisherige steht danach
    ///   nur noch in der Sicherung „vor Sync“. Scheitert es vorher, ist alles wie vor dem Aufruf.
    /// - [`ConnectMode::Reconnect`]: koppelt mit einem Gerät derselben Bibliothek, es wird
    ///   zusammengeführt. Schaltet den Abgleich dazu ein und erneuert den Schlüssel, wenn der alte nichts
    ///   mehr taugt; beides bleibt so, auch wenn die Kopplung dann scheitert.
    ///
    /// `confirmed`: So viele Notizen darf ein Beitritt ersetzen (fehlt es, keine). Gibt es hier mehr, geht
    /// nichts an das andere Gerät, und es endet mit [`Kind::MoreNotes`].
    ///
    /// Wartet auf das Ende, also auch auf die Antwort zum Code (Ereignis [`SyncEvent::Pairing`]). Läuft
    /// weiter, auch wenn der Aufrufer nicht mehr wartet; beenden kann es [`Manager::cancel_connect`].
    pub async fn connect_new(
        &self,
        target: Target,
        mode: ConnectMode,
        confirmed: Option<usize>,
    ) -> Result<SyncConnected, SyncFailure> {
        self.available()?;
        let exclusive = self.exclusive()?;
        let place = self.inner.place(target)?;
        if let (Place::Unseen(_), ConnectMode::Join) = (&place, mode) {
            return Err(not_found());
        }
        let cancel = Cancel::default();
        self.inner.state().cancel = Some(cancel.clone());
        let mut connecting = Connecting {
            inner: self.inner.clone(),
            resting: None,
            _exclusive: exclusive,
        };
        let connect = move |inner: Arc<Inner>, turn| async move {
            let own = &mut connecting;
            let done = match mode {
                ConnectMode::Join => match inner
                    .prepare_join(turn, place, confirmed.unwrap_or(0), &cancel, own)
                    .await
                {
                    Ok(ready) => inner.join(turn, ready, &cancel, own).await,
                    Err(e) => Err(inner.not_begun(turn, e).await),
                },
                ConnectMode::Reconnect => match inner.reconnect(turn, place, &cancel).await {
                    Ok(done) => Ok(done),
                    Err(e) => Err(inner.not_begun(turn, e).await),
                },
            };
            drop(connecting);
            done.map_err(|e| match cancel.is_cancelled() {
                // Der eigentliche Fehler ist nur die Folge.
                true if e.kind != Kind::LibraryUnavailable => SyncFailure {
                    still_paired: e.still_paired.clone(),
                    message: tr!("Abgebrochen", "Cancelled"),
                    peer: None,
                    kind: Kind::Cancelled,
                },
                _ => e,
            })
        };
        let task = self.inner.enqueue(Entry::Interrupt, connect);
        task.await.map_err(|_| crashed())?
    }

    /// Antwort des Nutzers: Stimmen die Codes überein? Ohne wartende Frage geschieht nichts.
    pub fn answer_pairing(&self, ok: bool) {
        let answer = {
            let mut state = self.inner.state();
            state.pairing.as_mut().and_then(|p| p.answer.take())
        };
        if let Some(answer) = answer {
            let _ = answer.send(ok);
        }
    }

    /// Bricht [`Manager::connect_new`] ab. Dessen Ergebnis kommt danach, nach höchstens ein paar
    /// Sekunden: So lange meldet sich dieses Gerät beim anderen wieder ab.
    pub fn cancel_connect(&self) -> Result<(), SyncFailure> {
        let Some(cancel) = self.inner.state().cancel.clone() else {
            return Ok(());
        };
        if cancel.is_cancelled() {
            return Ok(());
        }
        if !cancel.cancel() {
            return Err(SyncFailure::new(
                Kind::TooLate,
                tr!(
                    "Die Bibliothek wird schon ersetzt, das lässt sich nicht mehr abbrechen.",
                    "The library is already being replaced, this can no longer be cancelled."
                ),
            ));
        }
        // Beendet auch das Warten auf einen Dialog des Schlüsselbunds. Den Knoten richtet danach dieser
        // hier, siehe Moduldoku von `manager`.
        self.inner
            .enqueue(Entry::Interrupt, |inner, turn| async move {
                inner.reconcile(turn, With::default()).await;
            });
        Ok(())
    }

    /// Entfernt eine Gegenstelle endgültig, auf allen Geräten. Geht auch, während der Abgleich ruht; die
    /// anderen erfahren es dann beim nächsten Mal.
    pub async fn remove(&self, device_id: &str) -> Result<(), SyncFailure> {
        self.available()?;
        self.idle()?;
        let (run, id) = (self.inner.run(), device_id.to_string());
        match run {
            Some(run) => spawn_blocking(move || run.remove_peer(&id))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| SyncFailure::from(&e))?,
            None => {
                let remove = move |s: &mut Store| {
                    s.remove_paired_peer(&id, crate::now())
                        .map_err(|e| e.to_string())
                };
                self.inner.with_store(remove).await?;
            }
        }
        self.inner.state().reports.remove(device_id);
        self.inner.sink.emit(SyncEvent::Status);
        Ok(())
    }

    /// Verlässt den Verbund: meldet dieses Gerät bei den anderen ab, vergisst sie und wirft den Schlüssel
    /// weg. Die Notizen bleiben. Geht auch, wenn niemand erreichbar ist; liefert die Namen der Geräte,
    /// die es nicht bestätigt haben und auf denen dieses von Hand zu entfernen ist.
    pub async fn leave(&self) -> Result<Vec<String>, SyncFailure> {
        self.available()?;
        let exclusive = self.exclusive()?;
        let leave = move |inner: Arc<Inner>, turn| async move {
            let _exclusive = exclusive;
            let left = inner.leave().await;
            inner.reconcile(turn, With::default()).await;
            left
        };
        let task = self.inner.enqueue(Entry::Interrupt, leave);
        task.await.map_err(|_| crashed())?
    }

    /// Prüft gegen die Gegenstelle und repariert Abweichungen.
    pub async fn check(&self, device_id: &str) -> Result<SyncCheckReport, SyncFailure> {
        self.examine(device_id, false).await
    }

    /// Gleicht mit der Gegenstelle alles noch einmal ab und prüft danach.
    pub async fn resync(&self, device_id: &str) -> Result<SyncCheckReport, SyncFailure> {
        self.examine(device_id, true).await
    }

    /// Läuft neben allem anderen und hält nichts auf: Hält der Knoten an, endet es mit
    /// [`Kind::Interrupted`].
    async fn examine(&self, device_id: &str, all: bool) -> Result<SyncCheckReport, SyncFailure> {
        self.available()?;
        self.idle()?;
        let run = self.inner.running()?;
        let _checking = Checking::begin(&self.inner, device_id);
        let checked = if all {
            run.resync_all(device_id).await
        } else {
            run.check_now(device_id).await
        };
        let still = {
            let state = self.inner.state();
            let active = state.active.as_ref();
            active.is_some_and(|a| Arc::ptr_eq(&a.run, &run))
        };
        match checked {
            Ok(report) => {
                let (inner, id) = (self.inner.clone(), device_id.to_string());
                let note = move |s: &mut Store| {
                    let view = SyncCheckReport::new(s, &report);
                    if still {
                        inner.state().note_report(s, &id, report);
                    }
                    Ok(view)
                };
                Ok(self.inner.with_store(note).await?)
            }
            Err(_) if !still => Err(SyncFailure::interrupted()),
            Err(SyncError::Rejected {
                code: None,
                message,
            }) => Err(SyncFailure::new(Kind::NotConnected, message)),
            Err(e) => Err((&e).into()),
        }
    }

    /// Letzter Prüfbericht zu dieser Gegenstelle als JSON, ohne Inhalt von Notizen
    /// ([`CheckReport::diagnostic_json`]).
    pub fn diagnostic(&self, device_id: &str) -> Result<String, SyncFailure> {
        self.available()?;
        let state = self.inner.state();
        let (report, _) = state.reports.get(device_id).ok_or_else(|| {
            SyncFailure::new(
                Kind::NoReport,
                tr!(
                    "Für dieses Gerät gibt es noch keinen Prüfbericht. Bitte zuerst prüfen.",
                    "There is no check report for this device yet. Please run a check first."
                ),
            )
        })?;
        Ok(report.diagnostic_json())
    }
}

/// Solange es das gibt, zeigt der Zustand, dass geprüft wird.
struct Checking<'a>(&'a Inner, &'a str);

impl<'a> Checking<'a> {
    fn begin(inner: &'a Inner, device_id: &'a str) -> Self {
        inner.state().checking.push(device_id.to_string());
        inner.sink.emit(SyncEvent::Status);
        Checking(inner, device_id)
    }
}

impl Drop for Checking<'_> {
    fn drop(&mut self) {
        {
            let mut state = self.0.state();
            if let Some(at) = state.checking.iter().position(|id| id == self.1) {
                state.checking.swap_remove(at);
            }
        }
        self.0.sink.emit(SyncEvent::Status);
    }
}

impl Inner {
    fn run(&self) -> Option<Arc<Running>> {
        self.state().active.as_ref().map(|a| a.run.clone())
    }

    /// Der laufende Knoten oder warum es keinen gibt.
    fn running(&self) -> Result<Arc<Running>, SyncFailure> {
        let state = self.state();
        match (&state.active, &state.error) {
            (Some(active), _) => Ok(active.run.clone()),
            (None, Some(e)) => Err(e.clone().into()),
            (None, None) => Err(SyncFailure::new(
                Kind::NotRunning,
                tr!(
                    "Sync ist ausgeschaltet oder pausiert",
                    "Sync is switched off or paused"
                ),
            )),
        }
    }

    fn place(&self, target: Target) -> Result<Place, SyncFailure> {
        Ok(match target {
            Target::Address { text } => {
                Place::Typed(parse_address(&text, self.env.default_sync_port())?)
            }
            Target::Found { device_id } => {
                self.seen(&device_id).unwrap_or(Place::Unseen(device_id))
            }
        })
    }

    fn seen(&self, device_id: &str) -> Option<Place> {
        let state = self.state();
        let found = state.found.iter().find(|f| f.device_id == device_id)?;
        Some(Place::Known {
            addrs: found.addrs.clone(),
            hash: found.library_hash.clone(),
        })
    }

    /// Die erste Adresse, unter der dort jemand antwortet.
    async fn locate(&self, place: Place, cancel: &Cancel) -> Result<SocketAddr, SyncFailure> {
        let search = async {
            let addrs = match place {
                Place::Known { addrs, .. } => addrs,
                Place::Typed(address) => address.lookup().await,
                Place::Unseen(id) => {
                    let end = Instant::now() + FIND;
                    loop {
                        if let Some(Place::Known { addrs, .. }) = self.seen(&id) {
                            break addrs;
                        }
                        if Instant::now() > end {
                            return Err(not_found());
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            };
            let first = weile_sync::first_reachable(&addrs).await;
            first.ok_or_else(SyncFailure::unreachable)
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(SyncFailure::cancelled()),
            found = search => found,
        }
    }

    /// Gescheitert, ohne dass sich an der Bibliothek etwas geändert hätte. Schon mit dem Einreihen wurden
    /// frühere Abläufe und weitere Versuche beendet; hier geht es weiter, ohne den Schlüsselbund noch
    /// einmal zu fragen.
    async fn not_begun(self: &Arc<Self>, turn: Turn, e: SyncFailure) -> SyncFailure {
        self.reconcile(turn, With::after_failure()).await;
        let mut state = self.state();
        let idle = state.active.is_none() && state.waiting.is_none() && state.view.settings.enabled;
        if idle && e.kind == Kind::KeychainUnavailable {
            let problem = StartProblem::KeychainUnavailable;
            state.error = Some(StartError::new(problem, e.message.clone()));
        }
        e
    }

    // ------------------------------------------------------------------------ Wieder verbinden

    async fn reconnect(
        self: &Arc<Self>,
        turn: Turn,
        place: Place,
        cancel: &Cancel,
    ) -> Result<SyncConnected, SyncFailure> {
        let facts = self.ready().await?;
        // Vor allem anderen: Ein neuer Schlüssel vergisst die Gegenstellen.
        if let Place::Known { hash, .. } = &place {
            if *hash != weile_sync::library_hash(&facts.library) {
                return Err(SyncFailure::new(
                    Kind::OtherLibrary,
                    tr!(
                        "Das Gerät gehört zu einer anderen Bibliothek.",
                        "The device belongs to a different library."
                    ),
                ));
            }
        }
        let mut renewed = false;
        match self.usable_key(&facts, turn).await? {
            Key::Renew => {
                self.new_key(turn).await?;
                renewed = true;
            }
            Key::Keep(loaded) => {
                let pair = Pair::of(&facts);
                self.with_store(move |s| {
                    pair.check(s)?;
                    switch_on(s, true)
                })
                .await?;
                let with = With {
                    loaded,
                    ..With::default()
                };
                self.reconcile(turn, with).await;
            }
        }
        let mut run = self.running()?;
        let address = self.locate(place, cancel).await?;
        let mut paired = run.pair_with(address, cancel).await;
        if !renewed && self.only_removed_there(&paired).await? {
            // Hier noch nicht bekannt, weil beide lange nicht verbunden waren. Einen Code gab es noch
            // nicht.
            self.new_key(turn).await?;
            run = self.running()?;
            paired = run.pair_with(address, cancel).await;
        }
        let peer = match paired {
            Ok(peer) => peer,
            Err(e) => {
                let there = e.peer_fingerprint.clone();
                let who = move |s: &mut Store| {
                    let rows = paired_rows(s).map_err(|e| e.to_string())?;
                    let row = rows
                        .into_iter()
                        .find(|p| Some(&p.fingerprint) == there.as_ref());
                    Ok(row.map(|p| p.device_id))
                };
                return Err(SyncFailure {
                    peer: self.with_store(who).await?,
                    ..refused(&e.error)
                });
            }
        };
        run.connect(&peer.device_id, vec![address]);
        Ok(SyncConnected {
            joined: false,
            former_peers: Vec::new(),
            warning: None,
        })
    }

    /// Die Bibliothek hat, was der Abgleich braucht, und die App läuft weiter.
    async fn ready(&self) -> Result<Facts, SyncFailure> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(SyncFailure::interrupted());
        }
        let facts = self.facts().await?;
        check_ids(&facts)?;
        Ok(facts)
    }

    async fn usable_key(self: &Arc<Self>, facts: &Facts, turn: Turn) -> Result<Key, SyncFailure> {
        let (runs, waits) = {
            let state = self.state();
            let runs = state.active.as_ref().is_some_and(|a| a.fits(facts));
            (runs, state.waiting.as_ref().is_some_and(|l| l.fits(facts)))
        };
        if runs {
            let inner = self.clone();
            let gone = self.with_store(move |s| {
                let state = inner.state();
                let Some(active) = &state.active else {
                    return Ok(false);
                };
                s.peer_removed(&active.fingerprint)
                    .map_err(|e| e.to_string())
            });
            return Ok(if gone.await? {
                Key::Renew
            } else {
                Key::Keep(None)
            });
        }
        if waits {
            return Ok(Key::Keep(None));
        }
        let account = account(&facts.library, &facts.device);
        let load = move |keys: &dyn KeyStore| match load_identity(keys, &account, false) {
            Err(KeyError::Unusable) => Ok(None),
            r => r,
        };
        // Auch ohne Gegenstellen kein neuer Schlüssel unter der alten Kennung: Nach dem Verlassen
        // kennen die anderen Geräte sie womöglich noch mit dem früheren.
        let Some(identity) = self.with_keys(turn, load).await? else {
            return Ok(Key::Renew);
        };
        let fp = identity.fingerprint();
        let removed = self.with_store(move |s| s.peer_removed(&fp).map_err(|e| e.to_string()));
        Ok(if removed.await? {
            Key::Renew
        } else {
            Key::Keep(Some(Loaded::new(facts, identity)))
        })
    }

    /// Das andere Gerät sagt, dass dieses entfernt ist, und sonst verliert niemand etwas: Es ist das
    /// einzige, mit dem dieses gekoppelt ist (bewiesen durch seinen Schlüssel), oder es gibt keines.
    async fn only_removed_there(
        &self,
        paired: &Result<weile_core::SyncPeer, weile_sync::PairError>,
    ) -> Result<bool, SyncFailure> {
        let Err(weile_sync::PairError {
            error:
                SyncError::Rejected {
                    code: Some(RejectCode::Removed),
                    ..
                },
            peer_fingerprint,
        }) = paired
        else {
            return Ok(false);
        };
        let there = peer_fingerprint.clone();
        let only = move |s: &mut Store| {
            let rows = paired_rows(s).map_err(|e| e.to_string())?;
            Ok(rows.iter().all(|p| Some(&p.fingerprint) == there.as_ref()))
        };
        Ok(self.with_store(only).await?)
    }

    // -------------------------------------------------------------------------------- Beitreten

    /// Alles, was noch nichts verändert; am Ende ruhen die Dienste der App.
    async fn prepare_join(
        &self,
        turn: Turn,
        place: Place,
        confirmed: usize,
        cancel: &Cancel,
        connecting: &mut Connecting,
    ) -> Result<JoinReady, SyncFailure> {
        let facts = self.ready().await?;
        let paths = (self.paths)();
        let folder = paths.clone();
        let look = move |s: &mut Store| {
            let backups = folder.backups(s);
            let rows = paired_rows(s).map_err(|e| e.to_string())?;
            let former = rows.into_iter().map(|p| p.name).collect::<Vec<_>>();
            let notes = s.document_count().map_err(|e| e.to_string())?;
            Ok((backups, former, s.generation(), notes))
        };
        let (backups, former, generation, notes) = self.with_store(look).await?;
        not_more_than(notes, confirmed)?;
        // Ohne die Bibliothek zu sperren: Ein Netzlaufwerk kann sich Zeit lassen.
        let backups = spawn_blocking(move || paths.check_backups(&backups).map(|_| backups))
            .await
            .map_err(|e| e.to_string())??;
        let own = account(&facts.library, &facts.device);
        // Fehlt er oder ist er unbrauchbar, stört das den Beitritt nicht. Sonst startet der Knoten damit
        // wieder, falls der Beitritt scheitert, ohne noch einmal zu fragen.
        let load = move |keys: &dyn KeyStore| match load_identity(keys, &own, false) {
            Err(KeyError::Unusable) => Ok(None),
            r => r,
        };
        let old = self.with_keys(turn, load).await?;
        let old = old.map(|identity| Loaded::new(&facts, identity));
        let begin = async {
            let address = self.locate(place, cancel).await?;
            let sink = self.sink.clone();
            spawn_blocking(move || sink.join_begins())
                .await
                .map_err(|e| e.to_string())??;
            connecting.resting = Some(generation);
            // Schlüsselbund und Suche können Minuten gedauert haben, und erst jetzt ruhen Agent und
            // Mail-Eingang.
            let count = |s: &mut Store| s.document_count().map_err(|e| e.to_string());
            not_more_than(self.with_store(count).await?, confirmed)?;
            Ok(address)
        };
        match begin.await {
            Ok(address) => Ok(JoinReady {
                facts,
                address,
                backups,
                former,
                old,
            }),
            Err(e) => {
                if connecting.resting.is_some() {
                    connecting.finish(false).await;
                }
                let mut state = self.state();
                if state.active.is_none() {
                    state.waiting = old;
                }
                Err(e)
            }
        }
    }

    /// Reihenfolge und Absturz: siehe Moduldoku.
    async fn join(
        self: &Arc<Self>,
        turn: Turn,
        ready: JoinReady,
        cancel: &Cancel,
        connecting: &mut Connecting,
    ) -> Result<SyncConnected, SyncFailure> {
        let JoinReady {
            facts,
            address,
            backups,
            former,
            old,
        } = ready;
        self.stop().await;
        let new = NewKey::default();
        let joined = self
            .take_library(&facts, address, backups, &new, cancel)
            .await;
        let prepared = new
            .pair
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let refused = new
            .refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let (warning, loaded) = match joined {
            Ok(identity) => {
                self.tidy_up().await;
                (None, prepared.map(|pair| Loaded { pair, identity }))
            }
            Err(e) => {
                let failure = refused.unwrap_or_else(|| failure_of(&e));
                if let SyncError::Unavailable(text) = &e.error {
                    connecting.resting = None;
                    self.sink.library_unavailable(text);
                    return Err(failure);
                }
                if !e.replaced {
                    if let Some(pair) = prepared {
                        self.drop_key(pair);
                    }
                    connecting.finish(false).await;
                    let with = With {
                        loaded: old,
                        ..With::default()
                    };
                    self.reconcile(turn, with).await;
                    return Err(failure);
                }
                // Die neue Bibliothek ist da, aber die Kopplung zurückgenommen und der Schlüssel damit
                // verbraucht: weiter als neues Gerät, bereit zum Wiederverbinden.
                self.tidy_up().await;
                if self.new_key(turn).await.is_err() {
                    if let Some(pair) = prepared {
                        self.drop_key(pair);
                    }
                }
                (Some(failure), None)
            }
        };
        self.drop_key(Pair::of(&facts));
        self.state().reports.clear();
        connecting.finish(true).await;
        let with = With {
            loaded,
            ..With::default()
        };
        self.reconcile(turn, with).await;
        Ok(SyncConnected {
            joined: true,
            former_peers: former,
            warning,
        })
    }

    /// Koppeln, laden, ersetzen. Liefert auch den Schlüssel, unter dem gekoppelt wurde.
    async fn take_library(
        self: &Arc<Self>,
        facts: &Facts,
        address: SocketAddr,
        backups: PathBuf,
        new: &NewKey,
        cancel: &Cancel,
    ) -> Result<Identity, JoinError> {
        // Immer ein frischer: Jeder Fehler nach der Kopplung verbraucht ihn.
        let fresh = Identity::generate().and_then(|identity| {
            let copy = Identity::from_pkcs8(&identity.to_pkcs8())?;
            Ok((identity, copy))
        });
        let (identity, copy) = fresh.map_err(|error| JoinError {
            error,
            key_given_up: false,
            still_paired: None,
            replaced: false,
        })?;
        let paths = (self.paths)();
        let before_replace =
            self.save_new_key(new, identity.to_pkcs8(), paths.clone(), backups.clone());
        let mut config = weile_sync::Config::new(
            self.store.clone(),
            identity,
            facts.settings.name.clone(),
            env!("CARGO_PKG_VERSION").into(),
            // Beim Beitritt lauscht niemand.
            SocketAddr::new(self.net.ip, 0),
            paths.db_dir,
            backups,
        );
        config.test = self.net.hooks.clone();
        let (requests, asked) = mpsc::channel(1);
        tokio::spawn(ask(Arc::downgrade(self), asked));
        let (progress, phases) = watch::channel(JoinPhase::WaitingForCode);
        let showing = tokio::spawn(self.clone().show_progress(phases));
        let options = JoinOptions {
            progress: Some(&progress),
            cancel: Some(cancel),
            before_replace: Some(before_replace),
        };
        let dir = &paths.config_dir;
        let joined = weile_sync::join_with(&config, dir, address, &requests, options).await;
        drop(progress);
        let _ = showing.await;
        joined.map(|_| copy)
    }

    /// Legt den neuen Schlüssel ab, sobald beide Kennungen bekannt sind, und merkt sich, wo. Wird das
    /// Warten darauf abgebrochen, läuft der Zugriff weiter; [`Inner::drop_key`] kommt danach dran.
    ///
    /// Vorher noch einmal die Frage, ob sich die alte Bibliothek sichern lässt: Seit dem Beginn können
    /// Minuten vergangen sein.
    fn save_new_key(
        &self,
        new: &NewKey,
        key: Vec<u8>,
        paths: Paths,
        backups: PathBuf,
    ) -> BeforeReplace {
        let (keys, gate, new) = (self.keys.clone(), self.key_gate.clone(), new.clone());
        Box::new(move |library, device| {
            let refuse = |failure: SyncFailure| {
                let text = failure.message.clone();
                *new.refused.lock().unwrap_or_else(PoisonError::into_inner) = Some(failure);
                text
            };
            paths.check_backups(&backups).map_err(refuse)?;
            let _gate = gate.blocking_lock();
            let place = account(&library, &device);
            let pair = Pair { library, device };
            *new.pair.lock().unwrap_or_else(PoisonError::into_inner) = Some(pair);
            keys.save(&place, &key)
                .map_err(|text| refuse(SyncFailure::new(Kind::KeychainUnavailable, text)))
        })
    }

    /// Wie beim Öffnen einer Bibliothek: leere Notizen verwerfen; dazu den Abgleich einschalten.
    async fn tidy_up(&self) {
        let tidy = |s: &mut Store| {
            if let Err(e) = s.discard_empty_documents() {
                eprintln!("weile: Leere Notizen nicht aufgeräumt: {e}");
            }
            switch_on(s, true)
        };
        if let Err(e) = self.with_store(tidy).await {
            eprintln!("weile: Sync nach dem Beitritt nicht eingeschaltet: {e}");
        }
    }

    /// Meldet den Fortschritt, höchstens alle [`PROGRESS_EVERY`], bis der Beitritt zu Ende ist. Sobald
    /// die neue Bibliothek offen ist, wird der Abgleich in ihr eingeschaltet: Wird Weile beendet,
    /// während noch Anhänge kommen, holt ihn der nächste Start nach.
    async fn show_progress(self: Arc<Self>, mut phases: watch::Receiver<JoinPhase>) {
        let mut on = false;
        loop {
            let phase = *phases.borrow_and_update();
            self.state().joining = Some(phase);
            self.sink.emit(SyncEvent::JoinProgress(phase.into()));
            if matches!(phase, JoinPhase::Attachments { .. }) && !on {
                on = true;
                let _ = self.with_store(|s| switch_on(s, true)).await;
            }
            tokio::time::sleep(PROGRESS_EVERY).await;
            if phases.changed().await.is_err() {
                return;
            }
        }
    }

    // -------------------------------------------------------------------------------- Verlassen

    async fn leave(self: &Arc<Self>) -> Result<Vec<String>, SyncFailure> {
        let facts = self.ready().await?;
        let missing = match self.run() {
            Some(run) => run.leave().await,
            None => {
                let names = |s: &mut Store| {
                    let rows = paired_rows(s).map_err(|e| e.to_string())?;
                    Ok(rows.into_iter().map(|p| p.name).collect())
                };
                self.with_store(names).await?
            }
        };
        self.stop().await;
        let pair = Pair::of(&facts);
        let own = pair.clone();
        self.with_store(move |s| {
            own.check(s)?;
            // Zuerst aus: Bricht es danach ab, startet nichts mehr mit dem verbrauchten Schlüssel, und
            // ein zweiter Versuch räumt den Rest weg.
            switch_off(s)?;
            s.leave_sync().map_err(|e| e.to_string())
        })
        .await?;
        self.drop_key(pair);
        self.state().reports.clear();
        Ok(missing)
    }
}

/// Was der Haken vor dem Ersetzen über den neuen Schlüssel weiß.
#[derive(Clone, Default)]
struct NewKey {
    /// Wo er liegt oder liegen sollte.
    pair: Arc<Mutex<Option<Pair>>>,
    /// Warum er sich nicht ablegen ließ.
    refused: Arc<Mutex<Option<SyncFailure>>>,
}

/// Zeigt dem Nutzer die Codes der Kopplungen aus `requests`, eine nach der anderen.
pub(super) async fn ask(inner: Weak<Inner>, mut requests: mpsc::Receiver<PairingRequest>) {
    while let Some(mut request) = requests.recv().await {
        let (tx, mut answer) = oneshot::channel();
        let mut view = PairingView {
            code: request.code.clone(),
            name: request.peer_name.clone(),
            confirmed: false,
            incoming: request.incoming,
            joining: request.joining,
        };
        let mark = Arc::new(());
        let show = |view: PairingView, answer| {
            if let Some(inner) = inner.upgrade() {
                inner.state().pairing = Some(Asked {
                    view: view.clone(),
                    answer,
                    mark: mark.clone(),
                });
                inner.sink.emit(SyncEvent::Pairing(Some(view)));
            }
        };
        let (shown, end) = (Instant::now(), view.name.clone());
        show(view.clone(), Some(tx));
        let mut declined = false;
        let paired = tokio::select! {
            ok = &mut answer => {
                let ok = ok.unwrap_or(false);
                request.answer(ok);
                declined = !ok;
                if ok {
                    view.confirmed = true;
                    show(view, None);
                }
                request.ended().await
            }
            paired = request.ended() => paired,
        };
        let Some(inner) = inner.upgrade() else {
            return;
        };
        let own = {
            let mut state = inner.state();
            let own = |p: &mut Asked| Arc::ptr_eq(&p.mark, &mark);
            state.pairing.take_if(own).is_some()
        };
        if own {
            inner.sink.emit(SyncEvent::Pairing(None));
        }
        if request.incoming {
            inner.sink.emit(SyncEvent::PairingEnded(PairingEnd {
                name: end,
                result: pairing_result(paired, declined, shown.elapsed()),
            }));
        }
    }
}

/// `waited`: so lange stand der Code da.
pub(super) fn pairing_result(paired: bool, declined: bool, waited: Duration) -> PairingResult {
    // Die Frist begann mit der Verbindung, also etwas vor dem Code.
    let limit = weile_sync::PAIRING_TIMEOUT - Duration::from_secs(5);
    match (paired, declined) {
        (true, _) => PairingResult::Paired,
        (_, true) => PairingResult::Declined,
        _ if waited >= limit => PairingResult::TimedOut,
        _ => PairingResult::Cancelled,
    }
}

/// Ein Beitritt ersetzt nie mehr Notizen, als der Nutzer bestätigt hat.
fn not_more_than(notes: usize, confirmed: usize) -> Result<(), SyncFailure> {
    if notes <= confirmed {
        return Ok(());
    }
    Err(SyncFailure::new(
        Kind::MoreNotes,
        tr!(
            "Auf diesem Gerät gibt es inzwischen {notes} Notizen. Bitte noch einmal bestätigen.",
            "There are {notes} notes on this device by now. Please confirm again."
        ),
    ))
}

/// Fehler beim Wiederverbinden.
fn refused(e: &SyncError) -> SyncFailure {
    let failure = SyncFailure::from(e);
    if failure.kind != Kind::Removed {
        return failure;
    }
    SyncFailure::new(
                Kind::Removed,
                tr!(
                    "Das andere Gerät hat dieses aus dem Verbund entfernt. Zum Verbinden braucht dieses Gerät einen neuen Schlüssel. Damit enden auch seine Kopplungen mit den übrigen Geräten; sie sind danach neu zu koppeln.",
                    "The other device removed this one from the group. To connect, this device needs a new key. That also ends its pairings with the remaining devices; they have to be paired again afterwards."
                ),
            )
}

/// Der Ablauf ist abgestürzt; aufgeräumt ist.
fn crashed() -> SyncFailure {
    SyncFailure::from(tr!(
        "Weile ist auf einen unerwarteten Fehler gestoßen. Bitte noch einmal versuchen.",
        "Weile ran into an unexpected error. Please try again."
    ))
}

fn not_found() -> SyncFailure {
    SyncFailure::new(
        Kind::NotFound,
        tr!(
            "Das Gerät meldet sich nicht mehr im Netz. Bitte noch einmal suchen oder seine Adresse eingeben.",
            "The device is no longer visible on the network. Please search again or enter its address."
        ),
    )
}

/// Fehler eines Beitritts; `still_paired` nennt das Gerät, auf dem noch etwas zu tun ist.
fn failure_of(e: &JoinError) -> SyncFailure {
    let failure = SyncFailure::from(&e.error);
    SyncFailure {
        still_paired: e.still_paired.clone(),
        ..failure
    }
}

fn switch_off(s: &mut Store) -> Result<(), String> {
    let off = Value::Bool(false);
    s.set_setting(ENABLED_SETTING, &off)
        .and_then(|_| s.set_setting(PAUSED_SETTING, &off))
        .map_err(|e| e.to_string())
}
