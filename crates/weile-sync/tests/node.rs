//! Knoten-API: Status, Entfernen (im ganzen Verbund), Wiederverbinden, abgewiesene Versuche
//! und Grenzen (Sync-Etappe 3a, Aufgabe 13).

mod common;

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use weile_core::backup::Reason;
use weile_core::{Store, SyncObject, SyncPeer};
use weile_sync::tls::{client_config, server_config, PeerCheck};
use weile_sync::{
    first_reachable, start, Config, Identity, NodeEvent, PeerProblem, PeerStatus, RejectCode,
    Running, SyncError, TestHooks, TestStats,
};

const CONVERGE: Duration = Duration::from_secs(20);

/// Ein Gerät mit Schlüssel und Adresse (für den Neustart auf demselben Port).
struct Dev {
    store: Arc<Mutex<Store>>,
    run: Running,
    key: Vec<u8>,
    name: String,
    stats: Arc<TestStats>,
}

impl Dev {
    fn stats(&self) -> &TestStats {
        &self.stats
    }

    fn id(&self) -> String {
        self.store.lock().unwrap().device_id().to_string()
    }

    fn fp(&self) -> String {
        Identity::from_pkcs8(&self.key).unwrap().fingerprint()
    }

    fn root(&self) -> String {
        self.store.lock().unwrap().sync_digest().unwrap().root
    }

    fn peer(&self, other: &Dev) -> Option<SyncPeer> {
        let id = other.id();
        self.store
            .lock()
            .unwrap()
            .sync_peers()
            .unwrap()
            .into_iter()
            .find(|p| p.device_id == id)
    }

    fn status_of(&self, other: &Dev) -> Option<PeerStatus> {
        let id = other.id();
        self.run.status().into_iter().find(|s| s.device_id == id)
    }

    fn connected(&self, other: &Dev) -> bool {
        self.status_of(other).is_some_and(|s| s.connected)
    }

    fn connect(&self, to: &Dev) {
        self.run.connect(&to.id(), vec![to.run.addr]);
    }

    fn has_doc(&self, id: &str) -> bool {
        self.store.lock().unwrap().get_document(id).is_ok()
    }

    fn clean(&self) {
        assert_eq!(
            self.store
                .lock()
                .unwrap()
                .sync_invariant_violations()
                .unwrap(),
            Vec::<String>::new()
        );
    }

    async fn stop(self) -> (Arc<Mutex<Store>>, Vec<u8>, String, SocketAddr) {
        let addr = self.run.addr;
        self.run.stop().await;
        (self.store, self.key, self.name, addr)
    }
}

async fn launch_at(
    dir: &Path,
    store: Arc<Mutex<Store>>,
    key: Vec<u8>,
    name: &str,
    listen: SocketAddr,
    hooks: TestHooks,
) -> Dev {
    launch_with(dir, store, key, name, listen, hooks, None).await
}

async fn launch_with(
    dir: &Path,
    store: Arc<Mutex<Store>>,
    key: Vec<u8>,
    name: &str,
    listen: SocketAddr,
    hooks: TestHooks,
    events: Option<mpsc::UnboundedSender<NodeEvent>>,
) -> Dev {
    let mut config = Config::new(
        store.clone(),
        Identity::from_pkcs8(&key).unwrap(),
        name.to_string(),
        "0.2.0".into(),
        listen,
        dir.join(name),
        dir.join("backups"),
    );
    let stats = hooks.stats.clone();
    config.test = hooks;
    config.events = events;
    let run = start(config).await.unwrap();
    let mut rx = run.pairing_requests();
    tokio::spawn(async move {
        while let Some(r) = rx.recv().await {
            r.confirm(true);
        }
    });
    Dev {
        store,
        run,
        key,
        name: name.to_string(),
        stats,
    }
}

/// Gerät `device` als Kopie von `seed` (gleiche Bibliothek).
async fn dev_with(dir: &Path, seed: &Store, device: &str, hooks: TestHooks) -> Dev {
    dev_events(dir, seed, device, hooks, None).await
}

async fn dev_events(
    dir: &Path,
    seed: &Store,
    device: &str,
    hooks: TestHooks,
    events: Option<mpsc::UnboundedSender<NodeEvent>>,
) -> Dev {
    let info = seed
        .backup_now(&dir.join("twin-backups"), Reason::Manual, now_ms())
        .unwrap();
    let db_dir = dir.join(device);
    std::fs::create_dir_all(&db_dir).unwrap();
    std::fs::rename(
        seed.backup_dir(&dir.join("twin-backups"))
            .join(&info.file_name),
        db_dir.join("weile.db"),
    )
    .unwrap();
    let store = Arc::new(Mutex::new(open_lib(dir, device)));
    let key = Identity::generate().unwrap().to_pkcs8();
    let any = "127.0.0.1:0".parse().unwrap();
    launch_with(dir, store, key, device, any, hooks, events).await
}

async fn dev(dir: &Path, seed: &Store, device: &str) -> Dev {
    dev_with(dir, seed, device, TestHooks::default()).await
}

fn seed(dir: &Path) -> Store {
    let mut s = open_lib(dir, "seed");
    s.ensure_library_id().unwrap();
    s
}

fn code(e: &SyncError) -> Option<RejectCode> {
    match e {
        SyncError::Rejected { code, .. } => *code,
        _ => None,
    }
}

/// `b` koppelt sich mit `a`.
async fn couple(a: &Dev, b: &Dev) {
    a.run.allow_pairing(Some(Duration::from_secs(60)));
    // Die vorige Kopplung kann ihren Platz noch einen Moment belegen.
    let end = tokio::time::Instant::now() + Duration::from_secs(5);
    while let Err(e) = b.run.pair(a.run.addr).await {
        let busy = code(&e) == Some(RejectCode::Busy) && tokio::time::Instant::now() < end;
        assert!(busy, "{e}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    wait_until(Duration::from_secs(5), "Kopplung auf beiden Seiten", || {
        a.peer(b).is_some() && b.peer(a).is_some()
    })
    .await;
}

fn notes(d: &Dev, n: usize, prefix: &str) -> Vec<String> {
    let mut s = d.store.lock().unwrap();
    let t = now_ms() - 10 * MIN;
    (0..n)
        .map(|i| note(&mut s, &format!("{prefix} {i}"), t + i as i64 * 10))
        .collect()
}

