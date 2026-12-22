//! Das Programm selbst als Brücke, so wie Claude Desktop es startet.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Ohne laufendes Weile, ohne Bildschirm und mit leerem Benutzerordner: Auf stdout stehen nur
/// MCP-Nachrichten, und mit stdin endet auch das Programm.
#[test]
fn program_serves_mcp_over_stdio() {
    let home = std::env::temp_dir().join(format!("weile-stdio-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_weile"))
        .arg("--mcp-stdio")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in stdout.lines() {
            let _ = tx.send(line.unwrap());
        }
    });
    let mut send = |msg: Value| writeln!(stdin, "{msg}").unwrap();
    let answer = || -> Value {
        let line = rx.recv_timeout(Duration::from_secs(30)).expect("Antwort");
        let msg: Value = serde_json::from_str(&line).unwrap_or_else(|_| panic!("{line}"));
        assert_eq!(msg["jsonrpc"], "2.0", "{line}");
        msg
    };

    send(json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }
    }));
    assert_eq!(answer()["result"]["serverInfo"]["name"], "weile");
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    let list = answer();
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "search_notes"), "{list}");
    send(json!({
        "jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": { "name": "list_notes", "arguments": {} }
    }));
    let call = answer();
    // Unter Windows gilt der umgebogene Benutzerordner nicht: Dort könnte ein echtes Weile Dev laufen.
    if cfg!(not(windows)) {
        assert_eq!(call["result"]["isError"], true, "{call}");
    }

    drop(stdin);
    let end = Instant::now() + Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > end {
            let _ = child.kill();
            panic!("läuft nach dem Ende von stdin weiter");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(0));
    assert_eq!(rx.recv().ok(), None);
    let _ = std::fs::remove_dir_all(&home);
}
