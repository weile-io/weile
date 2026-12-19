//! Leistungsmessung mit einer großen, erzeugten Bibliothek.
//!
//! ```text
//! cargo run --release -p weile-mcp --example bench_library -- gen <datenbank> [notizen] [personen]
//! cargo run --release -p weile-mcp --example bench_library -- run <datenbank>
//! ```
//!
//! `gen` erzeugt eine neue Bibliothek (Standard: 20 000 Notizen, 1 000 Personen; Datei etwa
//! 450 MB). Das dauert lange, auf einem Testrechner 24 Minuten, davon 18 Minuten Systemzeit: Jede
//! Speicherung ist eine eigene Transaktion, und das Anlegen wird mit der Dateigröße langsamer.
//!
//! `run` misst auf einer Kopie, denn das Öffnen migriert und legt Statistiken an, und die
//! Schreibwerkzeuge ändern die Bibliothek:
//!
//! - jedes Werkzeug über echtes HTTP (wie ein Agent) und direkt (so lange hält es die Sperre),
//! - typische Schreibvorgänge der Oberfläche,
//! - wie lange die Oberfläche auf die Sperre wartet, während ein Agent das teuerste Werkzeug in
//!   Schleife aufruft.
//!
//! `REPS` legt die Zahl der Wiederholungen fest (Standard 5). Die Datenerzeugung teilt sich der
//! Befehl mit dem Test `tests/large_library.rs`.

#[path = "../tests/support/library.rs"]
mod library;

use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use weile_core::{DocumentKind, Store};

const ACCEPT: &str = "application/json, text/event-stream";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    match (arg(0), arg(1)) {
        (Some("gen"), Some(path)) => {
            let notes = arg(2).map_or(20_000, |n| n.parse().expect("Zahl der Notizen"));
            let people = arg(3).map_or(1_000, |n| n.parse().expect("Zahl der Personen"));
            generate(path, notes, people);
        }
        (Some("run"), Some(path)) => tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .unwrap()
            .block_on(run(path)),
        _ => {
            eprintln!("bench_library gen <datenbank> [notizen] [personen] | run <datenbank>");
            std::process::exit(2);
        }
    }
}

fn reps() -> usize {
    std::env::var("REPS")
        .ok()
        .and_then(|r| r.parse().ok())
        .unwrap_or(5)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn generate(path: &str, notes: usize, people: usize) {
    if Path::new(path).exists() {
        eprintln!("{path} gibt es schon; bitte einen neuen Pfad angeben");
        std::process::exit(1);
    }
    let mut store = Store::open(Path::new(path)).unwrap();
    let t = Instant::now();
    library::generate(&mut store, notes, people, |i| {
        eprintln!("{i} Notizen, {:.0} s", t.elapsed().as_secs_f64());
    });
    eprintln!(
        "fertig: {notes} Notizen, {} Themen, {people} Personen in {:.0} s",
        notes / 100,
        t.elapsed().as_secs_f64()
    );
}

/// MCP-Sitzung über HTTP.
struct Client {
    http: reqwest::Client,
    url: String,
    token: String,
    session: Option<String>,
    next_id: u64,
}

impl Client {
    async fn post(&self, body: Value) -> String {
        let mut q = self
            .http
            .post(&self.url)
            .header("accept", ACCEPT)
            .bearer_auth(&self.token)
            .json(&body);
        if let Some(id) = &self.session {
            q = q
                .header("mcp-session-id", id)
                .header("mcp-protocol-version", "2025-11-25");
        }
        q.send().await.unwrap().text().await.unwrap()
    }

    async fn initialize(&mut self) {
        let body = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "bench", "version": "1"}}});
        let res = self
            .http
            .post(&self.url)
            .header("accept", ACCEPT)
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .unwrap();
        self.session = res
            .headers()
            .get("mcp-session-id")
            .map(|v| v.to_str().unwrap().to_string());
        res.text().await.unwrap();
        self.post(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
    }

    /// Dauer, Antwortgröße in Byte, Fehler?
    async fn call(&mut self, name: &str, args: &Value) -> (Duration, usize, bool) {
        self.next_id += 1;
        let body = json!({"jsonrpc": "2.0", "id": self.next_id, "method": "tools/call",
            "params": {"name": name, "arguments": args}});
        let t = Instant::now();
        let res = self.post(body).await;
        (t.elapsed(), res.len(), res.contains("\"isError\":true"))
    }
}