async fn converge(devs: &[&Dev]) {
    wait_until(CONVERGE, "gleiche Wurzel", || {
        devs.iter().map(|d| d.root()).collect::<BTreeSet<_>>().len() == 1
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn status_reflects_connection_and_sync() {
    let d = tmp("node-status");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    assert!(a.run.status().is_empty());
    notes(&a, 3, "A");
    couple(&a, &b).await;
    let st = a.status_of(&b).expect("B im Status von A");
    assert!(!st.connected);
    assert_eq!((st.last_sync, st.paused.clone()), (None, None));
    assert_eq!(st.name, b.name);
    assert_eq!(st.rejected_attempts, 0);

    b.connect(&a);
    wait_until(CONVERGE, "verbunden und abgeglichen", || {
        let (sa, sb) = (a.status_of(&b), b.status_of(&a));
        sa.is_some_and(|s| s.connected && s.last_sync.is_some())
            && sb.is_some_and(|s| s.connected && s.last_sync.is_some())
    })
    .await;
    let st = a.status_of(&b).unwrap();
    assert!(st.last_seen.is_some());
    assert_eq!(st.last_error, "");
    assert_eq!(st.paused, None);
    assert_eq!(st.clock_skew_ms, None, "gleiche Uhr: kein Hinweis");
    let (conflicts, questions) = {
        let s = a.store.lock().unwrap();
        (
            s.sync_conflicts().unwrap().len(),
            s.purge_questions().unwrap().len(),
        )
    };
    assert_eq!(
        (st.open_conflicts, st.open_questions),
        (conflicts, questions)
    );
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn status_shows_clock_skew_and_paused() {
    let d = tmp("node-skew");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let skewed = TestHooks {
        clock_offset_ms: Some(10 * MIN),
        ..TestHooks::default()
    };
    let b = dev_with(&d.0, &s, "dev-b", skewed).await;
    let other = TestHooks {
        schema_version: Some(99),
        ..TestHooks::default()
    };
    let c = dev_with(&d.0, &s, "dev-c", other).await;
    couple(&a, &b).await;
    b.connect(&a);
    wait_until(CONVERGE, "Uhrenhinweis", || {
        a.status_of(&b).is_some_and(|s| s.clock_skew_ms.is_some())
    })
    .await;
    let skew = a.status_of(&b).unwrap().clock_skew_ms.unwrap();
    assert!((9 * MIN..=11 * MIN).contains(&skew), "{skew}");

    // Andere Version: Die Kopplung selbst pausiert schon; den Text zeigt der Status der Sitzung.
    // C wird deshalb von Hand eingetragen.
    for (x, y) in [(&a, &c), (&c, &a)] {
        let peer = SyncPeer {
            device_id: y.id(),
            name: y.name.clone(),
            fingerprint: y.fp(),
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
        x.store.lock().unwrap().add_sync_peer(&peer).unwrap();
    }
    c.connect(&a);
    wait_until(CONVERGE, "pausiert", || {
        a.status_of(&c).is_some_and(|s| s.paused.is_some())
    })
    .await;
    let st = a.status_of(&c).unwrap();
    assert!(!st.connected);
    assert!(st.paused.unwrap().contains("dev-c"));
    wait_until(CONVERGE, "Grund auf beiden Seiten", || {
        [(&a, &c), (&c, &a)]
            .iter()
            .all(|(x, y)| x.status_of(y).unwrap().problem == Some(PeerProblem::Paused))
    })
    .await;
    for x in [a, b, c] {
        x.run.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reconnects_after_restart_of_peer() {
    let d = tmp("node-reconnect");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    a.connect(&b);
    wait_until(CONVERGE, "verbunden", || a.connected(&b) && b.connected(&a)).await;

    let (store, key, name, addr) = b.stop().await;
    wait_until(Duration::from_secs(5), "A bemerkt das Ende", || {
        a.status_of_id("dev-b").is_some_and(|s| !s.connected)
    })
    .await;
    wait_until(Duration::from_secs(10), "nicht erreichbar", || {
        a.status_of_id("dev-b").unwrap().problem == Some(PeerProblem::Unreachable)
    })
    .await;
    // B ist eine Weile weg; A versucht es weiter (1, 2, 4 … s).
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let b = launch_at(&d.0, store, key, &name, addr, TestHooks::default()).await;
    // Ohne erneutes `connect`: A verbindet sich von selbst.
    wait_until(Duration::from_secs(10), "wieder verbunden", || {
        a.connected(&b) && b.connected(&a)
    })
    .await;
    wait_until(Duration::from_secs(5), "Problem vorbei", || {
        let s = a.status_of(&b).unwrap();
        s.problem.is_none() && s.last_error.is_empty()
    })
    .await;
    let id = notes(&b, 1, "nach Neustart")[0].clone();
    wait_until(Duration::from_secs(5), "Notiz auf A", || a.has_doc(&id)).await;
    a.clean();
    b.clean();
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removed_peer_is_rejected() {
    let d = tmp("node-removed");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    b.connect(&a);
    wait_until(CONVERGE, "verbunden", || a.connected(&b) && b.connected(&a)).await;
    assert_eq!(a.run.rejected_attempts(), 0);

    a.run.remove_peer(&b.id()).unwrap();
    assert!(a.status_of(&b).is_none());
    assert!(a.peer(&b).is_none());
    assert!(a.store.lock().unwrap().peer_removed(&b.fp()).unwrap());
    wait_until(Duration::from_secs(5), "Sitzung beendet", || {
        !b.connected(&a) && a.run.status().is_empty()
    })
    .await;
    // B versucht es weiter (es kennt A noch): Der Handshake scheitert, A zählt nur.
    b.connect(&a);
    wait_until(Duration::from_secs(10), "abgewiesene Versuche", || {
        a.run.rejected_attempts() >= 2
    })
    .await;
    wait_until(Duration::from_secs(5), "Fehler auf B", || {
        b.status_of(&a)
            .is_some_and(|s| !s.connected && !s.last_error.is_empty())
    })
    .await;
    // Der Nutzer erfährt, dass A ihn nicht mehr kennt, nicht nur „nicht erreichbar“.
    wait_until(Duration::from_secs(10), "Grund auf B", || {
        b.status_of(&a).unwrap().problem == Some(PeerProblem::RefusedThere)
    })
    .await;
    let text = b.status_of(&a).unwrap().last_error;
    assert!(text.contains("kennt dieses Gerät nicht"), "{text}");
    assert!(a.run.status().is_empty());
    assert!(a.peer(&b).is_none());
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stranger_attempts_counted_not_served() {
    let d = tmp("node-stranger");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let x = dev(&d.0, &s, "dev-x").await;
    notes(&x, 2, "fremd");
    // X kennt A, A kennt X nicht.
    let peer = SyncPeer {
        device_id: a.id(),
        name: "A".into(),
        fingerprint: a.fp(),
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
    x.store.lock().unwrap().add_sync_peer(&peer).unwrap();
    let root = a.root();
    x.connect(&a);
    // X versucht es mit Wartezeit erneut; jeder Versuch zählt, keiner wird bedient.
    wait_until(Duration::from_secs(10), "zwei abgewiesene Versuche", || {
        a.run.rejected_attempts() >= 2
    })
    .await;
    assert!(a.run.status().is_empty());
    assert!(a.store.lock().unwrap().sync_peers().unwrap().is_empty());
    assert_eq!(a.root(), root, "nichts übernommen");
    assert!(!x.status_of(&a).unwrap().connected);
    x.run.stop().await;

    // Zu viele Verbindungen vor der Anmeldung: Überzählige werden sofort geschlossen und
    // gezählt; der Port bleibt für andere erreichbar.
    let before = a.run.rejected_attempts();
    let mut idle = Vec::new();
    for _ in 0..24 {
        idle.push(tokio::net::TcpStream::connect(a.run.addr).await.unwrap());
    }
    wait_until(Duration::from_secs(5), "Überzählige gezählt", || {
        a.run.rejected_attempts() >= before + 8
    })
    .await;
    drop(idle);
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    b.connect(&a);
    wait_until(CONVERGE, "danach normal verbunden", || {
        a.connected(&b) && b.connected(&a)
    })
    .await;
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn second_pairing_is_busy() {
    let d = tmp("node-busy");
    let s = seed(&d.0);
    // A beantwortet Kopplungsanfragen nicht (die erste Kopplung bleibt offen).
    let store = Arc::new(Mutex::new({
        let info = s
            .backup_now(&d.0.join("twin-backups"), Reason::Manual, now_ms())
            .unwrap();
        std::fs::create_dir_all(d.0.join("dev-a")).unwrap();
        std::fs::rename(
            s.backup_dir(&d.0.join("twin-backups"))
                .join(&info.file_name),
            d.0.join("dev-a").join("weile.db"),
        )
        .unwrap();
        open_lib(&d.0, "dev-a")
    }));
    let a = start(config(&d.0, store, "dev-a", TestHooks::default()))
        .await
        .unwrap();
    a.allow_pairing(Some(Duration::from_secs(60)));
    let mut requests = a.pairing_requests();
    let b = dev(&d.0, &s, "dev-b").await;
    let c = dev(&d.0, &s, "dev-c").await;
    let addr = a.addr;
    let first = tokio::spawn(async move {
        let r = b.run.pair(addr).await;
        b.run.stop().await;
        r
    });
    let held = tokio::time::timeout(Duration::from_secs(5), requests.recv())
        .await
        .unwrap()
        .unwrap();
    // Die zweite Kopplung wird sofort abgewiesen, nicht erst nach dem Zeitlimit.
    let err = tokio::time::timeout(Duration::from_secs(5), c.run.pair(addr))
        .await
        .expect("sofort abgewiesen")
        .unwrap_err();
    assert_eq!(code(&err), Some(RejectCode::Busy), "{err}");
    held.confirm(false);
    assert!(first.await.unwrap().is_err());
    c.run.stop().await;
    a.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_closes_port() {
    let d = tmp("node-stop");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    a.connect(&b);
    wait_until(CONVERGE, "verbunden", || a.connected(&b)).await;
    let (_, _, _, addr) = a.stop().await;
    let again = tokio::net::TcpListener::bind(addr).await;
    assert!(again.is_ok(), "Port frei nach stop: {again:?}");
    b.run.stop().await;
}

/// Scheitert der Start, nachdem der Port schon offen ist, bleibt nichts liegen, das weiter lauscht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_start_frees_the_port() {
    let d = tmp("node");
    let store = Arc::new(Mutex::new(open_lib(&d.0, "dev-a")));
    let mut config = config(&d.0, store, "dev-a", TestHooks::default());
    let addr = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr();
    config.listen = addr.unwrap();
    let addr = config.listen;
    rusqlite::Connection::open(d.0.join("dev-a/weile.db"))
        .unwrap()
        .execute_batch("DROP TABLE sync_peers")
        .unwrap();
    assert!(start(config).await.is_err());
    wait_until(Duration::from_secs(5), "Port frei", || {
        std::net::TcpListener::bind(addr).is_ok()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removal_propagates_to_all_devices() {
    let d = tmp("node-trio");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    let c = dev(&d.0, &s, "dev-c").await;
    notes(&a, 2, "A");
    notes(&c, 2, "C");
    couple(&a, &b).await;
    couple(&a, &c).await;
    couple(&b, &c).await;
    b.connect(&a);
    c.connect(&a);
    c.connect(&b);
    wait_until(CONVERGE, "alle verbunden", || {
        a.connected(&b) && a.connected(&c) && b.connected(&c)
    })
    .await;
    converge(&[&a, &b, &c]).await;

    // A entfernt C: B vergisst C ebenfalls, beide weisen C danach ab.
    a.run.remove_peer(&c.id()).unwrap();
    wait_until(CONVERGE, "B vergisst C", || {
        b.peer(&c).is_none() && b.status_of(&c).is_none()
    })
    .await;
    assert!(b.store.lock().unwrap().peer_removed(&c.fp()).unwrap());
    wait_until(Duration::from_secs(15), "C von beiden abgewiesen", || {
        a.run.rejected_attempts() >= 1 && b.run.rejected_attempts() >= 1
    })
    .await;
    assert!(!c.connected(&a) && !c.connected(&b));
    // C selbst vergisst niemanden.
    assert!(c.peer(&a).is_some() && c.peer(&b).is_some());
    converge(&[&a, &b]).await;

    // Entfernen ist endgültig: Mit dem alten Schlüssel koppelt C mit niemandem mehr, egal wer
    // die Kopplung beginnt; einen Code gibt es nicht.
    for (from, to) in [(&c, &a), (&a, &c), (&c, &b), (&b, &c)] {
        to.run.allow_pairing(Some(Duration::from_secs(60)));
        let e = loop {
            let e = from.run.pair(to.run.addr).await.unwrap_err();
            // Die vorige abgewiesene Kopplung kann auf der Gegenseite noch ausklingen.
            if code(&e) != Some(RejectCode::Busy) {
                break e;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        // Wer von beiden einen neuen Schlüssel braucht, sagt schon die Art.
        let (expected, text) = if from.id() == c.id() {
            (RejectCode::Removed, "Neuen Schlüssel erzeugen")
        } else {
            (RejectCode::PeerRemoved, "auf dem anderen Gerät")
        };
        assert_eq!(code(&e), Some(expected), "{e}");
        assert!(e.to_string().contains(text), "{e}");
    }
    assert!(a.peer(&c).is_none() && b.peer(&c).is_none());
    assert!(!a.run.removed_here() && !b.run.removed_here());

    // Erreicht C der Datensatz über den eigenen Schlüssel, weiß C, dass es entfernt ist.
    {
        let mut me = c.peer(&a).unwrap();
        me.device_id = "dev-c-kopie".into();
        me.fingerprint = c.fp();
        let mut s = c.store.lock().unwrap();
        s.add_sync_peer(&me).unwrap();
        s.remove_paired_peer("dev-c-kopie", now_ms()).unwrap();
    }
    assert!(c.run.removed_here());

    // „Neuen Schlüssel erzeugen“: C bekommt einen neuen Schlüssel (Kennung bleibt) und koppelt normal.
    let old_fp = c.fp();
    let (store, _, name, _) = c.stop().await;
    let key = Identity::generate().unwrap().to_pkcs8();
    let any = "127.0.0.1:0".parse().unwrap();
    let c = launch_at(&d.0, store, key, &name, any, TestHooks::default()).await;
    assert_ne!(c.fp(), old_fp);
    couple(&a, &c).await;
    c.connect(&a);
    wait_until(CONVERGE, "A und C wieder verbunden", || {
        a.connected(&c) && c.connected(&a)
    })
    .await;
    let id = notes(&c, 1, "wieder da")[0].clone();
    wait_until(CONVERGE, "Notiz von C auf B (über A)", || b.has_doc(&id)).await;
    converge(&[&a, &b, &c]).await;
    // Der alte Schlüssel bleibt überall entfernt; B kennt den neuen erst nach eigener Kopplung.
    for x in [&a, &b] {
        assert!(x.store.lock().unwrap().peer_removed(&old_fp).unwrap());
        assert!(!x.store.lock().unwrap().peer_removed(&c.fp()).unwrap());
    }
    assert!(b.peer(&c).is_none(), "B koppelt nicht von selbst");
    couple(&b, &c).await;
    c.connect(&b);
    wait_until(CONVERGE, "B und C verbunden", || {
        b.connected(&c) && c.connected(&b)
    })
    .await;
    for x in [&a, &b, &c] {
        x.clean();
    }
    for x in [a, b, c] {
        x.run.stop().await;
    }
}

impl Dev {
    fn status_of_id(&self, id: &str) -> Option<PeerStatus> {
        self.run.status().into_iter().find(|s| s.device_id == id)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removal_during_hello_is_not_missed() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let d = tmp("node-hello-race");
    let s = seed(&d.0);
    let hold = Arc::new(AtomicBool::new(true));
    let hooks = TestHooks {
        hold_before_register: Some(hold.clone()),
        ..TestHooks::default()
    };
    let a = dev_with(&d.0, &s, "dev-a", hooks.clone()).await;
    let b = dev(&d.0, &s, "dev-b").await;
    let from_b = notes(&b, 2, "B");
    couple(&a, &b).await;
    b.connect(&a);
    // A hat B nachgeschlagen und die Begrüßung getauscht, ist aber noch nicht angemeldet.
    wait_until(
        Duration::from_secs(10),
        "A wartet vor der Anmeldung",
        || hooks.stats.held_before_register.load(Ordering::SeqCst) >= 1,
    )
    .await;
    a.run.remove_peer(&b.id()).unwrap();
    hold.store(false, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(a.run.sessions().is_empty(), "nie angemeldet");
    assert!(!b.connected(&a));
    assert_eq!(hooks.stats.imports.load(Ordering::SeqCst), 0);
    assert_eq!(hooks.stats.packages_sent.load(Ordering::SeqCst), 0);
    assert!(from_b.iter().all(|id| !a.has_doc(id)));
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stalled_stranger_does_not_block_pairing() {
    let d = tmp("node-stall");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    // Vorspann „Kopplung“, dann nichts mehr (hängt im TLS-Handshake).
    let mut stalled = tokio::net::TcpStream::connect(a.run.addr).await.unwrap();
    stalled.write_all(b"P").await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    tokio::time::timeout(Duration::from_secs(5), couple(&a, &b))
        .await
        .expect("Kopplung trotz hängendem Fremden");
    drop(stalled);
    a.run.stop().await;
    b.run.stop().await;
}

/// B spielt eine Sicherung zurück (neue Gerätekennung, R23), koppelt neu mit A und bearbeitet:
/// Beide Seiten laufen zusammen, Bs Einträge nach der Sicherung kommen von A zurück.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restored_device_resyncs_with_new_id() {
    let d = tmp("node-restore");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    b.connect(&a);
    notes(&b, 2, "B alt");
    converge(&[&a, &b]).await;
    let bk = d.0.join("b-backups");
    let saved = b
        .store
        .lock()
        .unwrap()
        .backup_now(&bk, Reason::Manual, now_ms())
        .unwrap();
    let lost = notes(&b, 3, "B nach der Sicherung");
    wait_until(CONVERGE, "A hat Bs neue Notizen", || {
        lost.iter().all(|id| a.has_doc(id))
    })
    .await;

    // Zurückspielen; der Knoten startet danach neu (die App macht das ebenso).
    let new_id = b
        .store
        .lock()
        .unwrap()
        .restore_backup(&bk, &d.0.join("cfg-b"), &saved.file_name, now_ms())
        .unwrap();
    assert_ne!(new_id, "dev-b");
    let (store, key, name, _) = b.stop().await;
    let any = "127.0.0.1:0".parse().unwrap();
    let b = launch_at(&d.0, store, key, &name, any, TestHooks::default()).await;
    assert_eq!(b.id(), new_id);
    assert!(lost.iter().all(|id| !b.has_doc(id)));
    couple(&a, &b).await;
    b.connect(&a);
    let fresh = notes(&b, 2, "B nach dem Zurückspielen");
    converge(&[&a, &b]).await;
    for id in fresh.iter().chain(&lost) {
        assert!(a.has_doc(id) && b.has_doc(id), "{id}");
    }
    a.clean();
    b.clean();
    a.run.stop().await;
    b.run.stop().await;
}

/// Eine Kopie mit älterem Stand unter derselben Kennung (Klon, Sicherung von Hand
/// zurückkopiert): Die Gegenstelle kennt mehr von ihr als sie selbst. Beide Seiten pausieren,
/// nichts wird ausgetauscht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clone_behind_its_own_history_pauses() {
    use std::sync::atomic::Ordering;
    let d = tmp("node-clone");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    b.connect(&a);
    notes(&b, 1, "B alt");
    converge(&[&a, &b]).await;
    let bk = d.0.join("b-backups");
    let saved = b
        .store
        .lock()
        .unwrap()
        .backup_now(&bk, Reason::Manual, now_ms())
        .unwrap();
    let lost = notes(&b, 2, "B danach");
    wait_until(CONVERGE, "A hat Bs neue Notizen", || {
        lost.iter().all(|id| a.has_doc(id))
    })
    .await;
    let (_, key, name, _) = b.stop().await;
    // Die alte Kopie mit Kennung und Kopplungen von B, als wäre nichts gewesen.
    let clone_dir = d.0.join("klon");
    std::fs::create_dir_all(&clone_dir).unwrap();
    std::fs::copy(bk.join(&saved.file_name), clone_dir.join("weile.db")).unwrap();
    let clone = Store::open(&clone_dir.join("weile.db"))
        .unwrap()
        .with_device("dev-b")
        .unwrap()
        .with_attachments_dir(clone_dir.join("attachments"));
    let store = Arc::new(Mutex::new(clone));
    let hooks = TestHooks::default();
    let any = "127.0.0.1:0".parse().unwrap();
    let b = launch_at(&d.0, store, key, &name, any, hooks.clone()).await;
    assert_eq!(b.id(), "dev-b");
    let id = notes(&b, 1, "auf dem Klon")[0].clone();
    b.connect(&a);
    wait_until(CONVERGE, "beide pausiert", || {
        a.status_of(&b).is_some_and(|s| s.paused.is_some())
            && b.status_of(&a).is_some_and(|s| s.paused.is_some())
    })
    .await;
    let text = b.status_of(&a).unwrap().paused.unwrap();
    assert!(text.contains("neu beitreten"), "{text}");
    wait_until(CONVERGE, "Grund auf beiden Seiten", || {
        [(&a, &b), (&b, &a)]
            .iter()
            .all(|(x, y)| x.status_of(y).unwrap().problem == Some(PeerProblem::BehindOwnHistory))
    })
    .await;
    assert!(!a.connected(&b));
    assert_eq!(hooks.stats.packages_sent.load(Ordering::SeqCst), 0);
    assert!(!a.has_doc(&id));
    a.run.stop().await;
    b.run.stop().await;
}

/// B öffnet zwischendurch eine ältere Kopie seiner Bibliothek (nur angesehen oder bearbeitet) und
/// kehrt zurück: Der Abgleich läuft weiter, ohne neu zu koppeln.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sync_goes_on_after_a_visit_to_an_older_copy() {
    use weile_core::sync::device;
    let any: SocketAddr = "127.0.0.1:0".parse().unwrap();
    for edited in [false, true] {
        let d = tmp("node-visit");
        let s = seed(&d.0);
        let a = dev(&d.0, &s, "dev-a").await;
        let cfg = d.0.join("cfg");
        let open = |dir: &Path| {
            let (store, _) =
                device::open_library_store(dir, &dir.join("backups"), &cfg, now_ms()).unwrap();
            store.with_attachments_dir(dir.join("attachments"))
        };
        let (x_dir, older) = (d.0.join("x"), d.0.join("aelter"));
        std::fs::create_dir_all(&x_dir).unwrap();
        s.sync_snapshot(&x_dir.join("weile.db"), &[]).unwrap();
        let key = Identity::generate().unwrap().to_pkcs8();
        let launch = |store: Store| {
            let store = Arc::new(Mutex::new(store));
            launch_at(&d.0, store, key.clone(), "b", any, TestHooks::default())
        };
        let b = launch(open(&x_dir)).await;
        let id = b.id();
        couple(&a, &b).await;
        b.connect(&a);
        notes(&b, 1, "B alt");
        converge(&[&a, &b]).await;
        std::fs::create_dir_all(&older).unwrap();
        let target = older.join("weile.db");
        let bk = d.0.join("bk");
        let saved = {
            let store = b.store.lock().unwrap();
            store.backup_now(&bk, Reason::Manual, now_ms()).unwrap()
        };
        std::fs::copy(bk.join(&saved.file_name), &target).unwrap();
        notes(&b, 2, "B danach");
        converge(&[&a, &b]).await;

        let (store, ..) = b.stop().await;
        device::record(&cfg, &store.lock().unwrap()).unwrap();
        drop(store);
        let mut copy = open(&older);
        assert_ne!(copy.device_id(), id);
        assert!(copy.sync_peers().unwrap().is_empty());
        if edited {
            note(&mut copy, "auf der Kopie", now_ms());
        }
        device::record(&cfg, &copy).unwrap();
        drop(copy);

        let b = launch(open(&x_dir)).await;
        assert_eq!(b.id(), id);
        b.connect(&a);
        let there = notes(&b, 1, "B zurück")[0].clone();
        let here = notes(&a, 1, "A inzwischen")[0].clone();
        wait_until(CONVERGE, "Neues kommt an", || {
            a.has_doc(&there) && b.has_doc(&here)
        })
        .await;
        converge(&[&a, &b]).await;
        a.run.stop().await;
        b.run.stop().await;
    }
}

/// B meldet sich mit demselben Schlüssel unter einer anderen Gerätekennung: Beide Seiten sagen, dass
/// neu zu koppeln ist, und nichts wird ausgetauscht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changed_device_id_is_named_on_both_sides() {
    let d = tmp("node-newid");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    let (store, key, name, _) = b.stop().await;
    store.lock().unwrap().set_device("dev-neu").unwrap();
    let any = "127.0.0.1:0".parse().unwrap();
    let b = launch_at(&d.0, store, key, &name, any, TestHooks::default()).await;
    let doc = notes(&b, 1, "B neu")[0].clone();
    b.connect(&a);
    let of = |x: &Dev, id: &str| {
        let mut all = x.run.status().into_iter();
        all.find(|s| s.device_id == id).unwrap()
    };
    wait_until(CONVERGE, "Grund auf beiden Seiten", || {
        let problem = Some(PeerProblem::DeviceIdChanged);
        of(&a, "dev-b").problem == problem && of(&b, "dev-a").problem == problem
    })
    .await;
    let (at_a, at_b) = (of(&a, "dev-b").last_error, of(&b, "dev-a").last_error);
    assert!(at_a.contains("Das andere Gerät"), "{at_a}");
    assert!(at_b.contains("Dieses Gerät hat eine neue"), "{at_b}");
    assert!(at_a.contains("neu koppeln") && at_b.contains("neu koppeln"));
    assert!(!a.has_doc(&doc));
    a.run.stop().await;
    b.run.stop().await;
}

/// Anhangdateien endgültig gelöschter Notizen räumt ein Gerät erst auf, wenn alle seine
/// gekoppelten Geräte abgeglichen sind (U7); solange eines fehlt, bleiben sie.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attachment_files_go_only_when_all_peers_synced() {
    let d = tmp("node-gc");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    let c = dev(&d.0, &s, "dev-c").await;
    couple(&a, &b).await;
    couple(&a, &c).await;
    couple(&b, &c).await;
    let (doc, hash) = {
        let mut st = a.store.lock().unwrap();
        let t = now_ms() - MIN;
        let hash = attach(&mut st, "plan.bin", &bytes(50_000, 7), t);
        let doc = st
            .list_documents(None, None, None)
            .unwrap()
            .into_iter()
            .find(|m| {
                st.get_document(&m.id)
                    .is_ok_and(|d| serde_json::to_string(&d.blocks).unwrap().contains(&hash))
            })
            .unwrap()
            .id;
        (doc, hash)
    };
    b.connect(&a);
    c.connect(&a);
    c.connect(&b);
    let path = |x: &Dev| {
        x.store
            .lock()
            .unwrap()
            .attachment_path(&hash)
            .map(|(_, p)| p)
    };
    wait_until(CONVERGE, "Datei überall", || {
        [&a, &b, &c]
            .iter()
            .all(|x| path(x).is_ok_and(|p| p.is_file()))
    })
    .await;
    converge(&[&a, &b, &c]).await;
    let files: Vec<_> = [&a, &b, &c].iter().map(|x| path(x).unwrap()).collect();

    // C ist weg; A löscht die Notiz endgültig.
    let (store_c, key_c, name_c, addr_c) = c.stop().await;
    {
        let mut st = a.store.lock().unwrap();
        st.trash(&doc, now_ms()).unwrap();
        st.purge(&doc, now_ms()).unwrap();
    }
    a.run.notify_changed();
    wait_until(CONVERGE, "B hat die Löschung", || !b.has_doc(&doc)).await;
    converge(&[&a, &b]).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(files[0].is_file(), "A räumt auf, obwohl C fehlt");
    assert!(files[1].is_file(), "B räumt auf, obwohl C fehlt");

    // C kommt wieder: Alle abgeglichen, die Dateien verschwinden überall.
    let c = launch_at(&d.0, store_c, key_c, &name_c, addr_c, TestHooks::default()).await;
    c.connect(&a);
    c.connect(&b);
    wait_until(CONVERGE, "Dateien überall aufgeräumt", || {
        files.iter().all(|f| !f.exists())
    })
    .await;
    converge(&[&a, &b, &c]).await;
    for x in [&a, &b, &c] {
        x.clean();
    }
    for x in [a, b, c] {
        x.run.stop().await;
    }
}

/// Stern (Beitretende koppeln nur mit dem Gerät, dem sie beitreten): A in der Mitte, B und C
/// außen. Fehlt C, räumt B schon auf (seine einzige Gegenstelle A ist abgeglichen), A noch nicht.
/// Die Prüfung zwischen A und B darf das nicht als Abweichung melden (N1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn early_gc_on_a_leaf_is_no_check_difference() {
    let d = tmp("node-gc-star");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    let c = dev(&d.0, &s, "dev-c").await;
    couple(&a, &b).await;
    couple(&a, &c).await;
    let (doc, hash) = {
        let mut st = a.store.lock().unwrap();
        let t = now_ms() - MIN;
        let hash = attach(&mut st, "plan.bin", &bytes(50_000, 9), t);
        let doc = st
            .list_documents(None, None, None)
            .unwrap()
            .into_iter()
            .find(|m| {
                st.get_document(&m.id)
                    .is_ok_and(|d| serde_json::to_string(&d.blocks).unwrap().contains(&hash))
            })
            .unwrap()
            .id;
        (doc, hash)
    };
    b.connect(&a);
    c.connect(&a);
    let path = |x: &Dev| {
        x.store
            .lock()
            .unwrap()
            .attachment_path(&hash)
            .map(|(_, p)| p)
    };
    wait_until(CONVERGE, "Datei überall", || {
        [&a, &b, &c]
            .iter()
            .all(|x| path(x).is_ok_and(|p| p.is_file()))
    })
    .await;
    converge(&[&a, &b, &c]).await;
    let files: Vec<_> = [&a, &b, &c].iter().map(|x| path(x).unwrap()).collect();

    let (store_c, key_c, name_c, addr_c) = c.stop().await;
    {
        let mut st = a.store.lock().unwrap();
        st.trash(&doc, now_ms()).unwrap();
        st.purge(&doc, now_ms()).unwrap();
    }
    a.run.notify_changed();
    wait_until(CONVERGE, "B räumt auf", || !files[1].exists()).await;
    assert!(files[0].is_file(), "A räumt auf, obwohl C fehlt");
    converge(&[&a, &b]).await;
    let report = a.run.check_now(&b.id()).await.unwrap();
    assert!(report.equal, "{:?}", report.differing);
    assert!(report.differing.is_empty(), "{:?}", report.differing);
    assert!(files[0].is_file());
    assert!(!files[1].exists());

    // C kommt wieder: Alle räumen auf und sind gleich.
    let c = launch_at(&d.0, store_c, key_c, &name_c, addr_c, TestHooks::default()).await;
    c.connect(&a);
    wait_until(CONVERGE, "Dateien überall aufgeräumt", || {
        files.iter().all(|f| !f.exists())
    })
    .await;
    converge(&[&a, &b, &c]).await;
    for x in [&b, &c] {
        let report = a.run.check_now(&x.id()).await.unwrap();
        assert!(report.differing.is_empty(), "{:?}", report.differing);
    }
    for x in [&a, &b, &c] {
        x.clean();
    }
    for x in [a, b, c] {
        x.run.stop().await;
    }
}

/// Knoten im Stern B – A – C, alle verbunden, die Notiz mit Anhang überall. Liefert die Geräte,
/// die Notiz, den Hash und die drei Dateipfade.
async fn star_with_attachment(
    d: &Path,
    hooks_a: TestHooks,
    hooks_c: TestHooks,
) -> ([Dev; 3], String, String, [std::path::PathBuf; 3]) {
    let s = seed(d);
    let a = dev_with(d, &s, "dev-a", hooks_a).await;
    let b = dev(d, &s, "dev-b").await;
    let c = dev_with(d, &s, "dev-c", hooks_c).await;
    couple(&a, &b).await;
    couple(&a, &c).await;
    // Die Bibliothek ist sonst leer: Die einzige Notiz ist die mit dem Anhang.
    let (doc, hash) = {
        let mut st = a.store.lock().unwrap();
        let hash = attach(&mut st, "plan.bin", &bytes(50_000, 11), now_ms() - MIN);
        let docs = st.list_documents(None, None, None).unwrap();
        assert_eq!(docs.len(), 1);
        (docs[0].id.clone(), hash)
    };
    b.connect(&a);
    c.connect(&a);
    let file = |x: &Dev| {
        let (_, p) = x.store.lock().unwrap().attachment_path(&hash).ok()?;
        p.is_file().then_some(p)
    };
    wait_until(CONVERGE, "Datei überall", || {
        [&a, &b, &c].iter().all(|x| file(x).is_some())
    })
    .await;
    // Beide Sitzungen von A waren abgeglichen: A hat schon einmal aufgeräumt.
    wait_until(CONVERGE, "A abgeglichen", || {
        a.stats().gc_runs.load(Ordering::SeqCst) > 0
    })
    .await;
    converge(&[&a, &b, &c]).await;
    let files = [&a, &b, &c].map(|x| file(x).unwrap());
    ([a, b, c], doc, hash, files)
}

fn purge(x: &Dev, doc: &str) {
    {
        let mut st = x.store.lock().unwrap();
        st.trash(doc, now_ms()).unwrap();
        st.purge(doc, now_ms()).unwrap();
    }
    x.run.notify_changed();
}

/// B1: Alle verbunden und abgeglichen, B löscht endgültig. A darf erst aufräumen, wenn C die
/// Löschung bestätigt hat, auch wenn As Sitzung zu C seither noch nichts davon bemerkt hat.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hub_keeps_files_until_connected_leaf_confirms() {
    let d = tmp("node-gc-hub");
    let hold = Arc::new(Mutex::new(None));
    let hooks = TestHooks {
        hold_session: Some(hold.clone()),
        ..Default::default()
    };
    let ([a, b, c], doc, _, files) = star_with_attachment(&d.0, hooks, TestHooks::default()).await;
    *hold.lock().unwrap() = Some(c.id());
    wait_until(CONVERGE, "Sitzung zu C steht", || {
        a.stats().held_sessions.load(Ordering::SeqCst) > 0
    })
    .await;

    purge(&b, &doc);
    wait_until(CONVERGE, "A hat die Löschung", || !a.has_doc(&doc)).await;
    // Die Prüfung läuft in derselben Sitzung nach dem Schritt, der über das Aufräumen entschied.
    a.run.check_now(&b.id()).await.unwrap();
    assert!(c.has_doc(&doc));
    assert!(files[0].is_file(), "A räumt auf, bevor C die Löschung hat");

    // C bestätigt: Das Aufräumen kommt nach, überall.
    *hold.lock().unwrap() = None;
    wait_until(CONVERGE, "Dateien überall aufgeräumt", || {
        files.iter().all(|f| !f.exists())
    })
    .await;
    assert!(!c.has_doc(&doc));
    converge(&[&a, &b, &c]).await;
    for x in [a, b, c] {
        x.clean();
        x.run.stop().await;
    }
}

/// B1: C hat den Anhang in einer noch nicht verschickten Bearbeitung wiederverwendet, während B
/// die Notiz endgültig löscht. Cs Bestätigung nennt seinen Stand; A sieht, dass C voraus ist, und
/// behält Datei und Metadaten.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hub_keeps_attachment_reused_in_unsent_edit() {
    let d = tmp("node-gc-reuse");
    let hold = Arc::new(AtomicBool::new(false));
    let hooks = TestHooks {
        hold_packages: Some(hold.clone()),
        ..Default::default()
    };
    let ([a, b, c], doc, hash, files) =
        star_with_attachment(&d.0, TestHooks::default(), hooks).await;
    hold.store(true, Ordering::SeqCst);
    // Derselbe Inhalt: derselbe Hash, kein neuer Anhang-Datensatz.
    let again = attach(
        &mut c.store.lock().unwrap(),
        "plan.bin",
        &bytes(50_000, 11),
        now_ms(),
    );
    assert_eq!(again, hash);

    let before = a.stats().gc_checks.load(Ordering::SeqCst);
    purge(&b, &doc);
    wait_until(CONVERGE, "C hat die Löschung", || !c.has_doc(&doc)).await;
    // Eine Entscheidung nach dem Einspielen von B, eine nach der Bestätigung von C.
    wait_until(CONVERGE, "A hat über das Aufräumen entschieden", || {
        a.stats().gc_checks.load(Ordering::SeqCst) >= before + 2
    })
    .await;
    assert!(files[0].is_file(), "A räumt auf, obwohl C voraus ist");
    assert!(a.store.lock().unwrap().attachment(&hash).is_ok());

    hold.store(false, Ordering::SeqCst);
    c.run.notify_changed();
    let refs = |x: &Dev| {
        let st = x.store.lock().unwrap();
        let docs = st.list_documents(None, None, None).unwrap();
        docs.iter().any(|m| {
            let blocks = st.get_document(&m.id).unwrap().blocks;
            serde_json::to_string(&blocks).unwrap().contains(&hash)
        })
    };
    wait_until(CONVERGE, "Wiederverwendung überall", || {
        [&a, &b, &c].iter().all(|x| refs(x))
    })
    .await;
    // B hatte zu Recht aufgeräumt; die Prüfung bringt Metadaten und Datei zurück.
    a.run.check_now(&b.id()).await.unwrap();
    wait_until(CONVERGE, "Datei überall", || {
        files.iter().all(|f| f.is_file())
    })
    .await;
    converge(&[&a, &b, &c]).await;
    for x in [a, b, c] {
        assert!(x.store.lock().unwrap().attachment(&hash).is_ok());
        x.clean();
        x.run.stop().await;
    }
}

/// B verlässt den Verbund: A und C vergessen B sofort, sein Schlüssel ist überall verbraucht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leave_removes_the_device_everywhere() {
    let d = tmp("node-leave");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    let c = dev(&d.0, &s, "dev-c").await;
    couple(&a, &b).await;
    couple(&a, &c).await;
    couple(&b, &c).await;
    b.connect(&a);
    c.connect(&a);
    c.connect(&b);
    wait_until(CONVERGE, "alle verbunden", || {
        a.connected(&b) && a.connected(&c) && b.connected(&c)
    })
    .await;
    let doc = notes(&b, 1, "B")[0].clone();
    converge(&[&a, &b, &c]).await;

    let start = std::time::Instant::now();
    assert_eq!(b.run.leave().await, Vec::<String>::new());
    assert!(start.elapsed() < Duration::from_secs(3));
    // Bestätigt heißt: schon entfernt.
    for x in [&a, &c] {
        assert!(x.peer(&b).is_none() && x.status_of(&b).is_none());
        assert!(x.store.lock().unwrap().peer_removed(&b.fp()).unwrap());
        assert!(x.has_doc(&doc), "Notizen bleiben");
    }
    let before = a.run.rejected_attempts();
    b.connect(&a);
    wait_until(Duration::from_secs(10), "B wird abgewiesen", || {
        a.run.rejected_attempts() > before
    })
    .await;
    assert!(!a.connected(&b) && a.connected(&c));
    a.run.allow_pairing(Some(Duration::from_secs(60)));
    let e = b.run.pair(a.run.addr).await.unwrap_err();
    assert_eq!(code(&e), Some(RejectCode::Removed), "{e}");
    for x in [a, b, c] {
        x.run.stop().await;
    }
}

/// Wer nicht erreichbar ist, wird genannt; verbundene Geräte bestätigen trotzdem.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leave_names_unreachable_devices() {
    let d = tmp("node-leave-gone");
    let s = seed(&d.0);
    let hold = Arc::new(Mutex::new(None));
    let hooks = TestHooks {
        hold_session: Some(hold.clone()),
        ..Default::default()
    };
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    let c = dev(&d.0, &s, "dev-c").await;
    let e = dev_with(&d.0, &s, "dev-e", hooks).await;
    couple(&a, &b).await;
    couple(&c, &b).await;
    couple(&e, &b).await;
    b.connect(&a);
    b.connect(&e);
    wait_until(CONVERGE, "A und E verbunden", || {
        b.connected(&a) && b.connected(&e) && e.connected(&b)
    })
    .await;
    // C ist nicht verbunden, E ist verbunden, antwortet aber nicht.
    *hold.lock().unwrap() = Some(b.id());
    wait_until(CONVERGE, "E steht", || {
        e.stats().held_sessions.load(Ordering::SeqCst) > 0
    })
    .await;
    let start = std::time::Instant::now();
    let mut missing = b.run.leave().await;
    missing.sort();
    assert_eq!(missing, ["dev-c", "dev-e"]);
    let took = start.elapsed();
    assert!(
        took >= Duration::from_secs(4) && took < Duration::from_secs(8),
        "{took:?}"
    );
    assert!(a.peer(&b).is_none());
    assert!(c.peer(&b).is_some());
    // E bekommt die Nachricht verspätet und handelt trotzdem.
    *hold.lock().unwrap() = None;
    wait_until(CONVERGE, "E entfernt B", || e.peer(&b).is_none()).await;
    for x in [a, b, c, e] {
        x.run.stop().await;
    }
}

/// Zwei verbundene, abgeglichene Geräte.
async fn connected_pair(d: &Path, hooks_a: TestHooks, hooks_b: TestHooks) -> (Dev, Dev) {
    let s = seed(d);
    let a = dev_with(d, &s, "dev-a", hooks_a).await;
    let b = dev_with(d, &s, "dev-b", hooks_b).await;
    couple(&a, &b).await;
    b.connect(&a);
    wait_until(CONVERGE, "verbunden", || a.connected(&b) && b.connected(&a)).await;
    converge(&[&a, &b]).await;
    (a, b)
}

/// Verlassen beide zugleich, muss niemand den anderen von Hand entfernen, gleich wie sich die
/// Nachrichten kreuzen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_sides_can_leave_at_once() {
    let d = tmp("node-leave-both");
    let (a, b) = connected_pair(&d.0, TestHooks::default(), TestHooks::default()).await;
    let (ra, rb) = tokio::join!(a.run.leave(), b.run.leave());
    assert_eq!((ra, rb), (vec![], vec![]));
    assert!(a.peer(&b).is_none() || b.peer(&a).is_none());
    a.run.stop().await;
    b.run.stop().await;
}

/// A hat B schon entfernt, wenn der Mensch auf A „Verlassen“ wählt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leaving_after_the_other_left_names_nobody() {
    let d = tmp("node-leave-after");
    let (a, b) = connected_pair(&d.0, TestHooks::default(), TestHooks::default()).await;
    assert_eq!(b.run.leave().await, Vec::<String>::new());
    assert!(a.peer(&b).is_none());
    assert_eq!(a.run.leave().await, Vec::<String>::new());
    a.run.stop().await;
    b.run.stop().await;
}

/// B verlässt, während `leave` auf A die Gegenstellen schon gelesen, aber noch nichts geschickt
/// hat: Bs Schlüssel ist dann hier entfernt, und B ist kein Gerät mehr, das von Hand zu entfernen
/// wäre.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leaving_while_the_other_leaves_names_nobody() {
    let d = tmp("node-leave-during");
    let hold = Arc::new(AtomicBool::new(true));
    let hooks = TestHooks {
        hold_leave: Some(hold.clone()),
        ..Default::default()
    };
    let (a, b) = connected_pair(&d.0, hooks, TestHooks::default()).await;
    let b_leaves = async {
        wait_until(CONVERGE, "A hat die Gegenstellen gelesen", || {
            a.stats().held_leaves.load(Ordering::SeqCst) == 1
        })
        .await;
        let rb = b.run.leave().await;
        wait_until(CONVERGE, "Sitzung auf A vorbei", || {
            a.run.sessions().is_empty()
        })
        .await;
        hold.store(false, Ordering::SeqCst);
        rb
    };
    let (ra, rb) = tokio::join!(a.run.leave(), b_leaves);
    assert_eq!((ra, rb), (vec![], vec![]));
    assert!(a.peer(&b).is_none());
    a.run.stop().await;
    b.run.stop().await;
}

/// Beide `Leave` sind unterwegs, bevor eine Seite eines liest: Beide bestätigen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn crossing_leaves_confirm_each_other() {
    let d = tmp("node-leave-cross");
    let hold = [None, None].map(|h: Option<String>| Arc::new(Mutex::new(h)));
    let hooks = [0, 1].map(|i| TestHooks {
        hold_session: Some(hold[i].clone()),
        ..Default::default()
    });
    let [ha, hb] = hooks;
    let (a, b) = connected_pair(&d.0, ha, hb).await;
    *hold[0].lock().unwrap() = Some(b.id());
    *hold[1].lock().unwrap() = Some(a.id());
    wait_until(CONVERGE, "beide Sitzungen stehen", || {
        [&a, &b]
            .iter()
            .all(|x| x.stats().held_sessions.load(Ordering::SeqCst) > 0)
    })
    .await;
    let release = async {
        wait_until(CONVERGE, "beide abgeschickt", || {
            [&a, &b]
                .iter()
                .all(|x| x.stats().sent_counts().get("leave") == Some(&1))
        })
        .await;
        for h in &hold {
            *h.lock().unwrap() = None;
        }
    };
    let (ra, rb, ()) = tokio::join!(a.run.leave(), b.run.leave(), release);
    assert_eq!((ra, rb), (vec![], vec![]));
    a.run.stop().await;
    b.run.stop().await;
}

/// Nur `Left` bestätigt eine Abmeldung. Ein bloßes `Bye` heißt nur, dass die Sitzung endet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_left_confirms_a_leave() {
    for answers in [&["bye"][..], &["left", "bye"], &["bye", "left"]] {
        let d = tmp("node-leave-fake");
        let s = seed(&d.0);
        let b = dev(&d.0, &s, "dev-b").await;
        let fake = Identity::generate().unwrap();
        let peer = SyncPeer {
            device_id: "dev-fake".into(),
            name: "Nachgestellt".into(),
            fingerprint: fake.fingerprint(),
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
        b.store.lock().unwrap().add_sync_peer(&peer).unwrap();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        b.run.connect("dev-fake", vec![l.local_addr().unwrap()]);
        let serve = async {
            let (mut tcp, _) = l.accept().await.unwrap();
            assert_eq!(tcp.read_u8().await.unwrap(), b'S');
            let config = server_config(&fake, PeerCheck::Pairing);
            let mut tls = TlsAcceptor::from(config).accept(tcp).await.unwrap();
            // Die Begrüßung von B unter eigenem Namen zurück: gleicher Stand, gleiche Bibliothek.
            let mut hello = read_frame(&mut tls).await;
            hello["device_id"] = "dev-fake".into();
            hello["name"] = "Nachgestellt".into();
            write_frame(&mut tls, &hello).await;
            while read_frame(&mut tls).await["t"] != "leave" {}
            for t in answers {
                write_frame(&mut tls, &serde_json::json!({ "t": t })).await;
            }
            tls.shutdown().await.unwrap();
            // Bis B schließt.
            let _ = tls.read_to_end(&mut Vec::new()).await;
        };
        let leave = async {
            wait_until(CONVERGE, "verbunden", || !b.run.sessions().is_empty()).await;
            b.run.leave().await
        };
        let ((), missing) = tokio::join!(serve, leave);
        let want: &[&str] = if answers.contains(&"left") {
            &[]
        } else {
            &["Nachgestellt"]
        };
        assert_eq!(missing, want, "{answers:?}");
        b.run.stop().await;
    }
}

/// Lässt sich die Entfernung nicht speichern, gibt es keine Bestätigung.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_removal_is_not_confirmed() {
    let d = tmp("node-leave-fail");
    let (a, b) = connected_pair(&d.0, TestHooks::default(), TestHooks::default()).await;
    rusqlite::Connection::open(d.0.join("dev-a/weile.db"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER kaputt BEFORE INSERT ON sync_removals
             BEGIN SELECT RAISE(ABORT, 'kaputt'); END;",
        )
        .unwrap();
    assert_eq!(b.run.leave().await, ["dev-a"]);
    assert!(a.peer(&b).is_some());
    a.run.stop().await;
    b.run.stop().await;
}

/// Ist die Bibliothek gesperrt, dauert `leave` trotzdem nicht viel länger als seine Frist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leave_is_bounded_while_the_library_is_locked() {
    let d = tmp("node-leave-locked");
    let (a, b) = connected_pair(&d.0, TestHooks::default(), TestHooks::default()).await;
    let store = b.store.clone();
    let (locked_tx, locked) = tokio::sync::oneshot::channel();
    let (free, freed) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let _guard = store.lock().unwrap();
        locked_tx.send(()).unwrap();
        let _ = freed.recv_timeout(Duration::from_secs(20));
    });
    locked.await.unwrap();
    let start = std::time::Instant::now();
    let missing = b.run.leave().await;
    assert!(
        start.elapsed() < Duration::from_secs(9),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(missing, ["dev-a"], "nicht bestätigt, nicht verschwiegen");
    free.send(()).unwrap();
    holder.join().unwrap();
    a.run.stop().await;
    b.run.stop().await;
}

/// Nächstes Ereignis, für das `f` etwas liefert (andere werden übergangen).
async fn next_event<T>(
    rx: &mut mpsc::UnboundedReceiver<NodeEvent>,
    what: &str,
    f: impl Fn(&NodeEvent) -> Option<T>,
) -> T {
    let find = async {
        loop {
            let e = rx.recv().await.expect("Knoten läuft");
            if let Some(t) = f(&e) {
                return t;
            }
        }
    };
    tokio::time::timeout(CONVERGE, find)
        .await
        .unwrap_or_else(|_| panic!("kein Ereignis: {what}"))
}

/// Alles, was schon da ist.
fn drain(rx: &mut mpsc::UnboundedReceiver<NodeEvent>) -> Vec<NodeEvent> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn imported(e: &NodeEvent) -> bool {
    matches!(e, NodeEvent::Imported { .. })
}

/// Je Art der Änderung ein `Imported` mit den betroffenen Objekten, auch nach einer Reparatur;
/// ohne Änderung keines.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn import_reports_changed_documents() {
    let d = tmp("node-events");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let b = dev_events(&d.0, &s, "dev-b", TestHooks::default(), Some(tx)).await;
    couple(&a, &b).await;
    b.connect(&a);
    wait_until(CONVERGE, "verbunden", || a.connected(&b) && b.connected(&a)).await;

    let doc = notes(&a, 1, "neu")[0].clone();
    a.run.notify_changed();
    let calendars = next_event(&mut rx, "Notiz", |e| match e {
        NodeEvent::Imported {
            documents,
            calendars,
            ..
        } => documents.contains(&doc).then_some(*calendars),
        _ => None,
    })
    .await;
    assert!(!calendars);
    assert!(b.has_doc(&doc), "erst gespeichert, dann gemeldet");

    person(&mut a.store.lock().unwrap(), "Anna", now_ms());
    a.run.notify_changed();
    next_event(&mut rx, "Person", |e| match e {
        NodeEvent::Imported { people, .. } => (!people.is_empty()).then_some(()),
        _ => None,
    })
    .await;

    a.store
        .lock()
        .unwrap()
        .add_calendar("Team", "https://example.org/team.ics", now_ms())
        .unwrap();
    a.run.notify_changed();
    next_event(&mut rx, "Kalender", |e| {
        matches!(
            e,
            NodeEvent::Imported {
                calendars: true,
                ..
            }
        )
        .then_some(())
    })
    .await;

    purge(&a, &doc);
    next_event(&mut rx, "Löschung", |e| match e {
        NodeEvent::Imported { removed, .. } => removed
            .contains(&SyncObject::Document(doc.clone()))
            .then_some(()),
        _ => None,
    })
    .await;
    assert!(!b.has_doc(&doc));

    // Alles noch einmal: nichts Neues, also kein Ereignis.
    let kept = notes(&a, 1, "bleibt")[0].clone();
    a.run.notify_changed();
    wait_until(CONVERGE, "Notiz auf B", || b.has_doc(&kept)).await;
    a.run.check_now(&b.id()).await.unwrap();
    drain(&mut rx);
    let imports = b.stats().imports.load(Ordering::SeqCst);
    b.run.resync_all(&a.id()).await.unwrap();
    assert!(b.stats().imports.load(Ordering::SeqCst) > imports);
    let seen = drain(&mut rx);
    assert!(!seen.iter().any(imported), "{seen:?}");

    // B verliert eine Version; die Reparatur meldet sie.
    let lost = rusqlite::Connection::open(d.0.join("dev-b/weile.db")).unwrap();
    let n = lost
        .execute(
            "DELETE FROM sync_changes WHERE uid IN \
             (SELECT uid FROM block_versions WHERE document_id = ?1)",
            [&kept],
        )
        .unwrap();
    lost.execute("DELETE FROM block_versions WHERE document_id = ?1", [&kept])
        .unwrap();
    assert!(n > 0);
    assert!(a.run.check_now(&b.id()).await.unwrap().repaired > 0);
    let seen = drain(&mut rx);
    assert!(
        seen.iter().any(
            |e| matches!(e, NodeEvent::Imported { documents, .. } if documents.contains(&kept))
        ),
        "{seen:?}"
    );
    a.run.stop().await;
    b.run.stop().await;
}

/// Eine geteilte Einstellung meldet sich allein, auch nach einer Reparatur.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn import_reports_shared_settings() {
    const KEY: &str = "contextWindowHours";
    let d = tmp("node-settings");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let b = dev_events(&d.0, &s, "dev-b", TestHooks::default(), Some(tx)).await;
    couple(&a, &b).await;
    b.connect(&a);
    wait_until(CONVERGE, "verbunden", || a.connected(&b) && b.connected(&a)).await;
    let only_settings = NodeEvent::Imported {
        documents: vec![],
        people: vec![],
        removed: vec![],
        restored_from_trash: vec![],
        calendars: false,
        settings: true,
    };
    let hours = || b.store.lock().unwrap().shared_setting(KEY).unwrap();

    a.store
        .lock()
        .unwrap()
        .set_shared_setting(KEY, &72.into(), now_ms())
        .unwrap();
    a.run.notify_changed();
    let e = next_event(&mut rx, "Einstellung", |e| imported(e).then(|| e.clone())).await;
    assert_eq!(e, only_settings);
    assert_eq!(hours(), Some(72.into()), "erst gespeichert, dann gemeldet");

    // B verliert sie; die Reparatur meldet sie wieder.
    a.run.check_now(&b.id()).await.unwrap();
    drain(&mut rx);
    let lost = rusqlite::Connection::open(d.0.join("dev-b/weile.db")).unwrap();
    for sql in [
        "DELETE FROM sync_changes WHERE uid = ?1",
        "DELETE FROM sync_settings WHERE key = ?1",
    ] {
        assert_eq!(lost.execute(sql, [KEY]).unwrap(), 1, "{sql}");
    }
    assert!(a.run.check_now(&b.id()).await.unwrap().repaired > 0);
    assert_eq!(hours(), Some(72.into()));
    let seen = drain(&mut rx);
    assert!(seen.contains(&only_settings), "{seen:?}");
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn arrived_attachments_are_reported() {
    let d = tmp("node-events-att");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let b = dev_events(&d.0, &s, "dev-b", TestHooks::default(), Some(tx)).await;
    couple(&a, &b).await;
    let hash = attach(
        &mut a.store.lock().unwrap(),
        "Plan.bin",
        &bytes(MIB + 7, 3),
        now_ms(),
    );
    b.connect(&a);
    let got = next_event(&mut rx, "Anhang", |e| match e {
        NodeEvent::AttachmentArrived { hash } => Some(hash.clone()),
        _ => None,
    })
    .await;
    assert_eq!(got, hash);
    assert!(att_bytes(&b.store.lock().unwrap(), &hash).is_some());
    a.run.stop().await;
    b.run.stop().await;
}

/// Jede Änderung des Zustands ist nach dem letzten `StatusChanged` auch zu lesen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn status_changes_are_announced() {
    async fn until(rx: &mut mpsc::UnboundedReceiver<NodeEvent>, what: &str, f: impl Fn() -> bool) {
        next_event(rx, what, |e| {
            (*e == NodeEvent::StatusChanged && f()).then_some(())
        })
        .await;
    }
    let d = tmp("node-events-status");
    let s = seed(&d.0);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let a = dev_events(&d.0, &s, "dev-a", TestHooks::default(), Some(tx)).await;
    let b = dev(&d.0, &s, "dev-b").await;
    a.run.allow_pairing(Some(Duration::from_secs(60)));
    b.run.pair(a.run.addr).await.unwrap();
    until(&mut rx, "neue Gegenstelle", || a.status_of(&b).is_some()).await;
    b.connect(&a);
    until(&mut rx, "verbunden und abgeglichen", || {
        a.status_of(&b)
            .is_some_and(|s| s.connected && s.last_sync.is_some())
    })
    .await;
    b.run.stop().await;
    until(&mut rx, "getrennt", || !a.run.status()[0].connected).await;
    a.run.remove_peer("dev-b").unwrap();
    until(&mut rx, "entfernt", || a.run.status().is_empty()).await;
    a.run.stop().await;
}

/// Ereignisse sind nur ein Hinweis: Hört niemand zu, geht der Abgleich trotzdem weiter.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn closed_event_receiver_does_not_disturb_sync() {
    let d = tmp("node-events-closed");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let (tx, rx) = mpsc::unbounded_channel();
    drop(rx);
    let b = dev_events(&d.0, &s, "dev-b", TestHooks::default(), Some(tx)).await;
    couple(&a, &b).await;
    notes(&a, 3, "A");
    b.connect(&a);
    converge(&[&a, &b]).await;
    wait_until(CONVERGE, "abgeglichen", || {
        b.status_of(&a).is_some_and(|s| s.last_sync.is_some())
    })
    .await;
    a.run.stop().await;
    b.run.stop().await;
}

