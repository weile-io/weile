//! Ende-zu-Ende über HTTP: Token, Origin, Initialisierung, Werkzeuge, Schreibsperre.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use weile_core::Store;
use weile_mcp::{new_token, start, Shared};

const ACCEPT: &str = "application/json, text/event-stream";

struct Fixture {
    url: String,
    token: String,
    store: Arc<Mutex<Store>>,
    allow_write: Arc<AtomicBool>,
    allow_people: Arc<AtomicBool>,
    allow_edit: Arc<AtomicBool>,
    allow_files_read: Arc<AtomicBool>,
    allow_files: Arc<AtomicBool>,
    /// Bei der letzten Frage, ob ein Dokument offen ist, lag schon eine geschriebene Datei bereit.
    file_ready: Arc<AtomicBool>,
    people_details: Arc<AtomicBool>,
    /// Dokumente, die „in der App offen“ sind.
    open: Arc<Mutex<Vec<String>>>,
    changed: Arc<Mutex<Vec<String>>>,
    accesses: Arc<std::sync::atomic::AtomicUsize>,
    doc_id: String,
    _server: weile_mcp::Running,
}

async fn fixture() -> Fixture {
    let files = std::env::temp_dir().join(format!("weile-mcp-http-{}", uuid_v7()));
    let parts = files.join(".part");
    let mut store = Store::open_in_memory().unwrap().with_attachments_dir(files);
    let m = store.create_document(1_000, "Europe/Berlin", None).unwrap();
    store
        .set_title(&m.id, "Wattturnier Planung", 1_000)
        .unwrap();
    let store = Arc::new(Mutex::new(store));
    let allow_write = Arc::new(AtomicBool::new(false));
    let allow_people = Arc::new(AtomicBool::new(false));
    let allow_edit = Arc::new(AtomicBool::new(false));
    let allow_files_read = Arc::new(AtomicBool::new(false));
    let allow_files = Arc::new(AtomicBool::new(false));
    let file_ready = Arc::new(AtomicBool::new(false));
    let ready = file_ready.clone();
    let open = Arc::new(Mutex::new(Vec::<String>::new()));
    let open_docs = open.clone();
    let people_details = Arc::new(AtomicBool::new(false));
    let changed = Arc::new(Mutex::new(Vec::new()));
    let log = changed.clone();
    let accesses = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = accesses.clone();
    let doc_id = m.id.clone();
    let shared = Shared {
        store: store.clone(),
        allow_write: allow_write.clone(),
        allow_people: allow_people.clone(),
        allow_edit: allow_edit.clone(),
        allow_trash: Arc::new(AtomicBool::new(false)),
        allow_people_edit: Arc::new(AtomicBool::new(false)),
        allow_files_read: allow_files_read.clone(),
        allow_files: allow_files.clone(),
        import_dir: Arc::new(Mutex::new(None)),
        is_open: Arc::new(move |id: &str| {
            let there = std::fs::read_dir(&parts).is_ok_and(|mut d| d.next().is_some());
            ready.store(there, Ordering::Relaxed);
            open_docs.lock().unwrap().iter().any(|d| d == id)
        }),
        people_details: people_details.clone(),
        on_change: Arc::new(move |id: &str| log.lock().unwrap().push(id.to_string())),
        on_access: Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        }),
    };
    let token = new_token();
    let server = start(shared, 0, token.clone()).await.unwrap();
    Fixture {
        url: server.url(),
        token,
        store,
        allow_write,
        allow_people,
        allow_edit,
        allow_files_read,
        allow_files,
        file_ready,
        people_details,
        open,
        changed,
        accesses,
        doc_id,
        _server: server,
    }
}

fn uuid_v7() -> String {
    format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}

/// Liest eine JSON- oder SSE-Antwort und gibt die JSON-RPC-Nachricht zurück.
async fn body_json(res: reqwest::Response) -> Value {
    let text = res.text().await.unwrap();
    if let Ok(v) = serde_json::from_str(&text) {
        return v;
    }
    text.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find(|v| v.get("id").is_some())
        .unwrap_or_else(|| panic!("keine JSON-RPC-Antwort in: {text}"))
}

