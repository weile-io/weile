//! MCP-Server: verbindet die Werkzeuge aus `tools` mit `rmcp`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ServerHandler};
use weile_core::Store;

use crate::edit::{self, AppendArgs, UpdateTaskArgs};
use crate::people::{self, CreatePersonArgs, PeopleArgs, PersonArgs};
use crate::tasks::{self, TagsArgs, TasksArgs};
use crate::time;
use crate::tools::{
    self, AroundArgs, CreateArgs, CreateTopicArgs, HistoryArgs, ListArgs, ReadArgs, SearchArgs,
    ToolResult, TopicsArgs,
};

/// Wird nach jeder Änderung durch einen Agenten mit der ID des neuen Dokuments bzw. der neuen
/// Person aufgerufen (die App lädt daraufhin Timeline und Personenliste neu).
pub type OnChange = Arc<dyn Fn(&str) + Send + Sync>;

/// Wird nach jedem Werkzeugaufruf aufgerufen, nachdem er protokolliert ist (die App zeigt das
/// Zugriffsprotokoll dann neu an).
pub type OnAccess = Arc<dyn Fn() + Send + Sync>;

/// Hat der Nutzer das Dokument gerade in der App offen? Dann darf ein Agent es nicht ändern.
/// Wird bei gesperrtem Store gefragt; die App meldet ein Dokument an, bevor sie es lädt.
pub type IsOpen = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Gemeinsamer Zustand aller Verbindungen. Die Freigaben wirken sofort, ohne Neustart.
#[derive(Clone)]
pub struct Shared {
    pub store: Arc<Mutex<Store>>,
    /// Darf der Agent neue Notizen und Themen anlegen?
    pub allow_write: Arc<AtomicBool>,
    /// Darf der Agent neue Personen anlegen?
    pub allow_people: Arc<AtomicBool>,
    /// Darf der Agent bestehende Dokumente ändern (Aufgaben, Text anhängen)?
    pub allow_edit: Arc<AtomicBool>,
    pub is_open: IsOpen,
    /// Darf der Agent Kontaktdaten von Personen lesen (E-Mail, Telefon, Adresse …)? Wirkt sofort.
    pub people_details: Arc<AtomicBool>,
    pub on_change: OnChange,
    pub on_access: OnAccess,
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
allowed them. `search_people` finds people by name, company and department.\n\
Tasks are checklist items in notes and topics, with a phase (open, in progress, waiting, done, \
archived) and an optional due date: `list_tasks` answers questions like “what is overdue?” or \
“what am I waiting for?”. `list_tags` shows the tags in use.\n\
Writing needs the user's permission in Weile, separately for creating notes and topics, creating \
people and changing existing documents. Changes never delete anything: `update_task` sets a \
task's phase or due date, `append_to_note` adds text at the end, and every change is kept in the \
history. A document the user has open in Weile cannot be changed. Everything an agent writes is \
marked as written by an agent. Link to existing documents with [[Title]](weile:ID) and to people \
with [@Name](person:ID); don't create a topic or person that already exists.\n\
Every tool call is recorded in an access log that the user can see in Weile.";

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

    /// Protokolliert einen Aufruf (Werkzeug, Angaben, und welche Dokumente und Personen die
    /// Ausgabe enthielt) und gibt das Ergebnis unverändert zurück. Ein Fehler beim Protokollieren
    /// lässt den Aufruf nicht scheitern.
    fn logged(&self, tool: &str, args: String, result: ToolResult) -> ToolResult {
        let refs = match &result {
            Ok(out) => weile_core::agent_log::ids_in(out),
            Err(_) => Vec::new(),
        };
        let ok = result.is_ok();
        if let Ok(mut store) = self.shared.store.lock() {
            let _ = store.record_agent_call(now(), tool, &args, ok, &refs);
        }
        (self.shared.on_access)();
        result
    }

    fn check(flag: &AtomicBool, what: &str) -> Result<(), String> {
        if flag.load(Ordering::Relaxed) {
            Ok(())
        } else {
            Err(format!(
                "{what} is not allowed in Weile (Settings → Access for AI agents)."
            ))
        }
    }