/// Eine Adresse ohne Gegenüber (TEST-NET-1, RFC 5737).
fn dead() -> SocketAddr {
    "192.0.2.1:9".parse().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn first_reachable_skips_dead_addresses() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let real = l.local_addr().unwrap();
    // Geschlossener Port: lehnt sofort ab.
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap()
    };
    let start = Instant::now();
    assert_eq!(first_reachable(&[dead(), closed, real]).await, Some(real));
    assert!(start.elapsed() < Duration::from_secs(3));
    // Die Probe schließt ihre Verbindung wieder, ohne etwas zu schicken.
    let (mut tcp, _) = l.accept().await.unwrap();
    let n = tokio::time::timeout(CONVERGE, tcp.read(&mut [0; 1])).await;
    assert_eq!(n.expect("geschlossen").unwrap(), 0);

    assert_eq!(first_reachable(&[]).await, None);
    let start = Instant::now();
    assert_eq!(first_reachable(&[dead(), closed]).await, None);
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connect_keeps_a_running_session() {
    let d = tmp("node-keep");
    let (a, b) = connected_pair(&d.0, TestHooks::default(), TestHooks::default()).await;
    let epochs = || (a.run.session_epoch(&b.id()), b.run.session_epoch(&a.id()));
    let before = epochs();
    for _ in 0..5 {
        b.run.connect(&a.id(), vec![dead(), a.run.addr]);
        a.run.connect(&b.id(), vec![b.run.addr]);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(a.connected(&b) && b.connected(&a));
    }
    assert_eq!(epochs(), before);
    a.run.stop().await;
    b.run.stop().await;
}

