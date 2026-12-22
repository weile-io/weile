//! MCP-Server auf einem freien Port mit einer kleinen Bibliothek, für `http.rs` und `bridge.rs`.

// Nicht jede Testdatei braucht alles.
#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use weile_core::Store;
use weile_mcp::{new_token, start, Shared};

pub struct Fixture {
    pub url: String,
    pub token: String,
    pub store: Arc<Mutex<Store>>,
    pub allow_write: Arc<AtomicBool>,
    pub allow_people: Arc<AtomicBool>,
    pub allow_edit: Arc<AtomicBool>,
    pub allow_files_read: Arc<AtomicBool>,
    pub allow_files: Arc<AtomicBool>,
    /// Bei der letzten Frage, ob ein Dokument offen ist, lag schon eine geschriebene Datei bereit.
    pub file_ready: Arc<AtomicBool>,
    pub people_details: Arc<AtomicBool>,
    /// Dokumente, die „in der App offen“ sind.
    pub open: Arc<Mutex<Vec<String>>>,
    pub changed: Arc<Mutex<Vec<String>>>,
    pub accesses: Arc<std::sync::atomic::AtomicUsize>,
    pub doc_id: String,
    _server: weile_mcp::Running,
}

pub async fn fixture() -> Fixture {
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

impl Fixture {
    /// Hängt ein Bild an das Dokument und gibt seine Kennung zurück.
    pub fn attach(&self, name: &str, mime: &str, bytes: &[u8]) -> String {
        let mut store = self.store.lock().unwrap();
        let added = store.add_attachment(name, mime, bytes, 2_000).unwrap();
        let block = weile_core::Block {
            id: "img".into(),
            kind: "image".into(),
            props: json!({ "url": added.url, "name": name, "caption": "" }),
            content: None,
            children: vec![],
        };
        store.save_document(&self.doc_id, &[block], 2_000).unwrap();
        added.attachment.hash
    }

    pub fn remove_files(&self) {
        let store = self.store.lock().unwrap();
        let _ = std::fs::remove_dir_all(store.attachments_dir().unwrap());
    }
}