struct Session {
    client: reqwest::Client,
    url: String,
    token: String,
    session: Option<String>,
    next_id: u64,
}

impl Session {
    async fn open(f: &Fixture) -> Session {
        let mut s = Session {
            client: reqwest::Client::new(),
            url: f.url.clone(),
            token: f.token.clone(),
            session: None,
            next_id: 1,
        };
        let res = s
            .post(json!({
                "jsonrpc": "2.0", "id": 0, "method": "initialize",
                "params": { "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }
            }))
            .await;
        assert!(res.status().is_success(), "{}", res.status());
        s.session = res
            .headers()
            .get("mcp-session-id")
            .map(|v| v.to_str().unwrap().to_string());
        let init = body_json(res).await;
        assert_eq!(init["result"]["serverInfo"]["name"], "weile");
        assert!(init["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("anchor time"));
        let res = s
            .post(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await;
        assert!(res.status().is_success(), "{}", res.status());
        s
    }

    async fn post(&self, body: Value) -> reqwest::Response {
        let mut req = self
            .client
            .post(&self.url)
            .header("accept", ACCEPT)
            .header("authorization", format!("Bearer {}", self.token))
            .json(&body);
        if let Some(id) = &self.session {
            req = req
                .header("mcp-session-id", id)
                .header("mcp-protocol-version", "2025-11-25");
        }
        req.send().await.unwrap()
    }

    async fn call(&mut self, name: &str, args: Value) -> Value {
        self.next_id += 1;
        let res = self
            .post(json!({ "jsonrpc": "2.0", "id": self.next_id, "method": "tools/call", "params": { "name": name, "arguments": args } }))
            .await;
        body_json(res).await["result"].clone()
    }
}

fn text(result: &Value) -> String {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[tokio::test]
async fn rejects_missing_or_wrong_token_and_browser_origins() {
    let f = fixture().await;
    let client = reqwest::Client::new();
    let init = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {} });
    let res = client
        .post(&f.url)
        .header("accept", ACCEPT)
        .json(&init)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
    let res = client
        .post(&f.url)
        .header("accept", ACCEPT)
        .header("authorization", "Bearer falsch")
        .json(&init)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 401);
    let res = client
        .post(&f.url)
        .header("accept", ACCEPT)
        .header("authorization", format!("Bearer {}", f.token))
        .header("origin", "https://evil.example")
        .json(&init)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 403);
    // Fremder Host-Header (DNS-Rebinding) wird von rmcp abgewiesen.
    let res = client
        .post(&f.url)
        .header("accept", ACCEPT)
        .header("authorization", format!("Bearer {}", f.token))
        .header("host", "evil.example")
        .json(&init)
        .send()
        .await
        .unwrap();
    assert!(res.status().is_client_error(), "{}", res.status());
}

#[tokio::test]
async fn lists_tools_and_answers_queries() {
    let f = fixture().await;
    let mut s = Session::open(&f).await;
    let res = s
        .post(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }))
        .await;
    let tools = body_json(res).await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for n in [
        "search_notes",
        "list_notes",
        "read_note",
        "context_around",
        "note_history",
        "create_note",
        "search_people",
        "read_person",
        "create_person",
        "list_tasks",
        "list_tags",
        "list_topics",
        "create_topic",
        "update_task",
        "append_to_note",
        "edit_note",
        "move_to_trash",
        "update_person",
        "read_attachment",
        "attach_file",
    ] {
        assert!(names.contains(&n), "{n} fehlt in {names:?}");
    }
    let hit = s.call("search_notes", json!({ "query": "watt" })).await;
    assert!(text(&hit).contains("Wattturnier Planung"), "{hit}");
    let bad = s.call("read_note", json!({ "id": "gibt-es-nicht" })).await;
    assert_eq!(bad["isError"], true, "{bad}");
}

