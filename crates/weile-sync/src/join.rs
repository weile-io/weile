//! Beitreten per Schnappschuss: Gerät B übernimmt die Bibliothek von Gerät A.
//!
//! Ablauf ([`join`], auf B):
//! 1. **Kopplung** mit A wie in `pairing`, beide Menschen bestätigen den Code. B schickt dabei
//!    keine Bibliothekskennung (Beitritt: B übernimmt die von A); eine normale Kopplung schickt
//!    sie immer. Die Kopplung landet in Bs **alter** Bibliothek.
//! 2. **Schnappschuss** über eine neue, festgenagelte Sitzungsverbindung (Vorspann `S`; A nagelt
//!    B jetzt fest): `Hello { joining: true }`, dann `SnapshotReq`. A liefert Schnappschüsse nur
//!    so, an gekoppelte Geräte, nie über die Kopplungsverbindung. A erzeugt ihn mit
//!    `sync_snapshot(…, DEVICE_SETTINGS)` in einer Temporärdatei neben seiner Datenbank, schickt
//!    ihn in 1-MiB-Stücken (`SnapshotChunk`, base64) und löscht die Datei danach.
//! 3. B sammelt die Stücke in `<db_dir>/weile.db.sync-part`, prüft die Vollständigkeit (`total`)
//!    und ruft `library::join_from_snapshot` (Sicherung „vor-sync“, Prüfung, eigene
//!    Geräteeinstellungen bleiben). Die Teildatei ist danach immer weg, auch bei Fehlern.
//! 4. B trägt A in der **neuen** Bibliothek als Gegenstelle ein und holt über eine gewöhnliche
//!    Sitzung die Anhänge (was dabei nicht gelingt, holt später der laufende Knoten).
//!
//! Die Geräteeinstellungen streicht immer A (`DEVICE_SETTINGS`); `join_from_snapshot` setzt die
//! des Beitretenden wieder ein. Deshalb gibt es keinen Parameter dafür.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::{mpsc, oneshot};
use weile_core::library::{self, JoinReport, DB_FILE, DEVICE_SETTINGS};
use weile_core::{tr, Store, SyncPeer};

use crate::attachments::{b64, blocking, remove_if_exists, CHUNK};
use crate::frame::{read_msg, write_msg};
use crate::hello::{check_hello, HelloOutcome};
use crate::msg::Msg;
use crate::node::{
    connect_pinned, connect_session, now_ms, own_device_id, timed, with_store, Node,
};
use crate::pairing::peer_error;
use crate::session::{checked_hello, farewell_early, read_hello, Io};
use crate::{Config, PairingRequest, Result, SyncError};

/// Teildatei des Schnappschusses neben der Datenbank.
pub(crate) const PART_FILE: &str = "weile.db.sync-part";
/// Ordner der Anhänge neben der Datenbank (wie in `weile_core::library`).
const ATTACHMENTS: &str = "attachments";
/// So lange wartet B höchstens auf das nächste Stück (A erzeugt den Schnappschuss erst).
const SNAPSHOT_WAIT: Duration = Duration::from_secs(120);
/// Direkt nach der Kopplung kann A die Gegenstelle noch nicht eingetragen haben: so oft und in
/// diesem Abstand versucht B die festgenagelte Verbindung.
const CONNECT_TRIES: u32 = 10;
const CONNECT_PAUSE: Duration = Duration::from_millis(200);
/// Anhänge nach dem Beitritt: Ohne Fortschritt so lange wird aufgegeben (der Knoten holt den Rest
/// später).
const FETCH_STALL: Duration = Duration::from_secs(30);

/// Ergebnis von [`join`].
#[derive(Debug, Clone)]
pub struct JoinOutcome {
    pub report: JoinReport,
    /// Das Gerät, dessen Bibliothek übernommen wurde, wie es in der neuen Bibliothek eingetragen
    /// ist.
    pub peer: SyncPeer,
}

