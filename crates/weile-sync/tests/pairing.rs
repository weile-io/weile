//! Kopplung über den Port eines laufenden Knotens: nur auf Wunsch, Abweisungen vor dem Code, was
//! die Begrüßung verrät (Sync-Etappe 3b, Aufgabe 2).

mod common;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use rustls::pki_types::ServerName;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::Receiver;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use weile_core::backup::Reason;
use weile_core::Store;
use weile_sync::tls::{client_config, server_config, PeerCheck};
use weile_sync::{
    join, start, Identity, PairingRequest, RejectCode, Running, SyncError, TestHooks,
};

const MINUTE: Option<Duration> = Some(Duration::from_secs(60));

/// Knoten, dessen Kopplungsanfragen der Test selbst beantwortet.
struct Manual {
    store: Arc<Mutex<Store>>,
    run: Running,
    requests: Receiver<PairingRequest>,
}

impl Manual {
    fn peers(&self) -> usize {
        self.store.lock().unwrap().sync_peers().unwrap().len()
    }

    /// Nächste Anfrage beantworten.
    async fn answer(&mut self, ok: bool) {
        let r = tokio::time::timeout(Duration::from_secs(5), self.requests.recv())
            .await
            .expect("Kopplungsanfrage")
            .unwrap();
        r.confirm(ok);
    }
}

async fn manual(dir: &Dir, store: Store, name: &str) -> Manual {
    let store = Arc::new(Mutex::new(store));
    let run = start(config(&dir.0, store.clone(), name, TestHooks::default()))
        .await
        .unwrap();
    let requests = run.pairing_requests();
    Manual {
        store,
        run,
        requests,
    }
}

/// Zwei Geräte mit derselben Bibliothek.
async fn same_library(d: &Dir) -> (Manual, Manual) {
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    let bk = d.0.join("twin");
    let info = sa.backup_now(&bk, Reason::Manual, now_ms()).unwrap();
    std::fs::create_dir_all(d.0.join("dev-b")).unwrap();
    std::fs::rename(
        sa.backup_dir(&bk).join(&info.file_name),
        d.0.join("dev-b/weile.db"),
    )
    .unwrap();
    let sb = open_lib(&d.0, "dev-b");
    (manual(d, sa, "dev-a").await, manual(d, sb, "dev-b").await)
}

fn code(e: &SyncError) -> Option<RejectCode> {
    match e {
        SyncError::Rejected { code, .. } => *code,
        _ => None,
    }
}

/// B koppelt mit A; beide antworten mit `ok`. Klingt auf A ein früherer Versuch noch aus
/// (`Busy`), erneut.
async fn attempt(a: &mut Manual, b: &mut Manual, ok: bool) -> Result<(), SyncError> {
    let addr = a.run.addr;
    let limit = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let r = {
            let pair = b.run.pair(addr);
            tokio::pin!(pair);
            let answers = async {
                tokio::join!(a.answer(ok), async {
                    b.requests.recv().await.unwrap().confirm(ok);
                })
            };
            tokio::select! {
                r = &mut pair => r,
                _ = answers => pair.await,
            }
        };
        // Lehnt eine Seite zuerst ab, bleibt die Anfrage der anderen unbeantwortet liegen.
        while a.requests.try_recv().is_ok() || b.requests.try_recv().is_ok() {}
        match r {
            Err(e) if code(&e) == Some(RejectCode::Busy) => {
                assert!(std::time::Instant::now() < limit, "bleibt belegt");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            r => return r,
        }
    }
}

async fn refused(a: &mut Manual, b: &mut Manual) {
    let e = b.run.pair(a.run.addr).await.unwrap_err();
    assert_eq!(code(&e), Some(RejectCode::PairingClosed), "{e}");
    assert!(e.to_string().contains("Gerät hinzufügen"), "{e}");
    assert!(a.requests.try_recv().is_err(), "A fragt nicht");
    assert!(b.requests.try_recv().is_err(), "B fragt nicht");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pairing_is_refused_until_allowed() {
    let d = tmp("pair-closed");
    let (mut a, mut b) = same_library(&d).await;
    assert_eq!(a.run.pairing_allowed_until(), None);
    refused(&mut a, &mut b).await;
    assert_eq!((a.peers(), b.peers()), (0, 0));

    // Nach Ablauf wieder zu, ohne dass jemand etwas tut.
    let before = now_ms();
    a.run.allow_pairing(Some(Duration::from_millis(300)));
    let until = a.run.pairing_allowed_until().expect("offen");
    assert!((before + 300..=now_ms() + 300).contains(&until), "{until}");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(a.run.pairing_allowed_until(), None);
    refused(&mut a, &mut b).await;

    // Von Hand geschlossen.
    a.run.allow_pairing(MINUTE);
    a.run.allow_pairing(None);
    assert_eq!(a.run.pairing_allowed_until(), None);
    refused(&mut a, &mut b).await;

    // Innerhalb der Zeit klappt es.
    a.run.allow_pairing(Some(Duration::from_secs(1)));
    attempt(&mut a, &mut b, true).await.unwrap();
    wait_until(Duration::from_secs(5), "gekoppelt", || {
        (a.peers(), b.peers()) == (1, 1)
    })
    .await;
    a.run.stop().await;
    b.run.stop().await;
}

/// Ein abgelehnter Versuch lässt das Fenster offen, ein erfolgreicher schließt es.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_successful_pairing_closes_the_window() {
    let d = tmp("pair-once");
    let (mut a, mut b) = same_library(&d).await;
    a.run.allow_pairing(MINUTE);
    let e = attempt(&mut a, &mut b, false).await.unwrap_err();
    assert_eq!(code(&e), Some(RejectCode::Declined), "{e}");
    assert!(a.run.pairing_allowed_until().is_some());
    attempt(&mut a, &mut b, true).await.unwrap();
    wait_until(Duration::from_secs(5), "Fenster zu", || {
        a.run.pairing_allowed_until().is_none()
    })
    .await;
    refused(&mut a, &mut b).await;
    a.run.stop().await;
    b.run.stop().await;
}