#[tokio::test]
async fn every_call_is_logged_with_the_documents_it_returned() {
    let f = fixture().await;
    let mut s = Session::open(&f).await;
    let hit = s.call("search_notes", json!({ "query": "watt" })).await;
    assert!(text(&hit).contains(&f.doc_id), "{hit}");
    let bad = s.call("read_note", json!({ "id": "gibt-es-nicht" })).await;
    assert_eq!(bad["isError"], true);
    let denied = s.call("create_note", json!({ "text": "x" })).await;
    assert_eq!(denied["isError"], true);
    let tasks = s.call("list_tasks", json!({})).await;
    assert_eq!(text(&tasks), "No matching tasks.");

    assert_eq!(f.accesses.load(Ordering::Relaxed), 4);
    let log = f.store.lock().unwrap().agent_log(10).unwrap();
    let tools: Vec<(&str, bool)> = log.iter().map(|e| (e.tool.as_str(), e.ok)).collect();
    assert_eq!(
        tools,
        vec![
            ("list_tasks", true),
            ("create_note", false),
            ("read_note", false),
            ("search_notes", true)
        ]
    );
    let search = &log[3];
    assert_eq!(search.args, r#"{"query":"watt","limit":null}"#);
    assert_eq!(search.refs.len(), 1);
    assert_eq!(search.refs[0].id, f.doc_id);
    assert_eq!(search.refs[0].label, "Wattturnier Planung");
    assert!(log[2].refs.is_empty());
}

#[tokio::test]
async fn create_note_only_when_allowed() {
    let f = fixture().await;
    let mut s = Session::open(&f).await;
    let args = json!({ "text": "Ergebnis #verein", "title": "Vom Agenten" });
    let denied = s.call("create_note", args.clone()).await;
    assert_eq!(denied["isError"], true, "{denied}");
    assert!(f.changed.lock().unwrap().is_empty());

    f.allow_write.store(true, Ordering::Relaxed);
    let ok = s.call("create_note", args).await;
    assert_ne!(ok["isError"], true, "{ok}");
    let changed = f.changed.lock().unwrap().clone();
    assert_eq!(changed.len(), 1);
    let meta = f.store.lock().unwrap().get_meta(&changed[0]).unwrap();
    assert_eq!(meta.title, "Vom Agenten");
    assert_eq!(meta.tags, vec!["verein".to_string()]);
}

#[tokio::test]
async fn people_with_contact_details_only_when_released() {
    let f = fixture().await;
    let id = {
        let mut store = f.store.lock().unwrap();
        let p = store
            .create_person(
                &weile_core::PersonData {
                    first_name: "Anna".into(),
                    last_name: "Berger".into(),
                    company: "Brauerei Seewald".into(),
                    emails: vec![weile_core::LabeledValue {
                        label: String::new(),
                        value: "anna@seewald.example".into(),
                    }],
                    ..Default::default()
                },
                1_000,
            )
            .unwrap();
        p.id
    };
    let mut s = Session::open(&f).await;
    let found = s.call("search_people", json!({ "query": "seewald" })).await;
    assert!(text(&found).contains(&id), "{found}");
    let hidden = s.call("read_person", json!({ "id": id })).await;
    assert!(!text(&hidden).contains("anna@seewald"), "{hidden}");
    f.people_details.store(true, Ordering::Relaxed);
    let shown = s.call("read_person", json!({ "id": id })).await;
    assert!(text(&shown).contains("anna@seewald.example"), "{shown}");

    let args = json!({ "first_name": "Sepp", "last_name": "Huber" });
    // Anlegen von Notizen erlaubt nicht das Anlegen von Personen.
    f.allow_write.store(true, Ordering::Relaxed);
    let denied = s.call("create_person", args.clone()).await;
    assert_eq!(denied["isError"], true, "{denied}");
    assert!(
        text(&denied).contains("Creating people is not allowed"),
        "{denied}"
    );
    f.allow_people.store(true, Ordering::Relaxed);
    let ok = s.call("create_person", args).await;
    assert_ne!(ok["isError"], true, "{ok}");
    let changed = f.changed.lock().unwrap().clone();
    assert_eq!(changed.len(), 1);
    let p = f.store.lock().unwrap().get_person(&changed[0]).unwrap();
    assert_eq!(p.display_name, "Sepp Huber");
    assert!(p.agent_created);

    // Eine Notiz mit Erwähnung anlegen und lesen.
    let note = s
        .call(
            "create_note",
            json!({ "text": format!("Treffen mit [@Anna](person:{id})"), "title": "Treffen" }),
        )
        .await;
    assert_ne!(note["isError"], true, "{note}");
    let doc = f.changed.lock().unwrap()[1].clone();
    let read = s.call("read_note", json!({ "id": doc })).await;
    assert!(
        text(&read).contains(&format!("Treffen mit [@Anna Berger](person:{id})")),
        "{read}"
    );
}

#[tokio::test]
async fn topics_links_and_edits_with_their_own_permissions() {
    let f = fixture().await;
    let mut s = Session::open(&f).await;
    f.allow_write.store(true, Ordering::Relaxed);

    // Thema mit Link auf die bestehende Notiz; ein zweites mit gleichem Titel gibt es nicht.
    let topic = s
        .call(
            "create_topic",
            json!({ "title": "Wattturnier", "text": format!("Planung: [[x]](weile:{})", f.doc_id) }),
        )
        .await;
    assert_ne!(topic["isError"], true, "{topic}");
    let topic_id = f.changed.lock().unwrap()[0].clone();
    let meta = f.store.lock().unwrap().get_meta(&topic_id).unwrap();
    assert_eq!(meta.kind, weile_core::DocumentKind::Topic);
    assert!(meta.agent_created);
    let back = f.store.lock().unwrap().backlinks(&f.doc_id).unwrap();
    assert_eq!(back[0].id, topic_id);
    let again = s
        .call("create_topic", json!({ "title": "wattturnier" }))
        .await;
    assert_eq!(again["isError"], true, "{again}");
    assert!(text(&again).contains(&topic_id), "{again}");

    // Aufgabe anhängen: braucht die Freigabe zum Ändern.
    let append = json!({ "id": f.doc_id, "text": "- [ ] Preise besorgen" });
    let denied = s.call("append_to_note", append.clone()).await;
    assert!(
        text(&denied).contains("Changing existing documents is not allowed"),
        "{denied}"
    );
    f.allow_edit.store(true, Ordering::Relaxed);
    f.open.lock().unwrap().push(f.doc_id.clone());
    let busy = s.call("append_to_note", append.clone()).await;
    assert!(text(&busy).contains("open in Weile"), "{busy}");
    f.open.lock().unwrap().clear();
    let ok = s.call("append_to_note", append).await;
    assert_ne!(ok["isError"], true, "{ok}");

    let tasks = text(&s.call("list_tasks", json!({})).await);
    let task_id = tasks
        .split("task: `")
        .nth(1)
        .and_then(|r| r.split('`').next())
        .unwrap()
        .to_string();
    let done = s
        .call(
            "update_task",
            json!({ "document_id": f.doc_id, "task_id": task_id, "phase": "done" }),
        )
        .await;
    assert!(
        text(&done).contains("- [x] Preise besorgen · done"),
        "{done}"
    );
    let meta = f.store.lock().unwrap().get_meta(&f.doc_id).unwrap();
    assert!(!meta.agent_created);
    assert!(meta.agent_changed_at.is_some());
    assert_eq!(
        f.changed
            .lock()
            .unwrap()
            .iter()
            .filter(|d| **d == f.doc_id)
            .count(),
        2
    );
}

#[tokio::test]
async fn attachments_are_read_as_images_only_when_allowed() {
    let f = fixture().await;
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 7];
    let hash = {
        let mut store = f.store.lock().unwrap();
        let added = store
            .add_attachment("plan.png", "image/png", PNG, 2_000)
            .unwrap();
        let block = weile_core::Block {
            id: "img".into(),
            kind: "image".into(),
            props: json!({ "url": added.url, "name": "plan.png", "caption": "" }),
            content: None,
            children: vec![],
        };
        store.save_document(&f.doc_id, &[block], 2_000).unwrap();
        added.attachment.hash
    };
    let mut s = Session::open(&f).await;
    let note = s
        .call("read_note", json!({ "id": f.doc_id, "block_ids": true }))
        .await;
    assert!(
        text(&note).contains(&format!("{{#img}} [Image: plan.png](attachment:{hash})")),
        "{note}"
    );
    let denied = s.call("read_attachment", json!({ "id": hash })).await;
    assert_eq!(denied["isError"], true, "{denied}");
    assert!(
        text(&denied).contains("Reading attachments is not allowed"),
        "{denied}"
    );

    f.allow_files_read.store(true, Ordering::Relaxed);
    let r = s.call("read_attachment", json!({ "id": hash })).await;
    assert_ne!(r["isError"], true, "{r}");
    assert_eq!(r["content"][1]["type"], "image", "{r}");
    assert_eq!(r["content"][1]["mimeType"], "image/png", "{r}");
    // Im Protokoll steht das Dokument, aus dem die Datei kam.
    let log = f.store.lock().unwrap().agent_log(10).unwrap();
    let entry = log
        .iter()
        .find(|e| e.tool == "read_attachment" && e.ok)
        .unwrap();
    assert!(entry.refs.iter().any(|r| r.id == f.doc_id), "{entry:?}");

    // Ändern, Papierkorb, Personen und Dateien anhängen sind ohne Freigabe gesperrt.
    for (tool, args, why) in [
        (
            "edit_note",
            json!({ "id": f.doc_id, "title": "X" }),
            "Changing existing documents",
        ),
        (
            "move_to_trash",
            json!({ "id": f.doc_id }),
            "Moving documents to the trash",
        ),
        (
            "update_person",
            json!({ "id": "p", "company": "X" }),
            "Changing people",
        ),
        (
            "attach_file",
            json!({ "document_id": f.doc_id, "name": "a.txt", "text": "x" }),
            "Adding files",
        ),
    ] {
        let r = s.call(tool, args).await;
        assert_eq!(r["isError"], true, "{tool}: {r}");
        assert!(
            text(&r).contains(&format!("{why} is not allowed")),
            "{tool}: {r}"
        );
    }
    assert_eq!(
        f.store.lock().unwrap().get_meta(&f.doc_id).unwrap().title,
        "Wattturnier Planung"
    );
    let dir = f
        .store
        .lock()
        .unwrap()
        .attachments_dir()
        .unwrap()
        .to_path_buf();
    let _ = std::fs::remove_dir_all(dir);
}

