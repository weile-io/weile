//! Abläufe zwischen zwei Geräten: zwei Manager in einem Prozess über `127.0.0.1`.

use std::sync::atomic::Ordering::SeqCst;

use weile_core::backup::Reason;
use weile_core::sync::device;
use weile_core::SyncPeer;
use weile_sync::TestHooks;

use super::super::failure::SyncFailureKind as Kind;
use super::super::target::Target;
use super::super::{
    titles, ConnectMode, PairingResult, SyncCheckReport, SyncConflictView, SyncConnected,
    SyncQuestionView,
};
use super::tests::{ends, local, open, rig, rig_with, wait, wait_or, Rig};
use super::*;

const TZ: &str = "Europe/Berlin";

type Connected = Result<SyncConnected, SyncFailure>;

fn with_hooks(hooks: TestHooks) -> Rig {
    rig_with(Env::Dev, Net { hooks, ..local() }, |_| {})
}

/// Gibt einen Testhaken am Testende frei; sonst wartete die Laufzeit nach einem Fehler ewig.
struct Release(Arc<AtomicBool>);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.store(false, SeqCst);
    }
}

fn held() -> (Arc<AtomicBool>, Release) {
    let hold = Arc::new(AtomicBool::new(true));
    (hold.clone(), Release(hold))
}

/// Was von einem Gerät nach einem gescheiterten Beitritt übrig bleiben muss.
#[derive(Debug, Clone, PartialEq)]
struct Snapshot {
    library: Option<String>,
    device: String,
    peers: Vec<SyncPeer>,
    settings: Vec<Option<Value>>,
    root: String,
    keys: Vec<(String, Vec<u8>)>,
    running: bool,
}

impl Rig {
    fn note(&self, title: &str) -> String {
        let mut s = self.store.lock().unwrap();
        s.create_topic(crate::now(), TZ, title).unwrap().id
    }

    pub fn has(&self, id: &str) -> bool {
        self.store.lock().unwrap().get_document(id).is_ok()
    }

    fn root(&self) -> String {
        self.store.lock().unwrap().sync_digest().unwrap().root
    }

    fn library(&self) -> Option<String> {
        self.store.lock().unwrap().library_id().unwrap()
    }

    fn accounts(&self) -> Vec<String> {
        let keys = self.keys.keys.lock().unwrap();
        let mut accounts: Vec<String> = keys.keys().cloned().collect();
        accounts.sort();
        accounts
    }

    /// Der eine Schlüssel im Schlüsselbund ist der für Bibliothek und Gerätekennung von jetzt.
    async fn only_own_key(&self) {
        let own = account(&self.library().unwrap(), &self.device());
        wait("nur der eigene Schlüssel", || {
            self.accounts() == [own.clone()]
        })
        .await;
    }

    fn snapshot(&self) -> Snapshot {
        let keys = self.keys.keys.lock().unwrap().clone();
        let mut keys: Vec<_> = keys.into_iter().collect();
        keys.sort();
        let peers = self.store.lock().unwrap().sync_peers().unwrap();
        let all = [ENABLED_SETTING, PAUSED_SETTING, PORT_SETTING, NAME_SETTING];
        Snapshot {
            library: self.library(),
            device: self.device(),
            peers,
            settings: all.iter().map(|k| self.saved(k)).collect(),
            root: self.root(),
            keys,
            running: self.listens(),
        }
    }

    fn backups(&self, reason: &str) -> Vec<std::path::PathBuf> {
        let Ok(dir) = std::fs::read_dir(self.dir().join("lib/backups")) else {
            return Vec::new();
        };
        let files = dir.map(|e| e.unwrap().path());
        files
            .filter(|p| p.file_name().unwrap().to_string_lossy().contains(reason))
            .collect()
    }

    pub fn target(&self) -> Target {
        let text = self.manager.addr().unwrap().to_string();
        Target::Address { text }
    }

    fn connect(&self, to: Target, mode: ConnectMode) -> JoinHandle<Connected> {
        let m = self.manager.clone();
        tokio::spawn(async move { m.connect_new(to, mode, Some(100)).await })
    }

    /// Wartet auf den Code.
    async fn code(&self) -> String {
        let code = || self.manager.status().pairing.filter(|p| !p.confirmed);
        wait("Code", || code().is_some()).await;
        code().unwrap().code
    }

    pub async fn answer(&self, ok: bool) {
        self.code().await;
        self.manager.answer_pairing(ok);
    }

    fn services(&self) -> Vec<String> {
        std::mem::take(&mut self.log.services.lock().unwrap())
    }

    fn peer_ids(&self) -> Vec<String> {
        let peers = self.manager.status().peers;
        peers.into_iter().map(|p| p.device_id).collect()
    }
}

/// Beide sehen denselben Code; erst dann antworten sie.
async fn both_answer(a: &Rig, ok_a: bool, b: &Rig, ok_b: bool) {
    assert_eq!(a.code().await, b.code().await);
    a.manager.answer_pairing(ok_a);
    b.manager.answer_pairing(ok_b);
}

/// `b` verbindet sich mit `a`, beide bestätigen.
async fn connect(b: &Rig, a: &Rig, mode: ConnectMode) -> Connected {
    a.manager.allow_pairing(true).await.unwrap();
    let connecting = b.connect(a.target(), mode);
    both_answer(a, true, b, true).await;
    ends(connecting).await.unwrap()
}

/// `a` mit eingeschaltetem Abgleich, `b` ist beigetreten.
async fn joined_with(a: Rig, b: Rig) -> (Rig, Rig) {
    a.manager.enable().await.unwrap();
    let done = connect(&b, &a, ConnectMode::Join).await.unwrap();
    assert_eq!((done.joined, done.warning), (true, None));
    connected(&a, &b).await;
    (a, b)
}

async fn connected(a: &Rig, b: &Rig) {
    for (r, other) in [(a, b), (b, a)] {
        let id = other.device();
        wait("verbunden", || {
            let peers = r.manager.status().peers;
            peers.iter().any(|p| p.device_id == id && p.connected)
        })
        .await;
    }
}

async fn same(a: &Rig, b: &Rig) {
    wait("gleicher Stand", || a.root() == b.root()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_replaces_the_library_and_syncs_both_ways() {
    let (hold, release) = held();
    let entered = Arc::new(AtomicBool::new(false));
    let (h, e) = (hold.clone(), entered.clone());
    let a = rig();
    let b = with_hooks(TestHooks {
        before_replace: Some(Arc::new(move || {
            e.store(true, SeqCst);
            while h.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        })),
        ..Default::default()
    });
    let (before_a, before_b) = (a.note("A vorher"), b.note("B vorher"));
    b.save("language", Value::String("en".into()));
    let empty = {
        let mut s = b.store.lock().unwrap();
        s.create_document(crate::now(), TZ, None).unwrap().id
    };
    let (old_library, old_device) = (b.library(), b.device());
    a.manager.enable().await.unwrap();
    b.manager.enable().await.unwrap();
    a.manager.allow_pairing(true).await.unwrap();
    assert!(a.manager.status().pairing_until.is_some());
    let joining = b.connect(a.target(), ConnectMode::Join);
    b.code().await;
    let late_b = b.note("B im Beitritt");
    both_answer(&a, true, &b, true).await;
    wait("Ersetzen beginnt", || entered.load(SeqCst)).await;
    // Zuerst liegt der neue Schlüssel bereit; der alte ist noch da.
    assert_eq!(b.accounts().len(), 2);
    assert_eq!(b.backups("sync"), [] as [std::path::PathBuf; 0]);
    let during = a.note("A währenddessen");
    drop(release);
    let done = ends(joining).await.unwrap().unwrap();
    assert_eq!((done.joined, done.warning), (true, None));
    assert_eq!(b.services(), ["ruht", "neu"]);

    assert_eq!(b.library(), a.library());
    assert_ne!(b.library(), old_library);
    assert_ne!(b.device(), old_device);
    b.only_own_key().await;
    assert!(!b.has(&before_b) && !b.has(&empty));
    // Die Einstellungen dieses Geräts bleiben.
    assert_eq!(b.saved("language"), Some(Value::String("en".into())));
    // Die bisherige Bibliothek steht in der Sicherung „vor Sync“.
    let backups = b.backups("sync");
    assert_eq!(backups.len(), 1);
    let old = Store::open(&backups[0]).unwrap();
    assert!(old.get_document(&before_b).is_ok());
    assert!(old.get_document(&late_b).is_ok());
    drop(old);

    connected(&a, &b).await;
    let after = [a.note("A danach"), b.note("B danach")];
    for id in [&before_a, &during, &after[0], &after[1]] {
        wait("überall angekommen", || a.has(id) && b.has(id)).await;
    }
    same(&a, &b).await;
    let s = b.manager.status();
    assert!(s.enabled && s.running && !s.busy && s.error.is_none());
    assert_eq!((s.pairing, s.joining), (None, None));
    // Fortschritt der Reihe nach, zuletzt keine Anhänge mehr offen.
    let events = b.log.events.lock().unwrap().clone();
    assert!(events.contains(&SyncEvent::Pairing(None)));
    let mut progress = events.iter().filter_map(|e| match e {
        SyncEvent::JoinProgress(p) => Some(*p),
        _ => None,
    });
    let last = progress.next_back();
    let done = |p| matches!(p, super::super::JoinProgress::Attachments { left: 0, done, total } if done == total);
    assert!(last.is_some_and(done), "{last:?}");
    // Nach einem Neustart der App läuft es mit dem abgelegten Schlüssel weiter.
    b.manager.suspend().await;
    b.manager.start_if_enabled().await;
    connected(&a, &b).await;
}

/// Mehr Notizen als bestätigt: Es geht nichts an das andere Gerät, auch wenn niemand eine Zahl nennt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_replaces_no_more_notes_than_confirmed() {
    let (a, b) = (rig(), rig());
    a.manager.enable().await.unwrap();
    a.manager.allow_pairing(true).await.unwrap();
    for i in 0..3 {
        b.note(&format!("B {i}"));
    }
    let before = b.snapshot();
    for confirmed in [None, Some(0), Some(2)] {
        let e = b
            .manager
            .connect_new(a.target(), ConnectMode::Join, confirmed)
            .await
            .unwrap_err();
        assert_eq!(e.kind, Kind::MoreNotes);
        assert!(e.message.contains("3 Notizen"), "{e}");
        assert_eq!(b.snapshot(), before);
        assert_eq!(b.services(), [] as [String; 0]);
    }
    assert_eq!(a.manager.status().pairing, None);
    assert_eq!(outcomes(&a), []);
    // Genau so viele, oder weniger als bestätigt, sind in Ordnung.
    let m = b.manager.clone();
    let to = a.target();
    let joining = tokio::spawn(async move { m.connect_new(to, ConnectMode::Join, Some(3)).await });
    both_answer(&a, true, &b, true).await;
    assert!(ends(joining).await.unwrap().unwrap().joined);
}

/// Bis die Dienste ruhen, vergehen womöglich Minuten (Schlüsselbund, Suche); was bis dahin dazukam, hat
/// niemand bestätigt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn notes_added_before_the_services_rest_are_counted() {
    let (a, b) = (rig(), rig());
    a.manager.enable().await.unwrap();
    a.manager.allow_pairing(true).await.unwrap();
    b.note("B vorher");
    let late = Arc::new(Mutex::new(None));
    let (store, id) = (b.store.clone(), late.clone());
    *b.log.on_begin.lock().unwrap() = Some(Box::new(move || {
        let mut s = store.lock().unwrap();
        let note = s.create_topic(crate::now(), TZ, "B noch schnell").unwrap();
        *id.lock().unwrap() = Some(note.id);
    }));
    let before = (b.library(), b.device(), b.accounts());
    let connecting = b
        .manager
        .connect_new(a.target(), ConnectMode::Join, Some(1));
    let e = ends(connecting).await.unwrap_err();
    assert_eq!(e.kind, Kind::MoreNotes);
    assert!(e.message.contains("2 Notizen"), "{e}");
    // Das andere Gerät hat davon nichts bemerkt, und hier läuft alles weiter.
    assert_eq!((b.library(), b.device(), b.accounts()), before);
    assert!(b.has(&late.lock().unwrap().clone().unwrap()));
    assert_eq!(b.services(), ["ruht", "wie vorher"]);
    assert_eq!((a.manager.status().pairing, outcomes(&a)), (None, vec![]));
    assert!(!b.manager.status().busy);
}

