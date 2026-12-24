//! Sitzung über 127.0.0.1: Abgleich, Bestätigung, Wiederaufnahme, laufendes Nachschieben
//! (Sync-Etappe 3a, Aufgabe 10).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use weile_core::backup::Reason;
use weile_core::{Block, Store, SyncObject};
use weile_sync::{start, Config, Identity, RejectCode, Running, SyncError, TestHooks};

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
/// Obergrenze für das Zusammenlaufen nach dem ersten Verbinden.
const CONVERGE: Duration = Duration::from_secs(20);
/// Bearbeitung muss in höchstens 2 s drüben sein.
const LIVE: Duration = Duration::from_secs(2);

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// Räumt das Temp-Verzeichnis am Testende weg.
struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp() -> Dir {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "weile-session-{}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst),
        now_ms()
    ));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// Eine Bibliothek; jedes Gerät bekommt eine Kopie (gleiche Bibliothekskennung).
struct Lib {
    dir: Dir,
    seed: Store,
}

fn lib() -> Lib {
    let dir = tmp();
    let mut seed = Store::open(&dir.0.join("seed.db"))
        .unwrap()
        .with_device("seed")
        .unwrap();
    seed.ensure_library_id().unwrap();
    Lib { dir, seed }
}

/// Kopie von `from` als Gerät `device` (Datei `<device>.db`).
fn twin(from: &Store, dir: &Path, device: &str) -> Store {
    let info = from
        .backup_now(&dir.join("backups"), Reason::Manual, now_ms())
        .unwrap();
    let path = dir.join(format!("{device}.db"));
    std::fs::rename(
        from.backup_dir(&dir.join("backups")).join(&info.file_name),
        &path,
    )
    .unwrap();
    Store::open(&path).unwrap().with_device(device).unwrap()
}

/// Ein laufender Knoten mit seinem Store und Schlüssel (für den Neustart).
struct Node {
    store: Arc<Mutex<Store>>,
    run: Running,
    key: Vec<u8>,
    name: String,
    hooks: TestHooks,
}

impl Node {
    fn id(&self) -> String {
        self.store.lock().unwrap().device_id().to_string()
    }

    fn root(&self) -> String {
        self.store.lock().unwrap().sync_digest().unwrap().root
    }

    fn peer(&self, other: &Node) -> weile_core::SyncPeer {
        let id = other.id();
        self.store
            .lock()
            .unwrap()
            .sync_peers()
            .unwrap()
            .into_iter()
            .find(|p| p.device_id == id)
            .expect("gekoppelt")
    }

    fn imports(&self) -> usize {
        self.hooks.stats.imports.load(Ordering::SeqCst)
    }

    fn connect(&self, to: &Node) {
        self.run.connect(&to.id(), vec![to.run.addr]);
    }

    /// Neustart mit demselben Store und Schlüssel.
    async fn restart(self, dir: &Path, hooks: TestHooks) -> Node {
        let Node {
            store,
            run,
            key,
            name,
            ..
        } = self;
        run.stop().await;
        launch(dir, store, key, &name, hooks).await
    }
}

async fn launch(
    dir: &Path,
    store: Arc<Mutex<Store>>,
    key: Vec<u8>,
    name: &str,
    hooks: TestHooks,
) -> Node {
    let mut config = Config::new(
        store.clone(),
        Identity::from_pkcs8(&key).unwrap(),
        name.to_string(),
        "0.2.0".into(),
        "127.0.0.1:0".parse().unwrap(),
        dir.join(name),
        dir.join("backups"),
    );
    config.test = hooks.clone();
    let run = start(config).await.unwrap();
    // Kopplungen automatisch bestätigen.
    let mut rx = run.pairing_requests();
    tokio::spawn(async move {
        while let Some(r) = rx.recv().await {
            r.confirm(true);
        }
    });
    Node {
        store,
        run,
        key,
        name: name.to_string(),
        hooks,
    }
}

async fn node_from(dir: &Path, store: Store, name: &str, hooks: TestHooks) -> Node {
    let key = Identity::generate().unwrap().to_pkcs8();
    launch(dir, Arc::new(Mutex::new(store)), key, name, hooks).await
}

/// Gerät `name` der Bibliothek mit Testhaken.
async fn node_with(lib: &Lib, name: &str, hooks: TestHooks) -> Node {
    let store = twin(&lib.seed, &lib.dir.0, name);
    node_from(&lib.dir.0, store, name, hooks).await
}

/// `node(dir, name) -> (Store, Running)` aus der Aufgabe, hier als `Node`.
async fn node(lib: &Lib, name: &str) -> Node {
    node_with(lib, name, TestHooks::default()).await
}

