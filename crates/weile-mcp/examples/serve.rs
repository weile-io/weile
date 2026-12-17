//! Startet den MCP-Server ohne die App, für Tests mit echten Clients:
//! `cargo run -p weile-mcp --example serve -- <datenbank> [port]`
//! Gibt Adresse und Token aus; alles ist erlaubt. Dateien per Pfad aus dem Ordner in
//! `WEILE_IMPORT_DIR`, Anhänge in `<datenbank>.attachments/`.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("Pfad zur Datenbank angeben");
    let port = args.next().map(|p| p.parse().expect("Port")).unwrap_or(0);
    let store = weile_core::Store::open(std::path::Path::new(&path))
        .expect("Datenbank")
        .with_attachments_dir(format!("{path}.attachments").into());
    let shared = weile_mcp::Shared {
        store: Arc::new(Mutex::new(store)),
        allow_write: Arc::new(AtomicBool::new(true)),
        allow_people: Arc::new(AtomicBool::new(true)),
        allow_edit: Arc::new(AtomicBool::new(true)),
        allow_trash: Arc::new(AtomicBool::new(true)),
        allow_people_edit: Arc::new(AtomicBool::new(true)),
        allow_files_read: Arc::new(AtomicBool::new(true)),
        allow_files: Arc::new(AtomicBool::new(true)),
        import_dir: Arc::new(Mutex::new(
            std::env::var_os("WEILE_IMPORT_DIR").map(Into::into),
        )),
        is_open: Arc::new(|_: &str| false),
        people_details: Arc::new(AtomicBool::new(true)),
        on_change: Arc::new(|id: &str| eprintln!("geändert: {id}")),
        on_access: Arc::new(|| {}),
    };
    let token = weile_mcp::new_token();
    let server = weile_mcp::start(shared, port, token.clone())
        .await
        .expect("Start");
    println!("{}\n{}", server.url(), token);
    std::future::pending::<()>().await;
}