/// Gemeldete Ausgänge von Kopplungen, die ein anderes Gerät begann.
fn outcomes(r: &Rig) -> Vec<PairingResult> {
    let events = r.log.events.lock().unwrap();
    let ends = events.iter().filter_map(|e| match e {
        SyncEvent::PairingEnded(end) => Some(end.result),
        _ => None,
    });
    ends.collect()
}

/// Beide Seiten wissen beim Vergleichen, wessen Bibliothek ersetzt wird, und die annehmende danach, dass
/// es gelang.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_code_comes_with_the_direction() {
    let (a, b) = (rig(), rig());
    a.manager.enable().await.unwrap();
    for (mode, joining) in [(ConnectMode::Join, true), (ConnectMode::Reconnect, false)] {
        a.manager.allow_pairing(true).await.unwrap();
        let connecting = b.connect(a.target(), mode);
        assert_eq!(a.code().await, b.code().await);
        let [asked_a, asked_b] = [&a, &b].map(|r| r.manager.status().pairing.unwrap());
        assert_eq!((asked_a.incoming, asked_b.incoming), (true, false));
        assert_eq!((asked_a.joining, asked_b.joining), (joining, joining));
        both_answer(&a, true, &b, true).await;
        ends(connecting).await.unwrap().unwrap();
    }
    wait("Ausgang", || {
        outcomes(&a) == [PairingResult::Paired, PairingResult::Paired]
    })
    .await;
    assert_eq!(outcomes(&b), []);
}

#[test]
fn an_unanswered_code_ends_as_timed_out() {
    let result = |paired, declined, secs| {
        super::flows::pairing_result(paired, declined, Duration::from_secs(secs))
    };
    assert_eq!(result(false, false, 119), PairingResult::TimedOut);
    assert_eq!(result(false, false, 60), PairingResult::Cancelled);
    assert_eq!(result(false, true, 119), PairingResult::Declined);
    assert_eq!(result(true, false, 119), PairingResult::Paired);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn declined_code_changes_nothing() {
    for (ok_a, ok_b) in [(false, true), (true, false)] {
        let (a, b) = (rig(), rig());
        b.note("B");
        a.manager.enable().await.unwrap();
        b.manager.enable().await.unwrap();
        b.add_peer("dev-c", &"c".repeat(64));
        let before = b.snapshot();
        a.manager.allow_pairing(true).await.unwrap();
        let joining = b.connect(a.target(), ConnectMode::Join);
        both_answer(&a, ok_a, &b, ok_b).await;
        let e = ends(joining).await.unwrap().unwrap_err();
        assert_eq!((e.kind, e.still_paired), (Kind::Declined, None));
        assert_eq!(b.snapshot(), before);
        assert_eq!(b.services(), ["ruht", "wie vorher"]);
        assert!(b.backups("sync").is_empty());
        assert!(a.peer_ids().is_empty());
        for r in [&a, &b] {
            wait("Frage weg", || r.manager.status().pairing.is_none()).await;
        }
        // Nur A erfährt den Ausgang als Ereignis; B hat ihn vom Befehl.
        let result = if ok_a {
            PairingResult::Cancelled
        } else {
            PairingResult::Declined
        };
        wait("Ausgang", || outcomes(&a) == [result]).await;
        assert_eq!(outcomes(&b), []);
        // Es lässt sich gleich noch einmal versuchen.
        assert!(!b.manager.status().busy);
    }
}

/// Nach der Kopplung gescheitert: Bibliothek, Gegenstellen, Schlüssel, Agent und Knoten sind wie vorher,
/// und das andere Gerät hat dieses wieder vergessen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_join_restores_agent_and_node() {
    let hooks = TestHooks {
        before_replace: Some(Arc::new(|| Err("Platte voll".into()))),
        ..Default::default()
    };
    let (a, b) = (rig(), with_hooks(hooks));
    b.note("B");
    a.manager.enable().await.unwrap();
    b.manager.enable().await.unwrap();
    b.add_peer("dev-c", &"c".repeat(64));
    let before = b.snapshot();
    let asked = b.keys.loads.load(SeqCst);
    let e = connect(&b, &a, ConnectMode::Join).await.unwrap_err();
    assert!(e.message.contains("Platte voll"), "{e}");
    assert_eq!(e.still_paired, None);
    wait("neuer Schlüssel gelöscht", || b.accounts().len() == 1).await;
    assert_eq!(b.snapshot(), before);
    assert_eq!(b.services(), ["ruht", "wie vorher"]);
    // Der Schlüsselbund wurde nur einmal gefragt, vor dem Beitritt.
    assert_eq!(b.keys.loads.load(SeqCst), asked + 1);
    assert!(a.peer_ids().is_empty());
}

/// Der neue Schlüssel lässt sich nicht ablegen: Dann wird nichts ersetzt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_place_for_the_key_nothing_is_replaced() {
    let (a, b) = (rig(), rig());
    b.note("B");
    a.manager.enable().await.unwrap();
    let before = b.snapshot();
    *b.keys.save_error.lock().unwrap() = Some("Schlüsselbund voll".into());
    let e = connect(&b, &a, ConnectMode::Join).await.unwrap_err();
    assert_eq!(e.kind, Kind::KeychainUnavailable);
    assert_eq!(e.message, "Schlüsselbund voll");
    assert_eq!(b.snapshot(), before);
    assert!(b.backups("sync").is_empty());
    assert!(a.peer_ids().is_empty());
    // Gesperrt schon beim Lesen: Es beginnt gar nicht erst.
    *b.keys.error.lock().unwrap() = Some("gesperrt".into());
    b.services();
    let e = ends(b.connect(a.target(), ConnectMode::Join))
        .await
        .unwrap();
    assert_eq!(e.unwrap_err().kind, Kind::KeychainUnavailable);
    assert!(b.services().is_empty());
}

/// Die Dienste der App lassen sich nicht anhalten (Notizfenster bleibt offen): kein Beitritt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn busy_app_does_not_join() {
    let (a, b) = (rig(), rig());
    a.manager.enable().await.unwrap();
    b.manager.enable().await.unwrap();
    let before = b.snapshot();
    *b.log.refuse.lock().unwrap() = Some("Fenster offen".into());
    let e = ends(b.connect(a.target(), ConnectMode::Join))
        .await
        .unwrap();
    assert_eq!(e.unwrap_err().message, "Fenster offen");
    assert_eq!(b.snapshot(), before);
    assert!(b.services().is_empty());
}

