//! Gemeinsame Hilfen der Integrationstests für Beitritt und Anhänge.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use weile_core::{Block, PersonData, Store, SyncPeer};
use weile_sync::{start, Config, Identity, RejectCode, Running, SyncError, TestHooks};

pub const TZ: &str = "Europe/Berlin";
pub const MIN: i64 = 60_000;
pub const MIB: usize = 1024 * 1024;

/// Gibt einen Testhaken am Testende frei. Sonst hinge ein gescheiterter Test: Die Laufzeit wartet
/// beim Beenden auf den Thread, der daran steht.
pub struct Release(pub Arc<AtomicBool>);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// Räumt das Temp-Verzeichnis am Testende weg.
pub struct Dir(pub PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn tmp(prefix: &str) -> Dir {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "weile-{prefix}-{}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst),
        now_ms()
    ));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// Bibliothek eines Geräts unter `<dir>/<device>/weile.db` mit Anhängen daneben.
pub fn open_lib(dir: &Path, device: &str) -> Store {
    let db_dir = dir.join(device);
    std::fs::create_dir_all(&db_dir).unwrap();
    Store::open(&db_dir.join("weile.db"))
        .unwrap()
        .with_device(device)
        .unwrap()
        .with_attachments_dir(db_dir.join("attachments"))
}

/// Ein laufender Knoten.
pub struct Node {
    pub store: Arc<Mutex<Store>>,
    pub run: Running,
    pub hooks: TestHooks,
    pub db_dir: PathBuf,
}

impl Node {
    pub fn id(&self) -> String {
        self.store.lock().unwrap().device_id().to_string()
    }

    pub fn root(&self) -> String {
        self.store.lock().unwrap().sync_digest().unwrap().root
    }

    pub fn peer(&self, id: &str) -> Option<SyncPeer> {
        self.store
            .lock()
            .unwrap()
            .sync_peers()
            .unwrap()
            .into_iter()
            .find(|p| p.device_id == id)
    }

    pub fn connect(&self, to: &Node) {
        self.run.connect(&to.id(), vec![to.run.addr]);
    }
}

pub fn config(dir: &Path, store: Arc<Mutex<Store>>, name: &str, hooks: TestHooks) -> Config {
    let mut config = Config::new(
        store,
        Identity::generate().unwrap(),
        name.to_string(),
        "0.2.0".into(),
        "127.0.0.1:0".parse().unwrap(),
        dir.join(name),
        dir.join("backups"),
    );
    config.test = hooks;
    config
}

/// Startet einen Knoten, der Kopplungen mit `confirm` beantwortet.
pub async fn launch(dir: &Path, store: Store, name: &str, hooks: TestHooks, confirm: bool) -> Node {
    let store = Arc::new(Mutex::new(store));
    let run = start(config(dir, store.clone(), name, hooks.clone()))
        .await
        .unwrap();
    let mut rx = run.pairing_requests();
    tokio::spawn(async move {
        while let Some(r) = rx.recv().await {
            r.confirm(confirm);
        }
    });
    Node {
        store,
        run,
        hooks,
        db_dir: dir.join(name),
    }
}

impl Node {
    /// Wie „Gerät hinzufügen“: nimmt die nächste Kopplung an.
    pub fn allow(&self) {
        self.run.allow_pairing(Some(Duration::from_secs(60)));
    }
}

/// Koppelt `b` mit `a` (beide bestätigen automatisch).
pub async fn pair(a: &Node, b: &Node) {
    a.allow();
    // Die vorige Kopplung kann ihren Platz noch einen Moment belegen.
    let end = Instant::now() + Duration::from_secs(5);
    while let Err(e) = b.run.pair(a.run.addr).await {
        let busy = matches!(
            &e,
            SyncError::Rejected {
                code: Some(RejectCode::Busy),
                ..
            }
        );
        assert!(busy && Instant::now() < end, "{e}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (ia, ib) = (a.id(), b.id());
    wait_until(Duration::from_secs(5), "Kopplung auf beiden Seiten", || {
        a.peer(&ib).is_some() && b.peer(&ia).is_some()
    })
    .await;
}

pub async fn wait_until(limit: Duration, what: &str, mut cond: impl FnMut() -> bool) {
    let start = Instant::now();
    loop {
        if cond() {
            return;
        }
        if start.elapsed() > limit {
            panic!("Zeitlimit ({limit:?}) überschritten: {what}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub fn para(id: &str, s: &str) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(json!([{"type": "text", "text": s, "styles": {}}])),
        children: vec![],
    }
}

pub fn note(s: &mut Store, text: &str, now: i64) -> String {
    let id = s.create_document(now, TZ, None).unwrap().id;
    s.save_document(&id, &[para("b0", text), para("b1", "zwei")], now + 1)
        .unwrap();
    id
}

pub fn person(s: &mut Store, first: &str, now: i64) {
    let data = PersonData {
        first_name: first.into(),
        last_name: "Muster".into(),
        ..Default::default()
    };
    s.create_person(&data, now).unwrap();
}

/// Anhang mit Inhalt `bytes` in einem eigenen Dokument; gibt den Hash zurück.
pub fn attach(s: &mut Store, name: &str, bytes: &[u8], now: i64) -> String {
    let added = s.add_attachment(name, "", bytes, now).unwrap();
    let id = s.create_document(now, TZ, None).unwrap().id;
    let file = Block {
        id: "f".into(),
        kind: "file".into(),
        props: json!({"url": added.url, "name": name, "caption": ""}),
        content: None,
        children: vec![],
    };
    s.save_document(&id, &[file], now + 1).unwrap();
    added.attachment.hash
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Inhalt der Anhangdatei `hash`, falls vorhanden.
pub fn att_bytes(s: &Store, hash: &str) -> Option<Vec<u8>> {
    s.attachment_path(hash)
        .ok()
        .map(|(_, p)| std::fs::read(p).unwrap())
}

/// Pseudozufälliger Inhalt (deterministisch, nicht komprimierbar genug für Abkürzungen).
pub fn bytes(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// Kopiert einen Ordner rekursiv.
pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

/// Rahmen des Protokolls roh lesen und schreiben (für nachgestellte Gegenstellen).
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> serde_json::Value {
    let len = r.read_u32().await.unwrap() as usize;
    let mut body = vec![0; len];
    r.read_exact(&mut body).await.unwrap();
    serde_json::from_slice(&body).unwrap()
}

pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, v: &serde_json::Value) {
    let body = serde_json::to_vec(v).unwrap();
    w.write_u32(body.len() as u32).await.unwrap();
    w.write_all(&body).await.unwrap();
    w.flush().await.unwrap();
}
