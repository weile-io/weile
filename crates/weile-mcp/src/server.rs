//! MCP-Server: verbindet die Werkzeuge aus `tools` mit `rmcp`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ServerHandler};
use weile_core::Store;

use crate::people::{self, CreatePersonArgs, PeopleArgs, PersonArgs};
use crate::time;
use crate::tools::{
    self, AroundArgs, CreateArgs, HistoryArgs, ListArgs, ReadArgs, SearchArgs, ToolResult,
    TopicsArgs,
};

/// Wird nach jeder Änderung durch einen Agenten mit der ID des neuen Dokuments bzw. der neuen
/// Person aufgerufen (die App lädt daraufhin Timeline und Personenliste neu).
pub type OnChange = Arc<dyn Fn(&str) + Send + Sync>;

/// Gemeinsamer Zustand aller Verbindungen.
#[derive(Clone)]
pub struct Shared {
    pub store: Arc<Mutex<Store>>,
    /// Darf der Agent neue Dokumente anlegen? Wirkt sofort, ohne Neustart des Servers.
    pub allow_write: Arc<AtomicBool>,
    /// Darf der Agent Kontaktdaten von Personen lesen (E-Mail, Telefon, Adresse …)? Wirkt sofort.
    pub people_details: Arc<AtomicBool>,
    pub on_change: OnChange,
}

/// Anweisungen und Ausgaben für Agenten sind immer Englisch (F24), unabhängig von der Sprache
/// der Oberfläche: Sprachmodelle verstehen beides, und Werkzeugbeschreibungen stehen als
/// Attribute fest im Code. Notizinhalte bleiben, wie der Nutzer sie geschrieben hat.
const INSTRUCTIONS: &str = "\
Weile is a notes app in which every note is pinned to a point in time (its anchor time). \
Temporal context is the main organizing principle: what was written around the same time, or \
edited at the same time? On top of that come tags (#tag) and links between documents. \
Topics are documents without a point in time that hold what is generally true, for example about \
a project; notes link to them. `list_topics` lists them, `context_around` with a topic's ID shows \
the notes that mention it. \
Notes are usually written in the user's language (often German).\n\
How to work: find documents with `search_notes` or `list_notes`, read them with `read_note`, and \
get the temporal context of a document or a point in time with `context_around`. Links in the \
text look like [[Title]](weile:ID); open the ID with `read_note`. \
Times are ISO 8601; without an offset, the user's local time zone applies. \
Documents in the trash and documents tagged #privat or #private are not visible.\n\
People: mentioned people appear in notes as [@Name](person:ID). `read_person` shows company, \
department, position, the notes that mention the person and changes over time; with `at` (for \
example the anchor time of a note) the state at that time. Contact details only if the user has \
allowed them. `search_people` finds people by name, company and department.";

#[derive(Clone)]
pub struct WeileServer {
    shared: Shared,
    tool_router: ToolRouter<Self>,
}

impl WeileServer {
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
            .map_err(|_| "Database locked".to_string())?;
        // Fehlertexte aus weile-core auf Englisch, wie alle Ausgaben für Agenten.
        weile_core::i18n::with_lang(weile_core::i18n::Lang::En, || f(&mut store))
    }

    fn check_write(&self) -> Result<(), String> {
        if self.shared.allow_write.load(Ordering::Relaxed) {
            Ok(())
        } else {
            Err("Creating is not allowed in Weile (Settings → Access for AI agents).".into())
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

#[tool_router]
impl WeileServer {
    #[tool(
        description = "Full-text search across all notes (title and text). Returns title, anchor \
                       time, tags, ID and a text snippet with the matches marked.",
        annotations(read_only_hint = true)
    )]
    fn search_notes(&self, Parameters(a): Parameters<SearchArgs>) -> ToolResult {
        self.with(|s| tools::search(s, a))
    }

    #[tool(
        description = "Notes in a time range (by anchor time), newest first, optionally filtered by \
                       tag. Good for questions like “what did I write down last week?”.",
        annotations(read_only_hint = true)
    )]
    fn list_notes(&self, Parameters(a): Parameters<ListArgs>) -> ToolResult {
        let tz = time::local_tz();
        self.with(|s| tools::list_notes(s, a, &tz))
    }

    #[tool(
        description = "Topics: documents without a point in time (e.g. general notes on a \
                       project), most recently active first, with the number of notes linking \
                       to each. Read one with `read_note`.",
        annotations(read_only_hint = true)
    )]
    fn list_topics(&self, Parameters(a): Parameters<TopicsArgs>) -> ToolResult {
        self.with(|s| tools::list_topics(s, a))
    }

    #[tool(
        description = "Read a note or topic as Markdown, with title, anchor time and tags. With `at`, the \
                       state at an earlier point in time (every change is versioned).",
        annotations(read_only_hint = true)
    )]
    fn read_note(&self, Parameters(a): Parameters<ReadArgs>) -> ToolResult {
        let tz = time::local_tz();
        self.with(|s| tools::read_note(s, a, &tz))
    }

    #[tool(
        description = "Temporal context: for a document (`id`), the notes with a nearby anchor \
                       time, the notes edited in the same periods and the documents linking to \
                       it; for a point in time (`time`), the notes in the window around it.",
        annotations(read_only_hint = true)
    )]
    fn context_around(&self, Parameters(a): Parameters<AroundArgs>) -> ToolResult {
        let tz = time::local_tz();
        self.with(|s| tools::context_around(s, a, &tz))
    }

    #[tool(
        description = "Search people (name, company, department, position) or, without `query`, \
                       list all of them along with the existing companies. Returns name, role \
                       and ID.",
        annotations(read_only_hint = true)
    )]
    fn search_people(&self, Parameters(a): Parameters<PeopleArgs>) -> ToolResult {
        let details = self.shared.people_details.load(Ordering::Relaxed);
        self.with(|s| people::search_people(s, a, details))
    }

    #[tool(
        description = "Read a person: company, department, position, the notes that mention them \
                       and changes over time. With `at`, the state at an earlier point in time. \
                       Contact details only if the user has allowed them.",
        annotations(read_only_hint = true)
    )]
    fn read_person(&self, Parameters(a): Parameters<PersonArgs>) -> ToolResult {
        let details = self.shared.people_details.load(Ordering::Relaxed);
        let tz = time::local_tz();
        self.with(|s| people::read_person(s, a, details, &tz))
    }

    #[tool(
        description = "Create a new person (existing people are never changed; if one with the \
                       same name or email already exists, nothing is created). Only possible if \
                       the user has allowed creating in Weile.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false
        )
    )]
    fn create_person(&self, Parameters(a): Parameters<CreatePersonArgs>) -> ToolResult {
        self.check_write()?;
        let (msg, id) = self.with(|s| people::create_person(s, a, now()))?;
        (self.shared.on_change)(&id);
        Ok(msg)
    }

    #[tool(
        description = "Points in time at which a note was edited. Read earlier states with \
                       `read_note` and `at`.",
        annotations(read_only_hint = true)
    )]
    fn note_history(&self, Parameters(a): Parameters<HistoryArgs>) -> ToolResult {
        self.with(|s| tools::history(s, a))
    }

    #[tool(
        description = "Create a new note (existing notes are never changed). Only possible if the \
                       user has allowed it in Weile.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false
        )
    )]
    fn create_note(&self, Parameters(a): Parameters<CreateArgs>) -> ToolResult {
        self.check_write()?;
        let tz = time::local_tz();
        let (msg, id) = self.with(|s| tools::create_note(s, a, &tz, now()))?;
        (self.shared.on_change)(&id);
        Ok(msg)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for WeileServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("weile", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}
