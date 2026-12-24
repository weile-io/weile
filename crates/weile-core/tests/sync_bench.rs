//! Messung der Prüfwerte an einer großen Bibliothek; läuft nur auf Wunsch:
//! `cargo test --release -p weile-core --test sync_bench -- --ignored --nocapture`

#[path = "property_run/editor.rs"]
mod editor;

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

fn one_block(text: &str, checked: bool) -> Vec<Block> {
    vec![Block {
        id: "x".into(),
        kind: "checkListItem".into(),
        props: json!({ "checked": checked, "textColor": "default" }),
        content: Some(json!([{"type": "text", "text": text, "styles": {}}])),
        children: vec![],
    }]
}

fn pull(from: &Store, to: &mut Store) {
    let pkg = from
        .export_changes(&to.version_vector().unwrap(), usize::MAX)
        .unwrap();
    to.import_changes(&pkg, T0 + 1_000 * LATER).unwrap();
}

/// Weiterschreiben in einem Block mit offenem Konflikt: drei Köpfe, einer davon eine lange Kette.
#[test]
#[ignore = "Messung"]
fn typing_in_a_block_with_a_long_divergence() {
    let dir = std::env::temp_dir().join(format!("weile-bench-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut stores = vec![];
    {
        let mut a = Store::open(&dir.join("a.db"))
            .unwrap()
            .with_device("dev-a")
            .unwrap()
            .with_coalesce_ms(0);
        a.ensure_library_id().unwrap();
        let id = a.create_document(T0, "Europe/Berlin", None).unwrap().id;
        a.save_document(&id, &one_block("eins", false), T0).unwrap();
        for d in ["b", "c"] {
            let info = a
                .backup_now(&dir, weile_core::backup::Reason::Manual, T0)
                .unwrap();
            let path = dir.join(format!("{d}.db"));
            std::fs::rename(a.backup_dir(&dir).join(&info.file_name), &path).unwrap();
            let mut s = Store::open(&path)
                .unwrap()
                .with_device(&format!("dev-{d}"))
                .unwrap();
            s.save_document(&id, &one_block(d, false), T0 + LATER)
                .unwrap();
            stores.push(s);
        }
        a.save_document(&id, &one_block("a", false), T0 + 2 * LATER)
            .unwrap();
        for s in &stores {
            pull(s, &mut a);
        }
        let text = "Ein Satz von üblicher Länge, an dem gerade jemand schreibt. ".repeat(3);
        for i in 0..=500 {
            let start = Instant::now();
            a.save_document(
                &id,
                &one_block(&format!("{text}{i}"), false),
                T0 + (3 + i) * LATER,
            )
            .unwrap();
            if [0, 1, 100, 250, 500].contains(&i) {
                println!(
                    "Kette {i}: Speichern samt Zusammenführen {:?}",
                    start.elapsed()
                );
            }
        }
        assert_eq!(a.sync_conflicts().unwrap()[0].other_uids.len(), 2);
    }
    drop(stores);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Fassungen je Minute: alle 2 s gespeichert, dazwischen `ticks`-mal abgehakt bzw. zurückgenommen.
#[test]
#[ignore = "Messung"]
fn versions_per_minute_of_typing() {
    for ticks in [0, 1, 4] {
        for paired in [false, true] {
            let mut s = Store::open_in_memory()
                .unwrap()
                .with_device("dev-a")
                .unwrap();
            s.ensure_library_id().unwrap();
            if paired {
                s.add_sync_peer(&weile_core::SyncPeer {
                    device_id: "dev-b".into(),
                    name: "b".into(),
                    fingerprint: "b".repeat(64),
                    address: String::new(),
                    acked: Default::default(),
                    last_seen: None,
                    last_sync: None,
                    last_error: String::new(),
                    app_version: String::new(),
                    schema_version: 0,
                    paired_at: 1,
                    last_check: None,
                })
                .unwrap();
            }
            let id = s.create_document(T0, "Europe/Berlin", None).unwrap().id;
            let mut checked = false;
            for i in 0..30 {
                let now = T0 + i * 2_000;
                s.save_document(
                    &id,
                    &one_block(&"wort".repeat(i as usize + 1), checked),
                    now,
                )
                .unwrap();
                if ticks > 0 && i % (30 / ticks) == 5 {
                    checked = !checked;
                    s.set_task_checked(&id, "x", checked, now + 1_000).unwrap();
                }
            }
            println!(
                "{ticks} Haken, gekoppelt {paired}: {} Fassungen",
                s.block_history(&id, "x").unwrap().len()
            );
        }
    }
}

/// Speichern einer langen Notiz mit und ohne Ausgangsstand, ohne Unbekanntes. Verglichen wird abwechselnd in zwei
/// gleichen Notizen, einmal mit einem geänderten Block, einmal mit allen.
#[test]
#[ignore = "Messung"]
fn save_document_from_of_a_long_note() {
    const LONG: i64 = 1_700;
    let dir = std::env::temp_dir().join(format!("weile-bench-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Store::open(&dir.join("weile.db"))
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    let text = |i: i64, v: i64| Block {
        id: format!("b{i}"),
        kind: "paragraph".into(),
        props: json!({"textColor": "default", "textAlignment": "left"}),
        content: Some(json!([{
            "type": "text",
            "text": format!("Absatz {i}, Fassung {v}: ein Satz von üblicher Länge."),
            "styles": {}
        }])),
        children: vec![],
    };
    let mut open = || {
        let id = s.create_document(T0, "Europe/Berlin", None).unwrap().id;
        let all: Vec<Block> = (0..LONG).map(|i| text(i, 0)).collect();
        s.save_document(&id, &all, T0).unwrap();
        editor::Editor::open(&s, &id)
    };
    let (mut plain, mut with_base) = (open(), open());
    s.optimize();
    let mut v = 0;
    for (what, step, runs) in [("ein Block", LONG, 200), ("alle Blöcke", 1, 50)] {
        let mut times = [vec![], vec![]];
        for _ in 0..runs {
            v += 1;
            let now = T0 + v * LATER;
            for i in (0..LONG).step_by(step as usize) {
                plain.blocks[i as usize] = text(i, v);
                with_base.blocks[i as usize] = text(i, v);
            }
            let base = with_base.base();
            // Abwechselnd zuerst, damit keiner vom Vorgänger profitiert.
            for with in [v % 2 == 0, v % 2 != 0] {
                let start = Instant::now();
                if with {
                    let r = s
                        .save_document_from(&with_base.id, &with_base.blocks, &base, now)
                        .unwrap();
                    times[1].push(start.elapsed());
                    assert_eq!((r.saved.len(), &r.merged), (base.edited.len(), &None));
                    with_base.saved(&base, &r);
                } else {
                    s.save_document(&plain.id, &plain.blocks, now).unwrap();
                    times[0].push(start.elapsed());
                }
            }
        }
        let [a, b] = times.map(|mut t| {
            t.sort();
            t[t.len() / 2]
        });
        println!(
            "{what}: save_document {a:.2?}, save_document_from {b:.2?} ({:+.1} %)",
            (b.as_secs_f64() / a.as_secs_f64() - 1.0) * 100.0
        );
    }
    drop(s);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Ein alter Stand einer langen, geteilten Notiz: 2.000 Absätze, 400 Umstellungen, und zuletzt haben beide
/// getrennt etwas eingefügt.
#[test]
#[ignore = "Messung, dauert Minuten"]
fn document_at_of_a_long_shared_note() {
    let dir = std::env::temp_dir().join(format!("weile-bench-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("b.db");
    let mut a = Store::open(&dir.join("a.db"))
        .unwrap()
        .with_device("dev-a")
        .unwrap();
    a.ensure_library_id().unwrap();
    let id = a.create_document(T0, "Europe/Berlin", None).unwrap().id;
    let para = |i: i64| {
        let mut b = blocks(1, 1, None).remove(1);
        b.id = format!("long-{i:06}");
        b
    };
    let mut all: Vec<Block> = (0..2_000).map(para).collect();
    for n in 0..400 {
        all.insert(5, para(10_000 + n));
        a.save_document(&id, &all, T0 + (n + 1) * LATER).unwrap();
    }
    a.sync_snapshot(&path, &[]).unwrap();
    let mut b = Store::open(&path).unwrap().with_device("dev-b").unwrap();
    let time = |what: &str, s: &Store| {
        let at = s.history(&id).unwrap().last().unwrap().at;
        let (min, median) = measure(|| s.document_at(&id, at).unwrap());
        println!("{what}: {min:?}, Median {median:?}");
    };
    time("nicht geteilt", &a);
    let own = |n: i64| {
        let mut own = all.clone();
        own.push(para(n));
        own
    };
    a.save_document(&id, &own(20_000), T0 + 500 * LATER)
        .unwrap();
    b.save_document(&id, &own(20_001), T0 + 501 * LATER)
        .unwrap();
    let pkg = b
        .export_changes(&a.version_vector().unwrap(), usize::MAX)
        .unwrap();
    a.import_changes(&pkg, T0 + 502 * LATER).unwrap();
    time("geteilt, ein Block fehlt in der Reihenfolge", &a);
    drop((a, b));
    let _ = std::fs::remove_dir_all(&dir);
}