/// B ist unter einer neuen Adresse zu finden; die erreichbare wird gespeichert und genügt nach
/// einem Neustart allein.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn address_change_is_followed() {
    let d = tmp("node-move");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    a.connect(&b);
    wait_until(CONVERGE, "verbunden", || a.connected(&b) && b.connected(&a)).await;
    assert_eq!(b.peer(&a).unwrap().address, "", "eingehend: keine Adresse");

    // Der alte Port bleibt belegt: B bekommt sicher einen anderen.
    let (store, key, name, old) = b.stop().await;
    let blocker = TcpListener::bind(old).await;
    let any = "127.0.0.1:0".parse().unwrap();
    let b = launch_at(&d.0, store, key, &name, any, TestHooks::default()).await;
    assert_ne!(b.run.addr, old);
    drop(blocker);
    let start = Instant::now();
    a.run.connect(&b.id(), vec![dead(), old, b.run.addr]);
    wait_until(CONVERGE, "wieder verbunden", || {
        a.connected(&b) && b.connected(&a)
    })
    .await;
    // Die tote Adresse hielte allein 10 s auf.
    assert!(start.elapsed() < Duration::from_secs(8));
    wait_until(CONVERGE, "Adresse gespeichert", || {
        a.peer(&b).unwrap().address == b.run.addr.to_string()
    })
    .await;

    let (store, key, name, addr) = a.stop().await;
    let a = launch_at(&d.0, store, key, &name, addr, TestHooks::default()).await;
    wait_until(CONVERGE, "nach Neustart ohne `connect`", || {
        a.connected(&b) && b.connected(&a)
    })
    .await;
    a.run.stop().await;
    b.run.stop().await;
}