/// Koppelt `b` mit `a` (B verbindet sich, beide bestätigen automatisch).
async fn pair(a: &Node, b: &Node) {
    a.run.allow_pairing(Some(Duration::from_secs(60)));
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
        let has = |n: &Node, id: &str| {
            n.store
                .lock()
                .unwrap()
                .sync_peers()
                .unwrap()
                .iter()
                .any(|p| p.device_id == id)
        };
        has(a, &ib) && has(b, &ia)
    })
    .await;
}

async fn wait_until(limit: Duration, what: &str, mut cond: impl FnMut() -> bool) -> Duration {
    let start = Instant::now();
    loop {
        if cond() {
            return start.elapsed();
        }
        if start.elapsed() > limit {
            panic!("Zeitlimit ({limit:?}) überschritten: {what}");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn converge(nodes: &[&Node]) {
    wait_until(CONVERGE, "gleiche Wurzel", || {
        let r: BTreeSet<String> = nodes.iter().map(|n| n.root()).collect();
        r.len() == 1
    })
    .await;
}

/// Sitzung steht und beide Seiten haben einander alles bestätigt.
async fn synced(a: &Node, b: &Node) {
    wait_until(
        Duration::from_secs(10),
        "last_sync auf beiden Seiten",
        || {
            a.run.sessions().contains(&b.id())
                && a.peer(b).last_sync.is_some()
                && b.peer(a).last_sync.is_some()
        },
    )
    .await;
}

/// Paket von `from` nach `to` ohne Netz.
fn sync_stores(from: &Store, to: &mut Store) {
    let pkg = from.export_changes(&to.version_vector().unwrap(), usize::MAX);
    to.import_changes(&pkg.unwrap(), now_ms()).unwrap();
}

/// Wie `purge_vs_edit` in weile-core: A löscht ein Dokument mit `blocks` Absätzen endgültig, B
/// bearbeitet es offline; danach beidseitig abgeglichen, beide haben eine Löschabfrage.
fn purge_vs_edit(lib: &Lib, blocks: usize) -> (Store, Store, String) {
    let mut sa = twin(&lib.seed, &lib.dir.0, "dev-a");
    let mut sb = twin(&lib.seed, &lib.dir.0, "dev-b");
    let t = now_ms() - 60 * MIN;
    let text = |v: &str| -> Vec<Block> {
        (0..blocks)
            .map(|i| para(&format!("b{i}"), &format!("{v} {i} {}", "x".repeat(300))))
            .collect()
    };
    let id = sa.create_document(t, TZ, None).unwrap().id;
    sa.save_document(&id, &text("eins"), t + MIN).unwrap();
    sync_stores(&sa, &mut sb);
    sa.trash(&id, t + 2 * MIN).unwrap();
    sa.purge(&id, t + 3 * MIN).unwrap();
    sb.save_document(&id, &text("neu"), t + 4 * MIN).unwrap();
    sync_stores(&sa, &mut sb);
    sync_stores(&sb, &mut sa);
    (sa, sb, id)
}

fn para(id: &str, s: &str) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(json!([{"type": "text", "text": s, "styles": {}}])),
        children: vec![],
    }
}

fn note(s: &mut Store, text: &str, now: i64) -> String {
    let id = s.create_document(now, TZ, None).unwrap().id;
    s.save_document(&id, &[para("b0", text), para("b1", "zwei")], now + 1)
        .unwrap();
    id
}

fn notes(n: &Node, count: usize, prefix: &str) -> Vec<String> {
    let mut s = n.store.lock().unwrap();
    let t = now_ms() - 10 * MIN;
    (0..count)
        .map(|i| note(&mut s, &format!("{prefix} {i}"), t + i as i64 * 10))
        .collect()
}

fn has_doc(n: &Node, id: &str) -> bool {
    n.store.lock().unwrap().get_document(id).is_ok()
}

fn clean(n: &Node) {
    assert_eq!(
        n.store.lock().unwrap().sync_invariant_violations().unwrap(),
        Vec::<String>::new()
    );
}

/// Alle Protokolleinträge: Anzahl und Anzahl verschiedener (Gerät, seq).
fn entries(n: &Node) -> (usize, usize) {
    let pkg = n
        .store
        .lock()
        .unwrap()
        .export_changes(&BTreeMap::new(), usize::MAX)
        .unwrap();
    let keys: BTreeSet<(String, i64)> = pkg
        .entries
        .iter()
        .map(|e| (e.origin_device.clone(), e.seq))
        .collect();
    (pkg.entries.len(), keys.len())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn initial_sync_converges() {
    let lib = lib();
    let a = node(&lib, "dev-a").await;
    let b = node(&lib, "dev-b").await;
    let da = notes(&a, 20, "A");
    let db = notes(&b, 20, "B");
    assert_ne!(a.root(), b.root());
    pair(&a, &b).await;
    b.connect(&a);
    converge(&[&a, &b]).await;
    for id in da.iter().chain(&db) {
        assert!(has_doc(&a, id) && has_doc(&b, id));
    }
    clean(&a);
    clean(&b);
    // Beide Richtungen bestätigt: `last_sync` auf beiden Seiten, `acked` deckt den eigenen Vektor.
    wait_until(Duration::from_secs(2), "last_sync gesetzt", || {
        a.peer(&b).last_sync.is_some() && b.peer(&a).last_sync.is_some()
    })
    .await;
    for (x, y) in [(&a, &b), (&b, &a)] {
        let own = x.store.lock().unwrap().version_vector().unwrap();
        let acked = x.peer(y).acked;
        let mine = &x.id();
        assert_eq!(acked.get(mine), own.get(mine), "{}: {acked:?}", x.name);
        assert_eq!(x.peer(y).last_error, "");
    }
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn live_edit_arrives_within_two_seconds() {
    let lib = lib();
    let a = node(&lib, "dev-a").await;
    let b = node(&lib, "dev-b").await;
    pair(&a, &b).await;
    a.connect(&b);
    converge(&[&a, &b]).await;
    synced(&a, &b).await;
    // Ohne `notify_changed`: Abfrage alle 250 ms.
    let id = notes(&a, 1, "live")[0].clone();
    let took = wait_until(LIVE, "Notiz auf B", || has_doc(&b, &id)).await;
    eprintln!("ohne notify_changed: {took:?}");
    // Mit `notify_changed`, in die andere Richtung.
    let id = notes(&b, 1, "sofort")[0].clone();
    b.run.notify_changed();
    let took = wait_until(LIVE, "Notiz auf A", || has_doc(&a, &id)).await;
    eprintln!("mit notify_changed: {took:?}");
    converge(&[&a, &b]).await;
    clean(&a);
    clean(&b);
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_nodes_forward_via_middle() {
    let lib = lib();
    let a = node(&lib, "dev-a").await;
    let b = node(&lib, "dev-b").await;
    let c = node(&lib, "dev-c").await;
    notes(&a, 3, "A");
    notes(&c, 3, "C");
    pair(&b, &a).await;
    pair(&b, &c).await;
    a.connect(&b);
    c.connect(&b);
    converge(&[&a, &b, &c]).await;
    synced(&a, &b).await;
    synced(&c, &b).await;
    // A und C kennen sich nicht.
    assert!(a
        .store
        .lock()
        .unwrap()
        .sync_peers()
        .unwrap()
        .iter()
        .all(|p| p.device_id != c.id()));
    let id = notes(&a, 1, "über B")[0].clone();
    let took = wait_until(LIVE, "Notiz von A auf C", || has_doc(&c, &id)).await;
    eprintln!("A → B → C: {took:?}");
    converge(&[&a, &b, &c]).await;
    for n in [&a, &b, &c] {
        clean(n);
    }
    for n in [a, b, c] {
        n.run.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drop_mid_package_resumes() {
    let lib = lib();
    let hooks = TestHooks {
        drop_in_package: Some(3),
        ..TestHooks::default()
    };
    let a = node_with(&lib, "dev-a", hooks).await;
    let b = node(&lib, "dev-b").await;
    // Mehr als drei volle Pakete zu je 500 Einträgen.
    {
        let mut s = a.store.lock().unwrap();
        let t = now_ms() - 10 * MIN;
        let mut i = 0;
        while s
            .export_changes(&BTreeMap::new(), usize::MAX)
            .unwrap()
            .entries
            .len()
            < 1_700
        {
            for _ in 0..50 {
                note(&mut s, &format!("viel {i}"), t + i * 10);
                i += 1;
            }
        }
    }
    // Stand nach zwei vollen Paketen.
    let two = a
        .store
        .lock()
        .unwrap()
        .export_changes(&BTreeMap::new(), 1_000)
        .unwrap()
        .covers["dev-a"];
    notes(&b, 5, "B");
    pair(&a, &b).await;
    a.connect(&b);
    // Das dritte Paket reißt mitten im Rahmen ab: B hat genau zwei eingespielt.
    wait_until(Duration::from_secs(20), "Abbruch im dritten Paket", || {
        a.hooks.stats.packages_sent.load(Ordering::SeqCst) >= 3 && a.run.sessions().is_empty()
    })
    .await;
    wait_until(Duration::from_secs(5), "B bemerkt den Abbruch", || {
        b.run.sessions().is_empty()
    })
    .await;
    assert_eq!(b.imports(), 2);
    let a_acked = a.peer(&b).acked;
    assert_eq!(a_acked.get("dev-a"), Some(&two), "zwei Pakete bestätigt");
    assert_ne!(a.root(), b.root());

    let own_a = a
        .store
        .lock()
        .unwrap()
        .export_changes(&BTreeMap::new(), usize::MAX)
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.origin_device == "dev-a")
        .count();
    a.connect(&b);
    converge(&[&a, &b]).await;
    synced(&a, &b).await;
    // Wiederaufnahme ab dem dritten Paket: zu den drei bisherigen kommen nur die Pakete für den
    // Rest nach den ersten 1000 Einträgen.
    let rest = (own_a - 1_000).div_ceil(500);
    assert_eq!(
        a.hooks.stats.packages_sent.load(Ordering::SeqCst),
        3 + rest,
        "nicht von vorn"
    );
    clean(&a);
    clean(&b);
    let (ea, ua) = entries(&a);
    let (eb, ub) = entries(&b);
    assert_eq!(ea, ua, "(Gerät, seq) eindeutig auf A");
    assert_eq!(eb, ub, "(Gerät, seq) eindeutig auf B");
    assert_eq!(ea, eb);
    // Keine Version doppelt: je Dokument gleich viele Versionen (Verlauf, Blöcke) auf beiden.
    let docs = a
        .store
        .lock()
        .unwrap()
        .list_documents(None, None, None)
        .unwrap();
    assert!(docs.len() > 300);
    for d in docs {
        let count = |n: &Node| {
            let s = n.store.lock().unwrap();
            (
                s.history(&d.id).unwrap().len(),
                s.block_history(&d.id, "b0").unwrap().len(),
                s.block_history(&d.id, "b1").unwrap().len(),
            )
        };
        assert_eq!(count(&a), count(&b), "{}", d.id);
    }
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn paused_peer_collects_and_sends_after_update() {
    let lib = lib();
    let a = node(&lib, "dev-a").await;
    let b = node(&lib, "dev-b").await;
    pair(&a, &b).await;
    // B „aktualisiert“ auf eine andere Schema-Version.
    let other = TestHooks {
        schema_version: Some(99),
        ..TestHooks::default()
    };
    let b = b.restart(&lib.dir.0, other).await;
    let da = notes(&a, 3, "A wartet");
    let db = notes(&b, 3, "B wartet");
    b.connect(&a);
    wait_until(Duration::from_secs(5), "pausiert auf beiden Seiten", || {
        !a.peer(&b).last_error.is_empty() && !b.peer(&a).last_error.is_empty()
    })
    .await;
    let text = a.peer(&b).last_error;
    assert!(text.contains("dev-b") && text.contains("0.2.0"), "{text}");
    let text = b.peer(&a).last_error;
    assert!(text.contains("dev-a"), "{text}");
    // Jede Seite kennt die Schema-Version der anderen.
    assert_eq!(a.peer(&b).schema_version, 99);
    assert_eq!(b.peer(&a).schema_version, weile_core::db::SCHEMA_VERSION);
    assert!(a.run.sessions().is_empty() && b.run.sessions().is_empty());
    assert_eq!(a.imports(), 0);
    assert_eq!(b.imports(), 0);
    assert!(!has_doc(&a, &db[0]) && !has_doc(&b, &da[0]));

    // Wieder gleiche Version: Die gesammelten Änderungen gehen raus.
    let b = b.restart(&lib.dir.0, TestHooks::default()).await;
    let more = notes(&b, 1, "nach Update");
    b.connect(&a);
    converge(&[&a, &b]).await;
    for id in da.iter().chain(&db).chain(&more) {
        assert!(has_doc(&a, id) && has_doc(&b, id));
    }
    wait_until(Duration::from_secs(2), "Fehler gelöscht", || {
        a.peer(&b).last_error.is_empty() && b.peer(&a).last_error.is_empty()
    })
    .await;
    clean(&a);
    clean(&b);
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unservable_want_not_repeated_over_network() {
    // Wie `unservable_want_is_not_repeated` in weile-core: A löscht endgültig, B bearbeitet
    // offline, B antwortet „behalten“, A danach „löschen“ → A wünscht das Dokument. C entstand
    // danach als Kopie von A und kann nichts liefern.
    let lib = lib();
    let (mut sa, mut sb, id) = purge_vs_edit(&lib, 2);
    let t = now_ms() - 60 * MIN;
    let qa = sa.purge_questions().unwrap().remove(0);
    let qb = sb.purge_questions().unwrap().remove(0);
    sb.answer_purge_question(&qb, true, t + 20 * MIN).unwrap();
    sa.answer_purge_question(&qa, false, t + 30 * MIN).unwrap();
    sync_stores(&sa, &mut sb);
    sync_stores(&sb, &mut sa);
    let sc = twin(&sa, &lib.dir.0, "dev-c");
    let wanted = vec![SyncObject::Document(id.clone())];
    assert_eq!(sa.wanted_objects().unwrap(), wanted);
    drop(sb);

    let a = node_from(&lib.dir.0, sa, "dev-a", TestHooks::default()).await;
    let c = node_from(&lib.dir.0, sc, "dev-c", TestHooks::default()).await;
    pair(&a, &c).await;
    let wants = |n: &Node| n.hooks.stats.wants_sent.load(Ordering::SeqCst);
    c.connect(&a);
    wait_until(Duration::from_secs(10), "gemerkt", || {
        a.store.lock().unwrap().wanted_objects().unwrap().is_empty()
            && a.peer(&c).last_sync.is_some()
    })
    .await;
    assert_eq!(wants(&a), 1);
    // Neue Sitzung (C startet neu, `connect` allein ersetzt keine laufende): kein erneuter Wunsch.
    let c = c.restart(&lib.dir.0, TestHooks::default()).await;
    let before = a.peer(&c).last_sync.unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    c.connect(&a);
    wait_until(
        Duration::from_secs(10),
        "zweite Sitzung abgeglichen",
        || a.peer(&c).last_sync.is_some_and(|t| t > before),
    )
    .await;
    assert_eq!((wants(&a), wants(&c)), (1, 0));
    assert!(a.store.lock().unwrap().wanted_objects().unwrap().is_empty());
    clean(&a);
    clean(&c);
    a.run.stop().await;
    c.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn simultaneous_connect_keeps_one_session() {
    let lib = lib();
    let a = node(&lib, "dev-a").await;
    let b = node(&lib, "dev-b").await;
    notes(&a, 2, "A");
    notes(&b, 2, "B");
    pair(&a, &b).await;
    a.connect(&b);
    b.connect(&a);
    converge(&[&a, &b]).await;
    wait_until(Duration::from_secs(5), "je eine Sitzung", || {
        a.run.sessions() == vec![b.id()] && b.run.sessions() == vec![a.id()]
    })
    .await;
    let id = notes(&b, 1, "danach")[0].clone();
    wait_until(LIVE, "Notiz auf A", || has_doc(&a, &id)).await;
    clean(&a);
    clean(&b);
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unpaired_key_is_rejected_before_any_message() {
    let lib = lib();
    let a = node(&lib, "dev-a").await;
    let x = node(&lib, "dev-x").await;
    notes(&x, 2, "fremd");
    // X kennt A, A kennt X nicht.
    {
        let peer = weile_core::SyncPeer {
            device_id: a.id(),
            name: "A".into(),
            fingerprint: Identity::from_pkcs8(&a.key).unwrap().fingerprint(),
            address: String::new(),
            acked: BTreeMap::new(),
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
    x.connect(&a);
    wait_until(Duration::from_secs(5), "Fehler auf X", || {
        !x.peer(&a).last_error.is_empty()
    })
    .await;
    assert_eq!(a.imports(), 0);
    assert_eq!(x.imports(), 0);
    assert!(a.run.sessions().is_empty());
    assert!(a.store.lock().unwrap().sync_peers().unwrap().is_empty());
    let kinds = a
        .store
        .lock()
        .unwrap()
        .export_changes(&BTreeMap::new(), usize::MAX)
        .unwrap();
    assert!(kinds.entries.iter().all(|e| e.origin_device != "dev-x"));
    a.run.stop().await;
    x.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn purged_entries_do_not_block_sync() {
    // B hat die letzten Bearbeitungen von A an D und löscht D danach endgültig: Die Einträge sind
    // weg, B's Vektor nennt A aber weiter bis zu ihnen. C kommt später dazu (A ist dann aus).
    let lib = lib();
    let a = node(&lib, "dev-a").await;
    let b = node(&lib, "dev-b").await;
    let c = node(&lib, "dev-c").await;
    notes(&a, 2, "bleibt");
    // Erst koppeln (das schreibt je Schlüssel einen Datensatz), damit D's Einträge die letzten
    // von A sind.
    pair(&b, &a).await;
    pair(&b, &c).await;
    let d = notes(&a, 1, "weg")[0].clone();
    a.connect(&b);
    synced(&a, &b).await;
    a.run.stop().await;
    let n = {
        let mut s = b.store.lock().unwrap();
        let t = now_ms();
        s.trash(&d, t).unwrap();
        s.purge(&d, t + 1).unwrap();
        let n = s.version_vector().unwrap()["dev-a"];
        let last = s
            .export_changes(&BTreeMap::new(), usize::MAX)
            .unwrap()
            .entries
            .iter()
            .filter(|e| e.origin_device == "dev-a")
            .map(|e| e.seq)
            .max()
            .unwrap();
        assert!(last < n, "A's letzte Einträge sind auf B gelöscht");
        n
    };
    c.connect(&b);
    synced(&c, &b).await;
    converge(&[&b, &c]).await;
    let vb = b.store.lock().unwrap().version_vector().unwrap();
    let vc = c.store.lock().unwrap().version_vector().unwrap();
    assert_eq!(vc["dev-a"], n);
    assert_eq!(vb, vc);
    assert!(!has_doc(&c, &d));
    clean(&b);
    clean(&c);
    b.run.stop().await;
    c.run.stop().await;
}

/// A hat „behalten“ geantwortet und wünscht das Dokument, B hat es.
async fn keep_scenario(lib: &Lib, b_hooks: TestHooks) -> (Node, Node, String) {
    let (mut sa, mut sb, id) = purge_vs_edit(lib, 12);
    let q = sa.purge_questions().unwrap().remove(0);
    sa.answer_purge_question(&q, true, now_ms() - 30 * MIN)
        .unwrap();
    sync_stores(&sa, &mut sb);
    assert_eq!(
        sa.wanted_objects().unwrap(),
        vec![SyncObject::Document(id.clone())]
    );
    let a = node_from(&lib.dir.0, sa, "dev-a", TestHooks::default()).await;
    let b = node_from(&lib.dir.0, sb, "dev-b", b_hooks).await;
    pair(&a, &b).await;
    (a, b, id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn large_want_answer_is_split() {
    let lib = lib();
    let hooks = TestHooks {
        max_frame: Some(4_096),
        ..TestHooks::default()
    };
    let (a, b, id) = keep_scenario(&lib, hooks).await;
    a.connect(&b);
    synced(&a, &b).await;
    assert!(a.store.lock().unwrap().wanted_objects().unwrap().is_empty());
    assert_eq!(
        a.store.lock().unwrap().get_document(&id).unwrap(),
        b.store.lock().unwrap().get_document(&id).unwrap()
    );
    assert_eq!(a.hooks.stats.wants_sent.load(Ordering::SeqCst), 1);
    let parts = b.hooks.stats.objects_sent.load(Ordering::SeqCst);
    assert!(parts >= 3, "Antwort in {parts} Teilen");
    assert_eq!(a.peer(&b).last_error, "");
    converge(&[&a, &b]).await;
    clean(&a);
    clean(&b);
    a.run.stop().await;
    b.run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn too_large_want_answer_is_not_marked_unservable() {
    let lib = lib();
    // Klein genug, dass keine Blockversion hineinpasst, groß genug für das Paket mit dem
    // Kopplungs-Datensatz von B.
    let hooks = TestHooks {
        max_frame: Some(500),
        ..TestHooks::default()
    };
    let (a, b, id) = keep_scenario(&lib, hooks).await;
    a.connect(&b);
    wait_until(Duration::from_secs(10), "Fehler vermerkt", || {
        !a.peer(&b).last_error.is_empty()
    })
    .await;
    synced(&a, &b).await;
    // Nicht gemerkt: Das Objekt bleibt gewünscht, die Sitzung läuft weiter.
    assert_eq!(
        a.store.lock().unwrap().wanted_objects().unwrap(),
        vec![SyncObject::Document(id)]
    );
    assert_eq!(a.run.sessions(), vec![b.id()]);
    assert_eq!(b.hooks.stats.objects_sent.load(Ordering::SeqCst), 0);
    a.run.stop().await;
    b.run.stop().await;
}

/// Wie gerade gründlich geprüft: Die Prüfung beim Verbinden vergleicht zunächst nur die Wurzel. Findet
/// sie einen Unterschied, folgt trotzdem gleich eine Reparatur (R21).
fn checked(a: &Node, b: &Node) {
    for (n, other) in [(a, b), (b, a)] {
        let mut p = n.peer(other);
        p.last_check = Some(now_ms());
        n.store.lock().unwrap().update_sync_peer(&p).unwrap();
    }
}

fn wants(n: &Node) -> usize {
    n.hooks.stats.wants_sent.load(Ordering::SeqCst)
}

/// B hat bearbeitet, A es bekommen und endgültig gelöscht; C antwortet „behalten“, während B nicht
/// da ist. A und C fragen einander einmal, haben aber beide nichts. B wird gefragt, sobald es da ist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn kept_note_is_asked_from_a_peer_that_comes_later() {
    let lib = lib();
    let dir = &lib.dir.0;
    let mut sa = twin(&lib.seed, dir, "dev-a");
    let t = now_ms() - 5 * MIN;
    let id = note(&mut sa, "eins", t);
    let mut sb = twin(&sa, dir, "dev-b");
    let mut sc = twin(&sa, dir, "dev-c");
    for (s, text) in [(&mut sb, "von B"), (&mut sc, "von C")] {
        s.save_document(&id, &[para("b0", text)], t + 2 * MIN)
            .unwrap();
    }
    sync_stores(&sb, &mut sa);
    sa.trash(&id, t + 3 * MIN).unwrap();
    sa.purge(&id, t + 3 * MIN + 1).unwrap();
    sync_stores(&sa, &mut sc);
    let q = sc.purge_questions().unwrap().remove(0);
    sc.answer_purge_question(&q, true, t + 4 * MIN).unwrap();

    let a = node_from(dir, sa, "dev-a", TestHooks::default()).await;
    let b = node_from(dir, sb, "dev-b", TestHooks::default()).await;
    let c = node_from(dir, sc, "dev-c", TestHooks::default()).await;
    for (x, y) in [(&a, &b), (&a, &c), (&b, &c)] {
        pair(x, y).await;
        checked(x, y);
    }
    a.connect(&c);
    synced(&a, &c).await;
    assert_eq!((wants(&a), wants(&c)), (1, 1));
    // Neue Sitzung: Dieselbe Gegenstelle wird nicht noch einmal gefragt.
    let c = c.restart(dir, TestHooks::default()).await;
    let before = a.peer(&c).last_sync.unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    c.connect(&a);
    wait_until(Duration::from_secs(10), "zweite Sitzung", || {
        a.peer(&c).last_sync.is_some_and(|t| t > before)
    })
    .await;
    assert_eq!((wants(&a), wants(&c)), (1, 0));

    b.connect(&a);
    b.connect(&c);
    synced(&a, &b).await;
    synced(&b, &c).await;
    converge(&[&a, &b, &c]).await;
    for n in [&a, &b, &c] {
        assert!(!n.hooks.stats.sent_counts().contains_key("repair_req"));
        assert!(has_doc(n, &id));
        assert_eq!(n.store.lock().unwrap().sync_conflicts().unwrap().len(), 1);
        clean(n);
    }
}

/// C konnte nichts liefern, D geht, bevor es geantwortet hat: Der Wunsch bleibt nicht offen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn want_is_settled_when_the_last_open_peer_leaves() {
    let lib = lib();
    let dir = &lib.dir.0;
    let (mut sa, mut sb, id) = purge_vs_edit(&lib, 2);
    let t = now_ms() - 60 * MIN;
    let qa = sa.purge_questions().unwrap().remove(0);
    let qb = sb.purge_questions().unwrap().remove(0);
    sb.answer_purge_question(&qb, true, t + 20 * MIN).unwrap();
    sa.answer_purge_question(&qa, false, t + 30 * MIN).unwrap();
    sync_stores(&sb, &mut sa);
    drop(sb);
    let sc = twin(&sa, dir, "dev-c");
    let sd = twin(&sa, dir, "dev-d");
    let a = node_from(dir, sa, "dev-a", TestHooks::default()).await;
    let c = node_from(dir, sc, "dev-c", TestHooks::default()).await;
    let hold = TestHooks {
        hold_session: Some(Arc::new(Mutex::new(Some("dev-a".into())))),
        ..TestHooks::default()
    };
    let d = node_from(dir, sd, "dev-d", hold).await;
    pair(&a, &c).await;
    pair(&a, &d).await;
    checked(&a, &c);
    a.connect(&d);
    wait_until(Duration::from_secs(5), "D verbunden", || {
        a.run.sessions().contains(&d.id())
    })
    .await;
    a.connect(&c);
    synced(&a, &c).await;
    let wanted = |n: &Node| n.store.lock().unwrap().wanted_objects().unwrap();
    assert_eq!(wanted(&a), vec![SyncObject::Document(id)]);
    // Beendet die Sitzung, ohne dass das stehende D noch antworten könnte.
    a.run.remove_peer(&d.id()).unwrap();
    wait_until(Duration::from_secs(5), "gemerkt", || wanted(&a).is_empty()).await;
    d.run.stop().await;
}

/// Die Wünsche werden nach einer Bestätigung nur neu gesucht, wenn das Paket einen Löschdatensatz
/// trug (die eigene Antwort „behalten“) oder Fremdes weiterreichte, nicht nach jeder eigenen
/// Bearbeitung.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn own_edit_does_not_search_for_wants() {
    let lib = lib();
    let a = node(&lib, "dev-a").await;
    let b = node(&lib, "dev-b").await;
    pair(&a, &b).await;
    a.connect(&b);
    synced(&a, &b).await;
    let scans = |n: &Node| n.hooks.stats.want_scans.load(Ordering::SeqCst);
    let before = scans(&a);
    let id = notes(&a, 1, "neu").remove(0);
    wait_until(LIVE, "Notiz auf B", || has_doc(&b, &id)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(scans(&a), before);
    {
        let mut s = a.store.lock().unwrap();
        let t = now_ms();
        s.trash(&id, t).unwrap();
        s.purge(&id, t + 1).unwrap();
    }
    a.run.notify_changed();
    wait_until(LIVE, "gesucht", || scans(&a) > before).await;
}

/// Y bringt C eine Version, deren Basis Y und C fehlt; nur X hat sie. C fragt X, sobald X die
/// weitergereichte Version bestätigt hat, auch ohne Löschdatensatz im Paket.
///
/// Eine Prüfung zwischen C und X fände die Lücke auch und reparierte sie zu Recht (R21). Damit hier nur
/// der Wunsch sie schließen kann, entsteht sie auf C erst nach der Prüfung beim Verbinden mit X, und
/// die nächste käme erst nach der Ruhezeit. Zwischen C und Y prüft Y (kleinere Kennung).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forwarded_version_makes_the_middle_ask_for_its_base() {
    let lib = lib();
    let dir = &lib.dir.0;
    let mut sx = twin(&lib.seed, dir, "dev-x");
    let t = now_ms() - 5 * MIN;
    let id = note(&mut sx, "eins", t);
    sx.save_document(&id, &[para("b0", "zwei")], t + MIN)
        .unwrap();
    let sc = twin(&sx, dir, "dev-c");
    let mut sy = twin(&sx, dir, "dev-b");
    sy.save_document(&id, &[para("b0", "von Y")], t + 2 * MIN)
        .unwrap();
    // Die mittlere Fassung von b0 geht verloren, der Vektor deckt sie weiter.
    let lose_base = |name: &str| {
        let conn = rusqlite::Connection::open(dir.join(format!("{name}.db"))).unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        let uid: String = conn
            .query_row(
                "SELECT uid FROM block_versions WHERE document_id = ?1 AND block_id = 'b0' \
                 AND content LIKE '%zwei%'",
                [&id],
                |r| r.get(0),
            )
            .unwrap();
        for table in ["block_versions", "sync_changes"] {
            let sql = format!("DELETE FROM {table} WHERE uid = ?1");
            assert_eq!(conn.execute(&sql, [&uid]).unwrap(), 1);
        }
    };
    lose_base("dev-b");
    let x = node_from(dir, sx, "dev-x", TestHooks::default()).await;
    let rare = TestHooks {
        auto_check_quiet_ms: Some(10 * MIN as u64),
        ..TestHooks::default()
    };
    let c = node_from(dir, sc, "dev-c", rare).await;
    let y = node_from(dir, sy, "dev-b", TestHooks::default()).await;
    pair(&c, &x).await;
    pair(&c, &y).await;
    checked(&c, &x);
    checked(&c, &y);
    c.connect(&x);
    synced(&c, &x).await;
    wait_until(Duration::from_secs(10), "C hat X geprüft", || {
        c.hooks.stats.checks_done.load(Ordering::SeqCst) == 1
    })
    .await;
    lose_base("dev-c");
    assert_ne!(c.root(), x.root());
    // Ohne die Version von Y weiß C nicht, dass ihm etwas fehlt.
    assert!(c.store.lock().unwrap().wanted_objects().unwrap().is_empty());
    assert_eq!(wants(&c), 0);
    y.connect(&c);
    converge(&[&x, &c]).await;
    assert!(c.store.lock().unwrap().wanted_objects().unwrap().is_empty());
    assert!(x.hooks.stats.objects_sent.load(Ordering::SeqCst) > 0);
    for n in [&x, &c] {
        assert!(!n.hooks.stats.sent_counts().contains_key("repair_req"));
        clean(n);
    }
}