/// Erst nach dem Ersetzen gescheitert: Es gilt die neue Bibliothek, als neues Gerät mit unverbrauchtem
/// Schlüssel; „Wieder verbinden“ holt den Rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn error_after_replacing_continues_with_the_new_library() {
    let hooks = TestHooks {
        after_replace: Some(Arc::new(|| Err("danach".into()))),
        ..Default::default()
    };
    let (a, b) = (rig(), with_hooks(hooks));
    let (note_a, note_b) = (a.note("A"), b.note("B"));
    a.manager.enable().await.unwrap();
    let done = connect(&b, &a, ConnectMode::Join).await.unwrap();
    assert!(done.joined);
    let warning = done.warning.unwrap();
    assert!(warning.message.contains("danach"), "{warning}");
    assert_eq!(b.services(), ["ruht", "neu"]);
    assert_eq!(b.library(), a.library());
    assert!(b.has(&note_a) && !b.has(&note_b));
    assert_eq!(b.backups("sync").len(), 1);
    assert!(b.listens() && b.peer_ids().is_empty());
    b.only_own_key().await;
    let later = a.note("später");
    let done = connect(&b, &a, ConnectMode::Reconnect).await.unwrap();
    assert!(!done.joined);
    wait("nachgeholt", || b.has(&later)).await;
    same(&a, &b).await;
}

/// Keine Bibliothek lässt sich mehr öffnen: Die App erfährt es und startet nichts mehr.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unavailable_library_is_reported() {
    let db = Arc::new(Mutex::new(std::path::PathBuf::new()));
    let path = db.clone();
    let b = with_hooks(TestHooks {
        before_replace: Some(Arc::new(move || {
            std::fs::write(&*path.lock().unwrap(), b"kaputt").unwrap();
            Err("Testhaken".into())
        })),
        ..Default::default()
    });
    *db.lock().unwrap() = b.dir().join("lib/weile.db");
    let a = rig();
    a.manager.enable().await.unwrap();
    let e = connect(&b, &a, ConnectMode::Join).await.unwrap_err();
    assert_eq!(e.kind, Kind::LibraryUnavailable);
    let services = b.services();
    assert_eq!(services.len(), 2, "{services:?}");
    assert!(services[1].starts_with("weg: "), "{services:?}");
}

/// Abbrechen an jeder Stelle: Auf beiden Geräten bleibt nichts zurück, und es dauert nicht lange. Danach
/// klappt derselbe Beitritt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelled_join_leaves_nothing_behind() {
    let (hold, release) = held();
    let hooks = TestHooks {
        hold_snapshot: Some(hold.clone()),
        ..Default::default()
    };
    let (a, b) = (with_hooks(hooks.clone()), rig());
    let note = a.note("A");
    b.note("B");
    a.manager.enable().await.unwrap();
    b.manager.enable().await.unwrap();
    b.add_peer("dev-c", &"c".repeat(64));
    let before = b.snapshot();
    // Ohne laufenden Versuch gibt es nichts abzubrechen.
    b.manager.cancel_connect().unwrap();
    for step in ["Code", "bestätigt", "Schnappschuss"] {
        a.manager.allow_pairing(true).await.unwrap();
        let joining = b.connect(a.target(), ConnectMode::Join);
        if step == "Code" {
            wait("Code", || b.manager.status().pairing.is_some()).await;
        } else {
            b.answer(true).await;
        }
        if step == "Schnappschuss" {
            a.answer(true).await;
            wait("lädt", || hooks.stats.held_snapshots.load(SeqCst) > 0).await;
            assert_eq!(a.peer_ids().len(), 1);
        }
        assert!(b.manager.status().busy, "{step}");
        b.manager.cancel_connect().unwrap();
        b.manager.cancel_connect().unwrap();
        let e = ends(joining).await.unwrap().unwrap_err();
        assert_eq!((e.kind, e.still_paired), (Kind::Cancelled, None), "{step}");
        wait("Knoten wieder da", || b.manager.status().running).await;
        assert_eq!(b.snapshot(), before, "{step}");
        assert_eq!(b.services(), ["ruht", "wie vorher"]);
        for r in [&a, &b] {
            wait("Frage weg", || r.manager.status().pairing.is_none()).await;
        }
        assert!(a.peer_ids().is_empty(), "{step}");
    }
    assert!(b.backups("sync").is_empty());
    drop(release);
    // A räumt den abgebrochenen Schnappschuss noch auf und meldet sich so lange als beschäftigt.
    let end = std::time::Instant::now() + Duration::from_secs(10);
    let done = loop {
        match connect(&b, &a, ConnectMode::Join).await {
            Err(e) if e.kind == Kind::PeerBusy && std::time::Instant::now() < end => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            r => break r.unwrap(),
        }
    };
    assert!(done.joined && b.has(&note));
}

/// Ab dem Ersetzen ist es zu spät; der Beitritt gelingt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancel_is_too_late_once_replacing() {
    let (hold, release) = held();
    let entered = Arc::new(AtomicBool::new(false));
    let (h, e) = (hold.clone(), entered.clone());
    let b = with_hooks(TestHooks {
        before_replace: Some(Arc::new(move || {
            e.store(true, SeqCst);
            while h.load(SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        })),
        ..Default::default()
    });
    let a = rig();
    a.manager.enable().await.unwrap();
    a.manager.allow_pairing(true).await.unwrap();
    let joining = b.connect(a.target(), ConnectMode::Join);
    both_answer(&a, true, &b, true).await;
    wait("ersetzt", || entered.load(SeqCst)).await;
    assert_eq!(b.manager.cancel_connect().unwrap_err().kind, Kind::TooLate);
    drop(release);
    assert!(ends(joining).await.unwrap().unwrap().joined);
}

/// Ein offener Dialog des Schlüsselbunds hält weder Abbrechen noch Beenden auf.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn keychain_dialog_does_not_block_cancelling_or_exit() {
    let (a, b) = (rig(), rig());
    a.manager.enable().await.unwrap();
    for exit in [false, true] {
        b.keys.hold.store(true, SeqCst);
        let asked = b.keys.loads.load(SeqCst);
        let mode = if exit {
            ConnectMode::Reconnect
        } else {
            ConnectMode::Join
        };
        let connecting = b.connect(a.target(), mode);
        wait("gefragt", || b.keys.loads.load(SeqCst) > asked).await;
        if exit {
            ends(b.manager.shutdown()).await;
        } else {
            b.manager.cancel_connect().unwrap();
        }
        let e = ends(connecting).await.unwrap().unwrap_err();
        assert_eq!(e.kind, Kind::Cancelled);
        b.keys.hold.store(false, SeqCst);
        // Der aufgegebene Zugriff läuft noch zu Ende.
        wait("Dialog zu", || b.manager.inner.key_gate.try_lock().is_ok()).await;
    }
    assert!(b.services().is_empty());
}

/// Beenden mitten im Beitritt: Das andere Gerät vergisst dieses noch.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn exit_during_a_join_cancels_it() {
    let (hold, _release) = held();
    let hooks = TestHooks {
        hold_snapshot: Some(hold),
        ..Default::default()
    };
    let (a, b) = (with_hooks(hooks.clone()), rig());
    a.manager.enable().await.unwrap();
    a.manager.allow_pairing(true).await.unwrap();
    let joining = b.connect(a.target(), ConnectMode::Join);
    both_answer(&a, true, &b, true).await;
    wait("lädt", || hooks.stats.held_snapshots.load(SeqCst) > 0).await;
    ends(b.manager.shutdown()).await;
    assert_eq!(
        ends(joining).await.unwrap().unwrap_err().kind,
        Kind::Cancelled
    );
    assert!(a.peer_ids().is_empty());
    assert!(!b.manager.status().running);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connect_says_why_it_failed() {
    let (a, b) = (rig(), rig());
    b.manager.enable().await.unwrap();
    let before = b.snapshot();
    let join = |target| b.connect(target, ConnectMode::Join);
    let bad = Target::Address { text: "a b".into() };
    let unknown = Target::Found {
        device_id: "x".into(),
    };
    let nobody = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().to_string()
    };
    for (target, kind) in [
        (bad, Kind::BadAddress),
        (unknown, Kind::NotFound),
        (Target::Address { text: nobody }, Kind::Unreachable),
    ] {
        let e = ends(join(target)).await.unwrap().unwrap_err();
        assert_eq!(e.kind, kind);
        assert!(!b.manager.status().busy);
    }
    assert!(b.services().is_empty(), "nichts angehalten");
    // Dort ist „Gerät hinzufügen“ nicht offen, oder es wurde wieder geschlossen.
    a.manager.enable().await.unwrap();
    a.manager.allow_pairing(true).await.unwrap();
    a.manager.allow_pairing(false).await.unwrap();
    assert_eq!(a.manager.status().pairing_until, None);
    let e = ends(join(a.target())).await.unwrap().unwrap_err();
    assert_eq!(e.kind, Kind::PairingClosed);
    // Wieder verbinden mit einer anderen Bibliothek: Die Oberfläche kann Beitreten anbieten.
    a.manager.allow_pairing(true).await.unwrap();
    let e = ends(b.connect(a.target(), ConnectMode::Reconnect)).await;
    assert_eq!(e.unwrap().unwrap_err().kind, Kind::OtherLibrary);
    assert_eq!(b.snapshot(), before);
    let off = rig();
    let e = off.manager.allow_pairing(true).await.unwrap_err();
    assert_eq!(e.kind, Kind::NotRunning);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leave_keeps_notes_and_removes_the_device_there() {
    let (a, b) = ends(joined_with(rig(), rig())).await;
    let notes = [a.note("A"), b.note("B")];
    for id in &notes {
        wait("überall", || a.has(id) && b.has(id)).await;
    }
    // Der Schlüssel einer anderen Bibliothek auf diesem Rechner geht das nichts an.
    b.keys.save("andere/kennung", b"x").unwrap();
    let missing = ends(b.manager.leave()).await.unwrap();
    assert_eq!(missing, [] as [String; 0]);
    let s = b.manager.status();
    assert!(!s.enabled && !s.running && !s.busy && s.peers.is_empty());
    assert_eq!(s.documents, notes.len());
    wait("Schlüssel weg", || b.accounts() == ["andere/kennung"]).await;
    assert!(notes.iter().all(|id| a.has(id) && b.has(id)));
    wait("dort entfernt", || a.peer_ids().is_empty()).await;
    // Der Abgleich ist nicht für immer angehalten: Wieder verbinden geht, mit neuem Schlüssel.
    let alone = b.note("allein");
    connect(&b, &a, ConnectMode::Reconnect).await.unwrap();
    wait("wieder da", || a.has(&alone)).await;
}

