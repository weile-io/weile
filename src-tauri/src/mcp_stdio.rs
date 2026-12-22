//! `weile --mcp-stdio`: Weile als Brücke für Claude Desktop (siehe `weile_mcp::bridge`).
//!
//! Claude Desktop startet lokale MCP-Server als Programm und spricht über stdin/stdout mit ihnen.
//! In dieser Betriebsart gibt es weder Fenster noch Einzelinstanz, und die Bibliothek bleibt zu: Die
//! Aufrufe gehen an das laufende Weile derselben Umgebung.

pub const ARG: &str = "--mcp-stdio";

pub fn requested() -> bool {
    std::env::args_os().skip(1).any(|a| a == ARG)
}

/// Läuft, bis stdin endet; gibt den Exitcode zurück. `identifier` bestimmt die Umgebung (`env`).
pub fn run(identifier: &str) -> i32 {
    // Derselbe Ordner wie Tauris `app_config_dir`, das es ohne App nicht gibt.
    let Some(config) = dirs::config_dir() else {
        eprintln!("weile: no config directory");
        return 1;
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let result = runtime
        .map_err(|e| e.to_string())
        .and_then(|rt| rt.block_on(weile_mcp::bridge::run_stdio(config.join(identifier))));
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("weile: {e}");
            1
        }
    }
}
