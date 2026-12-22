//! Tote Verbindungen: Eine Gegenstelle, die verstummt, ohne die Verbindung zu schließen (Laptop
//! zugeklappt, WLAN gewechselt), wird erkannt und neu verbunden (Sync-Etappe 3b, Aufgabe 1).

mod common;

use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpSocket, TcpStream};
use weile_core::backup::Reason;
use weile_core::Store;
use weile_sync::{join, JoinError, JoinOutcome, PairingRequest, SyncError, TestHooks};

const PING: u64 = 100;
const DEAD: u64 = 400;
const CONVERGE: Duration = Duration::from_secs(20);

/// Zustand des Vermittlers.
#[derive(Default)]
struct Gate {
    /// Verbindungen mit kleinerer Nummer leiten nichts mehr weiter, bleiben aber offen.
    silent: AtomicUsize,
    /// Wie `silent`, aber nur von der verbindenden zur annehmenden Seite.
    silent_up: AtomicUsize,
    /// Neue Verbindungen werden sofort geschlossen.
    refuse: AtomicBool,
    count: AtomicUsize,
}

/// TCP-Vermittler vor einem Knoten.
struct Proxy {
    addr: SocketAddr,
    gate: Arc<Gate>,
}

impl Proxy {
    async fn new(target: SocketAddr) -> Proxy {
        // Kleiner Empfangspuffer: Ein Schreiber steckt früh fest, wenn der Vermittler nicht liest.
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_recv_buffer_size(64 * 1024).unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let listener = socket.listen(16).unwrap();
        let addr = listener.local_addr().unwrap();
        let gate = Arc::new(Gate::default());
        let g = gate.clone();
        tokio::spawn(async move {
            while let Ok((from, _)) = listener.accept().await {
                if g.refuse.load(Ordering::SeqCst) {
                    continue;
                }
                let Ok(to) = TcpStream::connect(target).await else {
                    continue;
                };
                let n = g.count.fetch_add(1, Ordering::SeqCst);
                let ((fr, fw), (tr, tw)) = (from.into_split(), to.into_split());
                tokio::spawn(pump(fr, tw, g.clone(), n, true));
                tokio::spawn(pump(tr, fw, g.clone(), n, false));
            }
        });
        Proxy { addr, gate }
    }

    /// Bestehende Verbindungen verstummen (bleiben offen), neue kommen nicht zustande.
    fn silence(&self) {
        self.gate.refuse.store(true, Ordering::SeqCst);
        let n = self.gate.count.load(Ordering::SeqCst);
        self.gate.silent.store(n, Ordering::SeqCst);
    }

    /// Nur die Richtung zur annehmenden Seite verstummt.
    fn silence_up(&self) {
        let n = self.gate.count.load(Ordering::SeqCst);
        self.gate.silent_up.store(n, Ordering::SeqCst);
    }

    /// Neue Verbindungen gehen wieder; die alten bleiben stumm.
    fn reopen(&self) {
        self.gate.refuse.store(false, Ordering::SeqCst);
    }
}