/// Unter manchen Adressen antwortet ein anderer Rechner (die Docker-Adresse der Gegenstelle gehört
/// hier oft diesem Gerät selbst): Dann kommt die nächste dran.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wrong_machine_at_an_address_is_skipped() {
    let d = tmp("node-wrong");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    let mut addrs = vec![b.run.addr];
    // So viele, dass fast sicher eine von ihnen zuerst antwortet, auch bei jedem weiteren Versuch.
    for _ in 0..60 {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        addrs.push(l.local_addr().unwrap());
        tokio::spawn(async move { while l.accept().await.is_ok() {} });
    }
    addrs.push(a.run.addr);
    b.run.connect(&a.id(), addrs);
    wait_until(CONVERGE, "verbunden", || a.connected(&b) && b.connected(&a)).await;
    assert_eq!(b.status_of(&a).unwrap().last_error, "");
    wait_until(CONVERGE, "Adresse gespeichert", || {
        b.peer(&a).unwrap().address == a.run.addr.to_string()
    })
    .await;
    a.run.stop().await;
    b.run.stop().await;
}

/// Ein Versuch, der an einer toten Adresse hängt, nimmt neue Adressen sofort auf.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn new_addresses_reach_a_hanging_attempt() {
    let d = tmp("node-hang");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    // Nimmt an und schweigt: Der Handshake hinge bis zu seinem Zeitlimit von 10 s.
    let mute = TcpListener::bind("127.0.0.1:0").await.unwrap();
    b.run.connect(&a.id(), vec![mute.local_addr().unwrap()]);
    let _held = mute.accept().await.unwrap();
    let start = Instant::now();
    b.run.connect(&a.id(), vec![a.run.addr]);
    wait_until(CONVERGE, "verbunden", || a.connected(&b) && b.connected(&a)).await;
    assert!(start.elapsed() < Duration::from_secs(8));
    a.run.stop().await;
    b.run.stop().await;
}