async fn run(path: &str) {
    let t = Instant::now();
    let store = Store::open(Path::new(path))
        .unwrap()
        .with_attachments_dir(format!("{path}.attachments").into());
    println!(
        "Store::open (Migration, Statistiken): {:.0} ms",
        ms(t.elapsed())
    );

    let mut cases = library::read_cases(&store);
    let recent = store
        .list_all_documents()
        .unwrap()
        .into_iter()
        .rfind(|m| m.kind == DocumentKind::Note)
        .unwrap()
        .id;
    let store = Arc::new(Mutex::new(store));
    let on = || Arc::new(AtomicBool::new(true));
    let off = || Arc::new(AtomicBool::new(false));
    let shared = weile_mcp::Shared {
        store: store.clone(),
        allow_write: on(),
        allow_people: on(),
        allow_edit: on(),
        allow_trash: off(),
        allow_people_edit: off(),
        allow_files_read: off(),
        allow_files: off(),
        import_dir: Arc::new(Mutex::new(None)),
        is_open: Arc::new(|_: &str| false),
        people_details: on(),
        on_change: Arc::new(|_: &str| {}),
        on_access: Arc::new(|| {}),
    };
    let token = weile_mcp::new_token();
    let server = weile_mcp::start(shared, 0, token.clone()).await.unwrap();
    let mut client = Client {
        http: reqwest::Client::new(),
        url: server.url(),
        token,
        session: None,
        next_id: 0,
    };
    client.initialize().await;

    // Sockel: Antwort ohne Store.
    let mut v = Vec::new();
    for i in 0..reps() {
        let t = Instant::now();
        client
            .post(json!({"jsonrpc": "2.0", "id": 1000 + i, "method": "tools/list"}))
            .await;
        v.push(t.elapsed());
    }
    v.sort();
    println!(
        "tools/list (ohne Store): Median {:.2} ms\n",
        ms(v[v.len() / 2])
    );

    println!("| Werkzeug (HTTP) | Argumente | Median ms | Max ms | Antwort KB | Fehler |");
    println!("|---|---|---:|---:|---:|---|");
    cases.push((
        "create_note",
        json!({"text": "Messung #bench\n- [ ] Aufgabe"}),
    ));
    cases.push(("append_to_note", json!({"id": recent, "text": "angehängt"})));
    let mut worst = (0.0, "", Value::Null);
    for (name, args) in &cases {
        client.call(name, args).await; // Aufwärmen
        let mut v = Vec::new();
        let (mut size, mut err) = (0, false);
        for _ in 0..reps() {
            let (d, n, e) = client.call(name, args).await;
            v.push(d);
            size = n;
            err |= e;
        }
        v.sort();
        let median = ms(v[v.len() / 2]);
        println!(
            "| {name} | `{}` | {median:.1} | {:.1} | {:.1} | {} |",
            library::short(args),
            ms(v[v.len() - 1]),
            size as f64 / 1024.0,
            if err { "ja" } else { "" }
        );
        if median > worst.0 {
            worst = (median, name, args.clone());
        }
    }
    cases.truncate(cases.len() - 2);

    println!("\n| Werkzeug (direkt, Sperre gehalten) | Argumente | Median ms | Max ms |");
    println!("|---|---|---:|---:|");
    for (name, args) in &cases {
        let g = store.lock().unwrap();
        let (median, max) = library::time(reps(), || {
            library::call(&g, name, args.clone()).unwrap();
        });
        println!(
            "| {name} | `{}` | {:.2} | {:.2} |",
            library::short(args),
            ms(median),
            ms(max)
        );
    }

    {
        let mut g = store.lock().unwrap();
        let mut blocks = g.get_document(&recent).unwrap().blocks;
        let k = blocks.iter().position(|b| b.kind == "paragraph").unwrap();
        let mut at = library::END + 86_400_000;
        let mut i = 0;
        let save = library::time(reps(), || {
            i += 1;
            at += 600_000;
            let line = json!([{"type": "text", "text": format!("Tippen {i}"), "styles": {}}]);
            blocks[k].content = Some(line);
            g.save_document(&recent, &blocks, at).unwrap();
        });
        let rename = library::time(reps(), || {
            i += 1;
            at += 600_000;
            g.set_title(&recent, &format!("Titel {i}"), at).unwrap();
        });
        let timeline = library::time(reps(), || {
            g.list_documents(None, None, None).unwrap();
        });
        for (what, (median, max)) in [
            ("save_document, eine Zeile geändert", save),
            ("set_title", rename),
            ("list_documents (Timeline, alles)", timeline),
        ] {
            println!("| (UI) {what} | | {:.2} | {:.2} |", ms(median), ms(max));
        }
    }

    // Oberfläche liest alle 20 ms ein Dokument; einmal ohne, einmal mit Agent in Schleife.
    let (_, name, args) = worst;
    let doc = cases
        .iter()
        .find(|(n, _)| *n == "read_note")
        .map(|(_, a)| a["id"].as_str().unwrap().to_string())
        .unwrap();
    for agent in [false, true] {
        let stop = Arc::new(AtomicBool::new(false));
        let ui = {
            let (store, doc, stop) = (store.clone(), doc.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut waits = Vec::new();
                while !stop.load(Ordering::Relaxed) {
                    let t = Instant::now();
                    store.lock().unwrap().get_document(&doc).unwrap();
                    waits.push(t.elapsed());
                    std::thread::sleep(Duration::from_millis(20));
                }
                waits
            })
        };
        let t = Instant::now();
        let mut calls = 0;
        while t.elapsed() < Duration::from_secs(5) {
            if agent {
                client.call(name, &args).await;
                calls += 1;
            } else {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        stop.store(true, Ordering::Relaxed);
        let mut waits = ui.join().unwrap();
        waits.sort();
        let p = |q: f64| ms(waits[((waits.len() - 1) as f64 * q) as usize]);
        let label = if agent {
            format!("Agent ruft {name} in Schleife ({calls}×)")
        } else {
            "ohne Agent".into()
        };
        println!(
            "\nOberfläche liest ein Dokument, {label}: p50 {:.1} ms, p95 {:.1} ms, max {:.1} ms",
            p(0.5),
            p(0.95),
            p(1.0)
        );
    }
}
