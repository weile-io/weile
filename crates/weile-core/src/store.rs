//! `Store`: alle Operationen auf der Datenbank.

use crate::tr;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row, Transaction};
use serde_json::Value;

use crate::blocks::{self, canonical, extract_with, flatten, normalize_tag, truncate};
use crate::db;
use crate::model::*;
use crate::reminders;
use crate::sync::basis::{is_shown, not_shown, Basis, Mark, Written};
use crate::sync::dag::{bases_json, heads, load_nodes, trash_known, VersionNode};
use crate::sync::deletion::tombstone_document;
use crate::sync::edit::{expect_shown, Change, Drafts, Object};
use crate::sync::held::{hold, release_if_content};
use crate::sync::log::{log_change, ChangeKind};
use crate::sync::materialize::{
    block_marks, flat_fields, flat_from_fields, materialize_document, meta_fields,
    meta_from_fields, refresh_merged, ParseCounter,
};
use crate::sync::peers::has_peers;
use crate::sync::sets;
use crate::sync::stamp::{claim_unassigned, Stamper};
use crate::sync::tree::insert_missing;
use crate::{Error, Result};

/// Änderungen am selben Block innerhalb dieses Fensters werden zu einer Version zusammengefasst.
pub const DEFAULT_COALESCE_MS: i64 = 30_000;
/// Einstellung mit der festen Kennung der Bibliothek (UUID). Steckt in jeder Sicherung mit drin.
pub const LIBRARY_ID_SETTING: &str = "libraryId";
const SNIPPET_CHARS: usize = 200;
const TAG_SEP: char = '\u{1f}';
/// Markierung der Suchtreffer im Auszug (Steuerzeichen, damit sie nicht mit Text kollidieren).
pub const HIT_START: char = '\u{2}';
pub const HIT_END: char = '\u{3}';

/// Spalten von [`DocumentMeta`] (Tabelle `documents` als `d`), gelesen von [`meta_from_row`].
///
/// `+checked` in den Aufgaben-Unterabfragen ist Absicht: Das `+` hält SQLite davon ab,
/// `idx_tasks_checked` zu nehmen. Ohne Statistiken (`ANALYZE`) wählte es sonst diesen Index und lief
/// für jedes Dokument durch alle offenen Aufgaben der Bibliothek statt über den Primärschlüssel
/// `(document_id, block_id)` – bei 20 000 Notizen und 15 000 offenen Aufgaben 11 ms statt 0,03 ms
/// je Dokument, und das in jeder Dokumentliste (Timeline, Suche, Agenten-Werkzeuge).
/// Test: `meta_query_uses_task_primary_key`.
pub(crate) const META_COLS: &str = "d.id, d.title, d.anchor_at, d.anchor_tz, d.snippet, d.created_at, d.updated_at, d.deleted_at, \
     (SELECT group_concat(tag, char(31)) FROM (SELECT DISTINCT tag FROM tags WHERE document_id = d.id ORDER BY tag)), \
     (SELECT count(*) FROM tasks WHERE document_id = d.id AND +checked = 0), \
     (SELECT due_at FROM tasks WHERE document_id = d.id AND +checked = 0 AND due_at IS NOT NULL ORDER BY due_at LIMIT 1), \
     (SELECT due_all_day FROM tasks WHERE document_id = d.id AND +checked = 0 AND due_at IS NOT NULL ORDER BY due_at LIMIT 1), \
     d.kind, d.agent_created, d.agent_changed_at";
/// Tags mit der Zahl ihrer Dokumente (außerhalb des Papierkorbs), ohne Dokumente mit einem Tag
/// aus der JSON-Liste `?1`. Von den Dokumenten aus über den Primärschlüssel von `tags`; `+t.tag`
/// hält SQLite davon ab, über `idx_tags_tag` zu gruppieren und dabei für jede Tag-Zeile in die
/// Tabelle zu springen (20 000 Notizen: 130 ms statt 30–40 ms). Test: `tag_counts_avoid_tag_index`.
const TAG_COUNTS_SQL: &str = "SELECT t.tag, count(DISTINCT t.document_id) \
     FROM documents d JOIN tags t ON t.document_id = d.id \
     WHERE d.deleted_at IS NULL \
       AND d.id NOT IN (SELECT document_id FROM tags WHERE tag IN (SELECT value FROM json_each(?1))) \
     GROUP BY +t.tag ORDER BY 2 DESC, 1";

/// Spalten einer Aufgabe vor `META_COLS` (Tabelle `tasks` als `t`), gelesen von [`task_from_row`].
const TASK_COLS: &str =
    "t.document_id, t.block_id, t.text, t.checked, t.checked_at, t.due_at, t.due_all_day, t.status";

fn task_from_row(r: &Row) -> rusqlite::Result<Task> {
    let status: String = r.get(7)?;
    Ok(Task {
        document_id: r.get(0)?,
        block_id: r.get(1)?,
        text: r.get(2)?,
        checked: r.get(3)?,
        checked_at: r.get(4)?,
        due_at: r.get(5)?,
        due_all_day: r.get(6)?,
        status: TaskStatus::parse(&status).unwrap_or(TaskStatus::Open),
        document: meta_from_row_at(r, 8)?,
    })
}

/// Sucht den Block im Baum eines Dokuments, den eine Änderung von außen meint: eine Aufgabe oder einen Link.
fn find_edited<'a>(
    blocks: &'a mut [Block],
    document_id: &str,
    block_id: &str,
    kind: &str,
) -> Result<&'a mut Block> {
    let block = blocks::find_mut(blocks, block_id).ok_or_else(|| {
        Error::NotFound(tr!(
            "Block {block_id} in Dokument {document_id}",
            "Block {block_id} in document {document_id}"
        ))
    })?;
    if block.kind != kind {
        return Err(Error::Invalid(if kind == blocks::TASK_TYPE {
            tr!(
                "Block {block_id} ist keine Aufgabe",
                "Block {block_id} is not a task"
            )
        } else {
            tr!(
                "Block {block_id} ist kein gespeicherter Link",
                "Block {block_id} is not a saved link"
            )
        }));
    }
    Ok(block)
}

/// Entfernt einen Block; seine Kinder rücken an seine Stelle.
fn remove_block(blocks: &mut Vec<Block>, id: &str) -> bool {
    if let Some(at) = blocks.iter().position(|b| b.id == id) {
        let children = std::mem::take(&mut blocks[at].children);
        blocks.splice(at..=at, children);
        return true;
    }
    blocks.iter_mut().any(|b| remove_block(&mut b.children, id))
}

/// Anzahl der Spalten in `META_COLS` (für Abfragen mit Spalten dahinter).
const META_COL_COUNT: usize = 15;

pub(crate) fn meta_from_row(r: &Row) -> rusqlite::Result<DocumentMeta> {
    meta_from_row_at(r, 0)
}

/// Liest `META_COLS` ab Spalte `o` (für Abfragen, die davor eigene Spalten haben).
fn meta_from_row_at(r: &Row, o: usize) -> rusqlite::Result<DocumentMeta> {
    let tags: Option<String> = r.get(o + 8)?;
    Ok(DocumentMeta {
        id: r.get(o)?,
        title: r.get(o + 1)?,
        anchor_at: r.get(o + 2)?,
        anchor_tz: r.get(o + 3)?,
        snippet: r.get(o + 4)?,
        created_at: r.get(o + 5)?,
        updated_at: r.get(o + 6)?,
        deleted_at: r.get(o + 7)?,
        tags: tags
            .map(|t| t.split(TAG_SEP).map(str::to_string).collect())
            .unwrap_or_default(),
        open_tasks: r.get(o + 9)?,
        next_due_at: r.get(o + 10)?,
        next_due_all_day: r.get::<_, Option<bool>>(o + 11)?.unwrap_or(false),
        kind: DocumentKind::parse(&r.get::<_, String>(o + 12)?).unwrap_or_default(),
        agent_created: r.get(o + 13)?,
        agent_changed_at: r.get(o + 14)?,
    })
}

/// Kennung des Themas, in dem die Ansicht „Links“ Neues ablegt ([`Store::link_collection`]).
pub(crate) const LINK_COLLECTION_SETTING: &str = "links.collection";

/// Version der Berechnung abgeleiteter Daten. Erhöhen, wenn sich z. B. die Textextraktion
/// ändert; beim nächsten Öffnen werden dann alle Dokumente neu indiziert.
/// 1: Satzzeichen nach Erwähnungen und Formatierungen ohne Leerzeichen.
/// 2: Titel verlinkter Dokumente (`docLink`) als `@Titel` im Text (Aufgaben, Textanfang, Suche).
/// 3: Notizen ohne Titel dort mit ihrem Zeitpunkt (`@2026-12-16 19:40`).
const DERIVED_VERSION: i64 = 3;
pub(crate) const DERIVED_VERSION_KEY: &str = "derived_version";

pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) coalesce_ms: i64,
    /// Gerät und Uhr, mit denen neue Versionen gestempelt werden.
    pub(crate) stamper: Stamper,
    /// Ordner der Anhänge (F23); ohne ihn keine Anhänge.
    pub(crate) attachments_dir: Option<std::path::PathBuf>,
    /// Schreibt gerade ein KI-Agent (siehe [`Store::as_agent`])?
    pub(crate) agent_write: bool,
    /// `total_changes()` beim letzten [`Store::optimize`] (siehe [`Store::optimize_after_writes`]).
    optimized_at: u64,
    /// Gelesene Strukturbäume und Blockinhalte beim Zusammenführen (nur für Tests).
    pub(crate) parsed: ParseCounter,
    /// Im Verbund steht ein Aufräumen der Anhänge aus (seit dem Öffnen oder seit etwas endgültig
    /// gelöscht wurde), siehe [`Store::gc_attachments_synced`].
    pub(crate) gc_pending: bool,
    /// Frühere Gerätekennungen (siehe [`crate::sync::device::known_ids`]); ihre Sicherungen räumt
    /// dieses Gerät mit auf.
    pub(crate) former_devices: Vec<String>,
    /// Siehe [`Store::generation`].
    generation: u64,
}