/// Niemand erreichbar oder pausiert: Verlassen geht trotzdem und nennt die Geräte.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leave_works_without_the_others() {
    for paused in [false, true] {
        let (a, b) = ends(joined_with(rig(), rig())).await;
        let note = b.note("B");
        wait("angekommen", || a.has(&note)).await;
        a.manager.suspend().await;
        b.manager.set_paused(paused).await.unwrap();
        let name = b.manager.status().peers[0].name.clone();
        assert_eq!(ends(b.manager.leave()).await.unwrap(), [name]);
        let s = b.manager.status();
        assert!(!s.enabled && !s.paused && s.peers.is_empty());
        assert!(b.has(&note));
        wait("Schlüssel weg", || b.accounts().is_empty()).await;
        b.manager.enable().await.unwrap();
        assert!(b.listens());
    }
}

/// Lässt sich die Bibliothek beim Verlassen nicht ändern, gibt es einen Fehler, und der Abgleich ruht
/// nicht für immer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_leave_does_not_suspend() {
    let r = rig();
    r.manager.enable().await.unwrap();
    r.save(weile_core::LIBRARY_ID_SETTING, Value::String(String::new()));
    let e = r.manager.leave().await.unwrap_err();
    assert_eq!(e.kind, Kind::NoLibraryId);
    r.save(
        weile_core::LIBRARY_ID_SETTING,
        Value::String(r.library.clone()),
    );
    r.manager.retry().await.unwrap();
    assert!(r.listens());
}

/// Eine ältere Sicherung auf A: Der Abgleich ist danach aus, der Schlüssel weg. Ein „Wieder verbinden“
/// genügt, und beide haben alles.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reconnect_after_restore_merges() {
    let (a, b) = ends(joined_with(rig(), rig())).await;
    let first = a.note("vor der Sicherung");
    let dir = a.dir().join("lib/backups");
    let backup = {
        let s = a.store.lock().unwrap();
        s.backup_now(&dir, Reason::Manual, crate::now()).unwrap()
    };
    let second = a.note("nach der Sicherung");
    wait("bei B", || b.has(&second)).await;
    {
        let mut alone = a.manager.exclusive().unwrap();
        alone.rest().await;
        let mut s = a.store.lock().unwrap();
        let before = Before::of(&s);
        s.restore_backup(&dir, &a.dir().join("cfg"), &backup.file_name, crate::now())
            .unwrap();
        alone.restored(&mut s, before);
    }
    assert!(a.has(&first) && !a.has(&second));
    assert_eq!(a.saved(ENABLED_SETTING), Some(Value::Bool(false)));
    wait("Schlüssel weg", || a.accounts().is_empty()).await;
    wait("frei", || !a.manager.status().busy).await;
    assert!(!a.manager.status().running && a.peer_ids().is_empty());
    let third = b.note("währenddessen auf B");
    let fourth = a.note("nach der Wiederherstellung auf A");

    connect(&a, &b, ConnectMode::Reconnect).await.unwrap();
    for id in [&first, &second, &third, &fourth] {
        wait("überall", || a.has(id) && b.has(id)).await;
    }
    same(&a, &b).await;
    a.only_own_key().await;
}

/// B wurde auf A entfernt. „Wieder verbinden“ braucht einen neuen Schlüssel und holt ihn selbst, ob B
/// schon davon weiß oder nicht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removed_device_reconnects_with_a_new_key() {
    for knows in [true, false] {
        let (a, b) = ends(joined_with(rig(), rig())).await;
        if !knows {
            b.manager.set_paused(true).await.unwrap();
        }
        let (old, keys) = (b.device(), b.accounts());
        a.manager.remove(&old).await.unwrap();
        assert!(a.peer_ids().is_empty());
        if knows {
            wait("abgewiesen", || {
                let s = b.manager.status();
                s.removed_here
                    || s.peers[0].problem == Some(super::super::SyncPeerProblem::RefusedThere)
            })
            .await;
        }
        let alone = b.note("allein geschrieben");
        connect(&b, &a, ConnectMode::Reconnect).await.unwrap();
        assert_ne!(b.device(), old);
        assert_ne!(b.accounts(), keys);
        wait("wieder da", || a.has(&alone)).await;
        b.only_own_key().await;
    }
}

/// Hat B mehrere Geräte und nur eines hält es für entfernt, verliert es deswegen nicht die anderen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_of_many_cannot_cost_the_key() {
    let (a, b) = ends(joined_with(rig(), rig())).await;
    b.manager.set_paused(true).await.unwrap();
    b.add_peer("dev-c", &"c".repeat(64));
    a.manager.remove(&b.device()).await.unwrap();
    a.manager.allow_pairing(true).await.unwrap();
    let old = b.device();
    let e = ends(b.connect(a.target(), ConnectMode::Reconnect)).await;
    let e = e.unwrap().unwrap_err();
    assert_eq!((e.kind, e.peer), (Kind::Removed, Some(a.device())));
    assert_eq!((b.device(), b.peer_ids().len()), (old, 2));
}

/// Während des Wechsels steht der Knoten, und alles andere ist sofort „beschäftigt“. Danach läuft er mit
/// der Bibliothek, die dann offen ist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn switching_library_stops_the_node_first() {
    let r = rig();
    r.manager.enable().await.unwrap();
    let addr = r.manager.addr().unwrap();
    let mut alone = r.manager.exclusive().unwrap();
    alone.rest().await;
    assert!(r.manager.addr().is_none());
    assert!(std::net::TcpStream::connect(addr).is_err() || !r.listens());
    let m = &r.manager;
    assert!(m.status().busy);
    let anywhere = Target::Address {
        text: "127.0.0.1".into(),
    };
    let mut busy = vec![
        m.exclusive().err().unwrap(),
        m.enable().await.unwrap_err(),
        m.set_paused(true).await.unwrap_err(),
        m.set_name("x").await.unwrap_err(),
        m.new_key().await.unwrap_err(),
        m.retry().await.unwrap_err(),
        m.leave().await.unwrap_err(),
        m.remove("x").await.unwrap_err(),
        m.allow_pairing(true).await.unwrap_err(),
        m.check("x").await.unwrap_err(),
    ];
    busy.push(
        m.connect_new(anywhere, ConnectMode::Join, Some(100))
            .await
            .unwrap_err(),
    );
    assert!(busy.iter().all(|e| e.kind == Kind::Busy), "{busy:?}");
    let (lib, copy, cfg) = (
        r.dir().join("lib"),
        r.dir().join("kopie"),
        r.dir().join("cfg"),
    );
    {
        let mut open = r.store.lock().unwrap();
        open.copy_library(&lib, &copy).unwrap();
        device::record(&cfg, &open).unwrap();
        open.create_topic(crate::now(), TZ, "nur im Original")
            .unwrap();
        device::record(&cfg, &open).unwrap();
        *open = device::open_library_store(&copy, &copy.join("backups"), &cfg, 0)
            .unwrap()
            .0;
    }
    drop(alone);
    // Eine ältere Kopie ist ein anderes Gerät: Dort ist der Abgleich aus.
    wait("angelaufen", || !r.manager.status().busy).await;
    wait("aus", || !r.manager.status().enabled).await;
    assert!(r.manager.addr().is_none());
    // Zurück: wie vorher.
    let mut alone = r.manager.exclusive().unwrap();
    alone.rest().await;
    *r.store.lock().unwrap() = device::open_library_store(&lib, &lib.join("backups"), &cfg, 0)
        .unwrap()
        .0;
    drop(alone);
    wait("läuft wieder", || r.listens()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_switch_resumes_sync() {
    let r = rig();
    r.manager.enable().await.unwrap();
    let before = r.snapshot();
    let switch = async || -> Result<(), String> {
        let mut alone = r.manager.exclusive()?;
        alone.rest().await;
        assert!(r.manager.addr().is_none());
        Err("Ordner nicht lesbar".into())
    };
    switch().await.unwrap_err();
    wait("läuft wieder", || r.listens()).await;
    assert_eq!(r.snapshot(), before);
    assert!(!r.manager.status().busy);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn check_reports_counts() {
    // Vor dem Verbinden: Gleich danach prüft eines der Geräte schon von selbst.
    let b = rig();
    let e = b.manager.diagnostic("unbekannt").unwrap_err();
    assert_eq!(e.kind, Kind::NoReport);
    let (a, b) = ends(joined_with(rig(), b)).await;
    let id = a.device();
    let note = a.note("GEHEIMER TITEL");
    wait("angekommen", || b.has(&note)).await;
    same(&a, &b).await;
    for all in [false, true] {
        let report = if all {
            ends(b.manager.resync(&id)).await
        } else {
            ends(b.manager.check(&id)).await
        };
        let report = report.unwrap();
        assert!(report.equal && report.checked_at > 0);
        assert_eq!((report.documents, report.people), (1, 0));
        assert_eq!((report.repaired, report.differing), (0, 0));
    }
    let text = b.manager.diagnostic(&id).unwrap();
    let json: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["documents"], 1);
    assert!(!text.contains("GEHEIM"), "{text}");
    let e = b.manager.check("unbekannt").await.unwrap_err();
    assert_eq!(e.kind, Kind::NotConnected);
    b.manager.set_paused(true).await.unwrap();
    let e = b.manager.check(&id).await.unwrap_err();
    assert_eq!(e.kind, Kind::NotRunning);
}

/// Eine laufende Prüfung hält weder die Pause noch einen Wechsel auf.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn running_check_blocks_nothing() {
    let hold = Arc::new(AtomicBool::new(false));
    let _release = Release(hold.clone());
    let hooks = TestHooks {
        hold_digest: Some(hold.clone()),
        ..Default::default()
    };
    let (a, b) = ends(joined_with(with_hooks(hooks.clone()), rig())).await;
    same(&a, &b).await;
    hold.store(true, SeqCst);
    let before = hooks.stats.held_digests.load(SeqCst);
    let (m, id) = (b.manager.clone(), a.device());
    let checking = tokio::spawn(async move { m.check(&id).await });
    wait("prüft", || hooks.stats.held_digests.load(SeqCst) > before).await;
    ends(b.manager.set_paused(true)).await.unwrap();
    assert_eq!(
        ends(checking).await.unwrap().unwrap_err().kind,
        Kind::Interrupted
    );
    hold.store(false, SeqCst);
}

