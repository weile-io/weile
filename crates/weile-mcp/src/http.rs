//! HTTP-Seite: Streamable HTTP unter `/mcp`, nur auf 127.0.0.1, mit Bearer-Token.
//!
//! Schutzschichten:
//! - Bindung an die Loopback-Adresse: von anderen Rechnern nicht erreichbar.
//! - `Host`-Prüfung (rmcp, nur Loopback-Namen) gegen DNS-Rebinding.
//! - Jede Anfrage mit `Origin`-Header wird abgewiesen: Webseiten im Browser kommen nicht durch,
//!   Agenten (kein Browser) senden keinen.
//! - Bearer-Token: schützt vor anderen Programmen und Nutzern auf demselben Rechner, die den Port
//!   erreichen, das Token aber nicht kennen.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::Request;
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::serve::ListenerExt;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::server::{Shared, WeileServer};

pub const PATH: &str = "/mcp";

/// Ein laufender Server; `stop()` oder Drop beendet ihn.
pub struct Running {
    pub addr: SocketAddr,
    cancel: CancellationToken,
}

impl Running {
    pub fn url(&self) -> String {
        format!("http://{}{PATH}", self.addr)
    }

    pub fn stop(&self) {
        self.cancel.cancel();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Neues zufälliges Token (32 Byte, hex).
pub fn new_token() -> String {
    let mut buf = [0u8; 32];
    getrandom::fill(&mut buf).expect("Zufallsquelle des Betriebssystems");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// Vergleich in konstanter Zeit (bezogen auf den Inhalt), damit das Token nicht zeichenweise
/// über Antwortzeiten erraten werden kann.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn auth(token: Arc<String>, req: Request, next: Next) -> Response {
    if req.headers().contains_key(header::ORIGIN) {
        return (
            StatusCode::FORBIDDEN,
            "Access from a browser is not allowed",
        )
            .into_response();
    }
    let given = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if !same(given.trim().as_bytes(), token.as_bytes()) {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            "Token missing or wrong",
        )
            .into_response();
    }
    next.run(req).await
}

/// Startet den Server auf `127.0.0.1:port` (0 = freier Port). Muss in einer Tokio-Laufzeit
/// aufgerufen werden.
pub async fn start(shared: Shared, port: u16, token: String) -> std::io::Result<Running> {
    if token.len() < 32 {
        return Err(std::io::Error::other("Token too short"));
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let addr = listener.local_addr()?;
    let cancel = CancellationToken::new();
    let config = StreamableHttpServerConfig::default()
        .with_cancellation_token(cancel.child_token())
        .enforce_origin_validation();
    let service: StreamableHttpService<WeileServer, LocalSessionManager> =
        StreamableHttpService::new(
            move || Ok(WeileServer::new(shared.clone())),
            Default::default(),
            config,
        );
    let token = Arc::new(token);
    let app = axum::Router::new()
        .route_service(PATH, service)
        .layer(middleware::from_fn(move |req, next| {
            auth(token.clone(), req, next)
        }));
    let stop = cancel.clone();
    // TCP_NODELAY: Ohne sie wartet die zweite Schreiboperation einer Antwort (Nagle) auf das
    // verzögerte ACK des Clients – jeder Aufruf kostete so rund 40 ms extra, auch `tools/list`.
    let listener = listener.tap_io(|tcp| {
        let _ = tcp.set_nodelay(true);
    });
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async move { stop.cancelled_owned().await })
            .await;
    });
    Ok(Running { addr, cancel })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_and_long() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }

    #[test]
    fn compares_tokens() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"abcd"));
        assert!(!same(b"", b"a"));
    }
}