async fn pump(mut r: OwnedReadHalf, mut w: OwnedWriteHalf, g: Arc<Gate>, n: usize, up: bool) {
    let mut buf = vec![0u8; 16 * 1024];
    let hush = async || {
        while n < g.silent.load(Ordering::SeqCst) || (up && n < g.silent_up.load(Ordering::SeqCst))
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    loop {
        hush().await;
        let len = r.read(&mut buf).await.unwrap_or(0);
        // Auch das Ende einer Seite erfährt die andere nicht, solange der Vermittler stumm ist.
        hush().await;
        if len == 0 || w.write_all(&buf[..len]).await.is_err() {
            return;
        }
    }
}

fn hooks() -> TestHooks {
    TestHooks {
        ping_ms: Some(PING),
        dead_ms: Some(DEAD),
        ..Default::default()
    }
}

/// Gerät `device` als Kopie der Bibliothek von `from`.
fn twin(from: &Store, dir: &Path, device: &str) -> Store {
    let backups = dir.join("twin-backups");
    let info = from.backup_now(&backups, Reason::Manual, now_ms()).unwrap();
    std::fs::create_dir_all(dir.join(device)).unwrap();
    std::fs::rename(
        from.backup_dir(&backups).join(&info.file_name),
        dir.join(device).join("weile.db"),
    )
    .unwrap();
    open_lib(dir, device)
}

/// Zwei gekoppelte Geräte mit gleicher Bibliothek (`notes` Notizen), noch nicht verbunden.
async fn devices(dir: &Path, notes: usize, ha: TestHooks, hb: TestHooks) -> (Node, Node) {
    let mut sa = open_lib(dir, "dev-a");
    sa.ensure_library_id().unwrap();
    for i in 0..notes {
        note(&mut sa, &format!("Notiz {i}"), now_ms() - 10 * MIN);
    }
    let sb = twin(&sa, dir, "dev-b");
    let a = launch(dir, sa, "dev-a", ha, true).await;
    let b = launch(dir, sb, "dev-b", hb, true).await;
    pair(&a, &b).await;
    (a, b)
}

/// `from` verbindet sich über einen Vermittler mit `to`; wartet, bis beide abgeglichen sind.
async fn connect_via_proxy(from: &Node, to: &Node) -> Proxy {
    let proxy = Proxy::new(to.run.addr).await;
    from.run.connect(&to.id(), vec![proxy.addr]);
    wait_until(CONVERGE, "verbunden und abgeglichen", || {
        both(from, to, |n, other| {
            connected(n) && n.peer(other).is_some_and(|p| p.last_sync.is_some())
        })
    })
    .await;
    proxy
}

fn both(a: &Node, b: &Node, f: impl Fn(&Node, &str) -> bool) -> bool {
    f(a, &b.id()) && f(b, &a.id())
}

fn connected(n: &Node) -> bool {
    n.run.sessions().len() == 1 && n.run.status()[0].connected
}

fn gone(n: &Node) -> bool {
    n.run.sessions().is_empty() && !n.run.status()[0].connected
}

fn epochs(a: &Node, b: &Node) -> (u64, u64) {
    (a.run.session_epoch(&b.id()), b.run.session_epoch(&a.id()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn silent_peer_ends_the_session() {
    let d = tmp("live-silent");
    let (a, b) = devices(&d.0, 1, hooks(), hooks()).await;
    let proxy = connect_via_proxy(&b, &a).await;
    proxy.silence();
    wait_until(Duration::from_secs(2), "beide Seiten getrennt", || {
        gone(&a) && gone(&b)
    })
    .await;
    // Die annehmende Seite verbindet nicht selbst; ihr letzter Fehler ist der Grund.
    wait_until(Duration::from_secs(1), "Grund vermerkt", || {
        let e = a.peer(&b.id()).unwrap().last_error;
        e.contains("meldet sich nicht mehr") || e.contains("stopped responding")
    })
    .await;
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reconnects_after_silence() {
    let d = tmp("live-again");
    let (a, b) = devices(&d.0, 1, hooks(), hooks()).await;
    let proxy = connect_via_proxy(&b, &a).await;
    proxy.silence();
    let id = note(&mut b.store.lock().unwrap(), "unterwegs", now_ms());
    b.run.notify_changed();
    wait_until(Duration::from_secs(2), "beide Seiten getrennt", || {
        gone(&a) && gone(&b)
    })
    .await;
    assert!(a.store.lock().unwrap().get_document(&id).is_err());
    proxy.reopen();
    wait_until(Duration::from_secs(5), "wieder verbunden", || {
        connected(&a) && connected(&b)
    })
    .await;
    wait_until(CONVERGE, "Notiz auf A", || {
        a.store.lock().unwrap().get_document(&id).is_ok()
    })
    .await;
    a.run.stop().await;
    b.run.stop().await;
}

/// Die tote Verbindung hat das Gerät mit der kleineren Kennung aufgebaut (sie gewinnt sonst gegen
/// eine Gegenverbindung). Die Gegenstelle verbindet sich zurück: Nach der Frist ist der Platz frei.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn peer_can_dial_back_after_silence() {
    let d = tmp("live-back");
    let (a, b) = devices(&d.0, 1, hooks(), hooks()).await;
    let proxy = connect_via_proxy(&a, &b).await;
    let before = epochs(&a, &b);
    proxy.silence();
    // Sofort, noch bevor eine Seite den Ausfall bemerkt hat; As eigene Versuche scheitern.
    b.connect(&a);
    wait_until(Duration::from_secs(5), "neue Sitzung", || {
        let now = epochs(&a, &b);
        connected(&a) && connected(&b) && now.0 > before.0 && now.1 > before.1
    })
    .await;
    let id = note(&mut a.store.lock().unwrap(), "nach der Rückkehr", now_ms());
    a.run.notify_changed();
    wait_until(CONVERGE, "Notiz auf B", || {
        b.store.lock().unwrap().get_document(&id).is_ok()
    })
    .await;
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn long_import_is_not_death() {
    let d = tmp("live-import");
    let hold = Arc::new(AtomicBool::new(false));
    let hb = TestHooks {
        hold_import: Some(hold.clone()),
        ..hooks()
    };
    let (a, b) = devices(&d.0, 1, hooks(), hb).await;
    let _proxy = connect_via_proxy(&b, &a).await;
    let before = epochs(&a, &b);
    let imports = b.hooks.stats.imports.load(Ordering::SeqCst);
    hold.store(true, Ordering::SeqCst);
    let id = note(&mut a.store.lock().unwrap(), "groß", now_ms());
    a.run.notify_changed();
    wait_until(CONVERGE, "B spielt ein", || {
        b.hooks.stats.imports.load(Ordering::SeqCst) > imports
    })
    .await;
    tokio::time::sleep(Duration::from_millis(3 * DEAD)).await;
    assert!(connected(&a) && connected(&b));
    hold.store(false, Ordering::SeqCst);
    wait_until(CONVERGE, "Notiz auf B", || {
        b.store.lock().unwrap().get_document(&id).is_ok()
    })
    .await;
    assert_eq!(epochs(&a, &b), before);
    a.run.stop().await;
    b.run.stop().await;
}

/// Wie oben, aber der Puffer für Eingehendes ist voll: Die Leseaufgabe von B wartet und liest
/// währenddessen nichts (auch keine Lebenszeichen). Beide Seiten halten die Sitzung.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_inbound_queue_is_not_death() {
    let d = tmp("live-full");
    let hold = Arc::new(AtomicBool::new(false));
    let ha = TestHooks {
        max_frame: Some(4 * 1024),
        ..hooks()
    };
    let hb = TestHooks {
        hold_import: Some(hold.clone()),
        ..hooks()
    };
    let (a, b) = devices(&d.0, 40, ha, hb).await;
    // Die gründliche Prüfung beim Verbinden soll nicht dazwischenkommen.
    for (n, other) in [(&a, b.id()), (&b, a.id())] {
        let mut p = n.peer(&other).unwrap();
        p.last_check = Some(now_ms());
        n.store.lock().unwrap().update_sync_peer(&p).unwrap();
    }
    let _proxy = connect_via_proxy(&b, &a).await;
    wait_until(CONVERGE, "Wurzel beim Verbinden verglichen", || {
        a.hooks.stats.checks_done.load(Ordering::SeqCst) >= 1
    })
    .await;
    let before = epochs(&a, &b);
    let imports = b.hooks.stats.imports.load(Ordering::SeqCst);

    // B verliert Versionen; die Prüfung schickt sie als viele kleine Rahmen auf einmal.
    rusqlite::Connection::open(b.db_dir.join("weile.db"))
        .unwrap()
        .execute_batch(
            "DELETE FROM sync_changes WHERE uid IN (SELECT uid FROM block_versions);
             DELETE FROM block_versions;",
        )
        .unwrap();
    hold.store(true, Ordering::SeqCst);
    let check = async { a.run.check_now(&b.id()).await };
    let watch = async {
        wait_until(CONVERGE, "B spielt ein, der Rest staut sich", || {
            let sent = a.hooks.stats.sent_counts();
            // Einer in Arbeit, vier im Puffer, einer in der Hand der Leseaufgabe.
            sent.get("repair").copied().unwrap_or(0) > 6
                && b.hooks.stats.imports.load(Ordering::SeqCst) > imports
        })
        .await;
        tokio::time::sleep(Duration::from_millis(3 * DEAD)).await;
        assert!(connected(&a) && connected(&b));
        assert_eq!(b.hooks.stats.imports.load(Ordering::SeqCst), imports + 1);
        hold.store(false, Ordering::SeqCst);
    };
    let (report, ()) = tokio::join!(check, watch);
    assert!(report.unwrap().equal);
    assert_eq!(epochs(&a, &b), before);
    assert_eq!(a.root(), b.root());
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn idle_connection_stays() {
    let d = tmp("live-idle");
    let (a, b) = devices(&d.0, 1, hooks(), hooks()).await;
    let _proxy = connect_via_proxy(&b, &a).await;
    let before = epochs(&a, &b);
    tokio::time::sleep(Duration::from_millis(5 * DEAD)).await;
    assert!(connected(&a) && connected(&b));
    assert_eq!(epochs(&a, &b), before);
    a.run.stop().await;
    b.run.stop().await;
}

/// B baut eine Verbindung zu A auf, in der Bs Schreibaufgabe im vollen TCP-Puffer feststeckt,
/// während von A noch Lebenszeichen kommen.
async fn stuck_writer(dir: &Path, dead_b: Option<u64>) -> (Node, Node, Proxy) {
    // A bemerkt den einseitigen Ausfall in diesem Test nicht.
    let ha = TestHooks {
        dead_ms: Some(60_000),
        ..hooks()
    };
    let hb = TestHooks {
        dead_ms: dead_b,
        ..hooks()
    };
    let (a, b) = devices(dir, 1, ha, hb).await;
    let proxy = connect_via_proxy(&b, &a).await;
    proxy.silence_up();
    let sent = b.hooks.stats.packages_sent.load(Ordering::SeqCst);
    note(&mut b.store.lock().unwrap(), &"x".repeat(7 * MIB), now_ms());
    b.run.notify_changed();
    wait_until(CONVERGE, "Paket eingereiht", || {
        b.hooks.stats.packages_sent.load(Ordering::SeqCst) > sent
    })
    .await;
    tokio::time::sleep(Duration::from_millis(2 * DEAD)).await;
    assert!(connected(&b), "Lebenszeichen von A halten die Sitzung");
    (a, b, proxy)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stuck_writer_does_not_hide_death() {
    let d = tmp("live-stuck");
    let (a, b, proxy) = stuck_writer(&d.0, Some(DEAD)).await;
    proxy.silence();
    wait_until(Duration::from_secs(2), "B getrennt", || gone(&b)).await;
    a.run.stop().await;
    b.run.stop().await;
}

/// Eine halb offene Verbindung hält das Anhalten des Knotens nicht auf, auch vor der Frist nicht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn half_open_session_does_not_block_stop() {
    let d = tmp("live-stop");
    let (a, b, proxy) = stuck_writer(&d.0, Some(60_000)).await;
    proxy.silence();
    for n in [a, b] {
        let start = Instant::now();
        n.run.stop().await;
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "{:?}",
            start.elapsed()
        );
    }
}

/// Dauert ein Einspielen länger als die Wartezeit beim Anhalten, wird die Sitzung abgebrochen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_during_a_long_import() {
    let d = tmp("live-stop-import");
    let hold = Arc::new(AtomicBool::new(false));
    let hb = TestHooks {
        hold_import: Some(hold.clone()),
        ..hooks()
    };
    let (a, b) = devices(&d.0, 1, hooks(), hb).await;
    let _proxy = connect_via_proxy(&b, &a).await;
    let imports = b.hooks.stats.imports.load(Ordering::SeqCst);
    hold.store(true, Ordering::SeqCst);
    note(&mut a.store.lock().unwrap(), "groß", now_ms());
    a.run.notify_changed();
    wait_until(CONVERGE, "B spielt ein", || {
        b.hooks.stats.imports.load(Ordering::SeqCst) > imports
    })
    .await;
    let start = Instant::now();
    b.run.stop().await;
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
    a.run.stop().await;
}

/// Bibliothek mit gut 12 MiB: mehr, als die Puffer zweier Verbindungen aufnehmen.
fn big_library(dir: &Path) -> Store {
    let mut s = open_lib(dir, "dev-a");
    s.ensure_library_id().unwrap();
    for i in 0..3u8 {
        let text = char::from(b'a' + i).to_string().repeat(2 * MIB);
        note(&mut s, &text, now_ms() - 10 * MIN);
    }
    s
}

/// `device` tritt über `addr` mit einem frischen Schlüssel bei.
async fn join_as(
    dir: &Path,
    device: &str,
    addr: SocketAddr,
    hooks: TestHooks,
) -> Result<JoinOutcome, JoinError> {
    let store = Arc::new(Mutex::new(open_lib(dir, device)));
    let config = config(dir, store, device, hooks);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<PairingRequest>(1);
    tokio::spawn(async move {
        while let Some(r) = rx.recv().await {
            r.confirm(true);
        }
    });
    let cfg = dir.join(format!("cfg-{device}"));
    join(&config, &cfg, addr, &tx, None).await
}

/// Frist für den Beitritt: großzügig, die Stücke gehen auch auf langsamen Rechnern schneller.
fn join_hooks() -> TestHooks {
    TestHooks {
        dead_ms: Some(2_000),
        ..hooks()
    }
}

/// Der Beitretende verschwindet mitten in der Übertragung: Beide Seiten geben nach der Frist auf,
/// und der Platz für Schnappschüsse wird wieder frei.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn vanished_joiner_frees_the_snapshot_slot() {
    let d = tmp("live-join");
    let ha = TestHooks {
        chunk_delay_ms: Some(50),
        ..join_hooks()
    };
    let a = launch(&d.0, big_library(&d.0), "dev-a", ha, true).await;
    a.allow();
    let proxy = Proxy::new(a.run.addr).await;
    let (dir, addr) = (d.0.clone(), proxy.addr);
    let joining = tokio::spawn(async move { join_as(&dir, "dev-b", addr, join_hooks()).await });
    wait_until(CONVERGE, "erstes Stück gesendet", || {
        a.hooks.stats.snapshot_chunks.load(Ordering::SeqCst) >= 1
    })
    .await;
    proxy.silence();
    let e = tokio::time::timeout(Duration::from_secs(40), joining)
        .await
        .expect("B gibt auf")
        .unwrap()
        .unwrap_err();
    assert!(
        matches!(&e.error, SyncError::Io(io) if io.kind() == std::io::ErrorKind::TimedOut),
        "{e:?}"
    );

    // Bis A den Platz freigibt, heißt es „beschäftigt“.
    let start = Instant::now();
    for n in 0.. {
        a.allow();
        match join_as(&d.0, &format!("dev-c{n}"), a.run.addr, join_hooks()).await {
            Ok(_) => break,
            Err(e) => assert!(start.elapsed() < Duration::from_secs(40), "{e:?}"),
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    a.run.stop().await;
}

/// Das Erzeugen des Schnappschusses dauert länger als die Frist: Lebenszeichen halten die Leitung.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_snapshot_production_is_not_death() {
    let d = tmp("live-slow");
    let hold = Arc::new(AtomicBool::new(true));
    let ha = TestHooks {
        hold_snapshot: Some(hold.clone()),
        ..join_hooks()
    };
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    note(&mut sa, "A", now_ms() - 10 * MIN);
    let a = launch(&d.0, sa, "dev-a", ha, true).await;
    a.allow();
    let (dir, addr) = (d.0.clone(), a.run.addr);
    let joining = tokio::spawn(async move { join_as(&dir, "dev-b", addr, join_hooks()).await });
    wait_until(CONVERGE, "A erzeugt den Schnappschuss", || {
        a.hooks.stats.held_snapshots.load(Ordering::SeqCst) >= 1
    })
    .await;
    tokio::time::sleep(Duration::from_millis(5_000)).await;
    assert!(!joining.is_finished(), "B gibt zu früh auf");
    hold.store(false, Ordering::SeqCst);
    joining.await.unwrap().unwrap();
    a.run.stop().await;
}

/// Während der Schnappschuss entsteht, bleibt die Bibliothek frei, auch zum Schreiben. Wird der
/// Beitretende dabei entfernt, bekommt er nichts; sonst gelingt der Beitritt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn store_is_free_while_a_snapshot_is_written() {
    let d = tmp("live-free");
    let hold = Arc::new(AtomicBool::new(true));
    let _release = Release(hold.clone());
    let ha = TestHooks {
        hold_snapshot: Some(hold.clone()),
        ..join_hooks()
    };
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    let a = launch(&d.0, sa, "dev-a", ha, true).await;
    for (i, remove) in [(1, true), (2, false)] {
        hold.store(true, Ordering::SeqCst);
        a.allow();
        let (dir, addr) = (d.0.clone(), a.run.addr);
        let name = format!("dev-b{i}");
        let joining = tokio::spawn(async move { join_as(&dir, &name, addr, join_hooks()).await });
        wait_until(CONVERGE, "A erzeugt den Schnappschuss", || {
            a.hooks.stats.held_snapshots.load(Ordering::SeqCst) == i
        })
        .await;
        wait_until(CONVERGE, "Bibliothek frei", || {
            a.store.try_lock().is_ok_and(|mut s| {
                note(&mut s, "währenddessen", now_ms());
                true
            })
        })
        .await;
        if remove {
            let joiner = a.store.lock().unwrap().sync_peers().unwrap()[0].clone();
            a.run.remove_peer(&joiner.device_id).unwrap();
        }
        hold.store(false, Ordering::SeqCst);
        let r = joining.await.unwrap();
        if remove {
            let e = r.unwrap_err().error;
            assert!(matches!(e, SyncError::Rejected { .. }), "{e:?}");
            assert_eq!(a.hooks.stats.snapshot_chunks.load(Ordering::SeqCst), 0);
        } else {
            r.unwrap();
        }
    }
    a.run.stop().await;
    let left: Vec<_> = std::fs::read_dir(&a.db_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains("snapshot"))
        .collect();
    assert_eq!(left, Vec::<String>::new());
}

/// `stop` bricht einen Schnappschuss in Arbeit ab und wartet auf sein Ende: Danach ist die
/// Bibliothek nicht mehr offen, und es liegt keine halbe Kopie herum.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_waits_for_a_snapshot_in_the_making() {
    let d = tmp("live-stop");
    let hold = Arc::new(AtomicBool::new(true));
    let _release = Release(hold.clone());
    let ha = TestHooks {
        hold_snapshot: Some(hold.clone()),
        ..join_hooks()
    };
    let a = launch(&d.0, big_library(&d.0), "dev-a", ha, true).await;
    a.allow();
    let (dir, addr) = (d.0.clone(), a.run.addr);
    let joining = tokio::spawn(async move { join_as(&dir, "dev-b", addr, join_hooks()).await });
    wait_until(CONVERGE, "A erzeugt den Schnappschuss", || {
        a.hooks.stats.held_snapshots.load(Ordering::SeqCst) == 1
    })
    .await;
    let release = tokio::spawn({
        let hold = hold.clone();
        async move {
            // Länger als `stop` auf seine Aufgaben wartet.
            tokio::time::sleep(Duration::from_secs(4)).await;
            hold.store(false, Ordering::SeqCst);
        }
    });
    a.run.stop().await;
    assert!(!hold.load(Ordering::SeqCst), "stop kam zu früh zurück");
    for e in std::fs::read_dir(&a.db_dir).unwrap() {
        let name = e.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!name.contains("snapshot"), "{name}");
    }
    release.await.unwrap();
    joining.await.unwrap().unwrap_err();
}