/// Eigener Ordner für Sicherungen: Dort landet „vor Sync“ samt Anhängen, die App findet sie und kann sie
/// zurückspielen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn backup_before_joining_goes_to_the_chosen_folder() {
    let (a, b) = (rig(), rig());
    let chosen = b.dir().join("Platte/Sicherungen");
    std::fs::create_dir_all(&chosen).unwrap();
    let text = chosen.to_str().unwrap().to_string();
    b.save(weile_core::backup::DIR_SETTING, Value::String(text));
    let (note, hash) = {
        let mut s = b.store.lock().unwrap();
        let added = s.add_attachment("a.bin", "", b"Inhalt", crate::now());
        let added = added.unwrap();
        let id = s.create_document(crate::now(), TZ, None).unwrap().id;
        let file = weile_core::Block {
            id: "f".into(),
            kind: "file".into(),
            props: serde_json::json!({"url": added.url, "name": "a.bin", "caption": ""}),
            content: None,
            children: vec![],
        };
        s.save_document(&id, &[file], crate::now()).unwrap();
        (id, added.attachment.hash)
    };
    a.manager.enable().await.unwrap();
    // Die Platte ist abgezogen: Es beginnt nicht erst, und der Ordner entsteht nicht neu.
    let away = b.dir().join("Platte.weg");
    std::fs::rename(b.dir().join("Platte"), &away).unwrap();
    let before = b.snapshot();
    let e = ends(b.connect(a.target(), ConnectMode::Join))
        .await
        .unwrap();
    let e = e.unwrap_err();
    assert_eq!(e.kind, Kind::BackupUnavailable);
    assert!(e.message.contains(chosen.to_str().unwrap()), "{e}");
    assert_eq!(b.snapshot(), before);
    assert!(b.services().is_empty() && !chosen.exists());
    // Erst während des Beitritts abgezogen: auch dann wird nichts ersetzt.
    std::fs::rename(&away, b.dir().join("Platte")).unwrap();
    a.manager.allow_pairing(true).await.unwrap();
    let joining = b.connect(a.target(), ConnectMode::Join);
    b.code().await;
    std::fs::rename(b.dir().join("Platte"), &away).unwrap();
    both_answer(&a, true, &b, true).await;
    let e = ends(joining).await.unwrap().unwrap_err();
    assert_eq!(e.kind, Kind::BackupUnavailable);
    assert_eq!(b.snapshot(), before);
    assert!(!chosen.exists() && a.peer_ids().is_empty());

    std::fs::rename(&away, b.dir().join("Platte")).unwrap();
    connect(&b, &a, ConnectMode::Join).await.unwrap();
    assert!(b.backups("sync").is_empty(), "im Standardordner");
    let (default, cfg) = (b.dir().join("lib/backups"), b.dir().join("cfg"));
    let mut s = b.store.lock().unwrap();
    // Wo die App ihre Sicherungen auflistet.
    let listed = weile_core::backup::list(&s.backup_dir(&default)).unwrap();
    let saved: Vec<_> = listed
        .iter()
        .filter(|i| i.reason == Reason::BeforeSync)
        .collect();
    assert_eq!(saved.len(), 1, "{listed:?}");
    // Auch der Anhang kommt aus der Sicherung.
    let _ = std::fs::remove_dir_all(b.dir().join("lib/attachments"));
    s.restore_backup(&default, &cfg, &saved[0].file_name, crate::now())
        .unwrap();
    assert!(s.get_document(&note).is_ok());
    let (_, file) = s.attachment_path(&hash).unwrap();
    assert_eq!(std::fs::read(file).unwrap(), b"Inhalt");
}

/// B hat A entfernt und ist nur noch mit C gekoppelt. A braucht den neuen Schlüssel, nicht B.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removing_the_other_does_not_cost_the_own_key() {
    let (a, b) = ends(joined_with(rig(), rig())).await;
    b.add_peer("dev-c", &"c".repeat(64));
    b.manager.remove(&a.device()).await.unwrap();
    let before = b.snapshot();
    a.manager.allow_pairing(true).await.unwrap();
    let e = ends(b.connect(a.target(), ConnectMode::Reconnect)).await;
    let e = e.unwrap().unwrap_err();
    assert_eq!(e.kind, Kind::PeerRemoved, "{e}");
    assert!(e.message.contains("auf dem anderen Gerät"), "{e}");
    assert_eq!(b.snapshot(), before);
}

/// A hat B entfernt; B ist aber nur mit C gekoppelt, nicht mit A. Auch dann keine Entscheidung ohne den
/// Nutzer; mit einem neuen Schlüssel klappt es.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_uninvolved_pairing_is_not_given_up() {
    let (a, b) = ends(joined_with(rig(), rig())).await;
    b.manager.set_paused(true).await.unwrap();
    a.manager.remove(&b.device()).await.unwrap();
    {
        let mut s = b.store.lock().unwrap();
        s.remove_sync_peer(&a.device()).unwrap();
    }
    b.add_peer("dev-c", &"c".repeat(64));
    b.manager.set_paused(false).await.unwrap();
    let before = b.snapshot();
    a.manager.allow_pairing(true).await.unwrap();
    let e = ends(b.connect(a.target(), ConnectMode::Reconnect)).await;
    let e = e.unwrap().unwrap_err();
    assert_eq!(e.kind, Kind::Removed);
    assert!(e.message.contains("neuen Schlüssel"), "{e}");
    assert_eq!(b.snapshot(), before);
    b.manager.new_key().await.unwrap();
    connect(&b, &a, ConnectMode::Reconnect).await.unwrap();
    connected(&a, &b).await;
}

/// Nach einem Beitritt erfährt der Nutzer, wo dieses Gerät noch unter der alten Kennung steht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_names_the_former_peers() {
    let (a, b) = (rig(), rig());
    a.manager.enable().await.unwrap();
    b.add_peer("dev-c", &"c".repeat(64));
    let old = b.manager.status().generation;
    let done = connect(&b, &a, ConnectMode::Join).await.unwrap();
    assert_eq!(done.former_peers, ["Mac"]);
    // Auch ein Fenster, das inzwischen neu geladen hat, sieht, dass es eine andere Bibliothek ist.
    assert_ne!(b.manager.status().generation, old);
}

/// Scheitert der Beitritt, zeigen offene Fenster weiter das Richtige und dürfen speichern.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_join_keeps_the_generation() {
    let hooks = TestHooks {
        before_replace: Some(Arc::new(|| Err("Platte voll".into()))),
        ..Default::default()
    };
    let (a, b) = (rig(), with_hooks(hooks));
    a.manager.enable().await.unwrap();
    let old = b.store.lock().unwrap().generation();
    connect(&b, &a, ConnectMode::Join).await.unwrap_err();
    assert_eq!(b.store.lock().unwrap().generation(), old);
}