    fn check_write(&self) -> Result<(), String> {
        Self::check(&self.shared.allow_write, "Creating notes and topics")
    }

    fn check_people(&self) -> Result<(), String> {
        Self::check(&self.shared.allow_people, "Creating people")
    }

    fn check_edit(&self) -> Result<(), String> {
        Self::check(&self.shared.allow_edit, "Changing existing documents")
    }

    /// Schreibt mit `f`, meldet das geänderte Dokument bzw. die Person und protokolliert.
    fn write(
        &self,
        tool: &str,
        args: String,
        allowed: Result<(), String>,
        f: impl FnOnce(&mut Store) -> Result<(String, String), String>,
    ) -> ToolResult {
        let r = allowed.and_then(|_| {
            let (msg, id) = self.with(f)?;
            (self.shared.on_change)(&id);
            Ok(msg)
        });
        self.logged(tool, args, r)
    }
}

/// Angaben eines Aufrufs für das Protokoll (JSON).
fn summary<T: serde::Serialize>(args: &T) -> String {
    serde_json::to_string(args).unwrap_or_default()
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
        let args = summary(&a);
        let r = self.with(|s| tools::search(s, a));
        self.logged("search_notes", args, r)
    }

    #[tool(
        description = "Notes in a time range (by anchor time), newest first, optionally filtered by \
                       tag. Good for questions like “what did I write down last week?”.",
        annotations(read_only_hint = true)
    )]
    fn list_notes(&self, Parameters(a): Parameters<ListArgs>) -> ToolResult {
        let args = summary(&a);
        let tz = time::local_tz();
        let r = self.with(|s| tools::list_notes(s, a, &tz));
        self.logged("list_notes", args, r)
    }

    #[tool(
        description = "Topics: documents without a point in time (e.g. general notes on a \
                       project), most recently active first, with the number of notes linking \
                       to each. Read one with `read_note`.",
        annotations(read_only_hint = true)
    )]
    fn list_topics(&self, Parameters(a): Parameters<TopicsArgs>) -> ToolResult {
        let args = summary(&a);
        let r = self.with(|s| tools::list_topics(s, a));
        self.logged("list_topics", args, r)
    }

    #[tool(
        description = "Tasks (checklist items in notes and topics) with their phase, due date \
                       and document. By default everything not done yet, due dates first \
                       (overdue ones are marked); filter by phase, due date or text.",
        annotations(read_only_hint = true)
    )]
    fn list_tasks(&self, Parameters(a): Parameters<TasksArgs>) -> ToolResult {
        let args = summary(&a);
        let tz = time::local_tz();
        let r = self.with(|s| tasks::list_tasks(s, a, &tz, now()));
        self.logged("list_tasks", args, r)
    }

    #[tool(
        description = "The tags in use, with the number of documents carrying each, most used \
                       first. Filter notes by tag with `list_notes` (`tag`) or `search_notes` \
                       (`#tag`).",
        annotations(read_only_hint = true)
    )]
    fn list_tags(&self, Parameters(a): Parameters<TagsArgs>) -> ToolResult {
        let args = summary(&a);
        let r = self.with(|s| tasks::list_tags(s, a));
        self.logged("list_tags", args, r)
    }

    #[tool(
        description = "Read a note or topic as Markdown, with title, anchor time and tags. With `at`, the \
                       state at an earlier point in time (every change is versioned).",
        annotations(read_only_hint = true)
    )]
    fn read_note(&self, Parameters(a): Parameters<ReadArgs>) -> ToolResult {
        let args = summary(&a);
        let tz = time::local_tz();
        let r = self.with(|s| tools::read_note(s, a, &tz));
        self.logged("read_note", args, r)
    }

    #[tool(
        description = "Temporal context: for a document (`id`), the notes with a nearby anchor \
                       time, the notes edited in the same periods and the documents linking to \
                       it; for a point in time (`time`), the notes in the window around it.",
        annotations(read_only_hint = true)
    )]
    fn context_around(&self, Parameters(a): Parameters<AroundArgs>) -> ToolResult {
        let args = summary(&a);
        let tz = time::local_tz();
        let r = self.with(|s| tools::context_around(s, a, &tz));
        self.logged("context_around", args, r)
    }

    #[tool(
        description = "Search people (name, company, department, position) or, without `query`, \
                       list all of them along with the existing companies. Returns name, role \
                       and ID.",
        annotations(read_only_hint = true)
    )]
    fn search_people(&self, Parameters(a): Parameters<PeopleArgs>) -> ToolResult {
        let args = summary(&a);
        let details = self.shared.people_details.load(Ordering::Relaxed);
        let r = self.with(|s| people::search_people(s, a, details));
        self.logged("search_people", args, r)
    }

    #[tool(
        description = "Read a person: company, department, position, the notes that mention them \
                       and changes over time. With `at`, the state at an earlier point in time. \
                       Contact details only if the user has allowed them.",
        annotations(read_only_hint = true)
    )]
    fn read_person(&self, Parameters(a): Parameters<PersonArgs>) -> ToolResult {
        let args = summary(&a);
        let details = self.shared.people_details.load(Ordering::Relaxed);
        let tz = time::local_tz();
        let r = self.with(|s| people::read_person(s, a, details, &tz));
        self.logged("read_person", args, r)
    }

    #[tool(
        description = "Create a new person (existing people are never changed; if one with the \
                       same name or email already exists, nothing is created). Only possible if \
                       the user has allowed creating people in Weile.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false
        )
    )]
    fn create_person(&self, Parameters(a): Parameters<CreatePersonArgs>) -> ToolResult {
        let args = summary(&a);
        self.write("create_person", args, self.check_people(), |s| {
            people::create_person(s, a, now())
        })
    }

    #[tool(
        description = "Points in time at which a note was edited. Read earlier states with \
                       `read_note` and `at`.",
        annotations(read_only_hint = true)
    )]
    fn note_history(&self, Parameters(a): Parameters<HistoryArgs>) -> ToolResult {
        let args = summary(&a);
        let r = self.with(|s| tools::history(s, a));
        self.logged("note_history", args, r)
    }

    #[tool(
        description = "Create a new note, pinned to a point in time. Only possible if the user \
                       has allowed creating notes and topics in Weile.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false
        )
    )]
    fn create_note(&self, Parameters(a): Parameters<CreateArgs>) -> ToolResult {
        let args = summary(&a);
        let tz = time::local_tz();
        self.write("create_note", args, self.check_write(), |s| {
            tools::create_note(s, a, &tz, now())
        })
    }

    #[tool(
        description = "Create a new topic: a document without a point in time for what is \
                       generally true, e.g. about a project. If a topic with the same title \
                       exists, nothing is created. Only possible if the user has allowed \
                       creating notes and topics in Weile.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false
        )
    )]
    fn create_topic(&self, Parameters(a): Parameters<CreateTopicArgs>) -> ToolResult {
        let args = summary(&a);
        self.write("create_topic", args, self.check_write(), |s| {
            tools::create_topic(s, a, &time::local_tz_name(), now())
        })
    }

    #[tool(
        description = "Change a task: set its phase (e.g. done or waiting) and/or its due date. \
                       Get the IDs from `list_tasks`. Not possible while the user has the \
                       document open in Weile. Only possible if the user has allowed changing \
                       existing documents in Weile; the previous state stays in the history.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    fn update_task(&self, Parameters(a): Parameters<UpdateTaskArgs>) -> ToolResult {
        let args = summary(&a);
        let tz = time::local_tz();
        let is_open = self.shared.is_open.clone();
        self.write("update_task", args, self.check_edit(), |s| {
            edit::update_task(s, a, &*is_open, &tz, now())
        })
    }

    #[tool(
        description = "Append text (Markdown, e.g. new tasks) at the end of an existing note or \
                       topic; nothing in it is changed or removed. Not possible while the user \
                       has the document open in Weile. Only possible if the user has allowed \
                       changing existing documents in Weile.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false
        )
    )]
    fn append_to_note(&self, Parameters(a): Parameters<AppendArgs>) -> ToolResult {
        let args = summary(&a);
        let is_open = self.shared.is_open.clone();
        self.write("append_to_note", args, self.check_edit(), |s| {
            edit::append_to_note(s, a, &*is_open, now())
        })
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
