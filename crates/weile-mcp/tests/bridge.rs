//! Die Brücke für Claude Desktop: nach vorn ein MCP-Server (hier über eine Röhre statt über stdio),
//! nach hinten der HTTP-Server der App.

#[path = "support/fixture.rs"]
mod fixture;

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use fixture::{fixture, Fixture};
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};
use weile_mcp::bridge::Bridge;
use weile_mcp::endpoint::Endpoint;

/// Konfigurationsordner, in dem die App `agent.json` ablegt.
struct Config(PathBuf);

impl Config {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("weile-bridge-{}", weile_mcp::new_token())))
    }

    fn points_to(&self, f: &Fixture) {
        self.write(&f.url, &f.token);
    }

    fn write(&self, url: &str, token: &str) {
        let (url, token) = (url.into(), token.into());
        Endpoint { url, token }.write(&self.0).unwrap();
    }
}

impl Drop for Config {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Client = RunningService<RoleClient, ()>;

/// Claude Desktop, verbunden mit einer Brücke.
async fn claude(config: &Config) -> Client {
    let (near, far) = tokio::io::duplex(64 * 1024);
    let bridge = Bridge::new(config.0.clone());
    tokio::spawn(async move {
        let _ = bridge.serve(far).await.unwrap().waiting().await;
    });
    ().serve(near).await.unwrap()
}

async fn call(c: &Client, tool: &'static str, args: Value) -> CallToolResult {
    let args = args.as_object().unwrap().clone();
    c.call_tool(CallToolRequestParams::new(tool).with_arguments(args))
        .await
        .unwrap()
}

fn text(r: &CallToolResult) -> String {
    let texts = r.content.iter().filter_map(|c| c.as_text());
    texts.map(|t| t.text.clone()).collect()
}

fn failed(r: &CallToolResult) -> bool {
    r.is_error == Some(true)
}

#[tokio::test]
async fn lists_the_same_tools_as_the_server_even_without_weile() {
    let f = fixture().await;
    let config = StreamableHttpClientTransportConfig::with_uri(f.url.clone());
    let direct = ()
        .serve(StreamableHttpClientTransport::from_config(
            config.auth_header(f.token.clone()),
        ))
        .await
        .unwrap();
    let c = claude(&Config::new()).await;
    let (ours, theirs) = (
        c.list_all_tools().await.unwrap(),
        direct.list_all_tools().await.unwrap(),
    );
    assert!(ours.iter().any(|t| t.name == "search_notes"));
    assert_eq!(json!(ours), json!(theirs));
    let instructions = |c: &Client| c.peer_info().unwrap().instructions.clone().unwrap();
    assert_eq!(instructions(&c), instructions(&direct));
}

#[tokio::test]
async fn call_reaches_the_app() {
    let (f, config) = (fixture().await, Config::new());
    config.points_to(&f);
    let r = call(&claude(&config).await, "list_notes", json!({})).await;
    assert!(!failed(&r), "{r:?}");
    assert!(text(&r).contains("Wattturnier Planung"), "{r:?}");
    assert_eq!(f.accesses.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn says_so_when_weile_is_not_running() {
    let config = Config::new();
    let c = claude(&config).await;
    let r = call(&c, "list_notes", json!({})).await;
    assert!(
        failed(&r) && text(&r).contains("Weile is not running"),
        "{r:?}"
    );

    // Rest eines Absturzes: Die Datei ist da, der Port tot.
    let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", dead.local_addr().unwrap());
    drop(dead);
    config.write(&url, &"t".repeat(64));
    let r = call(&c, "list_notes", json!({})).await;
    assert!(
        failed(&r) && text(&r).contains("Weile is not running"),
        "{r:?}"
    );
}

#[tokio::test]
async fn works_once_weile_starts() {
    let config = Config::new();
    let c = claude(&config).await;
    assert!(failed(&call(&c, "list_notes", json!({})).await));
    let f = fixture().await;
    config.points_to(&f);
    let r = call(&c, "list_notes", json!({})).await;
    assert!(!failed(&r), "{r:?}");
}

#[tokio::test]
async fn follows_a_new_token_and_port() {
    let (old, config) = (fixture().await, Config::new());
    config.points_to(&old);
    let c = claude(&config).await;
    assert!(!failed(&call(&c, "list_notes", json!({})).await));
    let new = fixture().await;
    assert_ne!((&old.url, &old.token), (&new.url, &new.token));
    config.points_to(&new);
    drop(old);
    let r = call(&c, "list_notes", json!({})).await;
    assert!(!failed(&r), "{r:?}");
    assert_eq!(new.accesses.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn refused_calls_stay_refused() {
    let (f, config) = (fixture().await, Config::new());
    config.points_to(&f);
    let r = call(
        &claude(&config).await,
        "create_note",
        json!({ "text": "x" }),
    )
    .await;
    assert!(failed(&r), "{r:?}");
    assert!(
        text(&r).contains("Creating notes and topics is not allowed"),
        "{r:?}"
    );
}

#[tokio::test]
async fn large_attachment_comes_through() {
    let (f, config) = (fixture().await, Config::new());
    config.points_to(&f);
    f.allow_files_read.store(true, Ordering::Relaxed);
    let bytes: Vec<u8> = (0..10 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    let hash = f.attach("plan.png", "image/png", &bytes);
    let r = call(
        &claude(&config).await,
        "read_attachment",
        json!({ "id": hash }),
    )
    .await;
    assert!(!failed(&r), "{}", text(&r));
    let image = r.content.iter().find_map(|c| c.as_image()).unwrap();
    let got = base64::engine::general_purpose::STANDARD.decode(&image.data);
    assert!(got.unwrap() == bytes, "Inhalt verändert");
    f.remove_files();
}

/// Weile wird beendet (oder der Zugang ausgeschaltet), während es noch an einem Aufruf arbeitet. Der
/// echte Server hat die Antwort dann schon als Ereignisstrom begonnen; die Brücke darf nicht auf
/// dessen Fortsetzung warten.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn call_ends_when_weile_stops_in_the_middle() {
    let (f, config) = (fixture().await, Config::new());
    config.points_to(&f);
    f.allow_write.store(true, Ordering::Relaxed);
    let c = claude(&config).await;
    // Belegte Bibliothek: Der Aufruf kommt an, wird aber nicht fertig.
    let store = f.store.clone();
    let (locked, is_locked) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let _guard = store.lock().unwrap();
        locked.send(()).unwrap();
        let _ = released.recv();
    });
    is_locked.recv().unwrap();
    let running =
        tokio::spawn(async move { call(&c, "create_note", json!({ "text": "x" })).await });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!running.is_finished());
    drop(f);
    let r = tokio::time::timeout(std::time::Duration::from_secs(8), running).await;
    drop(release);
    holder.join().unwrap();
    let r = r.expect("hängt").unwrap();
    assert!(failed(&r), "{r:?}");
    assert!(text(&r).contains("may have been carried out"), "{r:?}");
}

/// Weile nimmt den Aufruf an und stürzt ab, bevor es antwortet: Er kann gewirkt haben und darf
/// deshalb nicht von selbst wiederholt werden.
#[tokio::test]
async fn broken_connection_is_not_retried() {
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let app = axum::Router::new().route(
        "/mcp",
        axum::routing::post(move |body: String| async move { crashing_app(&body, &count) }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let config = Config::new();
    config.write(&url, &"t".repeat(64));
    let r = call(
        &claude(&config).await,
        "create_note",
        json!({ "text": "x" }),
    )
    .await;
    assert!(failed(&r), "{r:?}");
    assert!(text(&r).contains("may have been carried out"), "{r:?}");
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

fn crashing_app(body: &str, calls: &AtomicUsize) -> Response {
    let msg: Value = serde_json::from_str(body).unwrap();
    let answer = |key: &str, value: Value| {
        let body = json!({ "jsonrpc": "2.0", "id": msg["id"], key: value }).to_string();
        ([(header::CONTENT_TYPE, "application/json")], body).into_response()
    };
    match msg["method"].as_str().unwrap() {
        "initialize" => answer(
            "result",
            json!({
                "protocolVersion": msg["params"]["protocolVersion"],
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "weile", "version": "0" }
            }),
        ),
        "tools/call" => {
            calls.fetch_add(1, Ordering::Relaxed);
            panic!("Absturz mitten im Aufruf");
        }
        m if m.starts_with("notifications/") => StatusCode::ACCEPTED.into_response(),
        _ => answer(
            "error",
            json!({ "code": -32601, "message": "Method not found" }),
        ),
    }
}
