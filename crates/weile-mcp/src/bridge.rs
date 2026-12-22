//! Brücke für Claude Desktop: `weile --mcp-stdio` spricht über stdin/stdout MCP und reicht jeden
//! Werkzeugaufruf an das laufende Weile weiter (HTTP auf 127.0.0.1, siehe [`crate::http`]).
//!
//! - Werkzeugliste und Anweisungen kommen aus dem Programm selbst. Claude Desktop liest sie nur beim
//!   eigenen Start; so darf es vor Weile starten.
//! - Jeder Aufruf liest [`Endpoint`] neu und nimmt eine frische Verbindung. Ein Neustart von Weile,
//!   ein neues Token oder ein anderer Port wirken deshalb sofort.
//! - Ein Aufruf geht höchstens einmal hinaus: Wiederholt würde er womöglich zweimal schreiben.
//!
//! Freigaben, `#privat` und Zugriffsprotokoll bleiben Sache des Servers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ServerConfig,
};
use rmcp::service::{RequestContext, RunningService, ServiceError};
use rmcp::transport::common::client_side_sse::SseRetryPolicy;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::{tool_handler, ErrorData, RoleClient, RoleServer, ServerHandler, ServiceExt};

use crate::endpoint::Endpoint;
use crate::server::{self, WeileServer};

/// Der Handschlag mit Weile braucht keine Bibliothek und ist sofort fertig. Antwortet so lange
/// niemand, hängt das Programm oder am Port lauscht ein anderes.
const CONNECT_LIMIT: Duration = Duration::from_secs(10);
/// Größte Antwort. Ein Anhang (höchstens 10 MB, `files::MAX_READ`) wird als Base64 ein Drittel größer.
const MAX_RESPONSE: usize = 32 * 1024 * 1024;

const NOT_RUNNING: &str = "Weile is not running, or access for AI agents is turned off. Ask the \
user to start Weile and check Settings → AI agents.";

#[derive(Clone)]
pub struct Bridge {
    config_dir: PathBuf,
    tool_router: ToolRouter<WeileServer>,
}

impl Bridge {
    /// `config_dir`: Konfigurationsordner der App, in dem sie [`Endpoint`] ablegt.
    pub fn new(config_dir: PathBuf) -> Self {
        Self {
            config_dir,
            tool_router: server::tools(),
        }
    }
}

/// Bricht der Ereignisstrom einer Antwort ab, versuchte `rmcp` sonst ohne Ende, ihn fortzusetzen, und
/// Claude wartete mit. Weile setzt nichts fort: Der Aufruf ist dann offen (siehe `call_tool`).
#[derive(Debug)]
struct NoResume;

impl SseRetryPolicy for NoResume {
    fn retry(&self, _current_times: usize) -> Option<Duration> {
        None
    }
}

/// Verbindung zum laufenden Weile.
async fn connect(endpoint: Endpoint) -> Result<RunningService<RoleClient, ()>, String> {
    // Ohne Proxy: Er erreicht diesen Rechner nicht und bekäme das Token zu sehen.
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;
    let mut config = StreamableHttpClientTransportConfig::with_uri(endpoint.url)
        .auth_header(endpoint.token)
        .reinit_on_expired_session(false)
        .max_sse_event_size(MAX_RESPONSE)
        .max_json_response_size(MAX_RESPONSE);
    config.retry_config = Arc::new(NoResume);
    let transport = StreamableHttpClientTransport::with_client(http, config);
    match tokio::time::timeout(CONNECT_LIMIT, ().serve(transport)).await {
        Ok(connected) => connected.map_err(|e| e.to_string()),
        Err(_) => Err("no answer".into()),
    }
}

fn failure(text: impl Into<String>) -> CallToolResponse {
    CallToolResult::error(vec![ContentBlock::text(text)]).into()
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Bridge {
    fn get_info(&self) -> ServerConfig {
        server::info()
    }

    async fn call_tool(
        &self,
        mut request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(endpoint) = Endpoint::read(&self.config_dir) else {
            return Ok(failure(NOT_RUNNING));
        };
        let mut weile = match connect(endpoint).await {
            Ok(weile) => weile,
            Err(e) => {
                eprintln!("weile: {e}");
                return Ok(failure(NOT_RUNNING));
            }
        };
        // Gilt für die Verbindung zu Claude (Protokollfassung, Fortschritt), nicht für diese.
        request.meta = None;
        let result = weile.call_tool_once(request).await;
        let _ = weile.close().await;
        match result {
            Ok(response) => Ok(response),
            Err(ServiceError::McpError(e)) => Err(e),
            Err(e) => Ok(failure(format!(
                "The connection to Weile broke off. The call may have been carried out; check \
                 before repeating it. ({e})"
            ))),
        }
    }
}

/// Läuft, bis Claude Desktop stdin schließt. Auf stdout stehen nur MCP-Nachrichten.
pub async fn run_stdio(config_dir: PathBuf) -> Result<(), String> {
    let service = Bridge::new(config_dir)
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|e| e.to_string())?;
    service.waiting().await.map_err(|e| e.to_string())?;
    Ok(())
}