/// Nächster Wert von [`Store::generation`], eindeutig in diesem Prozess.
fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Nach so vielen geänderten Zeilen frischt der Store die Planer-Statistiken selbst auf.
const OPTIMIZE_EVERY_CHANGES: u64 = 5_000;

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_connection(db::open(path)?)
    }

    /// Store über einer schon migrierten Verbindung.
    pub(crate) fn from_connection(conn: Connection) -> Result<Self> {
        let stamper = Stamper::load(&conn, "")?;
        let mut store = Self {
            conn,
            coalesce_ms: DEFAULT_COALESCE_MS,
            stamper,
            attachments_dir: None,
            agent_write: false,
            optimized_at: 0,
            parsed: ParseCounter::default(),
            gc_pending: true,
            former_devices: Vec::new(),
            generation: next_generation(),
        };
        store.refresh_derived()?;
        refresh_merged(&mut store.conn, &store.parsed);
        reminders::take_over_sent(&store.conn)?;
        db::optimize(&store.conn);
        Ok(store)
    }

    /// Welche Bibliothek das ist, als Zahl: Jedes Öffnen und jedes Zurückspielen einer Sicherung gibt
    /// eine neue, nie eine schon vergebene. Wer etwas in ihr speichern will, das er vorher gelesen hat,
    /// erkennt daran, ob inzwischen eine andere (oder ein anderer Stand) an ihre Stelle getreten ist.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Dieselbe Bibliothek mit demselben Inhalt noch einmal geöffnet: Sie behält ihre Zahl.
    pub fn continuing(mut self, generation: u64) -> Self {
        self.generation = generation;
        self
    }

    /// Der Inhalt ist ausgetauscht.
    pub(crate) fn renew_generation(&mut self) {
        self.generation = next_generation();
    }

    /// Nach dem Zurückspielen eines Backups: abgeleitete Daten ggf. neu berechnen.
    pub(crate) fn refresh_after_restore(&mut self) -> Result<()> {
        // Die Uhr muss zur wiederhergestellten Datenbank passen; das Gerät bleibt.
        let device = self.stamper.device().to_string();
        claim_unassigned(&mut self.conn, &device)?;
        self.stamper = Stamper::load(&self.conn, &device)?;
        self.refresh_derived()?;
        refresh_merged(&mut self.conn, &self.parsed);
        reminders::take_over_sent(&self.conn)
    }

    /// Schreibt abgeleitete Daten (Suchindex, Textanfang …) einmalig neu, wenn sich ihre
    /// Berechnung geändert hat. Stand steht in der Einstellung `derived_version`.
    fn refresh_derived(&mut self) -> Result<()> {
        let done = self
            .get_setting(DERIVED_VERSION_KEY)?
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        if done >= DERIVED_VERSION {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        reindex_all(&tx)?;
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![DERIVED_VERSION_KEY, DERIVED_VERSION.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Statistiken für den Abfrageplaner auffrischen, wo nötig (siehe [`db::optimize`]). Beim
    /// Öffnen, nach vielen Änderungen ([`Store::optimize_after_writes`]) und in der App stündlich
    /// (meist ohne Arbeit). Fehler werden ignoriert.
    pub fn optimize(&self) {
        db::optimize(&self.conn);
    }

    /// Frischt die Statistiken nach vielen Änderungen auch innerhalb einer Sitzung auf, ohne auf
    /// die stündliche Runde der App zu warten. Nötig, weil eine Statistik aus einer fast leeren
    /// Bibliothek gefährlich ist: Steht für `blocks_fts_data` „2 Zeilen“, löscht FTS5 alte
    /// Segmente per Scan der ganzen Tabelle statt über den Primärschlüssel. Bei 4 000 Notizen,
    /// in einem Zug angelegt (Massenimport, Agent), kostete eine Notiz so 20 statt 3 ms, bei
    /// 20 000 über 100 ms. Test: `stale_statistics_are_refreshed_while_writing`.
    fn optimize_after_writes(&mut self) {
        let n = self.conn.total_changes();
        if n.saturating_sub(self.optimized_at) >= OPTIMIZE_EVERY_CHANGES {
            self.optimize();
            self.optimized_at = self.conn.total_changes();
        }
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = db::open_in_memory()?;
        let stamper = Stamper::load(&conn, "")?;
        Ok(Self {
            conn,
            coalesce_ms: DEFAULT_COALESCE_MS,
            stamper,
            attachments_dir: None,
            agent_write: false,
            optimized_at: 0,
            parsed: ParseCounter::default(),
            gc_pending: true,
            former_devices: Vec::new(),
            generation: next_generation(),
        })
    }

    /// Leerer, schreibgeschützter Platzhalter im Speicher: Jedes Schreiben scheitert. Steht
    /// im gemeinsamen Mutex, während die Bibliotheksdatei ersetzt wird, und bleibt dort, wenn
    /// sie danach nicht wieder geöffnet werden kann (dann geht nichts in eine Bibliothek, die
    /// beim Neustart fehlt).
    pub fn placeholder() -> Result<Self> {
        let s = Self::open_in_memory()?;
        s.conn.pragma_update(None, "query_only", true)?;
        Ok(s)
    }

    /// Eigene Verbindung zur Bibliotheksdatei, nur zum Lesen: Lange Abfragen darüber halten weder
    /// diesen `Store` noch das Schreiben auf (WAL), und jede sieht einen festen Stand. Fehler, wenn
    /// es keine Datei gibt oder sie nicht im WAL-Modus ist (manche Netzlaufwerke können ihn nicht):
    /// Dann stünden sich Lesen und Schreiben im Weg.
    pub fn open_reader(&self) -> Result<Connection> {
        let mode: String = self
            .conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        let path = self.conn.path().filter(|p| !p.is_empty() && mode == "wal");
        let path = path.ok_or_else(|| {
            Error::Invalid(tr!(
                "Die Bibliothek erlaubt keine zweite Verbindung",
                "The library does not allow a second connection"
            ))
        })?;
        Ok(Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?)
    }

    /// Zahl der Dokumente ohne den Papierkorb.
    pub fn document_count(&self) -> Result<usize> {
        let n: i64 = self.conn.query_row(
            "SELECT count(*) FROM documents WHERE deleted_at IS NULL",
            [],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    pub fn with_coalesce_ms(mut self, ms: i64) -> Self {
        self.coalesce_ms = ms;
        self
    }

    /// Führt `f` als Schreibzugriff eines KI-Agenten aus: Angelegte Dokumente und Personen werden
    /// als solche markiert, geänderte Dokumente bekommen `agent_changed_at`, und jede Fassung in der
    /// Historie ist eine eigene (`by_agent`), die auch spätere Bearbeitungen des Nutzers nicht
    /// mit aufnehmen.
    pub fn as_agent<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let window = std::mem::replace(&mut self.coalesce_ms, 0);
        let before = std::mem::replace(&mut self.agent_write, true);
        let result = f(self);
        self.coalesce_ms = window;
        self.agent_write = before;
        result
    }

    // ------------------------------------------------------------------ Dokumente

    /// Legt ein leeres Dokument an. Ankerzeit = `anchor_at` oder `now`.
    pub fn create_document(
        &mut self,
        now: i64,
        tz: &str,
        anchor_at: Option<i64>,
    ) -> Result<DocumentMeta> {
        self.create(now, tz, anchor_at, DocumentKind::Note)
    }

    /// Legt ein leeres Canvas an. Es steht wie eine Notiz mit seiner Ankerzeit in der Timeline; seine
    /// Blöcke sind Karten (`canvasCard`) und Pfeile (`canvasEdge`).
    pub fn create_canvas(
        &mut self,
        now: i64,
        tz: &str,
        anchor_at: Option<i64>,
    ) -> Result<DocumentMeta> {
        self.create(now, tz, anchor_at, DocumentKind::Canvas)
    }

    fn create(
        &mut self,
        now: i64,
        tz: &str,
        anchor_at: Option<i64>,
        kind: DocumentKind,
    ) -> Result<DocumentMeta> {
        if tz.trim().is_empty() {
            return Err(Error::Invalid(tr!("Zeitzone fehlt", "Time zone missing")));
        }
        let id = uuid::Uuid::now_v7().to_string();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO documents (id, title, anchor_at, anchor_tz, created_at, updated_at, agent_created, agent_changed_at, kind) \
             VALUES (?1, '', ?2, ?3, ?4, ?4, ?5, CASE WHEN ?5 THEN ?4 END, ?6)",
            params![id, anchor_at.unwrap_or(now), tz, now, self.agent_write, kind.as_str()],
        )?;
        tx.execute(
            "INSERT INTO document_structure (document_id, structure, updated_at) VALUES (?1, '[]', ?2)",
            params![id, now],
        )?;
        let meta = load_meta(&tx, &id)?;
        // Neu, also ohne andere Köpfe.
        write_document_version(&tx, &mut self.stamper, &meta, None, now, 0)?;
        // Leere neue Notiz: erst mit Inhalt für den Abgleich freigeben (Regel 4.9).
        hold(&tx, &id)?;
        tx.commit()?;
        Ok(meta)
    }

    /// Legt ein leeres Thema an (Dokument ohne Zeitpunkt, nicht in der Timeline). Ankerzeit und Zone
    /// werden trotzdem gesetzt (`now`), damit es sich später in eine Notiz umwandeln lässt.
    pub fn create_topic(&mut self, now: i64, tz: &str, title: &str) -> Result<DocumentMeta> {
        let meta = self.create_document(now, tz, None)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE documents SET kind = 'topic', title = ?2 WHERE id = ?1",
            params![meta.id, title.trim()],
        )?;
        // Titel suchbar machen wie in `set_title`.
        if !title.trim().is_empty() {
            tx.execute(
                "INSERT INTO search_text (document_id, block_id, text) VALUES (?1, '', ?2)",
                params![meta.id, title.trim()],
            )?;
        }
        let meta = load_meta(&tx, &meta.id)?;
        // Die eben angelegte Fassung (Notiz ohne Titel) gilt nicht: gleich als Thema festhalten.
        // Alle Fassungen des Dokuments hat dieser Store eben selbst geschrieben (eigenes Gerät).
        // Das ändert die Fassung: neue Revision und neuer HLC, im Protokoll nachgezogen.
        let rows: Vec<(i64, String, i64)> = {
            let mut stmt = tx.prepare(
                "SELECT version_id, uid, rev FROM document_versions WHERE document_id = ?1 AND uid IS NOT NULL",
            )?;
            let rows = stmt.query_map([&meta.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        for (vid, uid, rev) in rows {
            let hlc = self.stamper.next(now);
            tx.execute(
                "UPDATE document_versions SET kind = 'topic', title = ?2, hlc = ?3, rev = ?4 WHERE version_id = ?1",
                params![vid, meta.title, hlc, rev + 1],
            )?;
            log_change(
                &tx,
                self.stamper.device(),
                ChangeKind::Document,
                &uid,
                rev + 1,
                hlc,
            )?;
        }
        release_if_content(&tx, &self.stamper, &meta.id)?;
        tx.commit()?;
        Ok(meta)
    }

    /// Macht aus einer Notiz ein Thema oder umgekehrt. Ankerzeit und Inhalt bleiben; die Änderung
    /// steht in der Historie des Dokuments. Ein Canvas bleibt, was es ist.
    pub fn set_kind(&mut self, id: &str, kind: DocumentKind, now: i64) -> Result<DocumentMeta> {
        let agent = self.agent_write;
        let tx = self.conn.transaction()?;
        let before = load_meta(&tx, id)?;
        if before.deleted_at.is_some() {
            return Err(Error::Invalid(tr!(
                "Dokument {id} liegt im Papierkorb",
                "Document {id} is in the trash"
            )));
        }
        if before.kind == kind {
            return Ok(before);
        }
        // Karten sind keine Absätze: Der Text-Editor könnte sie nicht zeigen.
        if [before.kind, kind].contains(&DocumentKind::Canvas) {
            return Err(Error::Invalid(tr!(
                "Ein Canvas lässt sich nicht umwandeln",
                "A canvas cannot be converted"
            )));
        }
        tx.execute(
            "UPDATE documents SET kind = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, kind.as_str(), now],
        )?;
        mark_agent(&tx, id, agent, now)?;
        reindex_linking(&tx, id)?;
        let meta = load_meta(&tx, id)?;
        let beside = write_document_version(&tx, &mut self.stamper, &meta, Some(&before), now, 0)?;
        let meta = rejoin_meta(&tx, &self.parsed, meta, beside)?;
        tx.commit()?;
        Ok(meta)
    }

    pub fn get_meta(&self, id: &str) -> Result<DocumentMeta> {
        load_meta(&self.conn, id)
    }

    pub fn get_document(&self, id: &str) -> Result<Document> {
        load_document(&self.conn, id)
    }

    /// Marken des Dokuments, wie `get_document` es zeigt, für `save_document_from` und `set_title_from`.
    pub fn document_heads(&self, id: &str) -> Result<DocumentHeads> {
        load_meta(&self.conn, id)?;
        load_document_heads(&self.conn, id)
    }

    /// Hängt Blöcke ans Ende eines Dokuments an (Aufgabe in eine bestehende Notiz, F11-Dialog).
    /// Nicht für Dokumente im Papierkorb. Ob das Dokument gerade in einem Editor offen ist, prüft
    /// der Aufrufer: Der Editor würde die Änderung sonst beim nächsten Speichern überschreiben.
    pub fn append_blocks(&mut self, id: &str, blocks: &[Block], now: i64) -> Result<SaveResult> {
        let doc = self.get_document(id)?;
        if doc.meta.deleted_at.is_some() {
            return Err(Error::Invalid(tr!(
                "Das Dokument liegt im Papierkorb",
                "The document is in the trash"
            )));
        }
        if doc.meta.kind == DocumentKind::Canvas {
            return Err(Error::Invalid(tr!(
                "An ein Canvas lässt sich kein Text anhängen",
                "Text cannot be appended to a canvas"
            )));
        }
        let mut all = doc.blocks;
        all.extend_from_slice(blocks);
        self.save_document(id, &all, now)
    }

    /// Speichert den vollständigen Editor-Stand. Vergleicht Block für Block mit dem gespeicherten
    /// Stand und schreibt Historie, Links, Tags und Suchindex.
    pub fn save_document(
        &mut self,
        id: &str,
        new_blocks: &[Block],
        now: i64,
    ) -> Result<SaveResult> {
        let window = Window {
            ms: self.coalesce_ms,
            agent: self.agent_write,
        };
        let tx = self.conn.transaction()?;
        let meta = load_meta(&tx, id)?;
        if meta.deleted_at.is_some() {
            return Err(in_trash(id));
        }
        let (flat, structure) = flatten(new_blocks);
        check_unique_ids(flat.iter().map(|f| f.id.as_str()))?;

        let current = load_blocks(&tx, id)?;
        let mut saving = Saving::new(&tx, &mut self.stamper, id, now, window);
        for fb in &flat {
            let old = current.get(&fb.id);
            if old != Some(fb) {
                let object = Object::load(&tx, ChangeKind::Block, id, Some(&fb.id))?;
                saving.put_block(&object, fb, old)?;
            }
        }
        for block_id in missing_ids(&current, &flat) {
            saving.remove_block(block_id)?;
        }
        let structure = serde_json::to_string(&structure)?;
        if stored_structure(&tx, id)? != structure {
            saving.put_structure(&structure, None)?;
        }
        saving.touch(&flat)?;
        let (result, beside) = (saving.result, saving.beside);
        if beside {
            materialize_document(&tx, id, &self.parsed)?;
            let merged = load_blocks(&tx, id)?;
            let same = flat.iter().all(|fb| merged.get(&fb.id) == Some(fb));
            expect_shown(same, ChangeKind::Block, id);
        }
        release_if_content(&tx, &self.stamper, id)?;
        tx.commit()?;
        self.optimize_after_writes();
        Ok(result)
    }

    /// Speichert den Editor-Stand `new_blocks`, der von `base` ausging. Geschrieben wird nur, was `base` als
    /// bearbeitet, entfernt oder umgeordnet nennt; alles andere bleibt, wie es jetzt ist. Was der Editor nicht kannte,
    /// überschreibt er nie: Es kommt dazu oder wird zum Konflikt, in dem seine Eingabe gilt (`sync::basis`).
    ///
    /// Eine Notiz, die inzwischen (ohne Wissen des Editors) in den Papierkorb kam, holt eine Bearbeitung zurück.
    ///
    /// Bleibt der Editor danach bei seinem Inhalt, gilt für die nächste Speicherung, was `SaveResult::saved` sagt.
    pub fn save_document_from(
        &mut self,
        id: &str,
        new_blocks: &[Block],
        base: &SaveBase,
        now: i64,
    ) -> Result<SaveResult> {
        let mut anew = BTreeSet::new();
        loop {
            match self.try_save_from(id, new_blocks, base, now, &anew)? {
                Ok(result) => return Ok(result),
                // Jeder Durchgang nennt andere Blöcke, sonst ist es ein Fehler in den Regeln.
                Err(hidden) if hidden.is_disjoint(&anew) => anew.extend(hidden),
                Err(_) => return Err(not_shown(id)),
            }
        }
    }

    /// Ein Durchgang von `save_document_from`. `Err` im Ergebnis: Blöcke, deren Eingabe danach nicht dastünde;
    /// geschrieben ist dann nichts. `anew`: Blöcke, bei denen das schon so war (`Basis::plan`).
    fn try_save_from(
        &mut self,
        id: &str,
        new_blocks: &[Block],
        base: &SaveBase,
        now: i64,
        anew: &BTreeSet<String>,
    ) -> Result<std::result::Result<SaveResult, BTreeSet<String>>> {
        let window = Window {
            ms: self.coalesce_ms,
            agent: self.agent_write,
        };
        let tx = self.conn.transaction()?;
        let meta = load_meta(&tx, id)?;
        let meta_basis = Basis::load(&tx, ChangeKind::Document, id, None, Some(&base.meta))?;
        let (flat, structure) = flatten(new_blocks);
        check_unique_ids(flat.iter().map(|f| f.id.as_str()))?;
        let sent: HashMap<&str, &FlatBlock> = flat.iter().map(|f| (f.id.as_str(), f)).collect();
        if let Some(t) = meta.deleted_at {
            let changed = |e: &EditedBlock| {
                let before = e.before.as_ref().map(blocks::flat);
                before.as_ref() != sent.get(e.id.as_str()).copied()
            };
            let edits = base.edited.iter().any(changed)
                || !base.removed.is_empty()
                || base.structure.is_some();
            if !edits || meta_basis.knew_trash(t)? {
                return Err(in_trash(id));
            }
            write_deleted(
                &tx,
                &mut self.stamper,
                &self.parsed,
                &meta,
                None,
                now,
                window.agent,
            )?;
        }
        let current = load_blocks(&tx, id)?;

        let structure_json = serde_json::to_string(&structure)?;
        let mut saving = Saving::new(&tx, &mut self.stamper, id, now, window);
        let edits = saving.put_edits(&sent, &current, base, anew)?;
        if let Some(h) = &base.structure {
            let mark = Mark::parse(h)?;
            if stored_structure(&tx, id)? != structure_json {
                saving.put_structure(&structure_json, Some(&mark))?;
            }
        }
        let foreign = saving.foreign || saving.differs(&sent, &current, base);
        saving.touch(&flat)?;
        let (mut result, beside) = (saving.result, saving.beside);
        if foreign || beside {
            materialize_document(&tx, id, &self.parsed)?;
            let merged = load_blocks(&tx, id)?;
            let mut hidden = BTreeSet::new();
            for (fb, before) in &edits {
                let fields = |b: Option<&FlatBlock>| b.map(|b| flat_fields(id, b)).transpose();
                let before = fields(before.as_ref())?.unwrap_or_default();
                let shown = fields(merged.get(&fb.id))?;
                if !is_shown(shown.as_ref(), &before, &flat_fields(id, fb)?) {
                    hidden.insert(fb.id.clone());
                }
            }
            if !hidden.is_empty() {
                return Ok(Err(hidden));
            }
        }
        release_if_content(&tx, &self.stamper, id)?;
        let order_differs =
            base.structure.is_none() && stored_structure(&tx, id)? != structure_json;
        if foreign || order_differs || meta.deleted_at.is_some() {
            let Document { meta: now, blocks } = load_document(&tx, id)?;
            if flatten(&blocks) != (flat, structure) || meta.deleted_at.is_some() {
                result.merged = Some(MergedDocument {
                    title: now.title,
                    blocks,
                    heads: load_document_heads(&tx, id)?,
                });
            }
        }
        tx.commit()?;
        self.optimize_after_writes();
        Ok(Ok(result))
    }

    /// Wie `set_title`, für einen Editor, der den Titel `before` mit der Marke `heads` zeigte. Ein inzwischen
    /// angekommener anderer Titel bleibt wählbar; der eingegebene gilt.
    ///
    /// Liefert den jetzigen Stand mit seiner Marke. Titel und Marke sind ein Paar: Für die nächste Speicherung werden
    /// `before` und `heads` beide daraus übernommen oder beide behalten, auch wenn nichts zu schreiben war.
    pub fn set_title_from(
        &mut self,
        id: &str,
        title: &str,
        before: &str,
        heads: &str,
        now: i64,
    ) -> Result<(DocumentMeta, Heads)> {
        for anew in [false, true] {
            if let Some(meta) = self.try_title_from(id, title, before, heads, now, anew)? {
                return Ok((meta, load_mark(&self.conn, ChangeKind::Document, id)?));
            }
        }
        Err(not_shown(id))
    }

    /// Ein Durchgang von `set_title_from`. `None`: Der Titel stünde danach nicht da; geschrieben ist nichts.
    fn try_title_from(
        &mut self,
        id: &str,
        title: &str,
        before: &str,
        heads: &str,
        now: i64,
        anew: bool,
    ) -> Result<Option<DocumentMeta>> {
        let window = self.coalesce_ms;
        let tx = self.conn.transaction()?;
        let meta = load_meta(&tx, id)?;
        let mut basis = Basis::load(&tx, ChangeKind::Document, id, None, Some(heads))?;
        if basis.is_current() {
            drop(basis);
            drop(tx);
            return self.set_title(id, title, now).map(Some);
        }
        if title == before {
            return Ok(Some(meta));
        }
        let shown = meta_fields(&meta);
        let known = DocumentMeta {
            title: before.into(),
            ..meta.clone()
        };
        let mut input = DocumentMeta {
            title: title.into(),
            ..meta.clone()
        };
        if let Some(t) = meta.deleted_at {
            if !basis.knew_trash(t)? {
                input.deleted_at = None;
            }
        }
        let (known, wanted) = (meta_fields(&known), meta_fields(&input));
        // Eine Version ohne Basen nur, wenn sich die gezeigte Fassung nicht findet.
        let back = if anew {
            basis.step_back("title", &known)?
        } else {
            None
        };
        let stepped = back.is_some();
        if let Some(back) = back {
            let m = meta_from_fields(&meta, &back.fields)?;
            let stamper = &mut self.stamper;
            let written = write_meta_drafts(&tx, stamper, &m, &basis.object, &back.drafts, now)?;
            let mark = Mark::written(&written[0]).to_heads();
            basis = Basis::load(&tx, ChangeKind::Document, id, None, Some(&mark))?;
        }
        let device = self.stamper.device().to_string();
        // In die zurückgestellte fasst sie nicht zusammen: Sonst fehlte der Schritt, der die Eingabe neu macht.
        let joins = |h: &VersionNode| {
            Ok(!stepped && joins_meta(&tx, h, input.deleted_at, now, window, &device)?)
        };
        let alone = (!has_peers(&tx)?).then_some(device.as_str());
        let Some(plan) = basis.plan(
            Some(&shown),
            &known,
            &wanted,
            &joins,
            alone,
            anew && !stepped,
        )?
        else {
            return Ok(Some(meta));
        };
        let m = meta_from_fields(&meta, &plan.fields)?;
        write_meta_drafts(&tx, &mut self.stamper, &m, &basis.object, &plan.drafts, now)?;
        mark_agent(&tx, id, self.agent_write, now)?;
        materialize_document(&tx, id, &self.parsed)?;
        let saved = load_meta(&tx, id)?;
        if !is_shown(Some(&meta_fields(&saved)), &known, &wanted) {
            return Ok(None);
        }
        release_if_content(&tx, &self.stamper, id)?;
        drop(basis);
        tx.commit()?;
        self.optimize_after_writes();
        Ok(Some(saved))
    }

    pub fn set_title(&mut self, id: &str, title: &str, now: i64) -> Result<DocumentMeta> {
        let window = self.coalesce_ms;
        let agent = self.agent_write;
        let tx = self.conn.transaction()?;
        let before = load_meta(&tx, id)?;
        if before.title == title {
            return Ok(before);
        }
        tx.execute(
            "UPDATE documents SET title = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, title, now],
        )?;
        mark_agent(&tx, id, agent, now)?;
        tx.execute(
            "DELETE FROM search_text WHERE document_id = ?1 AND block_id = ''",
            [id],
        )?;
        if !title.trim().is_empty() {
            tx.execute(
                "INSERT INTO search_text (document_id, block_id, text) VALUES (?1, '', ?2)",
                params![id, title],
            )?;
        }
        reindex_linking(&tx, id)?;
        let meta = load_meta(&tx, id)?;
        let beside =
            write_document_version(&tx, &mut self.stamper, &meta, Some(&before), now, window)?;
        let meta = rejoin_meta(&tx, &self.parsed, meta, beside)?;
        release_if_content(&tx, &self.stamper, id)?;
        tx.commit()?;
        self.optimize_after_writes();
        Ok(meta)
    }

    pub fn set_anchor(
        &mut self,
        id: &str,
        anchor_at: i64,
        tz: &str,
        now: i64,
    ) -> Result<DocumentMeta> {
        if tz.trim().is_empty() {
            return Err(Error::Invalid(tr!("Zeitzone fehlt", "Time zone missing")));
        }
        let agent = self.agent_write;
        let tx = self.conn.transaction()?;
        let before = load_meta(&tx, id)?;
        if (before.anchor_at, before.anchor_tz.as_str()) == (anchor_at, tz) {
            return Ok(before);
        }
        tx.execute(
            "UPDATE documents SET anchor_at = ?2, anchor_tz = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, anchor_at, tz, now],
        )?;
        mark_agent(&tx, id, agent, now)?;
        reindex_linking(&tx, id)?;
        let meta = load_meta(&tx, id)?;
        let beside = write_document_version(&tx, &mut self.stamper, &meta, Some(&before), now, 0)?;
        let meta = rejoin_meta(&tx, &self.parsed, meta, beside)?;
        tx.commit()?;
        Ok(meta)
    }

    /// Timeline: nicht gelöschte Notizen und Canvas (ohne Themen), neueste Ankerzeit zuerst, optional begrenzt.
    pub fn list_documents(
        &self,
        from: Option<i64>,
        to: Option<i64>,
        tag: Option<&str>,
    ) -> Result<Vec<DocumentMeta>> {
        self.list_metas(true, from, to, tag)
    }

    /// Alle nicht gelöschten Dokumente, auch Themen (z. B. für den Export).
    pub fn list_all_documents(&self) -> Result<Vec<DocumentMeta>> {
        self.list_metas(false, None, None, None)
    }

    fn list_metas(
        &self,
        timeline: bool,
        from: Option<i64>,
        to: Option<i64>,
        tag: Option<&str>,
    ) -> Result<Vec<DocumentMeta>> {
        Ok(self.list_metas_page(timeline, from, to, tag, &[], None)?.0)
    }

    /// Notizen wie [`Self::list_documents`], aber ohne Dokumente mit einem der Tags in `exclude`
    /// und höchstens `limit` (neueste zuerst). Dazu die Gesamtzahl ohne Limit. Für Agenten
    /// (private Dokumente ausblenden), ohne erst alle Dokumente zu laden.
    pub fn list_documents_page(
        &self,
        from: Option<i64>,
        to: Option<i64>,
        tag: Option<&str>,
        exclude: &[&str],
        limit: usize,
    ) -> Result<(Vec<DocumentMeta>, usize)> {
        let (docs, total) = self.list_metas_page(true, from, to, tag, exclude, Some(limit))?;
        Ok((docs, total.unwrap_or_default()))
    }

    /// Gemeinsame Abfrage der Dokumentlisten; `timeline`: ohne Themen. Mit `limit` auch die Gesamtzahl.
    fn list_metas_page(
        &self,
        timeline: bool,
        from: Option<i64>,
        to: Option<i64>,
        tag: Option<&str>,
        exclude: &[&str],
        limit: Option<usize>,
    ) -> Result<(Vec<DocumentMeta>, Option<usize>)> {
        let filter = "d.deleted_at IS NULL AND (NOT ?4 OR d.kind <> 'topic') \
             AND (?1 IS NULL OR d.anchor_at >= ?1) AND (?2 IS NULL OR d.anchor_at <= ?2) \
             AND (?3 IS NULL OR EXISTS (SELECT 1 FROM tags t WHERE t.document_id = d.id AND t.tag = ?3)) \
             AND d.id NOT IN (SELECT document_id FROM tags WHERE tag IN (SELECT value FROM json_each(?5)))";
        let tag = tag.map(normalize_tag);
        let exclude: Vec<String> = exclude.iter().map(|t| normalize_tag(t)).collect();
        let exclude = serde_json::to_string(&exclude)?;
        let sql = format!(
            "SELECT {META_COLS} FROM documents d WHERE {filter} \
             ORDER BY d.anchor_at DESC, d.id DESC LIMIT ?6"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let max = limit.map_or(-1, |l| l as i64);
        let rows = stmt.query_map(
            params![from, to, tag, timeline, exclude, max],
            meta_from_row,
        )?;
        let docs: Vec<DocumentMeta> = rows.collect::<rusqlite::Result<_>>()?;
        let total = match limit {
            Some(l) if docs.len() >= l => {
                let n: i64 = self.conn.query_row(
                    &format!("SELECT count(*) FROM documents d WHERE {filter}"),
                    params![from, to, tag, timeline, exclude],
                    |r| r.get(0),
                )?;
                Some(n as usize)
            }
            Some(_) => Some(docs.len()),
            None => None,
        };
        Ok((docs, total))
    }

    /// Themen mit der Zahl der Notizen, die sie verlinken; zuletzt aktive zuerst (bearbeitet oder
    /// in einer Notiz erwähnt, je nachdem, was später war).
    pub fn list_topics(&self) -> Result<Vec<TopicSummary>> {
        let sql = format!(
            "SELECT {META_COLS}, m.n, m.last FROM documents d LEFT JOIN ( \
               SELECT l.target_document_id AS doc, count(DISTINCT s.id) AS n, max(s.anchor_at) AS last \
               FROM links l JOIN documents s ON s.id = l.source_document_id \
               WHERE s.deleted_at IS NULL AND s.kind <> 'topic' GROUP BY l.target_document_id) m ON m.doc = d.id \
             WHERE d.deleted_at IS NULL AND d.kind = 'topic' \
             ORDER BY max(d.updated_at, coalesce(m.last, 0)) DESC, d.id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            Ok(TopicSummary {
                meta: meta_from_row(r)?,
                mentions: r.get::<_, Option<i64>>(META_COL_COUNT)?.unwrap_or(0),
                last_mention_at: r.get(META_COL_COUNT + 1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ------------------------------------------------------------------ Historie

    /// Kennungen, unter denen dieses Gerät Fassungen geschrieben hat (auch früher, auch ohne Kennung),
    /// als JSON für `json_each`.
    fn own_devices(&self) -> Result<String> {
        let mut ids = vec!["", self.stamper.device()];
        ids.extend(self.former_devices.iter().map(String::as_str));
        Ok(serde_json::to_string(&ids)?)
    }

    /// Zeitpunkte, zu denen sich Inhalt oder Struktur geändert haben (aufsteigend).
    /// Jeder Punkt ist das Ende einer (ggf. zusammengefassten) Bearbeitungsphase.
    pub fn history(&self, id: &str) -> Result<Vec<HistoryPoint>> {
        load_meta(&self.conn, id)?;
        // Punkte, die mitten in einer (zusammengefassten) Bearbeitungsphase desselben Geräts liegen,
        // entfallen: dort zeigt die Rekonstruktion ohnehin schon das Ende der Phase. Was währenddessen
        // von einem anderen Gerät kam, bleibt ein Punkt: Am Ende der Phase ist es vielleicht schon
        // überschrieben, und nirgends sonst wäre es zu sehen.
        let mut stmt = self.conn.prepare(
            "SELECT valid_from, last_edit, \
               CASE WHEN origin_device IN (SELECT value FROM json_each(?2)) THEN '' ELSE origin_device END \
             FROM (SELECT valid_from, last_edit, origin_device FROM block_versions WHERE document_id = ?1 \
               UNION SELECT valid_from, last_edit, origin_device FROM structure_versions WHERE document_id = ?1)",
        )?;
        let mut phases: HashMap<String, Vec<(i64, i64)>> = HashMap::new();
        let mut rows = stmt.query(params![id, self.own_devices()?])?;
        while let Some(r) = rows.next()? {
            phases
                .entry(r.get(2)?)
                .or_default()
                .push((r.get(0)?, r.get(1)?));
        }
        // Je Gerät ein Durchgang statt eines Vergleichs jeder Phase mit jeder.
        let mut points = BTreeSet::new();
        for mut starts in phases.into_values() {
            starts.sort_unstable();
            let mut ends: Vec<i64> = starts.iter().map(|p| p.1).collect();
            ends.sort_unstable();
            let mut begun = starts.into_iter().peekable();
            // Spätestes Ende der Phasen, die bis `at` begonnen haben.
            let mut latest = i64::MIN;
            for at in ends {
                while let Some((_, end)) = begun.next_if(|p| p.0 <= at) {
                    latest = latest.max(end);
                }
                if latest <= at {
                    points.insert(at);
                }
            }
        }
        Ok(points.into_iter().map(|at| HistoryPoint { at }).collect())
    }

    /// Rekonstruiert den Block-Baum zum Zeitpunkt `at`: je Block (und für die Struktur) die jüngste
    /// Fassung, die da schon begonnen hatte, mit ihrem Inhalt vom Ende ihrer Bearbeitungsphase.
    ///
    /// Haben auch andere Geräte an dem Dokument geschrieben, überlappen sich ihre Phasen. Dann zählt für
    /// eine abgeschlossene Phase ihr Ende: Sonst zeigte der Punkt einer Fassung nicht sie, sondern
    /// eine, die später begann, aber früher endete. Außerdem nennt die gewählte Reihenfolge dann nicht jeden
    /// Block, den es gab: Haben beide getrennt etwas eingefügt oder wurde ein gelöschter Block behalten, steht die
    /// gemeinsame Reihenfolge erst nach der nächsten Umstellung in einer Fassung. Solche Blöcke kommen dazu, an
    /// die Stelle, die sie zuletzt hatten.
    pub fn document_at(&self, id: &str, at: i64) -> Result<Vec<Block>> {
        load_meta(&self.conn, id)?;
        let shared: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM (SELECT origin_device FROM block_versions WHERE document_id = ?1 \
               UNION SELECT origin_device FROM structure_versions WHERE document_id = ?1) \
             WHERE origin_device NOT IN (SELECT value FROM json_each(?2)))",
            params![id, self.own_devices()?],
            |r| r.get(0),
        )?;
        const SINCE: &str = "CASE WHEN ?3 AND last_edit <= ?2 THEN last_edit ELSE valid_from END";
        let structure: Option<String> = self
            .conn
            .query_row(
                &format!(
                    "SELECT structure FROM structure_versions WHERE document_id = ?1 AND valid_from <= ?2 \
                     ORDER BY {SINCE} DESC, version_id DESC LIMIT 1"
                ),
                params![id, at, shared],
                |r| r.get(0),
            )
            .optional()?;
        let Some(structure) = structure else {
            return Ok(Vec::new());
        };
        let mut structure: Vec<StructureNode> = serde_json::from_str(&structure)?;

        let mut stmt = self.conn.prepare(&format!(
            "SELECT block_id, op, type, props, content, coalesce(hlc, 0) FROM block_versions \
             WHERE document_id = ?1 AND valid_from <= ?2 ORDER BY {SINCE}, version_id"
        ))?;
        let mut contents: HashMap<String, FlatBlock> = HashMap::new();
        // Je Block die Stempel seiner jüngsten Fassung und seiner spätesten Löschung.
        let mut stamps: HashMap<String, (i64, i64)> = HashMap::new();
        let mut rows = stmt.query(params![id, at, shared])?;
        while let Some(r) = rows.next()? {
            let block_id: String = r.get(0)?;
            let op: String = r.get(1)?;
            let hlc: i64 = r.get(5)?;
            let stamp = stamps.entry(block_id.clone()).or_insert((hlc, i64::MIN));
            stamp.0 = hlc;
            if op == "delete" {
                stamp.1 = stamp.1.max(hlc);
                contents.remove(&block_id);
            } else {
                contents.insert(
                    block_id.clone(),
                    FlatBlock {
                        id: block_id,
                        kind: r.get(2)?,
                        props: r.get(3)?,
                        content: r.get(4)?,
                    },
                );
            }
        }
        if shared {
            let named: HashSet<String> = blocks::order(&structure).into_iter().collect();
            // Ging die Uhr des Schreibenden vor, liegt seine Fassung scheinbar nach der Löschung, die sie schon kannte.
            contents.retain(|b, _| named.contains(b) || stamps[b].0 >= stamps[b].1);
            let mut missing: BTreeSet<String> = contents.keys().cloned().collect();
            missing.retain(|b| !named.contains(b));
            if !missing.is_empty() {
                let mut stmt = self.conn.prepare(&format!(
                    "SELECT structure FROM structure_versions WHERE document_id = ?1 AND valid_from <= ?2 \
                     ORDER BY {SINCE} DESC, version_id DESC"
                ))?;
                let mut rows = stmt.query(params![id, at, shared])?;
                while let Some(r) = rows.next()? {
                    if missing.is_empty() {
                        break;
                    }
                    let older: Vec<StructureNode> = serde_json::from_str(&r.get::<_, String>(0)?)?;
                    let ids = blocks::order(&older);
                    let found: Vec<&String> = ids.iter().filter(|b| missing.contains(*b)).collect();
                    if found.is_empty() {
                        continue;
                    }
                    let found: BTreeSet<String> = found.into_iter().cloned().collect();
                    missing.retain(|b| !found.contains(b));
                    structure = insert_missing(&structure, &older, found);
                }
                // Steht ein Block in keiner Reihenfolge, die da schon galt, kommt er ans Ende.
                structure.extend(missing.into_iter().map(|id| StructureNode {
                    id,
                    children: Vec::new(),
                }));
            }
        }
        Ok(blocks::assemble(&structure, &contents))
    }

    /// Stellt den Stand von `at` als neue Version wieder her (nichts wird überschrieben).
    pub fn restore_version(&mut self, id: &str, at: i64, now: i64) -> Result<SaveResult> {
        let old = self.document_at(id, at)?;
        // Ohne Zusammenfassen, damit die Wiederherstellung als eigener Punkt sichtbar bleibt.
        let window = std::mem::replace(&mut self.coalesce_ms, 0);
        let res = self.save_document(id, &old, now);
        self.coalesce_ms = window;
        res
    }

    /// Alle Fassungen eines Blocks, älteste zuerst.
    pub fn block_history(&self, id: &str, block_id: &str) -> Result<Vec<BlockVersion>> {
        load_meta(&self.conn, id)?;
        let mut stmt = self.conn.prepare(
            "SELECT version_id, op, type, props, content, valid_from, last_edit, by_agent FROM block_versions \
             WHERE document_id = ?1 AND block_id = ?2 ORDER BY valid_from, version_id",
        )?;
        let rows = stmt.query_map(params![id, block_id], |r| {
            let op: String = r.get(1)?;
            let fb = (op != "delete").then(|| -> rusqlite::Result<FlatBlock> {
                Ok(FlatBlock {
                    id: block_id.to_string(),
                    kind: r.get(2)?,
                    props: r.get(3)?,
                    content: r.get(4)?,
                })
            });
            Ok((
                r.get::<_, i64>(0)?,
                fb.transpose()?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (version_id, fb, at, until, by_agent) = row?;
            out.push(BlockVersion {
                version_id,
                at,
                until,
                deleted: fb.is_none(),
                block: fb.map(|fb| flat_to_block(&fb)),
                by_agent,
            });
        }
        Ok(out)
    }

    /// Setzt einen Block auf eine frühere Fassung zurück (Typ, Eigenschaften, Inhalt; Kinder
    /// bleiben). Wird als neue Fassung gespeichert, ohne Zusammenfassen: Sonst überschriebe ein
    /// Zurücksetzen kurz nach dem Tippen die letzte Fassung, und die wäre aus der Historie weg.
    pub fn restore_block(&mut self, id: &str, version_id: i64, now: i64) -> Result<SaveResult> {
        let version: Option<(String, FlatBlock)> = self
            .conn
            .query_row(
                "SELECT op, block_id, type, props, content FROM block_versions WHERE version_id = ?1 AND document_id = ?2",
                params![version_id, id],
                |r| {
                    Ok((
                        r.get(0)?,
                        FlatBlock {
                            id: r.get(1)?,
                            kind: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                            props: r.get::<_, Option<String>>(3)?.unwrap_or_else(|| "{}".into()),
                            content: r.get(4)?,
                        },
                    ))
                },
            )
            .optional()?;
        let Some((op, fb)) = version else {
            return Err(Error::NotFound(tr!(
                "Fassung {version_id} in Dokument {id}",
                "Version {version_id} in document {id}"
            )));
        };
        if op == "delete" {
            return Err(Error::Invalid(tr!(
                "Eine Löschung lässt sich nicht wiederherstellen",
                "A deletion cannot be restored"
            )));
        }
        let block_id = fb.id.clone();
        let old = flat_to_block(&fb);
        let mut doc = self.get_document(id)?;
        let block = blocks::find_mut(&mut doc.blocks, &block_id).ok_or_else(|| {
            Error::NotFound(tr!(
                "Block {block_id} ist nicht mehr im Dokument",
                "Block {block_id} is no longer in the document"
            ))
        })?;
        block.kind = old.kind;
        block.props = old.props;
        block.content = old.content;
        let window = std::mem::replace(&mut self.coalesce_ms, 0);
        let res = self.save_document(id, &doc.blocks, now);
        self.coalesce_ms = window;
        res
    }

    // ------------------------------------------------------------------ Kontext

    /// Dokumente, deren Ankerzeit höchstens `window_ms` vom Bezugsdokument entfernt ist,
    /// nach Abstand sortiert.
    pub fn near(&self, id: &str, window_ms: i64, limit: usize) -> Result<Vec<NearDocument>> {
        let me = load_meta(&self.conn, id)?;
        // Themen haben keinen Zeitpunkt: weder Bezug noch Treffer.
        if me.kind == DocumentKind::Topic {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {META_COLS} FROM documents d WHERE d.deleted_at IS NULL AND d.id <> ?1 AND d.kind <> 'topic' \
             AND d.anchor_at BETWEEN ?2 - ?3 AND ?2 + ?3 ORDER BY abs(d.anchor_at - ?2), d.anchor_at LIMIT ?4"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![id, me.anchor_at, window_ms, limit as i64],
            meta_from_row,
        )?;
        let mine: BTreeSet<&String> = me.tags.iter().collect();
        let my_people = crate::people::mentioned_ids(&self.conn, id)?;
        rows.map(|r| {
            let meta = r?;
            let shared_tags = meta
                .tags
                .iter()
                .filter(|t| mine.contains(t))
                .cloned()
                .collect();
            let shared_people = if my_people.is_empty() {
                Vec::new()
            } else {
                crate::people::mentioned_ids(&self.conn, &meta.id)?
                    .intersection(&my_people)
                    .filter_map(|p| person_name(&self.conn, p))
                    .collect()
            };
            Ok(NearDocument {
                delta_ms: meta.anchor_at - me.anchor_at,
                shared_tags,
                shared_people,
                meta,
            })
        })
        .collect()
    }

    /// Dokumente, die in denselben Zeiträumen bearbeitet wurden wie dieses (± `margin_ms`).
    pub fn parallel(
        &self,
        id: &str,
        margin_ms: i64,
        limit: usize,
    ) -> Result<Vec<ParallelDocument>> {
        load_meta(&self.conn, id)?;
        let sql = parallel_sql();
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![id, margin_ms, limit as i64], |r| {
            Ok(ParallelDocument {
                meta: meta_from_row(r)?,
                from: r.get(META_COL_COUNT)?,
                to: r.get(META_COL_COUNT + 1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Dokumente, die per `docLink` auf dieses verweisen.
    pub fn backlinks(&self, id: &str) -> Result<Vec<DocumentMeta>> {
        load_meta(&self.conn, id)?;
        let sql = format!(
            "SELECT {META_COLS} FROM documents d WHERE d.deleted_at IS NULL AND d.id <> ?1 AND d.id IN \
             (SELECT source_document_id FROM links WHERE target_document_id = ?1) ORDER BY d.anchor_at DESC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([id], meta_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ------------------------------------------------------------------ Export

    /// Aktueller Stand plus vollständige Historie eines Dokuments (für den JSON-Export).
    pub fn export_document(&self, id: &str) -> Result<ExportDocument> {
        let document = self.get_document(id)?;
        let json = |s: Option<String>| -> Result<Value> {
            Ok(match s {
                Some(s) => serde_json::from_str(&s)?,
                None => Value::Null,
            })
        };
        let mut history = ExportHistory::default();
        let mut stmt = self.conn.prepare(
            "SELECT block_id, op, type, props, content, valid_from, last_edit FROM block_versions \
             WHERE document_id = ?1 ORDER BY version_id",
        )?;
        let mut rows = stmt.query([id])?;
        while let Some(r) = rows.next()? {
            history.block_versions.push(serde_json::json!({
                "blockId": r.get::<_, String>(0)?,
                "op": r.get::<_, String>(1)?,
                "type": r.get::<_, Option<String>>(2)?,
                "props": json(r.get(3)?)?,
                "content": json(r.get(4)?)?,
                "validFrom": r.get::<_, i64>(5)?,
                "lastEdit": r.get::<_, i64>(6)?,
            }));
        }
        let mut stmt = self.conn.prepare(
            "SELECT structure, valid_from, last_edit FROM structure_versions \
             WHERE document_id = ?1 ORDER BY version_id",
        )?;
        let mut rows = stmt.query([id])?;
        while let Some(r) = rows.next()? {
            history.structure_versions.push(serde_json::json!({
                "structure": json(r.get(0)?)?,
                "validFrom": r.get::<_, i64>(1)?,
                "lastEdit": r.get::<_, i64>(2)?,
            }));
        }
        let mut stmt = self.conn.prepare(
            "SELECT title, anchor_at, anchor_tz, deleted_at, valid_from, last_edit, kind FROM document_versions \
             WHERE document_id = ?1 ORDER BY version_id",
        )?;
        let mut rows = stmt.query([id])?;
        while let Some(r) = rows.next()? {
            history.document_versions.push(serde_json::json!({
                "title": r.get::<_, String>(0)?,
                "anchorAt": r.get::<_, i64>(1)?,
                "anchorTz": r.get::<_, String>(2)?,
                "deletedAt": r.get::<_, Option<i64>>(3)?,
                "validFrom": r.get::<_, i64>(4)?,
                "lastEdit": r.get::<_, i64>(5)?,
                "kind": r.get::<_, String>(6)?,
            }));
        }
        Ok(ExportDocument {
            format: 1,
            document,
            history,
        })
    }

    // ------------------------------------------------------------------ Suche & Vorschläge

    /// Volltextsuche. Wörter werden als Präfix gesucht; jedes muss im Dokument vorkommen, egal in
    /// welchem Block oder im Titel. `#tag` filtert zusätzlich nach Tags. Ergebnis: Themen zuerst, dann nach Ankerzeit absteigend.
    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let (tags, terms) = parse_query(query);
        if tags.is_empty() && terms.is_empty() {
            return Ok(Vec::new());
        }
        if terms.is_empty() {
            let mut hits: Vec<SearchHit> = self
                .list_metas(false, None, None, Some(&tags[0]))?
                .into_iter()
                .filter(|meta| tags.iter().all(|t| meta.tags.contains(t)))
                .map(|meta| SearchHit {
                    excerpt: meta.snippet.clone(),
                    meta,
                })
                .collect();
            hits.sort_by(|a, b| {
                (b.meta.kind == DocumentKind::Topic)
                    .cmp(&(a.meta.kind == DocumentKind::Topic))
                    .then_with(|| b.meta.anchor_at.cmp(&a.meta.anchor_at))
                    .then_with(|| b.meta.id.cmp(&a.meta.id))
            });
            hits.truncate(limit);
            return Ok(hits);
        }
        // Je Suchwort die passenden Blöcke; ein Dokument trifft, wenn jedes Wort in einem davon steht.
        // Je Dokument der Block mit den meisten Wörtern, dann der passendste (FTS-Rang). Themen zuerst (sie sind die
        // Nachschlage-Seiten), dann nach Ankerzeit; sortiert und begrenzt wird in SQL, damit
        // Metadaten und Auszug (`snippet`) nur für die angezeigten Treffer entstehen – vorher für
        // jeden Treffer der ganzen Bibliothek. Test: `search_limit_keeps_order_filters_and_best_excerpt`.
        let tag_filter: String = (0..tags.len())
            .map(|i| {
                format!(
                    " AND EXISTS (SELECT 1 FROM tags t WHERE t.document_id = d.id AND t.tag = ?{})",
                    terms.len() + i + 2
                )
            })
            .collect();
        let per_term: Vec<String> = (0..terms.len())
            .map(|i| {
                format!(
                    "SELECT {i} AS term, document_id, rowid AS rid, rank AS r \
                     FROM blocks_fts WHERE blocks_fts MATCH ?{}",
                    i + 2
                )
            })
            .collect();
        let sql = format!(
            "WITH hits AS MATERIALIZED ({}), \
             best AS ( \
               SELECT document_id, rid FROM ( \
                 SELECT document_id, rid, \
                        row_number() OVER (PARTITION BY document_id \
                                           ORDER BY count(*) DESC, sum(r), rid) AS n \
                 FROM hits \
                 WHERE document_id IN (SELECT document_id FROM hits GROUP BY document_id \
                                       HAVING count(DISTINCT term) = {}) \
                 GROUP BY document_id, rid) \
               WHERE n = 1), \
             top AS ( \
               SELECT d.id AS id, b.rid AS rid, d.kind = 'topic' AS topic, d.anchor_at AS at \
               FROM best b JOIN documents d ON d.id = b.document_id \
               WHERE d.deleted_at IS NULL{tag_filter} \
               ORDER BY topic DESC, at DESC, d.id DESC LIMIT ?1) \
             SELECT {META_COLS}, top.rid FROM top JOIN documents d ON d.id = top.id \
             ORDER BY top.topic DESC, top.at DESC, d.id DESC",
            per_term.join(" UNION ALL "),
            terms.len(),
        );
        // Der Auszug markiert jedes gesuchte Wort, das in seinem Block steht.
        let any_term = terms.join(" OR ");
        let mut args: Vec<rusqlite::types::Value> = vec![(limit as i64).into()];
        args.extend(terms.into_iter().map(Into::into));
        args.extend(tags.into_iter().map(Into::into));
        let mut stmt = self.conn.prepare(&sql)?;
        let found: Vec<(DocumentMeta, i64)> = stmt
            .query_map(rusqlite::params_from_iter(&args), |r| {
                Ok((meta_from_row(r)?, r.get(META_COL_COUNT)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut excerpt = self.conn.prepare(
            "SELECT snippet(blocks_fts, 2, ?2, ?3, '…', 12) FROM blocks_fts \
             WHERE blocks_fts MATCH ?1 AND rowid = ?4",
        )?;
        found
            .into_iter()
            .map(|(meta, rid)| {
                let excerpt = excerpt.query_row(
                    params![any_term, HIT_START.to_string(), HIT_END.to_string(), rid],
                    |r| r.get(0),
                )?;
                Ok(SearchHit { meta, excerpt })
            })
            .collect()
    }

    /// Prüft, ob `text` **alle** FTS-Suchwörter aus `query` trifft – unter demselben Tokenizer
    /// (`unicode61 remove_diacritics 2`) und mit derselben Präfix-Semantik wie [`search`](Self::search),
    /// über eine temporäre FTS5-Tabelle. Gedacht für den Agentenpfad: Ein Treffer der Suche kann
    /// nur dadurch zustande kommen, dass der Suchindex den – für Agenten entfernten – Titel eines
    /// verlinkten privaten Dokuments enthält. Übergibt man hier den agenten-sichtbaren Text (ohne
    /// solche Titel) und er trifft nicht mehr, war es ein solcher Treffer und gehört verworfen.
    ///
    /// Die temporäre Tabelle statt einer Nachbildung des Tokenizers in Rust: so folden Umlaute,
    /// Groß-/Kleinschreibung, Wortgrenzen und Präfixe exakt wie im echten Index, also fallen keine
    /// echten Treffer fälschlich heraus. Hat die Anfrage keine Suchwörter (nur Tags), ist über den
    /// Text nichts zu prüfen: `true` (Tags treffen über die Tabelle `tags`, nicht über Titel).
    pub fn text_matches_query(&self, query: &str, text: &str) -> Result<bool> {
        let (_, terms) = parse_query(query);
        if terms.is_empty() {
            return Ok(true);
        }
        // In das temp-Schema, aber unqualifiziert angesprochen: FTS5 `MATCH` verlangt den bloßen
        // Tabellennamen links, und SQLite löst unqualifizierte Namen zuerst im temp-Schema auf.
        self.conn.execute_batch(
            "CREATE VIRTUAL TABLE IF NOT EXISTS temp.agent_match \
               USING fts5(text, tokenize = 'unicode61 remove_diacritics 2'); \
             DELETE FROM agent_match;",
        )?;
        self.conn
            .execute("INSERT INTO agent_match (text) VALUES (?1)", [text])?;
        let query = terms.join(" AND ");
        let hit: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_match WHERE agent_match MATCH ?1)",
            [query],
            |r| r.get(0),
        )?;
        Ok(hit)
    }

    /// Vorschläge für das `@`-Menü: Titel/Textanfang enthält `query`; Themen zuerst, dann nach
    /// zeitlicher Nähe zu `around`.
    pub fn suggest_documents(
        &self,
        query: &str,
        around: i64,
        exclude: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DocumentMeta>> {
        let pattern = format!(
            "%{}%",
            query
                .trim()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let sql = format!(
            "SELECT {META_COLS} FROM documents d WHERE d.deleted_at IS NULL AND (?4 IS NULL OR d.id <> ?4) \
             AND (d.title LIKE ?1 ESCAPE '\\' OR d.snippet LIKE ?1 ESCAPE '\\') \
             ORDER BY d.kind = 'topic' DESC, abs(d.anchor_at - ?2) LIMIT ?3"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![pattern, around, limit as i64, exclude],
            meta_from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Alle Tags nicht gelöschter Dokumente mit Anzahl Dokumente, häufigste zuerst.
    pub fn all_tags(&self) -> Result<Vec<(String, i64)>> {
        self.tag_counts(&[])
    }

    /// Wie [`Self::all_tags`], aber ohne Dokumente mit einem der Tags in `exclude` – und ohne
    /// diese Tags selbst (für Agenten: private Dokumente bleiben unsichtbar).
    pub fn tag_counts(&self, exclude: &[&str]) -> Result<Vec<(String, i64)>> {
        let exclude: Vec<String> = exclude.iter().map(|t| normalize_tag(t)).collect();
        let mut stmt = self.conn.prepare(TAG_COUNTS_SQL)?;
        let rows = stmt.query_map([serde_json::to_string(&exclude)?], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ------------------------------------------------------------------ Aufgaben

    /// Aufgaben (Checklisten-Blöcke) aller Dokumente außerhalb des Papierkorbs, ohne archivierte.
    ///
    /// Offene Aufgaben kommen zuerst, nach Ankerzeit des Dokuments (neueste zuerst) und innerhalb
    /// eines Dokuments in Dokument-Reihenfolge. Mit `include_done` folgen höchstens `done_limit`
    /// erledigte Aufgaben, zuletzt abgehakte zuerst.
    pub fn list_tasks(&self, include_done: bool, done_limit: usize) -> Result<Vec<Task>> {
        let sql = format!(
            "SELECT {TASK_COLS}, {META_COLS} \
             FROM tasks t JOIN documents d ON d.id = t.document_id \
             WHERE d.deleted_at IS NULL AND t.checked = ?1 AND t.status != 'archived' \
             ORDER BY t.checked_at DESC, d.anchor_at DESC, d.id LIMIT ?2"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut query = |checked: bool, limit: i64| -> Result<Vec<Task>> {
            let rows = stmt.query_map(params![checked, limit], task_from_row)?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        let mut open = query(false, -1)?;
        // Innerhalb eines Dokuments in der Reihenfolge, in der die Aufgaben dort stehen.
        let mut positions: HashMap<String, HashMap<String, usize>> = HashMap::new();
        for t in &open {
            if !positions.contains_key(&t.document_id) {
                let pos = self
                    .structure_order(&t.document_id)?
                    .into_iter()
                    .enumerate()
                    .map(|(i, id)| (id, i))
                    .collect();
                positions.insert(t.document_id.clone(), pos);
            }
        }
        let pos = |t: &Task| {
            positions[&t.document_id]
                .get(&t.block_id)
                .copied()
                .unwrap_or(usize::MAX)
        };
        open.sort_by(|a, b| {
            b.document
                .anchor_at
                .cmp(&a.document.anchor_at)
                .then_with(|| a.document_id.cmp(&b.document_id))
                .then_with(|| pos(a).cmp(&pos(b)))
        });
        if include_done {
            open.extend(query(true, done_limit as i64)?);
        }
        Ok(open)
    }

    /// Nur die erledigten Aufgaben aus [`Self::list_tasks`] (höchstens `limit`, zuletzt abgehakte
    /// zuerst), ohne erst alle offenen zu laden.
    pub fn list_done_tasks(&self, limit: usize) -> Result<Vec<Task>> {
        let sql = format!(
            "SELECT {TASK_COLS}, {META_COLS} \
             FROM tasks t JOIN documents d ON d.id = t.document_id \
             WHERE d.deleted_at IS NULL AND t.checked = 1 AND t.status != 'archived' \
             ORDER BY t.checked_at DESC, d.anchor_at DESC, d.id LIMIT ?1"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![limit as i64], task_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Hakt eine Aufgabe ab oder öffnet sie wieder (Phase erledigt bzw. offen; ein Status-Chip fällt
    /// weg). Läuft über `save_document`, damit die Änderung wie jede Bearbeitung in der Historie landet.
    pub fn set_task_checked(
        &mut self,
        document_id: &str,
        block_id: &str,
        checked: bool,
        now: i64,
    ) -> Result<SaveResult> {
        let status = if checked {
            TaskStatus::Closed
        } else {
            TaskStatus::Open
        };
        self.set_task_status(document_id, block_id, status, now)
    }

    /// Setzt die Fälligkeit einer Aufgabe (ersetzt vorhandene `due`-Elemente im Block) oder
    /// entfernt sie mit `None`. Läuft wie `set_task_checked` über `save_document`.
    pub fn set_task_due(
        &mut self,
        document_id: &str,
        block_id: &str,
        due: Option<&DueInput>,
        now: i64,
    ) -> Result<SaveResult> {
        if let Some(d) = due {
            if d.at <= 0 || d.tz.trim().is_empty() {
                return Err(Error::Invalid(tr!(
                    "Fälligkeit ohne Zeitpunkt oder Zeitzone",
                    "Due date without time or time zone"
                )));
            }
        }
        self.edit_task(
            document_id,
            block_id,
            &blocks::TaskEdit::Due { due: due.cloned() },
            now,
        )
    }

    /// Eine Aufgabe mit ihrem Dokument.
    pub fn get_task(&self, document_id: &str, block_id: &str) -> Result<Task> {
        let sql = format!(
            "SELECT {TASK_COLS}, {META_COLS} \
             FROM tasks t JOIN documents d ON d.id = t.document_id \
             WHERE t.document_id = ?1 AND t.block_id = ?2"
        );
        self.conn
            .query_row(&sql, params![document_id, block_id], task_from_row)
            .optional()?
            .ok_or_else(|| {
                Error::NotFound(tr!(
                    "Aufgabe {block_id} in Dokument {document_id}",
                    "Task {block_id} in document {document_id}"
                ))
            })
    }

    /// Archivierte Aufgaben, zuletzt abgehakte zuerst, höchstens `limit`.
    pub fn list_archived_tasks(&self, limit: usize) -> Result<Vec<Task>> {
        let sql = format!(
            "SELECT {TASK_COLS}, {META_COLS} \
             FROM tasks t JOIN documents d ON d.id = t.document_id \
             WHERE d.deleted_at IS NULL AND t.status = 'archived' \
             ORDER BY t.checked_at DESC, d.anchor_at DESC, d.id, t.block_id LIMIT ?1"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![limit as i64], task_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Setzt die Phase einer Aufgabe: Haken (`props.checked`) und Status-Chip im Block. Läuft wie
    /// `set_task_checked` über `save_document`, landet also in der Historie. Eine Fälligkeit bleibt.
    pub fn set_task_status(
        &mut self,
        document_id: &str,
        block_id: &str,
        status: TaskStatus,
        now: i64,
    ) -> Result<SaveResult> {
        self.edit_task(
            document_id,
            block_id,
            &blocks::TaskEdit::Status { status },
            now,
        )
    }

    /// Ändert Phase oder Fälligkeit einer Aufgabe oder die Angaben eines Links über `save_document` (landet in der Historie).
    pub fn edit_task(
        &mut self,
        document_id: &str,
        block_id: &str,
        edit: &blocks::TaskEdit,
        now: i64,
    ) -> Result<SaveResult> {
        let mut doc = self.get_document(document_id)?;
        let block = find_edited(&mut doc.blocks, document_id, block_id, edit.block_type())?;
        edit.apply(block);
        self.save_document(document_id, &doc.blocks, now)
    }

    /// Gespeicherte Links (`bookmark`) aus allen Dokumenten außerhalb des Papierkorbs, neueste zuerst.
    pub fn list_links(&self) -> Result<Vec<SavedLink>> {
        let sql = format!(
            "SELECT b.document_id, b.block_id, b.props, coalesce((SELECT min(v.valid_from) FROM block_versions v \
               WHERE v.document_id = b.document_id AND v.block_id = b.block_id AND v.type = 'bookmark'), b.updated_at) \
               AS saved_at, {META_COLS} \
             FROM blocks b JOIN documents d ON d.id = b.document_id \
             WHERE b.type = 'bookmark' AND d.deleted_at IS NULL \
             ORDER BY saved_at DESC, b.document_id, b.block_id"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |r| {
            let props: Value = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or(Value::Null);
            let of = |key: &str| {
                let v = props.get(key).and_then(Value::as_str);
                v.unwrap_or("").to_string()
            };
            Ok(SavedLink {
                document_id: r.get(0)?,
                block_id: r.get(1)?,
                url: of("url"),
                title: of("title"),
                description: of("description"),
                tags: blocks::bookmark_tags(&props),
                saved_at: r.get(3)?,
                document: meta_from_row_at(r, 4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Das Thema, in dem die Ansicht „Links“ Neues ablegt: das gemerkte, solange es ein Thema außerhalb des Papierkorbs
    /// ist, sonst eines namens `title` (etwa vom anderen Gerät), sonst ein neues.
    pub fn link_collection(&mut self, now: i64, tz: &str, title: &str) -> Result<DocumentMeta> {
        let usable = |m: &DocumentMeta| m.kind == DocumentKind::Topic && m.deleted_at.is_none();
        let known = self.get_setting(LINK_COLLECTION_SETTING)?;
        if let Some(id) = known.as_ref().and_then(Value::as_str) {
            if let Some(meta) = self.get_meta(id).ok().filter(usable) {
                return Ok(meta);
            }
        }
        let named: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM documents WHERE kind = 'topic' AND deleted_at IS NULL AND title = ?1 \
                 ORDER BY created_at, id LIMIT 1",
                [title.trim()],
                |r| r.get(0),
            )
            .optional()?;
        let meta = match named {
            Some(id) => self.get_meta(&id)?,
            None => self.create_topic(now, tz, title)?,
        };
        self.set_setting(LINK_COLLECTION_SETTING, &Value::String(meta.id.clone()))?;
        Ok(meta)
    }

    /// Löscht einen gespeicherten Link aus seinem Dokument (landet in der Historie).
    pub fn delete_link(
        &mut self,
        document_id: &str,
        block_id: &str,
        now: i64,
    ) -> Result<SaveResult> {
        let mut doc = self.get_document(document_id)?;
        find_edited(
            &mut doc.blocks,
            document_id,
            block_id,
            blocks::BOOKMARK_TYPE,
        )?;
        remove_block(&mut doc.blocks, block_id);
        self.save_document(document_id, &doc.blocks, now)
    }

    /// Archiviert alle erledigten (nicht archivierten) Aufgaben; gibt ihre Anzahl zurück.
    pub fn archive_closed_tasks(&mut self, now: i64) -> Result<usize> {
        self.archive_closed_tasks_with(now, &mut |_, _| {})
    }

    /// Wie `archive_closed_tasks`; `before_save(Dokument, Aufgaben)` läuft vor jeder Speicherung
    /// (die App vermerkt dort die Änderung für offene Editoren).
    pub fn archive_closed_tasks_with(
        &mut self,
        now: i64,
        before_save: &mut dyn FnMut(&str, &[String]),
    ) -> Result<usize> {
        let closed: Vec<(String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT t.document_id, t.block_id FROM tasks t JOIN documents d ON d.id = t.document_id \
                 WHERE d.deleted_at IS NULL AND t.status = 'closed' ORDER BY t.document_id",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut by_doc: Vec<(String, Vec<String>)> = Vec::new();
        for (doc, block) in closed {
            match by_doc.last_mut() {
                Some((d, bs)) if *d == doc => bs.push(block),
                _ => by_doc.push((doc, vec![block])),
            }
        }
        let mut count = 0;
        for (doc_id, block_ids) in by_doc {
            let mut doc = self.get_document(&doc_id)?;
            for id in &block_ids {
                if let Some(b) = blocks::find_mut(&mut doc.blocks, id) {
                    blocks::TaskEdit::Status {
                        status: TaskStatus::Archived,
                    }
                    .apply(b);
                    count += 1;
                }
            }
            before_save(&doc_id, &block_ids);
            self.save_document(&doc_id, &doc.blocks, now)?;
        }
        Ok(count)
    }

    /// Offene Aufgaben, an die dieses Gerät jetzt erinnern soll und noch nicht erinnert hat (siehe
    /// [`crate::reminders`]), früheste zuerst. Erinnert wird zur Fälligkeit, bei ganztägigen
    /// `all_day_offset_ms` nach Tagesbeginn (z. B. 9 h). Dokumente im Papierkorb zählen nicht.
    pub fn pending_reminders(&self, now: i64, all_day_offset_ms: i64) -> Result<Vec<Task>> {
        let at = reminders::remind_at(2);
        let sql = format!(
            "SELECT {TASK_COLS}, {META_COLS} \
             FROM tasks t JOIN documents d ON d.id = t.document_id \
             WHERE d.deleted_at IS NULL AND t.checked = 0 AND t.due_at IS NOT NULL \
             AND {at} <= ?1 AND {} \
             ORDER BY {at}, d.id, t.block_id",
            reminders::not_sent(3)
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let device = self.stamper.device();
        let rows = stmt.query_map(params![now, all_day_offset_ms, device], task_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Merkt, dass dieses Gerät an diese Aufgaben (mit ihrer jetzigen Fälligkeit) erinnert hat.
    pub fn mark_reminded(&mut self, tasks: &[Task]) -> Result<()> {
        let sent = self.get_setting(reminders::SENT_KEY)?;
        let mut sent = match sent {
            Some(Value::Array(sent)) => sent,
            _ => Vec::new(),
        };
        let before = sent.len();
        for t in tasks {
            if let Some(due) = t.due_at {
                let key = reminders::key(&t.document_id, &t.block_id, due);
                sent.push(Value::String(key));
            }
        }
        if sent.len() == before {
            return Ok(());
        }
        self.set_setting(reminders::SENT_KEY, &Value::Array(sent))
    }

    /// Wie ein älteres Weile: Die Erinnerung geht als Datensatz an alle Geräte. Nur für Tests, was solche
    /// Datensätze hier anrichten.
    #[doc(hidden)]
    pub fn share_reminder(&mut self, t: &Task, due_at: i64, now: i64) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let rec = serde_json::json!({
            "document_id": t.document_id, "block_id": t.block_id, "due_at": due_at, "sent_at": now,
        });
        let new = sets::insert_local(&tx, &mut self.stamper, ChangeKind::Reminder, rec, now)?;
        tx.commit()?;
        Ok(new)
    }

    pub(crate) fn structure_order(&self, id: &str) -> Result<Vec<String>> {
        let structure: String = self.conn.query_row(
            "SELECT structure FROM document_structure WHERE document_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        let structure: Vec<StructureNode> = serde_json::from_str(&structure)?;
        Ok(blocks::order(&structure))
    }

    // ------------------------------------------------------------------ Papierkorb

    pub fn trash(&mut self, id: &str, now: i64) -> Result<DocumentMeta> {
        self.set_deleted(id, Some(now), now)
    }

    pub fn restore(&mut self, id: &str, now: i64) -> Result<DocumentMeta> {
        self.set_deleted(id, None, now)
    }

    fn set_deleted(&mut self, id: &str, deleted_at: Option<i64>, now: i64) -> Result<DocumentMeta> {
        let agent = self.agent_write;
        let tx = self.conn.transaction()?;
        let before = load_meta(&tx, id)?;
        if before.deleted_at == deleted_at {
            return Ok(before);
        }
        let stamper = &mut self.stamper;
        let meta = write_deleted(&tx, stamper, &self.parsed, &before, deleted_at, now, agent)?;
        tx.commit()?;
        Ok(meta)
    }

    pub fn list_trash(&self) -> Result<Vec<DocumentMeta>> {
        let sql = format!("SELECT {META_COLS} FROM documents d WHERE d.deleted_at IS NOT NULL ORDER BY d.deleted_at DESC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], meta_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Löscht ein Dokument aus dem Papierkorb endgültig, samt Historie, und gibt den Platz frei.
    /// Vorher wird ein Grabstein geschrieben (Regel 4.6), außer für gehaltene leere Notizen.
    pub fn purge(&mut self, id: &str, now: i64) -> Result<()> {
        let meta = load_meta(&self.conn, id)?;
        if meta.deleted_at.is_none() {
            return Err(Error::Invalid(tr!(
                "Dokument {id} ist nicht im Papierkorb",
                "Document {id} is not in the trash"
            )));
        }
        let tx = self.conn.transaction()?;
        tombstone_document(&tx, &mut self.stamper, id, now)?;
        purge_rows(&tx, id)?;
        tx.commit()?;
        // Anhänge, auf die jetzt nichts mehr verweist, sind mit weg (im Verbund erst nach dem
        // nächsten vollständigen Abgleich, Spec 4.8).
        self.gc_attachments_synced(false)?;
        self.erase_deleted()?;
        Ok(())
    }

    /// Leert den Papierkorb. Gibt die Anzahl endgültig gelöschter Dokumente zurück.
    /// Löscht ein Dokument spurlos, wenn es **nie Inhalt hatte**: kein Titel, kein Text, keine
    /// Anhänge – auch in keiner früheren Fassung. Für „+ Neu“, ohne etwas einzugeben. Eine bewusst
    /// leer geräumte Notiz bleibt (sie hat eine Historie). Gibt zurück, ob gelöscht wurde.
    ///
    /// Nur gehaltene Notizen (`sync_held`, Regel 4.9) werden verworfen: Sie wurden nie
    /// übertragen, darum braucht es keinen Grabstein. Eine fremde Notiz, von der erst ein Teil
    /// angekommen ist, sähe sonst leer aus und verschwände ohne Grabstein; eine einmal
    /// freigegebene eigene Notiz kann schon drüben sein (auch wenn das Zusammenfassen ihre
    /// einzige Fassung mit Inhalt wieder geleert hat). Beide sind nie gehalten bzw. nicht mehr.
    pub fn discard_if_empty(&mut self, id: &str) -> Result<bool> {
        let held: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sync_held WHERE document_id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if !held || !never_had_content(&self.conn, id)? {
            return Ok(false);
        }
        let tx = self.conn.transaction()?;
        purge_rows(&tx, id)?;
        tx.commit()?;
        Ok(true)
    }

    /// Verwirft alle Dokumente, die nie Inhalt hatten (beim Start: übrig nach Absturz oder Beenden
    /// mit offener leerer Notiz). Gibt die Anzahl zurück.
    pub fn discard_empty_documents(&mut self) -> Result<usize> {
        let ids: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id FROM documents WHERE deleted_at IS NULL AND title = ''")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut n = 0;
        for id in ids {
            if self.discard_if_empty(&id)? {
                n += 1;
            }
        }
        Ok(n)
    }

    /// Wie [`Store::purge`] für jedes Dokument im Papierkorb, samt Grabstein.
    pub fn empty_trash(&mut self, now: i64) -> Result<usize> {
        let ids: Vec<String> = self.list_trash()?.into_iter().map(|m| m.id).collect();
        let tx = self.conn.transaction()?;
        for id in &ids {
            tombstone_document(&tx, &mut self.stamper, id, now)?;
            purge_rows(&tx, id)?;
        }
        tx.commit()?;
        self.gc_attachments_synced(false)?;
        self.erase_deleted()?;
        Ok(ids.len())
    }

    /// Nach endgültigem Löschen: Gelöschtes auch physisch aus der Datei entfernen. FTS5 behält die
    /// Wörter gelöschter Einträge in seinen Indexsegmenten, bis diese zusammengeführt werden –
    /// `VACUUM` allein ändert daran nichts. `optimize` führt alle Segmente zusammen (kostet bei
    /// großen Bibliotheken etwas, endgültiges Löschen ist aber selten), danach überschreibt
    /// `VACUUM` mit `secure_delete` die freien Seiten.
    pub(crate) fn erase_deleted(&self) -> Result<()> {
        self.conn.execute(
            "INSERT INTO blocks_fts (blocks_fts) VALUES ('optimize')",
            [],
        )?;
        self.conn.execute_batch("VACUUM")?;
        Ok(())
    }

    // ------------------------------------------------------------------ Einstellungen

    /// Einstellung aus `settings`; geteilte stehen woanders ([`Store::shared_setting`]).
    pub fn get_setting(&self, key: &str) -> Result<Option<Value>> {
        reject_shared(key)?;
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(match v {
            Some(s) => Some(serde_json::from_str(&s)?),
            None => None,
        })
    }

    /// Feste Kennung der Bibliothek ([`LIBRARY_ID_SETTING`]); `None`, solange keine angelegt ist.
    pub fn library_id(&self) -> Result<Option<String>> {
        Ok(self
            .get_setting(LIBRARY_ID_SETTING)?
            .and_then(|v| v.as_str().map(str::to_string))
            .filter(|s| !s.is_empty()))
    }

    /// Gibt die Kennung der Bibliothek zurück und legt sie an, falls sie fehlt.
    pub fn ensure_library_id(&mut self) -> Result<String> {
        if let Some(id) = self.library_id()? {
            return Ok(id);
        }
        let id = uuid::Uuid::now_v7().to_string();
        self.set_setting(LIBRARY_ID_SETTING, &Value::String(id.clone()))?;
        Ok(id)
    }

    pub fn set_setting(&mut self, key: &str, value: &Value) -> Result<()> {
        reject_shared(key)?;
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, canonical(value)],
        )?;
        Ok(())
    }
}

// ---------------------------------------------------------------------- Hilfsfunktionen

/// Eine geteilte Einstellung in `settings` bliebe auf diesem Gerät und gälte nirgends.
fn reject_shared(key: &str) -> Result<()> {
    if crate::library::is_shared_setting(key) {
        return Err(Error::Invalid(tr!(
            "Einstellung {key} ist geteilt und hat eigene Befehle",
            "Setting {key} is shared and has its own commands"
        )));
    }
    Ok(())
}

pub(crate) fn load_meta(conn: &Connection, id: &str) -> Result<DocumentMeta> {
    let sql = format!("SELECT {META_COLS} FROM documents d WHERE d.id = ?1");
    conn.query_row(&sql, [id], meta_from_row)
        .optional()?
        .ok_or_else(|| Error::NotFound(tr!("Dokument {id}", "Document {id}")))
}

fn load_document(conn: &Connection, id: &str) -> Result<Document> {
    let meta = load_meta(conn, id)?;
    let structure: Vec<StructureNode> = serde_json::from_str(&stored_structure(conn, id)?)?;
    let contents = load_blocks(conn, id)?;
    Ok(Document {
        meta,
        blocks: blocks::assemble(&structure, &contents),
    })
}

/// Marke des jetzigen Stands eines Objekts (kein Block).
pub(crate) fn load_mark(conn: &Connection, kind: ChangeKind, id: &str) -> Result<Heads> {
    let nodes = load_nodes(conn, kind, id, None)?;
    Ok(Mark::of(&heads(&nodes)).to_heads())
}

fn load_document_heads(conn: &Connection, id: &str) -> Result<DocumentHeads> {
    Ok(DocumentHeads {
        meta: load_mark(conn, ChangeKind::Document, id)?,
        structure: load_mark(conn, ChangeKind::Structure, id)?,
        blocks: block_marks(conn, id)?,
    })
}

/// Gespeicherte Blockreihenfolge als JSON.
fn stored_structure(conn: &Connection, id: &str) -> Result<String> {
    Ok(conn.query_row(
        "SELECT structure FROM document_structure WHERE document_id = ?1",
        [id],
        |r| r.get(0),
    )?)
}

fn in_trash(id: &str) -> Error {
    Error::Invalid(tr!(
        "Dokument {id} liegt im Papierkorb",
        "Document {id} is in the trash"
    ))
}

fn wrong_base(block_id: &str) -> Error {
    Error::Invalid(tr!(
        "Der Ausgangsstand passt nicht zum Inhalt (Block {block_id})",
        "The base state does not match the content (block {block_id})"
    ))
}

/// Gespeicherte Blöcke, die in `flat` fehlen, nach ID.
fn missing_ids<'a>(current: &'a HashMap<String, FlatBlock>, flat: &[FlatBlock]) -> Vec<&'a String> {
    let ids: HashSet<&str> = flat.iter().map(|f| f.id.as_str()).collect();
    let mut gone: Vec<&String> = current
        .keys()
        .filter(|k| !ids.contains(k.as_str()))
        .collect();
    gone.sort();
    gone
}

pub(crate) fn load_blocks(conn: &Connection, id: &str) -> Result<HashMap<String, FlatBlock>> {
    let mut stmt =
        conn.prepare("SELECT block_id, type, props, content FROM blocks WHERE document_id = ?1")?;
    let rows = stmt.query_map([id], |r| {
        Ok(FlatBlock {
            id: r.get(0)?,
            kind: r.get(1)?,
            props: r.get(2)?,
            content: r.get(3)?,
        })
    })?;
    Ok(rows
        .map(|r| r.map(|fb| (fb.id.clone(), fb)))
        .collect::<rusqlite::Result<_>>()?)
}

/// Abfrage für [`Store::parallel`] (Parameter: Dokument, Spielraum in ms, Höchstzahl).
fn parallel_sql() -> String {
    // Überschneidung zweier Fassungen: o beginnt vor dem Ende von m und endet nach dessen
    // Beginn (je ± margin). Keine Fassung dauert länger als `span` (die längste, über
    // `idx_bv_span` sofort bekannt), also beginnt jede passende Fassung o frühestens
    // `span` vor dem Beginn von m. Diese Grenze ändert das Ergebnis nicht, lässt aber
    // `idx_bv_time` greifen statt alle Fassungen der Bibliothek zu lesen.
    // Test: `parallel_finds_long_coalesced_versions`, `parallel_uses_time_index`.
    format!(
        "SELECT {META_COLS}, p.f, p.t FROM documents d JOIN ( \
           SELECT o.document_id AS doc, min(o.valid_from) AS f, max(o.last_edit) AS t \
           FROM block_versions m \
           JOIN (SELECT coalesce(max(last_edit - valid_from), 0) AS span FROM block_versions) s \
           JOIN block_versions o \
             ON o.valid_from BETWEEN m.valid_from - ?2 - s.span AND m.last_edit + ?2 \
           WHERE m.document_id = ?1 AND o.document_id <> ?1 AND o.last_edit >= m.valid_from - ?2 \
           GROUP BY o.document_id) p ON p.doc = d.id \
         WHERE d.deleted_at IS NULL ORDER BY p.t DESC LIMIT ?3"
    )
}

fn flat_to_block(fb: &FlatBlock) -> Block {
    blocks::assemble(
        &[StructureNode {
            id: fb.id.clone(),
            children: vec![],
        }],
        &HashMap::from([(fb.id.clone(), fb.clone())]),
    )
    .remove(0)
}

fn parse_content(fb: &FlatBlock) -> Option<Value> {
    fb.content
        .as_deref()
        .and_then(|c| serde_json::from_str(c).ok())
}

/// Zusammenfassungsfenster einer Speicherung: Bearbeitungen innerhalb von `ms` nach der letzten
/// Fassung ergänzen diese. Fassungen eines Agenten stehen immer für sich.
#[derive(Clone, Copy)]
pub(crate) struct Window {
    pub(crate) ms: i64,
    pub(crate) agent: bool,
}

impl Window {
    fn joins(self, now: i64, last_edit: i64, last_by_agent: bool) -> bool {
        !self.agent && !last_by_agent && now - last_edit < self.ms
    }
}

/// Schreibt die Teile eines Dokuments beim Speichern, mit und ohne Ausgangsstand.
struct Saving<'a> {
    tx: &'a Transaction<'a>,
    stamper: &'a mut Stamper,
    doc: &'a str,
    now: i64,
    window: Window,
    result: SaveResult,
    /// Neben einer Fassung bleiben weitere Köpfe: Der Aufrufer muss neu zusammenführen, damit `sync_conflicts`
    /// die neuen Fassungen nennt.
    beside: bool,
    /// Geschrieben wurde neben Ungesehenem und bisher nur als Version: Der Stand entsteht erst beim
    /// Zusammenführen.
    foreign: bool,
}

impl<'a> Saving<'a> {
    fn new(
        tx: &'a Transaction,
        stamper: &'a mut Stamper,
        doc: &'a str,
        now: i64,
        window: Window,
    ) -> Self {
        Saving {
            tx,
            stamper,
            doc,
            now,
            window,
            result: SaveResult::default(),
            beside: false,
            foreign: false,
        }
    }

    /// Speichert den Block `fb` (`old`: der angezeigte davor; `None`: hier neu).
    fn put_block<'o>(
        &mut self,
        object: &'o Object,
        fb: &FlatBlock,
        old: Option<&FlatBlock>,
    ) -> Result<(Drafts<'o>, Vec<Written>)> {
        let sql = match old {
            None => "INSERT INTO blocks (document_id, block_id, type, props, content, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            Some(_) => "UPDATE blocks SET type = ?3, props = ?4, content = ?5, updated_at = ?6 WHERE document_id = ?1 AND block_id = ?2",
        };
        self.tx.execute(
            sql,
            params![self.doc, fb.id, fb.kind, fb.props, fb.content, self.now],
        )?;
        let drafts = self.edit_block(object, fb, old)?;
        let written = self.write_drafts(fb, &drafts, old.is_none())?;
        self.beside |= drafts.beside;
        write_derived(self.tx, self.doc, fb, Some(self.now))?;
        Ok((drafts, written))
    }

    /// Wie `put_block` für einen Editor, der `before` zeigte. `true`: Er kannte den jetzigen Stand, oder es gibt den
    /// Block nicht mehr und er gibt ihn neu ein; dann zählt alles, was abweicht, sonst nur seine Änderungen.
    fn put_block_from(
        &mut self,
        e: &EditedBlock,
        fb: &FlatBlock,
        before: Option<&FlatBlock>,
        old: Option<&FlatBlock>,
        anew: bool,
    ) -> Result<bool> {
        let (block, heads) = (Some(e.id.as_str()), e.heads.as_deref());
        let basis = Basis::load(self.tx, ChangeKind::Block, self.doc, block, heads)?;
        let known = basis.is_current() || (old.is_none() && before.is_none());
        let mark = if known {
            if old == Some(fb) {
                // Er kannte alles: Gesendetes und Marke gehören zusammen. Sonst bleibt der Block ungenannt, siehe
                // `SaveResult::saved`.
                if let Some(heads) = &e.heads {
                    self.result.saved.insert(e.id.clone(), heads.clone());
                }
                return Ok(true);
            }
            let (drafts, written) = self.put_block(&basis.object, fb, old)?;
            basis.after(&drafts, &written)
        } else {
            let fields = |b: Option<&FlatBlock>| b.map(|b| flat_fields(self.doc, b)).transpose();
            let (now, before) = (fields(old)?, fields(before)?.unwrap_or_default());
            let device = self.stamper.device().to_string();
            let joins = |h: &VersionNode| self.joins(h, &device);
            let input = flat_fields(self.doc, fb)?;
            let alone = (!has_peers(self.tx)?).then_some(device.as_str());
            let Some(plan) = basis.plan(now.as_ref(), &before, &input, &joins, alone, anew)? else {
                self.foreign |= old != Some(fb);
                return Ok(false);
            };
            let plain = match &plan.fields {
                f if f.is_empty() => fb.clone(),
                f => flat_from_fields(self.doc, &fb.id, f)?,
            };
            let written = self.write_drafts(&plain, &plan.drafts, old.is_none())?;
            self.foreign = true;
            basis.after(&plan.drafts, &written)
        };
        self.result.saved.insert(e.id.clone(), mark.to_heads());
        Ok(known)
    }

    /// Schreibt, was `base` an Blöcken nennt. Liefert je bearbeitetem, woran sich zeigt, was eingegeben wurde.
    fn put_edits<'b>(
        &mut self,
        sent: &HashMap<&str, &'b FlatBlock>,
        current: &HashMap<String, FlatBlock>,
        base: &SaveBase,
        anew: &BTreeSet<String>,
    ) -> Result<Vec<(&'b FlatBlock, Option<FlatBlock>)>> {
        let mut edits = Vec::new();
        for e in &base.edited {
            let fb = *sent.get(e.id.as_str()).ok_or_else(|| wrong_base(&e.id))?;
            let old = current.get(&e.id);
            let before = e.before.as_ref().map(blocks::flat);
            let known = self.put_block_from(e, fb, before.as_ref(), old, anew.contains(&e.id))?;
            edits.push((fb, if known { old.cloned() } else { before }));
        }
        for e in &base.removed {
            if sent.contains_key(e.id.as_str()) {
                return Err(wrong_base(&e.id));
            }
            if current.contains_key(&e.id) {
                self.remove_block_from(e)?;
            }
        }
        Ok(edits)
    }

    /// Weicht das Dokument auch ohne ungesehene Fassungen der bearbeiteten Blöcke vom Gesendeten ab? Gehören andere
    /// Blöcke dazu, passt die gesendete Reihenfolge nicht; ohne neue Reihenfolge findet erst das Zusammenführen die
    /// Stelle eines neuen Blocks.
    fn differs(
        &self,
        sent: &HashMap<&str, &FlatBlock>,
        current: &HashMap<String, FlatBlock>,
        base: &SaveBase,
    ) -> bool {
        let result = &self.result;
        let edited: HashSet<&str> = base.edited.iter().map(|e| e.id.as_str()).collect();
        let same =
            |fb: &FlatBlock| current.get(&fb.id) == Some(fb) || edited.contains(fb.id.as_str());
        let gone = current.keys().filter(|id| !sent.contains_key(id.as_str()));
        let reordered = !(result.created.is_empty() && result.deleted.is_empty());
        !sent.values().all(|fb| same(fb))
            || gone.count() != result.deleted.len()
            || (reordered && base.structure.is_none())
    }

    /// Was die Bearbeitung `fb` eines Blocks schreibt. Folgt sie auf eine eigene Fassung innerhalb des Fensters,
    /// wird diese überschrieben (Zusammenfassen), mit Gegenstellen nur, wenn sie dieselben Felder ändert
    /// (`fields::Origins::extendable`). Welche Köpfe sie ablöst und ob mehrere Fassungen entstehen: `sync::edit`.
    fn edit_block<'o>(
        &self,
        object: &'o Object,
        fb: &FlatBlock,
        shown: Option<&FlatBlock>,
    ) -> Result<Drafts<'o>> {
        let from = object.heads();
        if shown.is_none() && !from.is_empty() {
            if let Some(drafts) = object.undo(&flat_fields(self.doc, fb)?)? {
                return Ok(drafts);
            }
        }
        let device = self.stamper.device().to_string();
        let joins = |h: &VersionNode| self.joins(h, &device);
        let change = shown.map(|shown| {
            move || {
                Ok(Change {
                    input: flat_fields(self.doc, fb)?,
                    shown: flat_fields(self.doc, shown)?,
                })
            }
        });
        let change = change.as_ref().map(|c| c as &dyn Fn() -> Result<Change>);
        object.edit(&from, change, &joins, has_peers(self.tx)?)
    }

    /// Darf eine Bearbeitung nach Zeit und Gerät in die Fassung `h` zusammengefasst werden?
    fn joins(&self, h: &VersionNode, device: &str) -> Result<bool> {
        let (op, last_edit, by_agent): (String, i64, bool) = self.tx.query_row(
            "SELECT op, last_edit, by_agent FROM block_versions WHERE version_id = ?1",
            [h.version_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let in_time = self.window.joins(self.now, last_edit, by_agent);
        Ok(op != "delete" && in_time && h.origin == device)
    }

    fn write_drafts(
        &mut self,
        fb: &FlatBlock,
        drafts: &Drafts,
        create: bool,
    ) -> Result<Vec<Written>> {
        let (op, list) = if create {
            ("create", &mut self.result.created)
        } else {
            ("update", &mut self.result.updated)
        };
        list.push(fb.id.clone());
        let (now, agent) = (self.now, self.window.agent);
        write_block_drafts(self.tx, self.stamper, self.doc, op, fb, drafts, now, agent)
    }

    /// Löscht einen Block. Das löst alle Köpfe ab; zusammenzuführen ist nichts.
    fn remove_block(&mut self, block_id: &str) -> Result<Written> {
        self.tx.execute(
            "DELETE FROM blocks WHERE document_id = ?1 AND block_id = ?2",
            params![self.doc, block_id],
        )?;
        let (now, agent) = (self.now, self.window.agent);
        let written = settle_block(self.tx, self.stamper, self.doc, block_id, None, now, agent)?;
        clear_derived(self.tx, self.doc, block_id)?;
        self.result.deleted.push(block_id.to_string());
        Ok(written)
    }

    /// Wie `remove_block` für einen Editor mit Marke: Gelöscht wird nur, was er gesehen hat. Gibt es mehr, bleibt der
    /// Block stehen, mit der Löschung zur Wahl.
    fn remove_block_from(&mut self, e: &EditedBlock) -> Result<()> {
        let mark = e.heads.as_deref().map(Mark::parse).transpose()?;
        let Some(mark) = mark.filter(Mark::has_seen) else {
            return Ok(());
        };
        let nodes = load_nodes(self.tx, ChangeKind::Block, self.doc, Some(&e.id))?;
        let written = if mark.is(&heads(&nodes)) {
            self.remove_block(&e.id)?
        } else {
            self.foreign = true;
            let (now, agent, bases) = (self.now, self.window.agent, mark.seen_json());
            let (tx, doc) = (self.tx, self.doc);
            insert_block_version(
                tx,
                self.stamper,
                doc,
                &e.id,
                "delete",
                None,
                &bases,
                now,
                agent,
            )?
        };
        let mark = Mark::written(&written);
        self.result.saved.insert(e.id.clone(), mark.to_heads());
        Ok(())
    }

    /// Speichert die Reihenfolge. `mark`: die der Aufrufer kannte; ohne sie alle Köpfe.
    fn put_structure(&mut self, structure: &str, mark: Option<&Mark>) -> Result<()> {
        let nodes = load_nodes(self.tx, ChangeKind::Structure, self.doc, None)?;
        let hs = heads(&nodes);
        let unseen = mark.filter(|m| !m.is(&hs));
        if unseen.is_none() {
            self.tx.execute(
                "UPDATE document_structure SET structure = ?2, updated_at = ?3 WHERE document_id = ?1",
                params![self.doc, structure, self.now],
            )?;
        }
        let written = write_structure_version(
            self.tx,
            self.stamper,
            self.doc,
            structure,
            self.now,
            self.window,
            &hs,
            unseen,
        )?;
        self.foreign |= unseen.is_some();
        self.result.structure_changed = true;
        self.result.saved_structure = mark.map(|_| Mark::written(&written).to_heads());
        Ok(())
    }

    /// Zeitpunkt und Textanfang des Dokuments, wenn etwas geschrieben wurde.
    fn touch(&self, flat: &[FlatBlock]) -> Result<()> {
        if self.result.is_empty() && !self.foreign {
            return Ok(());
        }
        self.tx.execute(
            "UPDATE documents SET snippet = ?2, updated_at = ?3, \
             agent_changed_at = CASE WHEN ?4 THEN ?3 ELSE agent_changed_at END WHERE id = ?1",
            params![
                self.doc,
                snippet_of(self.tx, flat),
                self.now,
                self.window.agent
            ],
        )?;
        Ok(())
    }
}

/// Entscheidung über einen Block (Löschen: `fb` ist `None`; Wahl einer Fassung): löst alle Köpfe ab, wird nie
/// zusammengefasst. Liefert die geschriebene Version.
pub(crate) fn settle_block(
    tx: &Transaction,
    stamper: &mut Stamper,
    doc: &str,
    block_id: &str,
    fb: Option<&FlatBlock>,
    now: i64,
    agent: bool,
) -> Result<Written> {
    let object = Object::load(tx, ChangeKind::Block, doc, Some(block_id))?;
    let bases = object.settle().list.remove(0).bases_json();
    let op = if fb.is_some() { "update" } else { "delete" };
    let written = insert_block_version(tx, stamper, doc, block_id, op, fb, &bases, now, agent)?;
    drop_conflicts(tx, "block", doc, Some(block_id))?;
    Ok(written)
}

/// Schreibt `drafts` für den Block `fb`; liefert je Draft die Version.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_block_drafts(
    tx: &Transaction,
    stamper: &mut Stamper,
    doc: &str,
    op: &str,
    fb: &FlatBlock,
    drafts: &Drafts,
    now: i64,
    agent: bool,
) -> Result<Vec<Written>> {
    let mut written = Vec::new();
    for d in &drafts.list {
        let own = match &d.fields {
            Some(f) => Some(flat_from_fields(doc, &fb.id, f)?),
            None => None,
        };
        let fb = own.as_ref().unwrap_or(fb);
        if !d.join {
            let bases = d.bases_json();
            let new =
                insert_block_version(tx, stamper, doc, &fb.id, op, Some(fb), &bases, now, agent)?;
            written.push(new);
            continue;
        }
        let h = d.bases[0].0;
        let hlc = stamper.next(now);
        tx.execute(
            "UPDATE block_versions SET type = ?2, props = ?3, content = ?4, last_edit = ?5, \
             hlc = ?6, rev = ?7 WHERE version_id = ?1",
            params![
                h.version_id,
                fb.kind,
                fb.props,
                fb.content,
                now,
                hlc,
                h.rev + 1
            ],
        )?;
        log_change(
            tx,
            stamper.device(),
            ChangeKind::Block,
            &h.uid,
            h.rev + 1,
            hlc,
        )?;
        written.push((h.uid.clone(), h.rev + 1));
    }
    if drafts.settled() {
        drop_conflicts(tx, "block", doc, Some(&fb.id))?;
    }
    Ok(written)
}

#[allow(clippy::too_many_arguments)]
fn insert_block_version(
    tx: &Transaction,
    stamper: &mut Stamper,
    doc: &str,
    block_id: &str,
    op: &str,
    fb: Option<&FlatBlock>,
    bases: &str,
    now: i64,
    agent: bool,
) -> Result<Written> {
    let uid = uuid::Uuid::now_v7().to_string();
    let hlc = stamper.next(now);
    tx.execute(
        "INSERT INTO block_versions (document_id, block_id, op, type, props, content, valid_from, last_edit, by_agent, \
         uid, origin_device, hlc, rev, bases) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9, ?10, ?11, 1, ?12)",
        params![doc, block_id, op, fb.map(|f| &f.kind), fb.map(|f| &f.props), fb.and_then(|f| f.content.as_ref()), now, agent,
            uid, stamper.device(), hlc, bases],
    )?;
    log_change(tx, stamper.device(), ChangeKind::Block, &uid, 1, hlc)?;
    Ok((uid, 1))
}

/// Schreibt die Reihenfolge `structure` neben bzw. über den Köpfen `hs`. `unseen`: Der Aufrufer kannte nur diese
/// Marke; dann nennt die Version nur sie und wird mit dem Übrigen zusammengeführt (Regel 4.3).
#[allow(clippy::too_many_arguments)]
fn write_structure_version(
    tx: &Transaction,
    stamper: &mut Stamper,
    doc: &str,
    structure: &str,
    now: i64,
    window: Window,
    hs: &[&VersionNode],
    unseen: Option<&Mark>,
) -> Result<Written> {
    if let ([h], None) = (hs, unseen) {
        let (last_edit, last_agent): (i64, bool) = tx.query_row(
            "SELECT last_edit, by_agent FROM structure_versions WHERE version_id = ?1",
            [h.version_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if window.joins(now, last_edit, last_agent) && h.origin == stamper.device() {
            let hlc = stamper.next(now);
            tx.execute(
                "UPDATE structure_versions SET structure = ?2, last_edit = ?3, hlc = ?4, rev = ?5 WHERE version_id = ?1",
                params![h.version_id, structure, now, hlc, h.rev + 1],
            )?;
            log_change(
                tx,
                stamper.device(),
                ChangeKind::Structure,
                &h.uid,
                h.rev + 1,
                hlc,
            )?;
            return Ok((h.uid.clone(), h.rev + 1));
        }
    }
    let bases = match unseen {
        Some(mark) => mark.seen_json(),
        None => bases_json(
            &hs.iter()
                .map(|h| (h.uid.as_str(), h.rev))
                .collect::<Vec<_>>(),
        ),
    };
    let uid = uuid::Uuid::now_v7().to_string();
    let hlc = stamper.next(now);
    tx.execute(
        "INSERT INTO structure_versions (document_id, structure, valid_from, last_edit, by_agent, uid, origin_device, hlc, rev, bases) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, 1, ?8)",
        params![doc, structure, now, window.agent, uid, stamper.device(), hlc, bases],
    )?;
    log_change(tx, stamper.device(), ChangeKind::Structure, &uid, 1, hlc)?;
    Ok((uid, 1))
}

/// Merkt an einem Dokument, dass ein Agent es gerade geändert hat (Titel, Zeit, Art, Papierkorb).
fn mark_agent(tx: &Transaction, id: &str, agent: bool, now: i64) -> Result<()> {
    if agent {
        tx.execute(
            "UPDATE documents SET agent_changed_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
    }
    Ok(())
}

/// Legt das Dokument `before` in den Papierkorb bzw. holt es zurück.
fn write_deleted(
    tx: &Transaction,
    stamper: &mut Stamper,
    parsed: &ParseCounter,
    before: &DocumentMeta,
    deleted_at: Option<i64>,
    now: i64,
    agent: bool,
) -> Result<DocumentMeta> {
    let id = before.id.as_str();
    tx.execute(
        "UPDATE documents SET deleted_at = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, deleted_at, now],
    )?;
    mark_agent(tx, id, agent, now)?;
    reindex_linking(tx, id)?;
    let meta = load_meta(tx, id)?;
    let beside = write_document_version(tx, stamper, &meta, Some(before), now, 0)?;
    rejoin_meta(tx, parsed, meta, beside)
}

/// Führt die Metadaten `m` neu zusammen, wenn neben den eben geschriebenen Fassungen weitere Köpfe geblieben
/// sind (`beside`, Rückgabe von `write_document_version`). Liefert die gültigen Metadaten.
fn rejoin_meta(
    tx: &Transaction,
    parsed: &ParseCounter,
    m: DocumentMeta,
    beside: bool,
) -> Result<DocumentMeta> {
    if !beside {
        return Ok(m);
    }
    materialize_document(tx, &m.id, parsed)?;
    let merged = load_meta(tx, &m.id)?;
    let same = meta_fields(&merged) == meta_fields(&m);
    expect_shown(same, ChangeKind::Document, &m.id);
    Ok(merged)
}

/// Darf eine Bearbeitung der Metadaten, nach der `deleted_at` gilt, in die Fassung `h` zusammengefasst werden? Nur
/// bei gleichem Papierkorb-Zustand.
fn joins_meta(
    tx: &Transaction,
    h: &VersionNode,
    deleted_at: Option<i64>,
    now: i64,
    window: i64,
    device: &str,
) -> Result<bool> {
    let (last_edit, deleted): (i64, Option<i64>) = tx.query_row(
        "SELECT last_edit, deleted_at FROM document_versions WHERE version_id = ?1",
        [h.version_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(now - last_edit < window && deleted == deleted_at && h.origin == device)
}

/// Schreibt die Metadaten `m` (`shown`: die davor). `true`: Daneben bleiben andere Köpfe; der Aufrufer muss neu
/// zusammenführen.
fn write_document_version(
    tx: &Transaction,
    stamper: &mut Stamper,
    m: &DocumentMeta,
    shown: Option<&DocumentMeta>,
    now: i64,
    window: i64,
) -> Result<bool> {
    let object = Object::load(tx, ChangeKind::Document, &m.id, None)?;
    let from = object.heads();
    let device = stamper.device().to_string();
    let joins = |h: &VersionNode| joins_meta(tx, h, m.deleted_at, now, window, &device);
    let change = shown.map(|shown| {
        move || {
            Ok(Change {
                input: meta_fields(m),
                shown: meta_fields(shown),
            })
        }
    });
    let change = change.as_ref().map(|c| c as &dyn Fn() -> Result<Change>);
    let drafts = object.edit(&from, change, &joins, has_peers(tx)?)?;
    write_meta_drafts(tx, stamper, m, &object, &drafts, now)?;
    Ok(drafts.beside)
}

/// Schreibt `drafts` für die Metadaten `m`; liefert je Draft die Version.
pub(crate) fn write_meta_drafts(
    tx: &Transaction,
    stamper: &mut Stamper,
    m: &DocumentMeta,
    object: &Object,
    drafts: &Drafts,
    now: i64,
) -> Result<Vec<Written>> {
    let mut written = Vec::new();
    let heads: Vec<&VersionNode> = object.heads().iter().map(|(n, _)| *n).collect();
    for d in &drafts.list {
        let own = match &d.fields {
            Some(f) => Some(meta_from_fields(m, f)?),
            None => None,
        };
        let m = own.as_ref().unwrap_or(m);
        if d.join {
            let h = d.bases[0].0;
            let hlc = stamper.next(now);
            tx.execute(
                "UPDATE document_versions SET title = ?2, anchor_at = ?3, anchor_tz = ?4, last_edit = ?5, kind = ?6, hlc = ?7, rev = ?8 WHERE version_id = ?1",
                params![h.version_id, m.title, m.anchor_at, m.anchor_tz, now, m.kind.as_str(), hlc, h.rev + 1],
            )?;
            log_change(
                tx,
                stamper.device(),
                ChangeKind::Document,
                &h.uid,
                h.rev + 1,
                hlc,
            )?;
            written.push((h.uid.clone(), h.rev + 1));
            continue;
        }
        let known = trash_known(tx, ChangeKind::Document, &heads, m.deleted_at)?;
        let uid = uuid::Uuid::now_v7().to_string();
        let hlc = stamper.next(now);
        tx.execute(
            "INSERT INTO document_versions (document_id, title, anchor_at, anchor_tz, deleted_at, valid_from, last_edit, kind, uid, origin_device, hlc, rev, bases, known) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8, ?9, ?10, 1, ?11, ?12)",
            params![m.id, m.title, m.anchor_at, m.anchor_tz, m.deleted_at, now, m.kind.as_str(), uid, stamper.device(), hlc,
                d.bases_json(), known],
        )?;
        log_change(tx, stamper.device(), ChangeKind::Document, &uid, 1, hlc)?;
        written.push((uid, 1));
    }
    if drafts.settled() {
        drop_conflicts(tx, "document", &m.id, None)?;
    }
    Ok(written)
}

/// Entfernt die abgeleiteten Konfliktzeilen eines Objekts (bzw. eines Ziels darin), nachdem eine
/// lokale Version alle Köpfe abgelöst hat. Ein Kopf hat keinen Konflikt; so zeigt das
/// bearbeitende Gerät dasselbe wie jedes andere, das die Version erhält.
pub(crate) fn drop_conflicts(
    tx: &Transaction,
    object_kind: &str,
    object_id: &str,
    target: Option<&str>,
) -> Result<()> {
    tx.execute(
        "DELETE FROM sync_conflicts WHERE object_kind = ?1 AND object_id = ?2 \
         AND (?3 IS NULL OR target = ?3)",
        params![object_kind, object_id, target],
    )?;
    Ok(())
}

pub(crate) fn clear_derived(tx: &Transaction, doc: &str, block_id: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM links WHERE source_document_id = ?1 AND source_block_id = ?2",
        params![doc, block_id],
    )?;
    tx.execute(
        "DELETE FROM tags WHERE document_id = ?1 AND block_id = ?2",
        params![doc, block_id],
    )?;
    tx.execute(
        "DELETE FROM mentions WHERE document_id = ?1 AND block_id = ?2",
        params![doc, block_id],
    )?;
    tx.execute(
        "DELETE FROM search_text WHERE document_id = ?1 AND block_id = ?2",
        params![doc, block_id],
    )?;
    tx.execute(
        "DELETE FROM tasks WHERE document_id = ?1 AND block_id = ?2",
        params![doc, block_id],
    )?;
    Ok(())
}

/// Text eines Blocks samt `@Name` erwähnter Personen und `@Titel` verlinkter Dokumente
/// (aus der Datenbank).
fn extract_block(conn: &Connection, fb: &FlatBlock) -> blocks::Extracted {
    let mut ex = extract_with(parse_content(fb).as_ref(), &|r| match r {
        blocks::Ref::Person(id) => person_name(conn, id),
        blocks::Ref::Document(id) => document_title(conn, id),
    });
    // Dateiblöcke haben keinen Inhalt: Dateiname und Bildunterschrift suchbar machen.
    if let Ok(props) = serde_json::from_str::<Value>(&fb.props) {
        if fb.kind == blocks::BOOKMARK_TYPE {
            ex.text = blocks::join_inline(&blocks::bookmark_text(&props));
            ex.tags.extend(blocks::bookmark_tags(&props));
        }
        let is_file = props
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(|u| u.starts_with(crate::attachments::URL_PREFIX));
        if is_file {
            let words: Vec<&str> = ["name", "caption"]
                .iter()
                .filter_map(|k| props.get(*k).and_then(Value::as_str))
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .collect();
            if !words.is_empty() {
                ex.text = blocks::join_inline(
                    &std::iter::once(ex.text.clone())
                        .chain(words.iter().map(|w| w.to_string()))
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>(),
                );
            }
        }
    }
    ex
}

/// Zerlegt eine Suchanfrage in Tags (`#tag`, normalisiert) und FTS-Suchwörter. Jedes Wort wird zu
/// `"wort"*`: ein in Anführungszeichen gefasstes Token (so sind Sonderzeichen sicher) mit Stern als
/// Präfixsuche. Reine Satzzeichen ergeben für FTS5 kein Wort und fallen weg. Von `search` und
/// `text_matches_query` genutzt, damit beide dieselben Wörter sehen.
fn parse_query(query: &str) -> (Vec<String>, Vec<String>) {
    let mut tags = Vec::new();
    let mut terms: Vec<String> = Vec::new();
    for tok in query.split_whitespace() {
        if tok.starts_with('#') {
            let t = normalize_tag(tok);
            if !t.is_empty() {
                tags.push(t);
            }
        } else if tok.chars().any(char::is_alphanumeric) {
            let term = format!("\"{}\"*", tok.replace('"', "\"\""));
            if !terms.contains(&term) {
                terms.push(term);
            }
        }
    }
    (tags, terms)
}

/// Anzeigename einer Person, die nicht im Papierkorb liegt.
pub(crate) fn person_name(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row(
        "SELECT display_name FROM people WHERE id = ?1 AND deleted_at IS NULL",
        [id],
        |r| r.get(0),
    )
    .ok()
}

/// Name eines verlinkten Dokuments, das nicht im Papierkorb liegt: der Titel, bei einer Notiz
/// ohne Titel ihr Zeitpunkt als `2026-12-16 19:40` in ihrer Zeitzone. Bewusst unabhängig von der
/// Sprache der Oberfläche, weil der Text gespeichert wird (Aufgaben, Suche) und bei einem
/// Sprachwechsel sonst veraltet wäre. Ein Thema ohne Namen hat keinen.
pub(crate) fn document_title(conn: &Connection, id: &str) -> Option<String> {
    let (title, anchor_at, tz, kind): (String, i64, String, String) = conn
        .query_row(
            "SELECT title, anchor_at, anchor_tz, kind FROM documents WHERE id = ?1 AND deleted_at IS NULL",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .ok()?;
    if !title.trim().is_empty() {
        return Some(title);
    }
    if kind == DocumentKind::Topic.as_str() {
        return None;
    }
    anchor_label(anchor_at, &tz)
}

/// Zeitpunkt `ms` (UTC) als `JJJJ-MM-TT HH:MM` in der Zone `tz` (unbekannt: UTC).
fn anchor_label(ms: i64, tz: &str) -> Option<String> {
    let zone = jiff::tz::TimeZone::get(tz).unwrap_or(jiff::tz::TimeZone::UTC);
    let at = jiff::Timestamp::from_millisecond(ms)
        .ok()?
        .to_zoned_datetime(zone);
    Some(at.strftime("%Y-%m-%d %H:%M").to_string())
}

/// Suchindex und Textanfang der Dokumente neu schreiben, die auf `target` verweisen
/// (nach Umbenennen, neuem Zeitpunkt, Wechsel Notiz/Thema, Papierkorb oder Wiederherstellen des Ziels).
pub(crate) fn reindex_linking(tx: &Transaction, target: &str) -> Result<()> {
    let docs: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT DISTINCT source_document_id FROM links WHERE target_document_id = ?1 AND source_document_id <> ?1",
        )?;
        let rows = stmt.query_map([target], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for doc in docs {
        reindex_document(tx, &doc)?;
    }
    Ok(())
}

/// Textanfang für die Timeline aus den Blöcken in Dokument-Reihenfolge.
fn snippet_of(conn: &Connection, flat: &[FlatBlock]) -> String {
    let text: Vec<String> = flat
        .iter()
        .map(|fb| extract_block(conn, fb).text)
        .filter(|t| !t.is_empty())
        .collect();
    truncate(&text.join(" "), SNIPPET_CHARS)
}

/// Suchindex und Textanfang der Dokumente neu schreiben, die eine Person erwähnen
/// (nach Umbenennen, Papierkorb, Wiederherstellen oder endgültigem Löschen der Person).
pub(crate) fn reindex_mentions(tx: &Transaction, person_id: &str) -> Result<()> {
    let docs: Vec<String> = {
        let mut stmt =
            tx.prepare("SELECT DISTINCT document_id FROM mentions WHERE person_id = ?1")?;
        let rows = stmt.query_map([person_id], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for doc in docs {
        reindex_document(tx, &doc)?;
    }
    Ok(())
}

/// Suchindex, Links, Tags, Erwähnungen und Textanfang aller Dokumente neu schreiben.
pub(crate) fn reindex_all(tx: &Transaction) -> Result<()> {
    let docs: Vec<String> = {
        let mut stmt = tx.prepare("SELECT document_id FROM document_structure")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for doc in docs {
        reindex_document(tx, &doc)?;
    }
    Ok(())
}

pub(crate) fn reindex_document(tx: &Transaction, doc: &str) -> Result<()> {
    let structure: Option<String> = tx
        .query_row(
            "SELECT structure FROM document_structure WHERE document_id = ?1",
            [doc],
            |r| r.get(0),
        )
        .optional()?;
    let Some(structure) = structure else {
        return Ok(());
    };
    let structure: Vec<StructureNode> = serde_json::from_str(&structure)?;
    let contents = load_blocks(tx, doc)?;
    let (flat, _) = flatten(&blocks::assemble(&structure, &contents));
    for fb in &flat {
        write_derived(tx, doc, fb, None)?;
    }
    tx.execute(
        "UPDATE documents SET snippet = ?2 WHERE id = ?1",
        params![doc, snippet_of(tx, &flat)],
    )?;
    Ok(())
}

/// Schreibt Links, Tags, Erwähnungen, Suchindex und Aufgabe eines Blocks neu. `now` ist der Zeitpunkt
/// einer Bearbeitung (für „seit wann abgehakt“); beim Neuindizieren `None`, dann bleibt der bisherige
/// Wert, ersatzweise die letzte Änderung des Blocks (wie in der Migration `0003_tasks.sql`).
fn write_derived(tx: &Transaction, doc: &str, fb: &FlatBlock, now: Option<i64>) -> Result<()> {
    // Vor dem Löschen merken, seit wann die Aufgabe abgehakt ist (bleibt bei Textänderungen erhalten).
    let was_checked_at: Option<i64> = tx
        .query_row(
            "SELECT checked_at FROM tasks WHERE document_id = ?1 AND block_id = ?2 AND checked = 1",
            params![doc, fb.id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    clear_derived(tx, doc, &fb.id)?;
    let ex = extract_block(tx, fb);
    if fb.kind == blocks::TASK_TYPE {
        let checked = blocks::is_checked(&serde_json::from_str(&fb.props)?);
        let checked_at = match (checked, was_checked_at.or(now)) {
            (false, _) => None,
            (true, Some(at)) => Some(at),
            (true, None) => tx
                .query_row(
                    "SELECT updated_at FROM blocks WHERE document_id = ?1 AND block_id = ?2",
                    params![doc, fb.id],
                    |r| r.get(0),
                )
                .optional()?,
        };
        tx.execute(
            "INSERT INTO tasks (document_id, block_id, checked, text, checked_at, due_at, due_all_day, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                doc,
                fb.id,
                checked,
                ex.text,
                checked_at,
                ex.due.map(|d| d.at),
                ex.due.is_some_and(|d| d.all_day),
                blocks::task_status(checked, ex.status).as_str()
            ],
        )?;
    }
    for target in &ex.links {
        tx.execute(
            "INSERT INTO links (source_document_id, source_block_id, target_document_id) VALUES (?1, ?2, ?3)",
            params![doc, fb.id, target],
        )?;
    }
    for tag in &ex.tags {
        tx.execute(
            "INSERT INTO tags (document_id, block_id, tag) VALUES (?1, ?2, ?3)",
            params![doc, fb.id, tag],
        )?;
    }
    for person in &ex.people {
        tx.execute(
            "INSERT INTO mentions (document_id, block_id, person_id) VALUES (?1, ?2, ?3)",
            params![doc, fb.id, person],
        )?;
    }
    if !ex.text.is_empty() {
        tx.execute(
            "INSERT INTO search_text (document_id, block_id, text) VALUES (?1, ?2, ?3)",
            params![doc, fb.id, ex.text],
        )?;
    }
    Ok(())
}

/// Hatte das Dokument nie Titel oder Inhalt (jetzt und in allen Fassungen)? Ein Block zählt als
/// Inhalt, wenn er Text oder Inline-Elemente hat oder auf einen Anhang verweist; leere Absätze,
/// Listenpunkte oder Checklisten zählen nicht. Dokumente im Papierkorb gelten nie als leer.
/// Jede Block-ID höchstens einmal (lokales Speichern und fremde Strukturversionen): Eine
/// doppelte ID macht den Baum mehrdeutig, als eigenes Kind sogar zyklisch.
pub(crate) fn check_unique_ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(Error::Invalid(tr!(
                "Block-ID doppelt: {}",
                "Duplicate block ID: {}",
                id
            )));
        }
    }
    Ok(())
}

/// Kein Titel, kein Text, keine Datei, weder Anhang noch eingebettete Adresse, auch in keiner früheren Fassung.
pub(crate) fn never_had_content(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT coalesce((SELECT title = '' AND deleted_at IS NULL FROM documents WHERE id = ?1), 0) \
               AND NOT EXISTS (SELECT 1 FROM document_versions WHERE document_id = ?1 AND title != '') \
               AND NOT EXISTS (SELECT 1 FROM blocks WHERE document_id = ?1 \
                     AND (coalesce(content, '[]') NOT IN ('[]', '') OR json_extract(props, '$.url') != '')) \
               AND NOT EXISTS (SELECT 1 FROM block_versions WHERE document_id = ?1 \
                     AND (coalesce(content, '[]') NOT IN ('[]', '') OR json_extract(props, '$.url') != ''))",
            [id],
            |r| r.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// Entfernt ein Dokument samt Versionen, Protokolleinträgen und abgeleiteten Zeilen (lokales
/// endgültiges Löschen und Löschung von einem anderen Gerät). `sync_deletions` bleibt.
pub(crate) fn purge_rows(tx: &Transaction, id: &str) -> Result<()> {
    for sql in [
        // Vor den Versionen: danach sind ihre `uid`s nicht mehr auffindbar.
        "DELETE FROM sync_changes WHERE uid IN (SELECT uid FROM block_versions WHERE document_id = ?1)",
        "DELETE FROM sync_changes WHERE uid IN (SELECT uid FROM structure_versions WHERE document_id = ?1)",
        "DELETE FROM sync_changes WHERE uid IN (SELECT uid FROM document_versions WHERE document_id = ?1)",
        "DELETE FROM blocks WHERE document_id = ?1",
        "DELETE FROM document_structure WHERE document_id = ?1",
        "DELETE FROM block_versions WHERE document_id = ?1",
        "DELETE FROM structure_versions WHERE document_id = ?1",
        "DELETE FROM document_versions WHERE document_id = ?1",
        "DELETE FROM links WHERE source_document_id = ?1",
        "DELETE FROM tags WHERE document_id = ?1",
        "DELETE FROM mentions WHERE document_id = ?1",
        "DELETE FROM search_text WHERE document_id = ?1",
        "DELETE FROM tasks WHERE document_id = ?1",
        // `reminders_sent` bleibt: Mengen wachsen nur (siehe `sync::sets`).
        "DELETE FROM sync_held WHERE document_id = ?1",
        "DELETE FROM sync_conflicts WHERE object_kind IN ('block', 'document') AND object_id = ?1",
        "DELETE FROM documents WHERE id = ?1",
    ] {
        tx.execute(sql, [id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ohne Fassungen eines anderen Geräts ist die Historie dieselbe wie vor dem Abgleich, auch wenn das
    /// Gerät inzwischen eine andere Kennung hat, Fassungen noch keine tragen oder die Uhr zurückging.
    /// `before`: die Abfragen von damals.
    #[test]
    fn history_without_other_devices_is_unchanged() {
        fn before(s: &Store, id: &str) -> Vec<(i64, Vec<Block>)> {
            let c = &s.conn;
            let points: Vec<i64> = c
                .prepare(
                    "SELECT x FROM (SELECT last_edit AS x FROM block_versions WHERE document_id = ?1 \
                     UNION SELECT last_edit FROM structure_versions WHERE document_id = ?1) \
                     WHERE NOT EXISTS (SELECT 1 FROM block_versions v WHERE v.document_id = ?1 AND v.valid_from <= x AND x < v.last_edit) \
                     AND NOT EXISTS (SELECT 1 FROM structure_versions v WHERE v.document_id = ?1 AND v.valid_from <= x AND x < v.last_edit) \
                     ORDER BY x",
                )
                .unwrap()
                .query_map([id], |r| r.get(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            let at = |at: i64| {
                let structure: String = c
                    .query_row(
                        "SELECT structure FROM structure_versions WHERE document_id = ?1 AND valid_from <= ?2 \
                         ORDER BY valid_from DESC, version_id DESC LIMIT 1",
                        params![id, at],
                        |r| r.get(0),
                    )
                    .unwrap();
                let mut contents = HashMap::new();
                let mut st = c
                    .prepare(
                        "SELECT block_id, op, type, props, content FROM block_versions \
                         WHERE document_id = ?1 AND valid_from <= ?2 ORDER BY valid_from, version_id",
                    )
                    .unwrap();
                let mut rows = st.query(params![id, at]).unwrap();
                while let Some(r) = rows.next().unwrap() {
                    let block: String = r.get(0).unwrap();
                    if r.get::<_, String>(1).unwrap() == "delete" {
                        contents.remove(&block);
                        continue;
                    }
                    let fb = FlatBlock {
                        id: block.clone(),
                        kind: r.get(2).unwrap(),
                        props: r.get(3).unwrap(),
                        content: r.get(4).unwrap(),
                    };
                    contents.insert(block, fb);
                }
                blocks::assemble(
                    &serde_json::from_str::<Vec<_>>(&structure).unwrap(),
                    &contents,
                )
            };
            points.into_iter().map(|p| (p, at(p))).collect()
        }
        let mut s = Store::open_in_memory()
            .unwrap()
            .with_device("dev-1")
            .unwrap();
        let mut now = 1_796_000_000_000;
        let id = s.create_document(now, "Europe/Berlin", None).unwrap().id;
        let seed = std::cell::Cell::new(7_u64);
        let random = |n: u64| {
            let next = seed.get().wrapping_mul(6_364_136_223_846_793_005);
            seed.set(next.wrapping_add(1));
            (next >> 33) % n
        };
        for i in 0..300 {
            now += [900, 5_000, 29_000, 31_000, 90_000, -20_000][random(6) as usize];
            let blocks: Vec<Block> = (0..4)
                .filter(|_| random(4) > 0)
                .map(|b| Block {
                    id: format!("b{b}"),
                    kind: "paragraph".into(),
                    props: serde_json::json!({}),
                    content: Some(serde_json::json!([{"type": "text", "text": format!("{i}-{}", random(3)), "styles": {}}])),
                    children: vec![],
                })
                .collect();
            s.save_document(&id, &blocks, now).unwrap();
            if i == 100 {
                for t in ["block_versions", "structure_versions"] {
                    s.conn
                        .execute(&format!("UPDATE {t} SET origin_device = ''"), [])
                        .unwrap();
                }
            }
            if i == 200 {
                s = s
                    .with_device("dev-2")
                    .unwrap()
                    .with_former_devices(vec!["dev-1".into()]);
            }
        }
        let old = before(&s, &id);
        assert!(old.len() > 50);
        let points = s.history(&id).unwrap();
        let new = points
            .iter()
            .map(|p| (p.at, s.document_at(&id, p.at).unwrap()));
        assert_eq!(new.collect::<Vec<_>>(), old);
    }

    /// Schritte des Abfrageplans (`EXPLAIN QUERY PLAN`), die die Tabelle `tasks` lesen.
    fn task_steps(conn: &Connection, sql: &str) -> Vec<String> {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        let plan: Vec<String> = stmt
            .query_map(["x"], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        plan.into_iter().filter(|d| d.contains("tasks")).collect()
    }

    fn assert_by_document(steps: &[String]) {
        assert_eq!(
            steps.len(),
            3,
            "drei Aufgaben-Unterabfragen erwartet: {steps:#?}"
        );
        for step in steps {
            assert!(
                step.contains("document_id=?") && !step.contains("idx_tasks_checked"),
                "Aufgaben je Dokument müssen über den Primärschlüssel gelesen werden, nicht über \
                 alle offenen Aufgaben der Bibliothek: {steps:#?}"
            );
        }
    }

    /// Regression: Ohne Statistiken nahm SQLite für `document_id = ? AND checked = 0` den Index
    /// `idx_tasks_checked` und las so je Dokument alle offenen Aufgaben (Timeline und Suche bei
    /// großen Bibliotheken: Minuten statt Millisekunden).
    #[test]
    fn meta_query_uses_task_primary_key() {
        let sql = format!("SELECT {META_COLS} FROM documents d WHERE d.id = ?1");
        // Frisch migriert, ohne Statistiken – so sah jede bestehende Bibliothek aus.
        let conn = db::open_in_memory().unwrap();
        let has_stats: bool = conn
            .query_row(
                "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'sqlite_stat1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!has_stats);
        assert_by_document(&task_steps(&conn, &sql));

        // Mit Statistiken: viele offene Aufgaben in wenigen Dokumenten (ungünstigster Fall).
        conn.execute_batch(
            "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 2999) \
             INSERT INTO tasks (document_id, block_id, checked, text, status) \
             SELECT 'd' || (i % 3), 'b' || i, i % 5 = 0, '', 'open' FROM n; ANALYZE;",
        )
        .unwrap();
        assert_by_document(&task_steps(&conn, &sql));
    }

    /// Regression: Löschen aus dem Suchindex (bei jedem gespeicherten Block) geht über einen Index,
    /// nicht über die ganze Tabelle (vorher `blocks_fts` mit UNINDEXED-Spalten).
    #[test]
    fn search_text_delete_uses_index() {
        let conn = db::open_in_memory().unwrap();
        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN DELETE FROM search_text WHERE document_id = ?1 AND block_id = ?2",
            )
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(["d", "b"], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter().any(|d| d.contains("idx_search_text_block")),
            "{plan:#?}"
        );
    }

    fn paragraph(id: &str, text: &str) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: serde_json::json!({}),
            content: Some(serde_json::json!([{ "type": "text", "text": text, "styles": {} }])),
            children: vec![],
        }
    }

    /// Volltextindex und Inhaltstabelle bleiben nach allen Schreibwegen gleich (FTS5
    /// `integrity-check` mit Abgleich gegen `search_text`), und die Suche findet den neuen Stand.
    #[test]
    fn search_index_stays_in_sync_with_search_text() {
        let mut s = Store::open_in_memory().unwrap();
        let check = |s: &Store| {
            s.conn
                .execute(
                    "INSERT INTO blocks_fts (blocks_fts, rank) VALUES ('integrity-check', 1)",
                    [],
                )
                .unwrap();
        };
        let found = |s: &Store, q: &str| s.search(q, 10).unwrap().len();
        let a = s.create_document(1_000, "Europe/Berlin", None).unwrap().id;
        let b = s.create_document(2_000, "Europe/Berlin", None).unwrap().id;
        s.set_title(&a, "Wattturnier", 3_000).unwrap();
        s.save_document(
            &a,
            &[paragraph("x", "Preise besorgen"), paragraph("y", "Karten")],
            4_000,
        )
        .unwrap();
        s.save_document(&b, &[paragraph("x", "Preise vergleichen")], 4_000)
            .unwrap();
        check(&s);
        assert_eq!(found(&s, "Preise"), 2);
        // Ändern, Löschen eines Blocks, Umbenennen
        s.save_document(&a, &[paragraph("x", "Pokale besorgen")], 5_000)
            .unwrap();
        s.set_title(&a, "Schafkopfturnier", 6_000).unwrap();
        check(&s);
        assert_eq!(found(&s, "Preise"), 1);
        assert_eq!(found(&s, "Karten"), 0);
        assert_eq!(found(&s, "Wattturnier"), 0);
        assert_eq!(found(&s, "Schafkopf"), 1);
        assert_eq!(found(&s, "Pokale"), 1);
        // Titel leeren, endgültig löschen
        s.set_title(&a, "", 7_000).unwrap();
        s.trash(&b, 8_000).unwrap();
        s.purge(&b, 9_000).unwrap();
        check(&s);
        assert_eq!(found(&s, "Preise"), 0);
        let rows: i64 = s
            .conn
            .query_row("SELECT count(*) FROM search_text", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1, "nur noch „Pokale besorgen“");
    }

    /// `text_matches_query` muss genau wie der echte Index falten (Umlaute, Groß-/Kleinschreibung,
    /// Präfix) und alle Suchwörter verlangen, damit der Agentenpfad keine echten Treffer verwirft.
    #[test]
    fn text_matches_query_folds_like_the_index() {
        let s = Store::open_in_memory().unwrap();
        let m = |q: &str, t: &str| s.text_matches_query(q, t).unwrap();
        // Umlaute und Groß-/Kleinschreibung falten wie `unicode61 remove_diacritics 2`.
        assert!(m("anwaltin", "Die Anwältin ruft an"));
        assert!(m("ANWALT", "anwältin"), "Präfix und Faltung");
        // Alle Wörter müssen treffen (UND über die Blöcke, hier ein Text).
        assert!(m("anrufen anwalt", "Anwalt anrufen"));
        assert!(!m("anrufen anwalt", "nur anrufen"));
        assert!(!m("scheidung", "siehe anrufen"));
        // Nur Tags (oder leer): über den Text ist nichts zu prüfen.
        assert!(m("#privat", "beliebig"));
        assert!(m("", "beliebig"));
    }

    /// Regression: `parallel` liest die Fassungen anderer Dokumente über den Zeitindex (mit der
    /// längsten Fassungsdauer aus `idx_bv_span`), nicht alle Fassungen der Bibliothek.
    #[test]
    fn parallel_uses_time_index() {
        let conn = db::open_in_memory().unwrap();
        let mut stmt = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {}", parallel_sql()))
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(params!["d", 1, 10], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|d| d.contains("idx_bv_time (valid_from>? AND valid_from<?)")),
            "{plan:#?}"
        );
        assert!(plan.iter().any(|d| d.contains("idx_bv_span")), "{plan:#?}");
        assert!(!plan.iter().any(|d| d.starts_with("SCAN o")), "{plan:#?}");
    }

    /// Regression: Tags werden nicht über `idx_tags_tag` gezählt (ein Tabellenzugriff je Tag-Zeile).
    #[test]
    fn tag_counts_avoid_tag_index() {
        let conn = db::open_in_memory().unwrap();
        let mut stmt = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {TAG_COUNTS_SQL}"))
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(["[]"], |r| r.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        // Je nach Statistik liest SQLite `tags` sequenziell oder je Dokument über den
        // Primärschlüssel (beides 30–40 ms bei 20 000 Notizen), nur nicht über `idx_tags_tag`.
        assert!(
            !plan
                .iter()
                .any(|d| d.contains("SCAN t USING INDEX idx_tags_tag")),
            "{plan:#?}"
        );
    }

    /// Plan, mit dem FTS5 alte Segmente löscht (diese Anweisung schickt FTS5 selbst).
    fn fts_segment_delete_plan(store: &Store) -> String {
        store
            .conn
            .query_row(
                "EXPLAIN QUERY PLAN DELETE FROM blocks_fts_data WHERE id >= ?1 AND id <= ?2",
                [1, 2],
                |r| r.get(3),
            )
            .unwrap()
    }

    /// Eine Notiz mit zwölf Absätzen anlegen.
    fn add_note(store: &mut Store, i: i64) {
        let id = store.create_document(i, "UTC", Some(i)).unwrap().id;
        let blocks: Vec<Block> = (0..12)
            .map(|k| {
                paragraph(
                    &format!("n{i}b{k}"),
                    &format!("Absatz {k} der Notiz {i} Wort{i}x{k}"),
                )
            })
            .collect();
        store.save_document(&id, &blocks, i).unwrap();
    }

    /// Bibliothek, deren Statistik für `blocks_fts_data` aus der Zeit stammt, als sie fast leer
    /// war (so legt sie das erste Öffnen einer neuen Bibliothek an): „2 Zeilen“.
    fn store_with_stale_fts_statistics() -> Store {
        let mut store = Store::open_in_memory().unwrap();
        let mut i = 0;
        while store
            .conn
            .query_row("SELECT count(*) FROM blocks_fts_data", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
            < 40
        {
            i += 1;
            add_note(&mut store, i);
        }
        store
            .conn
            .execute_batch(
                "ANALYZE; UPDATE sqlite_stat1 SET stat = '2' WHERE tbl = 'blocks_fts_data'; \
                 ANALYZE sqlite_schema;",
            )
            .unwrap();
        let plan = fts_segment_delete_plan(&store);
        assert_eq!(plan, "SCAN blocks_fts_data", "Voraussetzung des Tests");
        store
    }

    /// Regression: Das stündliche `optimize` der App frischt auch die Statistik von Tabellen ohne
    /// Index auf (`PRAGMA optimize = 0x10002`; ohne `0x10000` blieb sie stehen).
    #[test]
    fn optimize_refreshes_statistics_of_tables_without_index() {
        let store = store_with_stale_fts_statistics();
        store.optimize();
        let plan = fts_segment_delete_plan(&store);
        assert!(plan.contains("USING INTEGER PRIMARY KEY"), "{plan}");
    }

    /// Regression: Wer in einer Sitzung viel schreibt (Massenimport, Agent), wartet nicht auf die
    /// stündliche Runde der App; der Store frischt die Statistik nach vielen Änderungen selbst auf.
    #[test]
    fn stale_statistics_are_refreshed_while_writing() {
        let mut store = store_with_stale_fts_statistics();
        let fixed = (1_000..1_300).find(|&i| {
            add_note(&mut store, i);
            fts_segment_delete_plan(&store).contains("USING INTEGER PRIMARY KEY")
        });
        assert!(fixed.is_some(), "{}", fts_segment_delete_plan(&store));
    }
}