/// Tritt der Bibliothek des Geräts unter `address` bei (siehe Moduldoku). Die Kopplungsanfrage
/// dieses Geräts (Code zum Vergleichen) kommt über `requests`.
///
/// Für die bisherige Bibliothek darf kein Knoten laufen; die App hält ihn vorher an. Danach ist
/// `config.store` veraltet (die Datei `weile.db` wurde ersetzt): Die App verwirft ihn, öffnet die
/// Bibliothek neu und startet den Knoten wieder (Etappe 3b). Unter Windows muss die bisherige
/// Bibliothek dafür schon vorher geschlossen sein; auch das ist Sache der App.
pub async fn join(
    config: &Config,
    address: SocketAddr,
    requests: &mpsc::Sender<PairingRequest>,
) -> Result<JoinOutcome> {
    let device_id = own_device_id(&config.store)?;
    let old = Node::new(
        config.for_store(config.store.clone())?,
        device_id.clone(),
        requests.clone(),
    );
    let peer = old.pair(address, true).await?;

    let part = config.db_dir.join(PART_FILE);
    let received = receive_snapshot(&old, &peer, address, &part).await;
    let report = match received {
        Ok(()) => {
            let (p, db_dir, backups, dev) = (
                part.clone(),
                config.db_dir.clone(),
                config.backups_dir.clone(),
                device_id.clone(),
            );
            tokio::task::spawn_blocking(move || {
                library::join_from_snapshot(&p, None, &db_dir, &backups, &dev, now_ms())
            })
            .await
            .map_err(|e| SyncError::Io(std::io::Error::other(e.to_string())))?
            .map_err(SyncError::from)
        }
        Err(e) => Err(e),
    };
    let p = part.clone();
    let _ = blocking(move || remove_if_exists(&p)).await;
    let report = report?;

    // Die Kopplung steht in der alten Bibliothek; in der neuen fehlt sie (der Schnappschuss
    // enthält keine Gegenstellen).
    let (db_dir, dev, now) = (config.db_dir.clone(), device_id.clone(), now_ms());
    let peer_id = peer.device_id.clone();
    let fresh = SyncPeer {
        address: address.to_string(),
        acked: Default::default(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        paired_at: now,
        ..peer
    };
    let store = tokio::task::spawn_blocking(move || -> Result<Store> {
        let mut s = Store::open(&db_dir.join(DB_FILE))?
            .with_device(&dev)?
            .with_attachments_dir(db_dir.join(ATTACHMENTS));
        s.save_paired_peer(&fresh)?;
        Ok(s)
    })
    .await
    .map_err(|e| SyncError::Io(std::io::Error::other(e.to_string())))??;
    let store = Arc::new(Mutex::new(store));

    fetch_attachments(config, store.clone(), &device_id, &peer_id, address).await?;
    let id = peer_id.clone();
    let peer = with_store(&store, move |s| {
        Ok(s.sync_peers()?.into_iter().find(|p| p.device_id == id))
    })
    .await?
    .ok_or_else(|| {
        SyncError::Rejected(tr!(
            "Das Gerät ist nicht gekoppelt",
            "The device is not paired"
        ))
    })?;
    Ok(JoinOutcome { report, peer })
}

/// Holt den Schnappschuss nach `part` (bei Fehlern bleibt eine unvollständige Datei, die der
/// Aufrufer löscht).
async fn receive_snapshot(
    node: &Arc<Node>,
    peer: &SyncPeer,
    address: SocketAddr,
    part: &Path,
) -> Result<()> {
    let mut tries = 0;
    let (tls, _) = loop {
        match connect_pinned(node.identity(), &peer.fingerprint, address).await {
            Ok(c) => break c,
            Err(_) if tries + 1 < CONNECT_TRIES => {
                tries += 1;
                tokio::time::sleep(CONNECT_PAUSE).await;
            }
            Err(e) => return Err(e),
        }
    };
    let (mut r, mut w) = tokio::io::split(tls);
    let own = node.hello_joining();
    write_msg(&mut w, &Msg::Hello(own.clone())).await?;
    let theirs = checked_hello(timed(read_hello(&mut r)).await??, peer)?;
    if let HelloOutcome::Paused(text) = check_hello(&own, &theirs)? {
        return Err(SyncError::Paused(text));
    }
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
        let m = tokio::time::timeout(SNAPSHOT_WAIT, read_msg(&mut r))
            .await
            .map_err(|_| {
                SyncError::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    tr!(
                        "Zeitüberschreitung beim Schnappschuss",
                        "Snapshot timed out"
                    ),
                ))
            })??;
        let (offset, total, data) = match m {
            Msg::SnapshotChunk {
                offset,
                total,
                data,
            } => (offset, total, data),
            Msg::Error { message, .. } => return Err(peer_error(&message)),
            _ => return Err(bad_snapshot()),
        };
        let bytes = b64().decode(data.as_bytes()).map_err(|_| bad_snapshot())?;
        let end = written + bytes.len() as u64;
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
        if written == total {
            break;
        }
    }
    blocking(move || file.sync_all()).await?;
    let _ = write_msg(&mut w, &Msg::Bye).await;
    let _ = w.shutdown().await;
    Ok(())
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
    store: Arc<Mutex<Store>>,
    device_id: &str,
    peer_id: &str,
    address: SocketAddr,
) -> Result<()> {
    let (tx, _rx) = mpsc::channel(1);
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
    }
    node.stop_and_wait().await;
    Ok(())
}

/// Löscht die Datei beim Fallenlassen.
struct RemoveOnDrop(PathBuf);
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = remove_if_exists(&self.0);
    }
}

/// Seite A: Auf `SnapshotReq` den Schnappschuss liefern, dann verabschieden. Nur über eine
/// festgenagelte Sitzungsverbindung zu einem gekoppelten Gerät erreichbar.
pub(crate) async fn serve_snapshot(
    node: &Arc<Node>,
    mut w: WriteHalf<Io>,
    mut r: ReadHalf<Io>,
) -> Result<()> {
    match timed(read_msg(&mut r)).await?? {
        Msg::SnapshotReq => {}
        _ => {
            let e = bad_snapshot();
            farewell_early(&mut w, &mut r, Some(&e)).await;
            return Err(e);
        }
    }
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd).map_err(|e| SyncError::Io(std::io::Error::other(e.to_string())))?;
    let name: String = rnd.iter().map(|b| format!("{b:02x}")).collect();
    let tmp = node.db_dir.join(format!("{DB_FILE}.snapshot-{name}.tmp"));
    let _cleanup = RemoveOnDrop(tmp.clone());
    let dir = node.db_dir.clone();
    blocking(move || std::fs::create_dir_all(dir)).await?;
    let t = tmp.clone();
    let built = with_store(&node.store, move |s| {
        // Ohne Kennung bekäme der Beitretende keine; mit ihr erkennen sich beide später wieder.
        s.ensure_library_id()?;
        s.sync_snapshot(&t, DEVICE_SETTINGS)?;
        Ok(())
    })
    .await;
    if let Err(e) = built {
        farewell_early(&mut w, &mut r, Some(&e)).await;
        return Err(e);
    }
    let t = tmp.clone();
    let (mut file, total) = blocking(move || {
        let f = std::fs::File::open(&t)?;
        let len = f.metadata()?.len();
        Ok((f, len))
    })
    .await?;
    let mut offset = 0u64;
    while offset < total {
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
        offset += len as u64;
    }
    drop(file);
    farewell_early(&mut w, &mut r, None).await;
    Ok(())
}