/// „Gerät hinzufügen“ während einer laufenden Kopplung öffnet ein neues Fenster. Gelingt die alte,
/// schließt sie es nicht mit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pairing_closes_only_its_own_window() {
    let d = tmp("pair-reopen");
    let (mut a, mut b) = same_library(&d).await;
    a.run.allow_pairing(MINUTE);
    let addr = a.run.addr;
    let on_a = async {
        let request = a.requests.recv().await.unwrap();
        a.run.allow_pairing(Some(Duration::from_secs(120)));
        request.confirm(true);
    };
    let on_b = async { b.requests.recv().await.unwrap().confirm(true) };
    let (r, (), ()) = tokio::join!(b.run.pair(addr), on_a, on_b);
    r.unwrap();
    wait_until(Duration::from_secs(5), "gekoppelt", || a.peers() == 1).await;
    // Ist die Kopplung auf A ganz zu Ende, ist ihr Platz frei: Ein weiterer Versuch wird dann nicht mehr
    // mit `Busy` abgewiesen, sondern kommt durch das neue Fenster bis zum Code.
    let e = attempt(&mut a, &mut b, false).await.unwrap_err();
    assert_eq!(code(&e), Some(RejectCode::Declined), "{e}");
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn joining_also_needs_allow_pairing() {
    let d = tmp("pair-join");
    let (mut a, b) = same_library(&d).await;
    b.run.stop().await;
    let config_b = config(&d.0, b.store.clone(), "dev-b", TestHooks::default());
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    let e = join(&config_b, &d.0.join("cfg-b"), a.run.addr, &tx, None)
        .await
        .unwrap_err();
    assert_eq!(code(&e.error), Some(RejectCode::PairingClosed), "{e}");
    assert!(!e.key_given_up);
    assert_eq!((e.still_paired, e.replaced), (None, false));
    assert!(a.requests.try_recv().is_err() && rx.try_recv().is_err());
    assert_eq!(a.peers(), 0);
    a.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn other_library_is_refused_before_the_code() {
    let d = tmp("pair-other");
    let mut sa = open_lib(&d.0, "dev-a");
    let mut sb = open_lib(&d.0, "dev-b");
    sa.ensure_library_id().unwrap();
    sb.ensure_library_id().unwrap();
    let mut a = manual(&d, sa, "dev-a").await;
    let mut b = manual(&d, sb, "dev-b").await;
    a.run.allow_pairing(MINUTE);
    let e = b.run.pair(a.run.addr).await.unwrap_err();
    assert_eq!(code(&e), Some(RejectCode::OtherLibrary), "{e}");
    assert!(a.requests.try_recv().is_err() && b.requests.try_recv().is_err());
    assert_eq!((a.peers(), b.peers()), (0, 0));
    a.run.stop().await;
    b.run.stop().await;
}

/// Was in der Begrüßung statt der Bibliothekskennung stehen muss.
fn blinded(exporter: &[u8; 32], library: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"weile-library");
    h.update(exporter);
    h.update(library.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

const LABEL: &[u8] = b"EXPORTER-weile-pairing";

/// Ein Fremder liest die Begrüßung beider Rollen mit: Die Bibliothekskennung kommt nicht vor, und
/// der Wert ist in jeder Verbindung ein anderer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pairing_hello_hides_the_library_id() {
    let d = tmp("pair-hide");
    let (a, b) = same_library(&d).await;
    let library = a.store.lock().unwrap().library_id().unwrap().unwrap();
    let stranger = Identity::generate().unwrap();

    // Der Fremde nimmt an, B verbindet sich.
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = l.local_addr().unwrap();
    let trap = async {
        let (mut tcp, _) = l.accept().await.unwrap();
        assert_eq!(tcp.read_u8().await.unwrap(), b'P');
        let mut tls = TlsAcceptor::from(server_config(&stranger, PeerCheck::Pairing))
            .accept(tcp)
            .await
            .unwrap();
        let x = tls
            .get_ref()
            .1
            .export_keying_material([0u8; 32], LABEL, None)
            .unwrap();
        (read_frame(&mut tls).await, x)
    };
    let (_, (from_b, xb)) = tokio::join!(b.run.pair(addr), trap);

    // Der Fremde verbindet sich mit A.
    a.run.allow_pairing(MINUTE);
    let mut tcp = TcpStream::connect(a.run.addr).await.unwrap();
    tcp.write_all(b"P").await.unwrap();
    let name = ServerName::try_from("weile-sync").unwrap();
    let mut tls = TlsConnector::from(client_config(&stranger, PeerCheck::Pairing))
        .connect(name, tcp)
        .await
        .unwrap();
    let xa = tls
        .get_ref()
        .1
        .export_keying_material([0u8; 32], LABEL, None)
        .unwrap();
    let mut hello = from_b.clone();
    hello["device_id"] = "fremd".into();
    write_frame(&mut tls, &hello).await;
    let from_a = read_frame(&mut tls).await;

    for (frame, x) in [(&from_b, &xb), (&from_a, &xa)] {
        assert_eq!(frame["t"], "hello");
        assert!(!frame.to_string().contains(&library), "{frame}");
        assert_eq!(frame["library_id"], blinded(x, &library));
    }
    assert_ne!(from_a["library_id"], from_b["library_id"]);
    a.run.stop().await;
    b.run.stop().await;
}
