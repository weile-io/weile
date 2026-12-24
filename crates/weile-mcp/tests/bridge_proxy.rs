//! Eigene Testdatei, weil Umgebungsvariablen für den ganzen Prozess gelten.

#[path = "support/fixture.rs"]
mod fixture;

use rmcp::model::CallToolRequestParams;
use rmcp::ServiceExt;
use weile_mcp::bridge::Bridge;
use weile_mcp::endpoint::Endpoint;

/// Ein eingestellter Proxy gilt nicht für das laufende Weile auf demselben Rechner.
#[test]
fn proxy_settings_do_not_apply() {
    // Vor der Laufzeit, solange es nur diesen Thread gibt.
    for key in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        std::env::set_var(key, "http://127.0.0.1:9");
    }
    for key in ["NO_PROXY", "no_proxy"] {
        std::env::remove_var(key);
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let f = fixture::fixture().await;
        let dir = std::env::temp_dir().join(format!("weile-proxy-{}", weile_mcp::new_token()));
        let (url, token) = (f.url.clone(), f.token.clone());
        Endpoint { url, token }.write(&dir).unwrap();
        let (near, far) = tokio::io::duplex(64 * 1024);
        let bridge = Bridge::new(dir.clone());
        tokio::spawn(async move {
            let _ = bridge.serve(far).await.unwrap().waiting().await;
        });
        let c = ().serve(near).await.unwrap();
        let r = c.call_tool(CallToolRequestParams::new("list_notes")).await;
        let _ = std::fs::remove_dir_all(&dir);
        let r = r.unwrap();
        let text = r.content[0].as_text().unwrap().text.clone();
        assert!(text.contains("Wattturnier Planung"), "{text}");
    });
}