/// Adresse, unter der jemand annimmt und schweigt (solange der Lauscher lebt).
async fn mute(held: &mut Vec<TcpListener>) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    held.push(l);
    addr
}

/// Ankündigungen im Netz sind fälschbar: Ständig neue Adressen, unter denen jemand annimmt und
/// schweigt, halten die echte nicht auf, auch wenn deren Handshake länger dauert als der Abstand
/// zwischen zwei Änderungen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changing_addresses_do_not_starve_the_real_one() {
    let d = tmp("node-flap");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    assert_eq!(b.peer(&a).unwrap().address, "", "noch keine gespeichert");
    // Träger Weg zu A: jedes Stück braucht 100 ms, der Handshake also mehrere davon.
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (slow, target) = (l.local_addr().unwrap(), a.run.addr);
    tokio::spawn(async move {
        while let Ok((from, _)) = l.accept().await {
            let to = TcpStream::connect(target).await.unwrap();
            let ((fr, fw), (tr, tw)) = (from.into_split(), to.into_split());
            for (mut r, mut w) in [(fr, tw), (tr, fw)] {
                tokio::spawn(async move {
                    let mut buf = vec![0; 16 * 1024];
                    while let Ok(n @ 1..) = r.read(&mut buf).await {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        if w.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                });
            }
        }
    });
    let mut held = Vec::new();
    let start = Instant::now();
    while !(a.connected(&b) && b.connected(&a)) {
        assert!(start.elapsed() < CONVERGE, "echte Adresse nie erreicht");
        b.run.connect(
            &a.id(),
            vec![mute(&mut held).await, slow, mute(&mut held).await],
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    a.run.stop().await;
    b.run.stop().await;
}

/// Die gespeicherte Adresse führte schon einmal zum richtigen Gerät: Sie kommt zuerst dran, egal
/// wie viele andere annehmen und schweigen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stored_address_goes_first() {
    let d = tmp("node-stored");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    let mut row = b.peer(&a).unwrap();
    row.address = a.run.addr.to_string();
    b.store.lock().unwrap().update_sync_peer(&row).unwrap();
    let mut held = Vec::new();
    let mut addrs = Vec::new();
    for _ in 0..60 {
        addrs.push(mute(&mut held).await);
    }
    addrs.insert(30, a.run.addr);
    let start = Instant::now();
    b.run.connect(&a.id(), addrs);
    wait_until(CONVERGE, "verbunden", || a.connected(&b) && b.connected(&a)).await;
    assert!(start.elapsed() < Duration::from_secs(8));
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn probe_is_not_a_rejected_attempt() {
    let d = tmp("node-probe");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    for _ in 0..5 {
        assert_eq!(first_reachable(&[a.run.addr]).await, Some(a.run.addr));
    }
    // Danach eine echte abgewiesene Verbindung: Genau sie zählt.
    let x = dev(&d.0, &s, "dev-x").await;
    couple(&a, &x).await;
    a.run.remove_peer(&x.id()).unwrap();
    x.connect(&a);
    wait_until(CONVERGE, "abgewiesen", || a.run.rejected_attempts() > 0).await;
    x.run.stop().await;
    let hits = a.run.rejected_attempts();
    assert!(hits < 5, "{hits}");
    a.run.stop().await;
}

/// Nimmt Verbindungen an, bis eine den Vorspann schickt (die Proben davor schließen ohne ein
/// Byte), und schweigt dann.
async fn silent_handshake(l: &TcpListener) -> TcpStream {
    let find = async {
        loop {
            let (mut tcp, _) = l.accept().await.unwrap();
            if tcp.read(&mut [0; 1]).await.unwrap_or(0) == 1 {
                return tcp;
            }
        }
    };
    tokio::time::timeout(CONVERGE, find).await.expect("Versuch")
}

/// A (die kleinere Kennung, gewinnt sonst jede Doppelverbindung) hängt an einer stummen Adresse,
/// währenddessen verbindet sich B. Liefert den Stand der Sitzungen danach.
async fn connected_while_a_hangs(a: &Dev, b: &Dev) -> (u64, u64) {
    b.connect(a);
    wait_until(CONVERGE, "B verbunden", || a.connected(b) && b.connected(a)).await;
    epochs(a, b)
}

fn epochs(a: &Dev, b: &Dev) -> (u64, u64) {
    (a.run.session_epoch(&b.id()), b.run.session_epoch(&a.id()))
}

/// Die Sitzung läuft weiter wie vorher, ohne Fehler auf einer Seite.
async fn undisturbed(a: &Dev, b: &Dev, before: (u64, u64)) {
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(epochs(a, b), before, "Sitzung ersetzt");
        assert!(a.connected(b) && b.connected(a));
    }
    for (x, y) in [(a, b), (b, a)] {
        assert_eq!(x.status_of(y).unwrap().last_error, "");
    }
}

/// `connect` mit einer guten Adresse, während ein Versuch noch an einer stummen hängt, aber
/// inzwischen eine Sitzung läuft: Sie bleibt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn connect_during_an_attempt_keeps_the_incoming_session() {
    let d = tmp("node-attempt-wake");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    let mute = TcpListener::bind("127.0.0.1:0").await.unwrap();
    a.run.connect(&b.id(), vec![mute.local_addr().unwrap()]);
    let _held = silent_handshake(&mute).await;
    let before = connected_while_a_hangs(&a, &b).await;
    a.run.connect(&b.id(), vec![b.run.addr]);
    undisturbed(&a, &b, before).await;
    a.run.stop().await;
    b.run.stop().await;
}