/// Stürzt der Beitritt ab, laufen die Dienste der App wieder und der nächste Versuch kann beginnen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn crashed_join_cleans_up() {
    let (a, b) = (rig(), rig());
    a.manager.enable().await.unwrap();
    b.manager.enable().await.unwrap();
    let before = b.snapshot();
    let bad = b.bad_paths.clone();
    *b.log.on_begin.lock().unwrap() = Some(Box::new(move || bad.store(true, SeqCst)));
    let e = ends(b.connect(a.target(), ConnectMode::Join))
        .await
        .unwrap();
    assert_eq!(e.unwrap_err().kind, Kind::Other);
    wait("Dienste laufen", || {
        *b.log.services.lock().unwrap() == ["ruht", "wie vorher"]
    })
    .await;
    wait("Knoten läuft", || b.listens()).await;
    let s = b.manager.status();
    assert!(!s.busy && s.joining.is_none());
    b.manager.cancel_connect().unwrap();
    assert_eq!(b.snapshot(), before);
    connect(&b, &a, ConnectMode::Join).await.unwrap();
}

/// Der Port wird frei, während etwas allein läuft: Der Versuch, der dabei fällig war, geht nicht verloren.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn port_retry_survives_an_exclusive_section() {
    let net = Net {
        port: None,
        port_retry: (Duration::from_millis(20), Duration::from_millis(20)),
        ..local()
    };
    let r = rig_with(Env::Dev, net, |_| {});
    let port = super::tests::free_port();
    let other = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    r.save(PORT_SETTING, Value::from(port));
    r.manager.enable().await.unwrap();
    let asked = r.keys.loads.load(SeqCst);
    let alone = r.manager.exclusive().unwrap();
    // Reichlich Zeit für den fälligen Versuch.
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(other);
    drop(alone);
    wait("läuft", || r.listens()).await;
    assert_eq!(r.keys.loads.load(SeqCst), asked);
}

/// Was bei B zuletzt über die Prüfung mit A bekannt ist.
fn checked(b: &Rig, id: &str) -> (bool, Option<SyncCheckReport>) {
    let peers = b.manager.status().peers;
    let p = peers.into_iter().find(|p| p.device_id == id).unwrap();
    (p.checking, p.last_check)
}

/// Fortschritt und Ergebnis stehen im Zustand, nicht nur in der Antwort; das Ergebnis übersteht eine Pause.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn status_knows_the_check() {
    let hold = Arc::new(AtomicBool::new(false));
    let _release = Release(hold.clone());
    let hooks = TestHooks {
        hold_digest: Some(hold.clone()),
        ..Default::default()
    };
    let (a, b) = ends(joined_with(with_hooks(hooks.clone()), rig())).await;
    same(&a, &b).await;
    let id = a.device();
    // Die Prüfung beim Verbinden käme sonst vielleicht erst nach der hier angestoßenen.
    wait("beim Verbinden geprüft", || checked(&b, &id).1.is_some()).await;
    assert!(!checked(&b, &id).0);
    hold.store(true, SeqCst);
    let before = hooks.stats.held_digests.load(SeqCst);
    let (m, i) = (b.manager.clone(), id.clone());
    let checking = tokio::spawn(async move { m.check(&i).await });
    wait("prüft", || hooks.stats.held_digests.load(SeqCst) > before).await;
    assert!(checked(&b, &id).0);
    hold.store(false, SeqCst);
    let report = ends(checking).await.unwrap().unwrap();
    wait("Ergebnis", || {
        checked(&b, &id) == (false, Some(report.clone()))
    })
    .await;
    b.manager.set_paused(true).await.unwrap();
    assert_eq!(checked(&b, &id), (false, Some(report)));
}

/// Eine Prüfung, die von selbst lief, löst das ältere Ergebnis ab.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn automatic_check_replaces_the_result() {
    let hooks = || TestHooks {
        auto_check_quiet_ms: Some(300),
        ..Default::default()
    };
    let (a, b) = ends(joined_with(with_hooks(hooks()), with_hooks(hooks()))).await;
    a.note("eins");
    for (r, other) in [(&a, b.device()), (&b, a.device())] {
        wait("von selbst geprüft", || {
            checked(r, &other)
                .1
                .is_some_and(|c| c.equal && c.documents == 1)
        })
        .await;
    }
}

/// Welches Ergebnis das neuere ist, sagt die laufende Nummer: Eine zurückgestellte Uhr lässt kein altes
/// stehen, und eine vorgehende kein altes gewinnen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn newer_result_wins_whatever_the_clock_says() {
    let (a, b) = ends(joined_with(rig(), rig())).await;
    same(&a, &b).await;
    let id = a.device();
    let first = ends(b.manager.check(&id)).await.unwrap();
    let run = b.manager.inner.state().active.as_ref().unwrap().run.clone();
    let mut later = run.last_report(&id).unwrap();
    assert!(later.number >= first.number);
    let note = |r| {
        let s = b.store.lock().unwrap();
        b.manager.inner.state().note_report(&s, &id, r);
    };
    let old = later.clone();
    later.number = u64::MAX;
    later.checked_at -= 3_600_000;
    note(later.clone());
    note(old);
    let shown = checked(&b, &id).1.unwrap();
    assert_eq!(
        (shown.number, shown.checked_at),
        (later.number, later.checked_at)
    );
}

/// Wer nur antwortet, zeigt dasselbe Ergebnis.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_devices_know_the_result() {
    let (a, b) = ends(joined_with(rig(), rig())).await;
    a.note("eins");
    same(&a, &b).await;
    let own = ends(b.manager.check(&a.device())).await.unwrap();
    wait("A weiß es", || {
        let known = checked(&a, &b.device()).1;
        known.is_some_and(|c| (c.equal, c.documents) == (own.equal, 1))
    })
    .await;
}

