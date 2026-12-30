//! Grobe Zeitgrenzen für die Werkzeuge der Agenten und die häufigsten Schreibvorgänge der
//! Oberfläche, auf einer erzeugten Bibliothek mit 2 000 Notizen.
//!
//! Die Grenzen liegen beim Fünffachen der langsamsten Zeit im Debug-Build (Suche nach drei
//! Wörtern, ~230 ms; vor PR #71, das über Absätze hinweg sucht, ~100 ms) und sollen keine feinen
//! Unterschiede messen, sondern Rückfälle in überlineares Verhalten fangen.
//! Gegenprobe mit dem Stand vor PR #53 (Dokumentlisten gingen für jedes Dokument alle offenen
//! Aufgaben durch): `list_notes`, `list_tasks`, `list_tags`, Timeline und Suche brauchten hier
//! 1,4–2,3 s. Kosten, die nur linear mit der Bibliothek wachsen (das frühere Löschen aus dem
//! Suchindex: 12 statt 1 ms je Speichern), sind bei dieser Größe zu klein für eine Zeitgrenze;
//! dafür gibt es die Plan-Tests in `weile-core`. Genauer misst `examples/bench_library.rs`.
//!
//! Die Bibliothek hat keine Statistiken für den Abfrageplaner, wie direkt nach einer Migration:
//! In diesem Zustand traten die bisherigen Ausreißer auf.

#[path = "support/library.rs"]
mod library;

use serde_json::json;
use std::time::Duration;
use weile_core::Store;

/// Größe der Bibliothek; `WEILE_TEST_NOTES` überschreibt sie für Versuche von Hand.
fn notes() -> usize {
    std::env::var("WEILE_TEST_NOTES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(2_000)
}

const READ_LIMIT: Duration = Duration::from_millis(1_200);
const WRITE_LIMIT: Duration = Duration::from_millis(100);

#[test]
fn tools_stay_fast_on_a_large_library() {
    let mut store = Store::open_in_memory().unwrap();
    let n = notes();
    library::generate(&mut store, n, n / 20, |_| {});

    let mut slow = Vec::new();
    let mut report = String::new();
    for (name, args) in library::read_cases(&store) {
        let mut result = Ok(String::new());
        let (median, _) = library::time(3, || result = library::call(&store, name, args.clone()));
        assert!(result.is_ok(), "{name} {args}: {result:?}");
        report += &format!("{name:16} {:62} {median:>10.1?}\n", library::short(&args));
        if median > READ_LIMIT {
            slow.push(format!("{name} {args}: {median:?}"));
        }
    }

    // Oberfläche: eine Zeile ändern, umbenennen, Timeline laden.
    let id = store.list_all_documents().unwrap()[n / 2].id.clone();
    let mut blocks = store.get_document(&id).unwrap().blocks;
    let k = blocks.iter().position(|b| b.kind == "paragraph").unwrap();
    let mut at = library::END + 86_400_000;
    let mut i = 0;
    let (save, _) = library::time(3, || {
        i += 1;
        at += 600_000;
        let line = json!([{"type": "text", "text": format!("Tippen {i}"), "styles": {}}]);
        blocks[k].content = Some(line);
        store.save_document(&id, &blocks, at).unwrap();
    });
    let (rename, _) = library::time(3, || {
        i += 1;
        at += 600_000;
        store.set_title(&id, &format!("Titel {i}"), at).unwrap();
    });
    let (timeline, _) = library::time(3, || {
        store.list_documents(None, None, None).unwrap();
    });
    for (what, d, limit) in [
        ("save_document", save, WRITE_LIMIT),
        ("set_title", rename, WRITE_LIMIT),
        ("list_documents", timeline, READ_LIMIT),
    ] {
        report += &format!("(UI) {what:79} {d:>10.1?}\n");
        if d > limit {
            slow.push(format!("{what}: {d:?}"));
        }
    }

    println!("{n} Notizen\n{report}");
    assert!(
        slow.is_empty(),
        "zu langsam:\n{}\n\n{report}",
        slow.join("\n")
    );
}