/// Eine während des Versuchs gemeldete Adresse führt über einen langsamen Weg zu B, und bevor der
/// Handshake durch ist, kommt eine Sitzung von B: Sie bleibt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn address_added_during_an_attempt_does_not_replace_the_incoming_session() {
    let d = tmp("node-attempt-next");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    couple(&a, &b).await;
    let mute = TcpListener::bind("127.0.0.1:0").await.unwrap();
    a.run.connect(&b.id(), vec![mute.local_addr().unwrap()]);
    let _held = silent_handshake(&mute).await;
    // Langsamer Weg zu B: Der Handshake von A ist angekommen, geht aber erst später weiter.
    let slow = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut addrs = vec![mute.local_addr().unwrap()];
    addrs.push(slow.local_addr().unwrap());
    a.run.connect(&b.id(), addrs);
    let mut from = silent_handshake(&slow).await;
    let before = connected_while_a_hangs(&a, &b).await;
    let mut to = TcpStream::connect(b.run.addr).await.unwrap();
    to.write_all(b"S").await.unwrap();
    let relay = tokio::spawn(async move {
        let _ = tokio::io::copy_bidirectional(&mut from, &mut to).await;
    });
    undisturbed(&a, &b, before).await;
    a.run.stop().await;
    b.run.stop().await;
    relay.abort();
}