/// Eine Datei wird gehasht und geschrieben, bevor `attach_file` die Bibliothek belegt: Schon die
/// erste Prüfung unter ihrer Sperre (ist das Dokument offen?) findet sie fertig vor.
#[tokio::test]
async fn attached_files_are_written_before_the_library_is_locked() {
    let f = fixture().await;
    f.allow_files.store(true, Ordering::Relaxed);
    let mut s = Session::open(&f).await;
    let args = json!({ "document_id": f.doc_id, "name": "a.txt", "text": "Inhalt" });
    let r = s.call("attach_file", args.clone()).await;
    assert_ne!(r["isError"], true, "{r}");
    assert!(f.file_ready.load(Ordering::Relaxed));
    let dir = {
        let s = f.store.lock().unwrap();
        s.attachments_dir().unwrap().to_path_buf()
    };
    let left = || std::fs::read_dir(dir.join(".part")).unwrap().count();
    assert_eq!(left(), 0);
    // Abgewiesen: Die geschriebene Datei verschwindet wieder.
    f.open.lock().unwrap().push(f.doc_id.clone());
    let r = s.call("attach_file", args).await;
    assert_eq!(r["isError"], true, "{r}");
    assert!(f.file_ready.load(Ordering::Relaxed));
    assert_eq!(left(), 0);
    let _ = std::fs::remove_dir_all(dir);
}
