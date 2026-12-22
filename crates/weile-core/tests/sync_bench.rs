//! Messung der Prüfwerte an einer großen Bibliothek; läuft nur auf Wunsch:
//! `cargo test --release -p weile-core --test sync_bench -- --ignored --nocapture`

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::json;
use weile_core::attachments::URL_PREFIX;
use weile_core::{Block, LibraryView, Store};

const NOTES: i64 = 5_000;
const BLOCKS: i64 = 20;
const VERSIONS: i64 = 3;
/// Jede so vielte Notiz enthält einen Anhang.
const ATTACHMENT_EVERY: i64 = 10;
/// Länger als das Fenster, in dem Fassungen zusammenfallen.
const LATER: i64 = 60_000;
const T0: i64 = 1_796_000_000_000;

fn blocks(note: i64, version: i64, url: Option<&str>) -> Vec<Block> {
    (0..BLOCKS)
        .map(|i| {
            let mut b = Block {
                id: format!("b{i}"),
                kind: "paragraph".into(),
                props: json!({"textColor": "default", "textAlignment": "left"}),
                content: Some(json!([{
                    "type": "text",
                    "text": format!("Notiz {note}, Absatz {i}, Fassung {version}: ein Satz von üblicher Länge."),
                    "styles": {}
                }])),
                children: vec![],
            };
            if let (0, Some(url)) = (i, url) {
                b.kind = "file".into();
                b.props = json!({"url": url, "name": "a.txt", "caption": format!("{version}")});
                b.content = None;
            }
            b
        })
        .collect()
}

/// Kürzeste und mittlere Dauer aus fünf Läufen.
fn measure<T>(mut f: impl FnMut() -> T) -> (Duration, Duration) {
    let mut times: Vec<_> = (0..5)
        .map(|_| {
            let start = Instant::now();
            f();
            start.elapsed()
        })
        .collect();
    times.sort();
    (times[0], times[2])
}

#[test]
#[ignore = "Messung, dauert Minuten"]
fn sync_digest_of_a_large_library() {
    let dir = std::env::temp_dir().join(format!("weile-bench-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("weile.db");
    let mut s = Store::open(&db)
        .unwrap()
        .with_device("dev-a")
        .unwrap()
        .with_attachments_dir(dir.join("attachments"));
    let start = Instant::now();
    for n in 0..NOTES {
        let t = T0 + n * 10 * LATER;
        let id = s.create_document(t, "Europe/Berlin", None).unwrap().id;
        let hash = (n % ATTACHMENT_EVERY == 0).then(|| {
            let text = format!("Anhang {n}");
            let added = s.add_attachment("a.txt", "", text.as_bytes(), t).unwrap();
            added.attachment.hash
        });
        let url = hash.map(|h| format!("{URL_PREFIX}{h}"));
        for v in 0..VERSIONS {
            s.save_document(&id, &blocks(n, v, url.as_deref()), t + v * LATER)
                .unwrap();
        }
    }
    s.optimize();
    let built = start.elapsed();
    let versions: i64 = s
        .open_reader()
        .unwrap()
        .query_row("SELECT count(*) FROM block_versions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(versions, NOTES * BLOCKS * VERSIONS);
    assert_eq!(s.document_count().unwrap() as i64, NOTES);

    let digest = measure(|| s.sync_digest().unwrap());
    let references = measure(|| s.referenced_attachments().unwrap());
    let missing = measure(|| s.missing_attachments().unwrap());
    // Wie eine Prüfung in der Sitzung: Unter der Sperre wird nur die Leseverbindung geöffnet.
    let attachments = dir.join("attachments");
    let with_reader = |s: &Store| {
        let reader = s.open_reader().unwrap();
        let view = LibraryView::new(&reader, Some(&attachments));
        view.digest_state(|| ()).unwrap()
    };
    let background = measure(|| with_reader(&s));
    let integrity = measure(|| s.integrity_problems().unwrap());
    let open = measure(|| s.open_reader().unwrap());
    // Längstes Warten auf die Sperre, während im Hintergrund fünfmal gerechnet wird.
    let shared = Mutex::new(s);
    let done = AtomicBool::new(false);
    let longest = std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..5 {
                let reader = shared.lock().unwrap().open_reader().unwrap();
                let view = LibraryView::new(&reader, Some(&attachments));
                view.integrity_problems().unwrap();
                view.digest_state(|| ()).unwrap();
                view.missing_attachments().unwrap();
            }
            done.store(true, Ordering::SeqCst);
        });
        let mut longest = Duration::ZERO;
        while !done.load(Ordering::SeqCst) {
            let start = Instant::now();
            drop(shared.lock().unwrap());
            longest = longest.max(start.elapsed());
            std::thread::sleep(Duration::from_micros(200));
        }
        longest
    });
    let s = shared.into_inner().unwrap();
    let snapshot = {
        let target = dir.join("snapshot.db");
        let start = Instant::now();
        s.sync_snapshot(&target, &[]).unwrap();
        start.elapsed()
    };
    println!(
        "{NOTES} Notizen, {versions} Blockfassungen, {} MiB, {} Kerne, {}",
        std::fs::metadata(&db).unwrap().len() >> 20,
        std::thread::available_parallelism().unwrap(),
        if cfg!(debug_assertions) {
            "Debug"
        } else {
            "Release"
        },
    );
    println!("angelegt in {built:?}");
    println!("sync_digest (kürzeste, mittlere): {digest:?}");
    println!("davon Verweise auf Anhänge: {references:?}");
    println!("über eine Leseverbindung, samt Öffnen und Vektor: {background:?}");
    println!("nur das Öffnen (unter der Sperre): {open:?}");
    println!("längstes Warten auf die Sperre während fünf Prüfungen: {longest:?}");
    println!("integrity_check: {integrity:?}, fehlende Anhänge: {missing:?}");
    println!("Schnappschuss: {snapshot:?}");
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
}