/// Eine überzählige Verbindung der Gegenstelle, die vor der Begrüßung wieder schließt, ist kein
/// Fehler der laufenden Sitzung.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropped_extra_connection_leaves_no_error() {
    let d = tmp("node-extra");
    let (a, b) = connected_pair(&d.0, TestHooks::default(), TestHooks::default()).await;
    let before = epochs(&a, &b);
    for _ in 0..3 {
        let mut tcp = TcpStream::connect(a.run.addr).await.unwrap();
        tcp.write_all(b"S").await.unwrap();
        let key = Identity::from_pkcs8(&b.key).unwrap();
        let config = client_config(&key, PeerCheck::Pinned(Arc::new(|_: &str| true)));
        let name = tokio_rustls::rustls::pki_types::ServerName::try_from("weile-sync").unwrap();
        let mut tls = tokio_rustls::TlsConnector::from(config)
            .connect(name, tcp)
            .await
            .unwrap();
        // A hat die Sitzung begonnen: Seine Begrüßung ist da.
        assert_eq!(read_frame(&mut tls).await["t"], "hello");
        tls.shutdown().await.unwrap();
    }
    undisturbed(&a, &b, before).await;
    a.run.stop().await;
    b.run.stop().await;
}

/// Ist die Gegenstelle aus und antwortet unter ihren Adressen nur ein anderer Rechner, heißt es
/// „nicht erreichbar“, nicht „falscher Schlüssel“.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn foreign_answers_read_as_unreachable() {
    let d = tmp("node-foreign");
    let s = seed(&d.0);
    let a = dev(&d.0, &s, "dev-a").await;
    let b = dev(&d.0, &s, "dev-b").await;
    let x = dev(&d.0, &s, "dev-x").await;
    couple(&a, &b).await;
    b.run.stop().await;
    // Ein fremder und der eigene Knoten antworten, beide mit einem anderen Schlüssel.
    for addrs in [vec![x.run.addr, a.run.addr], vec![x.run.addr]] {
        let clean = SyncPeer {
            last_error: String::new(),
            ..a.peer_by_id("dev-b")
        };
        a.store.lock().unwrap().update_sync_peer(&clean).unwrap();
        a.run.connect("dev-b", addrs);
        wait_until(CONVERGE, "Fehler vermerkt", || {
            !a.peer_by_id("dev-b").last_error.is_empty()
        })
        .await;
        let e = a.peer_by_id("dev-b").last_error;
        assert!(
            e.contains("unter keiner Adresse") || e.contains("at any address"),
            "{e}"
        );
    }
    a.run.stop().await;
    x.run.stop().await;
}

impl Dev {
    fn peer_by_id(&self, id: &str) -> SyncPeer {
        let peers = self.store.lock().unwrap().sync_peers().unwrap();
        peers.into_iter().find(|p| p.device_id == id).unwrap()
    }
}