/// Bis zu fünf abweichende Notizen mit Titel, ohne Titel mit dem Anfang des Textes; die Zahl gilt für alles.
#[tokio::test]
async fn differing_notes_get_titles() {
    let r = rig();
    let mut s = r.store.lock().unwrap();
    let mut ids = Vec::new();
    for i in 0..6 {
        let id = s.create_document(crate::now(), TZ, None).unwrap().id;
        if i > 0 {
            s.set_title(&id, &format!("Titel {i}"), crate::now())
                .unwrap();
        } else {
            let block = weile_core::Block {
                id: "p".into(),
                kind: "paragraph".into(),
                props: serde_json::json!({}),
                content: Some(
                    serde_json::json!([{"type": "text", "text": "Nur Text ".repeat(20), "styles": {}}]),
                ),
                children: vec![],
            };
            s.save_document(&id, &[block], crate::now()).unwrap();
        }
        ids.push(format!("doc:{id}"));
    }
    let titles = titles(&s, &[vec!["att:x".into(), "doc:weg".into()], ids].concat());
    assert_eq!(titles.len(), 5);
    assert!(titles[0].starts_with("Nur Text Nur Text"), "{titles:?}");
    assert!(titles[0].ends_with('…') && titles[0].chars().count() <= 61);
    assert_eq!(titles[1..], ["Titel 1", "Titel 2", "Titel 3", "Titel 4"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn addresses_only_while_running() {
    let r = rig();
    assert!(r.manager.status().addresses.is_empty());
    r.manager.enable().await.unwrap();
    // Welche es sind, hängt vom Rechner ab; in einer Umgebung ohne Netz keine.
    for a in r.manager.status().addresses {
        assert!(a.parse::<std::net::Ipv4Addr>().unwrap().is_private(), "{a}");
    }
    r.manager.set_paused(true).await.unwrap();
    assert!(r.manager.status().addresses.is_empty());
}

// ------------------------------------------------------------------ Konflikte und Löschfragen

fn text(s: &str) -> Vec<weile_core::Block> {
    let content = serde_json::json!([{"type": "text", "text": s, "styles": {}}]);
    let block =
        serde_json::json!({"id": "x", "type": "paragraph", "props": {}, "content": content});
    vec![serde_json::from_value(block).unwrap()]
}

impl Rig {
    fn save_text(&self, id: &str, s: &str) {
        let mut store = self.store.lock().unwrap();
        store.save_document(id, &text(s), crate::now()).unwrap();
    }

    fn blocks(&self, id: &str) -> Vec<weile_core::Block> {
        let s = self.store.lock().unwrap();
        s.get_document(id).unwrap().blocks
    }

    fn conflicts(&self) -> Vec<SyncConflictView> {
        review::conflicts(&self.store.lock().unwrap(), None).unwrap()
    }

    fn questions(&self) -> Vec<SyncQuestionView> {
        review::questions(&self.store.lock().unwrap()).unwrap()
    }

    fn name(&self) -> String {
        self.manager.status().name
    }

    fn notices(&self) -> Vec<SyncNotice> {
        let events = self.log.events.lock().unwrap();
        let notices = events.iter().filter_map(|e| match e {
            SyncEvent::Notice(n) => Some(n.clone()),
            _ => None,
        });
        notices.collect()
    }

    fn choose(&self, v: &SyncConflictView, side: usize) -> Result<(), SyncFailure> {
        let uid = &v.sides[side].uid;
        let mut s = self.store.lock().unwrap();
        let done = s.resolve_shown_conflict(&v.conflict, &v.seen, uid, crate::now());
        drop(s);
        done?;
        let id = v.conflict.object_id.clone();
        self.manager.decided(SyncObject::Document(id));
        Ok(())
    }
}

/// Beide haben die Notiz und dann ohne Verbindung geändert (`b` zuletzt); jetzt sind sie wieder verbunden.
async fn diverged(
    on_a: impl FnOnce(&mut Store, &str),
    on_b: impl FnOnce(&mut Store, &str),
) -> (Rig, Rig, String) {
    let (a, b) = (rig(), rig());
    a.manager.set_name("Büro").await.unwrap();
    b.manager.set_name("Laptop").await.unwrap();
    let (a, b) = joined_with(a, b).await;
    let id = a.note("Einkauf");
    a.save_text(&id, "eins");
    wait("angekommen", || b.has(&id) && !b.blocks(&id).is_empty()).await;
    same(&a, &b).await;
    // Nur `b`: Nach einem Neustart hätte `a` einen anderen Port.
    b.manager.suspend().await;
    on_a(&mut a.store.lock().unwrap(), &id);
    tokio::time::sleep(Duration::from_millis(5)).await;
    on_b(&mut b.store.lock().unwrap(), &id);
    b.manager.start_if_enabled().await;
    connected(&a, &b).await;
    (a, b, id)
}

fn save(s: &'static str) -> impl FnOnce(&mut Store, &str) {
    move |store, id| {
        store.save_document(id, &text(s), crate::now()).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_choice_settles_the_conflict_on_both_devices() {
    let (a, b, id) = diverged(save("von A"), save("von B")).await;
    wait("Konflikt", || {
        a.conflicts().len() == 1 && b.conflicts().len() == 1
    })
    .await;
    let (on_a, on_b) = (a.conflicts().remove(0), b.conflicts().remove(0));
    let names = |v: &SyncConflictView| v.sides.iter().map(|s| s.device.clone()).collect::<Vec<_>>();
    // Das eigene Gerät hat keinen Namen.
    assert_eq!(names(&on_a), [Some(b.name()), None]);
    assert_eq!(names(&on_b), [None, Some(a.name())]);
    assert_eq!((on_a.title.as_str(), &on_a.seen), ("Einkauf", &on_b.seen));
    // Erst, wenn das Einspielen gemeldet ist: Sonst käme dessen Meldung dazwischen.
    tokio::time::sleep(CHANGES_EVERY * 2).await;
    a.log.events.lock().unwrap().clear();
    a.choose(&on_a, 1).unwrap();
    // Auch hier laden alle Fenster neu.
    let events = a.log.events.lock().unwrap().clone();
    assert!(events.contains(&SyncEvent::Documents(vec![id.clone()])));
    assert!(events.contains(&SyncEvent::Status));
    wait("auch dort gelöst", || b.conflicts().is_empty()).await;
    for r in [&a, &b] {
        assert_eq!(r.blocks(&id)[0].content, text("von A")[0].content);
        assert_eq!(r.manager.status().open_conflicts, 0);
    }
    let e = b.choose(&on_b, 0).unwrap_err();
    assert_eq!(e.kind, Kind::Settled);
    assert_eq!(e.message, "Das ist schon entschieden.");
}

/// Dort in den Papierkorb gelegt, hier aus der alten Ansicht gewählt: Die Notiz bleibt überall im Papierkorb. Zahl und
/// Liste stimmen immer überein.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_choice_does_not_take_a_note_out_of_the_trash() {
    let (a, b, id) = diverged(save("von A"), save("von B")).await;
    let shows = |r: &Rig, n: usize| {
        let listed = r.conflicts().len() == n;
        listed && r.manager.status().open_conflicts == n
    };
    wait("Konflikt", || shows(&a, 1) && shows(&b, 1)).await;
    let old = b.conflicts().remove(0);
    let trashed = |r: &Rig| {
        let s = r.store.lock().unwrap();
        s.get_meta(&id).unwrap().deleted_at.is_some()
    };
    a.store.lock().unwrap().trash(&id, crate::now()).unwrap();
    wait("auch dort im Papierkorb", || trashed(&b)).await;
    wait("nichts zu wählen", || shows(&a, 0) && shows(&b, 0)).await;
    for side in 0..2 {
        let e = b.choose(&old, side).unwrap_err();
        assert_eq!(e.kind, Kind::Settled);
        assert!(e
            .message
            .starts_with("Hier hat sich inzwischen etwas geändert."));
    }
    same(&a, &b).await;
    assert!(trashed(&a) && trashed(&b));
    // Auch ohne Knoten.
    b.manager.suspend().await;
    wait("ohne Knoten", || shows(&b, 0)).await;
    b.manager.start_if_enabled().await;
    connected(&a, &b).await;
    a.store.lock().unwrap().restore(&id, crate::now()).unwrap();
    wait("wieder da", || shows(&a, 1) && shows(&b, 1)).await;
    let again = b.conflicts().remove(0);
    b.choose(&again, 1).unwrap();
    wait("gelöst", || shows(&a, 0) && shows(&b, 0)).await;
    assert!(!trashed(&a) && !trashed(&b));
}

/// Ohne Gegenstelle zählt der Zustand selbst.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unpaired_device_counts_what_it_lists() {
    let (a, b, id) = diverged(save("von A"), save("von B")).await;
    wait("Konflikt", || b.conflicts().len() == 1).await;
    same(&a, &b).await;
    b.manager.leave().await.unwrap();
    assert!(b.manager.status().peers.is_empty());
    wait("gezählt", || b.manager.status().open_conflicts == 1).await;
    b.store.lock().unwrap().trash(&id, crate::now()).unwrap();
    wait("nicht mehr", || b.manager.status().open_conflicts == 0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_is_reported_once_and_answered_for_both() {
    let purge = |s: &mut Store, id: &str| {
        s.trash(id, crate::now()).unwrap();
        s.purge(id, crate::now()).unwrap();
    };
    let (a, b, id) = diverged(purge, save("von B")).await;
    let told = || a.notices().len() == 1 && b.notices().len() == 1;
    wait_or("gemeldet", told, || {
        [&a, &b].map(|r| {
            let events = r.log.events.lock().unwrap();
            let events = format!("{events:?}");
            (events, r.questions(), r.manager.status())
        })
    })
    .await;
    let notice = |title: &str, device: Option<String>| SyncNotice {
        kind: review::SyncNoticeKind::Question,
        object: Some(SyncObject::Document(id.clone())),
        title: title.into(),
        device,
    };
    assert_eq!(b.notices(), [notice("Einkauf", Some(a.name()))]);
    // Wo sie gelöscht wurde, gibt es keinen Titel mehr.
    assert_eq!(a.notices(), [notice("", None)]);
    let (qa, qb) = (a.questions().remove(0), b.questions().remove(0));
    assert_eq!((qa.deleted_by, qa.edited_by), (None, vec![Some(b.name())]));
    assert_eq!((qb.deleted_by, qb.edited_by), (Some(a.name()), vec![None]));
    // Weiteres Einspielen und ein Neustart melden sie nicht noch einmal.
    b.manager.suspend().await;
    b.manager.start_if_enabled().await;
    connected(&a, &b).await;
    for title in ["andere", "noch eine"] {
        let other = a.note(title);
        wait("angekommen", || b.has(&other)).await;
        tokio::time::sleep(CHANGES_EVERY * 2).await;
    }
    assert_eq!((a.notices().len(), b.notices().len()), (1, 1));
    let answer = |r: &Rig, q: &weile_core::PurgeQuestion, seen: &str| {
        let mut s = r.store.lock().unwrap();
        s.answer_shown_question(q, seen, true, crate::now())
    };
    answer(&b, &qb.question, &qb.seen).unwrap();
    b.manager.decided(qb.question.target.clone());
    wait("beantwortet", || a.questions().is_empty() && a.has(&id)).await;
    let e = SyncFailure::from(answer(&a, &qa.question, &qa.seen).unwrap_err());
    assert_eq!(e.kind, Kind::Settled);
}

/// Nach einem Neustart kurz nach etwas Eingespieltem fragt nur einer, auch wenn den alten Knoten noch jemand hält.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restarted_node_does_not_ask_twice() {
    let (a, b) = joined_with(rig(), rig()).await;
    let id = a.note("Einkauf");
    wait("angekommen", || b.has(&id)).await;
    // Kommt gleich nach dem Ersten: Das meldet `b` erst nach `CHANGES_EVERY`.
    a.save_text(&id, "eins");
    wait("angekommen", || !b.blocks(&id).is_empty()).await;
    same(&a, &b).await;
    let held = b.manager.inner.state().active.as_ref().unwrap().run.clone();
    b.manager.suspend().await;
    {
        let mut s = a.store.lock().unwrap();
        s.trash(&id, crate::now()).unwrap();
        s.purge(&id, crate::now()).unwrap();
    }
    save("von B")(&mut b.store.lock().unwrap(), &id);
    b.manager.start_if_enabled().await;
    wait("gemeldet", || !b.notices().is_empty()).await;
    tokio::time::sleep(CHANGES_EVERY * 2).await;
    assert_eq!(b.notices().len(), 1);
    drop(held);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_back_from_the_trash_is_reported_once() {
    let trash = |s: &mut Store, id: &str| {
        s.trash(id, crate::now()).unwrap();
    };
    let (a, b, id) = diverged(trash, save("von B")).await;
    wait("gemeldet", || !a.notices().is_empty()).await;
    tokio::time::sleep(CHANGES_EVERY * 2).await;
    let want = SyncNotice {
        kind: review::SyncNoticeKind::RestoredFromTrash,
        object: Some(SyncObject::Document(id)),
        title: "Einkauf".into(),
        device: Some(b.name()),
    };
    assert_eq!(a.notices(), [want]);
    assert_eq!(b.notices(), []);
}

/// Das Zeitfenster der Seitenleiste, auf A geändert: B meldet es, und nichts sonst zum Neuladen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_setting_is_reported_on_the_other_device() {
    let (a, b) = joined_with(rig(), rig()).await;
    same(&a, &b).await;
    let set = |r: &Rig, hours: u32| {
        let mut s = r.store.lock().unwrap();
        s.set_shared_setting("contextWindowHours", &hours.into(), crate::now())
            .unwrap();
    };
    let reported = |r: &Rig| r.log.events.lock().unwrap().contains(&SyncEvent::Settings);
    // Gemeldet wird der Reihe nach, Einstellungen nach allem anderen: Danach steht vom Beitritt nichts mehr aus.
    set(&a, 48);
    wait("der Beitritt ist gemeldet", || reported(&b)).await;
    b.log.events.lock().unwrap().clear();
    set(&a, 72);
    wait("B meldet es", || reported(&b)).await;
    let hours = |r: &Rig| {
        let s = r.store.lock().unwrap();
        s.shared_setting("contextWindowHours").unwrap()
    };
    assert_eq!(hours(&b), Some(72.into()));
    let events = b.log.events.lock().unwrap().clone();
    let of_content = |e: &&SyncEvent| {
        let calendars = matches!(e, SyncEvent::Calendars);
        calendars || matches!(e, SyncEvent::Documents(_) | SyncEvent::People)
    };
    assert_eq!(events.iter().find(of_content), None);

    // Und zurück.
    set(&b, 24);
    wait("A meldet es", || reported(&a)).await;
    wait("A hat es", || hours(&a) == Some(24.into())).await;
}

/// B schaltet den Mail-Eingang von A aus: A meldet es genau einmal, auch nach weiteren Ereignissen und einem
/// Neustart. Die Meldung in der App selbst prüft `app_tests`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b_turns_the_mail_inbox_of_a_off_and_a_reports_it_once() {
    use crate::mail::{reconcile, Reconciled};
    use weile_mail::config;
    let (a, b) = joined_with(rig(), rig()).await;
    let inbox = |enabled| config::MailConfig {
        enabled,
        host: "imap.example.org".into(),
        username: "u".into(),
        ..Default::default()
    };
    let done = |r: &Rig| reconcile(&mut r.store.lock().unwrap(), crate::now()).unwrap();
    let on =
        |r: &Rig, id: &str| r.store.lock().unwrap().mail_devices().unwrap().get(id) == Some(&true);
    config::save(&mut a.store.lock().unwrap(), &inbox(true)).unwrap();
    assert_eq!(done(&a), Reconciled::Announced);
    wait("B weiß es", || on(&b, &a.device())).await;
    a.log.events.lock().unwrap().clear();
    {
        let mut s = b.store.lock().unwrap();
        config::save_shared(
            &mut s,
            &inbox(true),
            None,
            true,
            &[a.device()],
            crate::now(),
        )
        .unwrap();
    }
    let reported = || a.log.events.lock().unwrap().contains(&SyncEvent::Settings);
    wait("A erfährt es", || reported() && on(&a, &b.device())).await;
    assert_eq!(done(&a), Reconciled::TurnedOff);
    let notice = review::mail_turned_off(&a.store.lock().unwrap());
    let want = SyncNotice {
        kind: review::SyncNoticeKind::MailTurnedOff,
        object: None,
        title: String::new(),
        device: Some(b.name()),
    };
    assert_eq!(notice, want);
    // Noch ein Ereignis, und ein Neustart.
    a.log.events.lock().unwrap().clear();
    let mail = || {
        b.store
            .lock()
            .unwrap()
            .set_my_email("ich@example.org", true, crate::now())
    };
    mail().unwrap();
    wait("noch ein Ereignis", reported).await;
    assert_eq!(done(&a), Reconciled::Unchanged);
    a.manager.suspend().await;
    a.manager.start_if_enabled().await;
    let again = open(a.dir());
    assert_eq!(config::load(&again), inbox(false));
    drop(again);
    assert_eq!(
        (done(&a), done(&b)),
        (Reconciled::Unchanged, Reconciled::Unchanged)
    );
    assert!(config::load(&b.store.lock().unwrap()).enabled);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_arrived_attachment_is_reported_once() {
    let (a, b) = joined_with(rig(), rig()).await;
    let hash = {
        let mut s = a.store.lock().unwrap();
        let added = s
            .add_attachment("a.txt", "", b"Inhalt", crate::now())
            .unwrap();
        let id = s.create_topic(crate::now(), TZ, "mit Anhang").unwrap().id;
        let block = serde_json::json!({"id": "f", "type": "file", "props": {"url": added.url, "name": "a.txt"}});
        let block = serde_json::from_value(block).unwrap();
        s.save_document(&id, &[block], crate::now()).unwrap();
        added.attachment.hash
    };
    let arrived = || {
        let events = b.log.events.lock().unwrap();
        let of = |e: &&SyncEvent| matches!(e, SyncEvent::AttachmentArrived(h) if *h == hash);
        events.iter().filter(of).count()
    };
    wait("Datei da", || arrived() > 0).await;
    tokio::time::sleep(CHANGES_EVERY * 2).await;
    assert_eq!(arrived(), 1);
}

/// Was über eine fehlende Datei gesagt werden darf, folgt der Verbindung.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_file_can_come_from_a_paired_device() {
    let (a, b) = joined_with(rig(), rig()).await;
    let source = || b.manager.file_source(&b.store.lock().unwrap());
    let name = b.manager.status().peers[0].name.clone();
    let from = |source| Some((source, Some(name.clone())));
    // Verbunden, aber es lädt nichts: Das andere Gerät hat die Datei wohl auch nicht.
    wait("nichts unterwegs", || source() == from(Source::Nowhere)).await;
    a.manager.shutdown().await;
    wait("getrennt", || source() == from(Source::Away)).await;
    b.manager.set_paused(true).await.unwrap();
    assert_eq!(source(), from(Source::Nowhere));
}

#[test]
fn which_peers_can_bring_a_file() {
    let peer = |connected, fetching_files, problem, paused: bool| PeerStatus {
        device_id: "b".into(),
        name: "Mac".into(),
        connected,
        fetching_files,
        problem,
        paused: paused.then(|| "ruht".into()),
        sending_files: false,
        last_sync: None,
        last_seen: None,
        last_error: String::new(),
        clock_skew_ms: None,
        open_conflicts: 0,
        open_questions: 0,
        rejected_attempts: 0,
    };
    let of = |peers: &[PeerStatus]| file_source(peers).map(|(source, _)| source);
    let (idle, busy) = (
        peer(true, false, None, false),
        peer(true, true, None, false),
    );
    let gone = |problem| peer(false, false, problem, false);
    let away = [None, Some(PeerProblem::Unreachable)].map(gone);
    assert_eq!(of(&[]), None);
    assert_eq!(of(std::slice::from_ref(&idle)), Some(Source::Nowhere));
    assert_eq!(of(&[idle.clone(), busy.clone()]), Some(Source::Loading));
    assert_eq!(of(&[away[0].clone(), busy]), Some(Source::Loading));
    for p in away {
        assert_eq!(of(&[idle.clone(), p]), Some(Source::Away));
    }
    // Was der Nutzer erst beheben muss, verbindet sich nicht von selbst.
    for problem in [
        PeerProblem::RefusedThere,
        PeerProblem::DeviceIdChanged,
        PeerProblem::Paused,
        PeerProblem::BehindOwnHistory,
        PeerProblem::Other,
    ] {
        assert_eq!(
            of(&[gone(Some(problem))]),
            Some(Source::Nowhere),
            "{problem:?}"
        );
    }
    assert_eq!(of(&[peer(false, false, None, true)]), Some(Source::Nowhere));
    // Genannt wird nur ein Gerät, das einen Namen hat und das einzige ist.
    let named = |peers: &[PeerStatus]| file_source(peers).unwrap().1;
    assert_eq!(named(std::slice::from_ref(&idle)).as_deref(), Some("Mac"));
    assert_eq!(named(&[idle.clone(), idle.clone()]), None);
    let nameless = PeerStatus {
        name: " ".into(),
        ..idle
    };
    assert_eq!(named(&[nameless]), None);
}

#[test]
fn devices_without_a_name() {
    let mut s = Store::open_in_memory().unwrap().with_device("ich").unwrap();
    let peer = |id: &str, name: &str| SyncPeer {
        device_id: id.into(),
        name: name.into(),
        fingerprint: id.repeat(8),
        address: String::new(),
        acked: Default::default(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        app_version: String::new(),
        schema_version: 0,
        paired_at: 1,
        last_check: None,
    };
    s.add_sync_peer(&peer("namenlos", " ")).unwrap();
    s.add_sync_peer(&peer("gekoppelt", "Büro")).unwrap();
    let names = review::Names::read(&s).unwrap();
    let of = |id: &str| names.of(id);
    assert_eq!(of("ich"), None);
    assert_eq!(of("gekoppelt").as_deref(), Some("Büro"));
    // Namenlos, entfernt oder nur über ein drittes Gerät bekannt.
    for id in ["namenlos", "entfernt"] {
        assert_eq!(of(id).as_deref(), Some("einem anderen Gerät"));
    }
}
