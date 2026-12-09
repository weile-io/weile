//! MCP-Server: verbindet die Werkzeuge aus `tools` mit `rmcp`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use context_core::Store;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ServerHandler};

use crate::time;
use crate::tools::{
    self, AroundArgs, CreateArgs, HistoryArgs, ListArgs, ReadArgs, SearchArgs, ToolResult,
};

/// Wird nach jeder Änderung durch einen Agenten mit der Dokument-ID aufgerufen
/// (die App lädt daraufhin die Timeline neu).
pub type OnChange = Arc<dyn Fn(&str) + Send + Sync>;

/// Gemeinsamer Zustand aller Verbindungen.
#[derive(Clone)]
pub struct Shared {
    pub store: Arc<Mutex<Store>>,
    /// Darf der Agent neue Dokumente anlegen? Wirkt sofort, ohne Neustart des Servers.
    pub allow_write: Arc<AtomicBool>,
    pub on_change: OnChange,
}

const INSTRUCTIONS: &str = "\
context ist eine Notiz-App, in der jedes Dokument an einem Zeitpunkt hängt (Ankerzeit). \
Zeitlicher Zusammenhang ist das wichtigste Ordnungsprinzip: Was wurde um denselben Zeitpunkt \
notiert oder gleichzeitig bearbeitet? Dazu kommen Tags (#tag) und Links zwischen Dokumenten.\n\
Vorgehen: Mit `search_notes` oder `list_notes` Dokumente finden, mit `read_note` lesen, mit \
`context_around` den zeitlichen Zusammenhang eines Dokuments oder Zeitpunkts holen. Links im \
Text haben die Form [[Titel]](context:ID); die ID lässt sich mit `read_note` öffnen. \
Zeitangaben sind ISO 8601; ohne Offset gilt die lokale Zeitzone des Nutzers. \
Dokumente im Papierkorb und mit dem Tag #privat sind nicht sichtbar.";

#[derive(Clone)]
pub struct ContextServer {
    shared: Shared,
    tool_router: ToolRouter<Self>,
}

impl ContextServer {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            tool_router: Self::tool_router(),
        }
    }

    /// Führt `f` mit gesperrtem Store aus. Die Abfragen sind kurz; ein eigener Thread lohnt nicht.
    fn with<T>(&self, f: impl FnOnce(&mut Store) -> Result<T, String>) -> Result<T, String> {
        let mut store = self
            .shared
            .store
            .lock()
            .map_err(|_| "Datenbank gesperrt".to_string())?;
        f(&mut store)
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

#[tool_router]
impl ContextServer {
    #[tool(
        description = "Volltextsuche über alle Notizen (Titel und Text). Liefert Titel, Ankerzeit, \
                       Tags, ID und einen Textausschnitt mit markierten Treffern.",
        annotations(read_only_hint = true)
    )]
    fn search_notes(&self, Parameters(a): Parameters<SearchArgs>) -> ToolResult {
        self.with(|s| tools::search(s, a))
    }

    #[tool(
        description = "Notizen in einem Zeitraum (nach Ankerzeit), neueste zuerst, optional nach Tag \
                       gefiltert. Gut für Fragen wie „was habe ich letzte Woche notiert?“.",
        annotations(read_only_hint = true)
    )]
    fn list_notes(&self, Parameters(a): Parameters<ListArgs>) -> ToolResult {
        let tz = time::local_tz();
        self.with(|s| tools::list_notes(s, a, &tz))
    }

    #[tool(
        description = "Eine Notiz als Markdown lesen, mit Titel, Ankerzeit und Tags. Mit `at` den \
                       Stand zu einem früheren Zeitpunkt (jede Änderung ist versioniert).",
        annotations(read_only_hint = true)
    )]
    fn read_note(&self, Parameters(a): Parameters<ReadArgs>) -> ToolResult {
        let tz = time::local_tz();
        self.with(|s| tools::read_note(s, a, &tz))
    }

    #[tool(
        description = "Zeitlicher Zusammenhang: zu einem Dokument (`id`) die Notizen mit naher \
                       Ankerzeit, die in denselben Zeiträumen bearbeiteten und die verlinkenden \
                       Dokumente; zu einem Zeitpunkt (`time`) die Notizen im Fenster darum.",
        annotations(read_only_hint = true)
    )]
    fn context_around(&self, Parameters(a): Parameters<AroundArgs>) -> ToolResult {
        let tz = time::local_tz();
        self.with(|s| tools::context_around(s, a, &tz))
    }

    #[tool(
        description = "Zeitpunkte, zu denen eine Notiz bearbeitet wurde. Frühere Stände mit \
                       `read_note` und `at` lesen.",
        annotations(read_only_hint = true)
    )]
    fn note_history(&self, Parameters(a): Parameters<HistoryArgs>) -> ToolResult {
        self.with(|s| tools::history(s, a))
    }

    #[tool(
        description = "Neue Notiz anlegen (bestehende werden nie verändert). Nur möglich, wenn der \
                       Nutzer das in context erlaubt hat.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false
        )
    )]
    fn create_note(&self, Parameters(a): Parameters<CreateArgs>) -> ToolResult {
        if !self.shared.allow_write.load(Ordering::Relaxed) {
            return Err(
                "Anlegen ist in context nicht erlaubt (Einstellungen → Zugang für KI-Agenten)."
                    .into(),
            );
        }
        let tz = time::local_tz();
        let (msg, id) = self.with(|s| tools::create_note(s, a, &tz, now()))?;
        (self.shared.on_change)(&id);
        Ok(msg)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for ContextServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("context", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}
