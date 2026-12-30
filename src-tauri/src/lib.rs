//! Tauri-Hülle: dünne Commands, die an `weile_core::Store` delegieren.
//!
//! Die gesamte Logik liegt in `weile-core`; hier wird nur die Datenbank geöffnet,
//! die aktuelle Zeit eingesetzt und Fehler in Strings übersetzt.

#[cfg(desktop)]
mod agent;
mod attachments;
mod autostart;
#[cfg(desktop)]
mod background;
mod backups;
#[cfg(test)]
mod bindings;
mod calendar;
#[cfg(desktop)]
mod claude_desktop;
mod db;
mod env;
mod export_dir;
mod language;
mod library;
mod links;
#[cfg(desktop)]
mod mail;
#[cfg(desktop)]
mod mcp_stdio;
mod open_docs;
#[cfg(desktop)]
mod reminders;
mod second_backup;
#[cfg(test)]
mod setting_keys;
#[cfg(desktop)]
mod sync;
mod windows;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use weile_core::tr;

use db::{Checked, Db, WriteDb, WriteResult};
use serde_json::Value;
use tauri::{Manager, State};
use weile_core::*;

/// Standard-Fenster (± ms) für die Suche nach "parallel bearbeitet".
const PARALLEL_MARGIN_MS: i64 = 5 * 60_000;

/// Der Store, wie er im Tauri-State liegt (geteilt mit dem MCP-Server in agent.rs).
pub(crate) type SharedStore = Arc<Mutex<Store>>;
type CmdResult<T> = std::result::Result<T, String>;

/// Öffnet die Bibliothek (mit Backups, F21) und startet den Rest der App.
fn open_and_start(app: &tauri::AppHandle) {
    let store = match library::open(app) {
        Ok((store, warnings)) => {
            for w in warnings {
                backups::add_warning(app, w);
            }
            store
        }
        Err(e) => {
            // Fenster bleibt unsichtbar; ohne Datenbank gibt es nichts anzuzeigen.
            eprintln!("weile: Datenbank nicht geöffnet: {e}");
            fatal(app, &e);
            return;
        }
    };
    // Das Hauptfenster ist in tauri.conf.json unsichtbar angelegt: Beim Autostart bleibt
    // es versteckt (nur Tray), sonst wird es sofort gezeigt.
    #[cfg(desktop)]
    if !autostart::is_login_start(std::env::args()) {
        background::show_main(app);
    }
    #[cfg(not(desktop))]
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
    }
    #[cfg(desktop)]
    let shortcuts = (
        quick_note::stored(&store, quick_note::Kind::Note),
        quick_note::stored(&store, quick_note::Kind::Task),
    );
    #[cfg(desktop)]
    app.manage(background::State::new(background::load(&store)));
    app.manage(background::Answers::default());
    // Arc: Der MCP-Server für Agenten (agent.rs) teilt sich den Store mit der Oberfläche.
    app.manage(Arc::new(Mutex::new(store)));
    #[cfg(desktop)]
    {
        app.manage(agent::State::default());
        agent::init(app);
        app.manage(quick_note::State::default());
        quick_note::register(app, quick_note::Kind::Note, &shortcuts.0);
        quick_note::register(app, quick_note::Kind::Task, &shortcuts.1);
        if let Err(e) = background::create_tray(app) {
            eprintln!("weile: {e}");
        }
        #[cfg(target_os = "macos")]
        if let Err(e) = background::install_macos_menu(app) {
            eprintln!("weile: App-Menü nicht angepasst: {e}");
        }
        reminders::start(app);
        backups::start(app.clone());
        second_backup::kick(app);
        autostart::refresh(app);
        calendar::start(app);
        mail::start(app);
        sync::init(app);
    }
}

/// Die Datenbank ließ sich nicht öffnen: Meldung zeigen, dann beenden.
fn fatal<R: tauri::Runtime>(app: &tauri::AppHandle<R>, message: &str) {
    #[cfg(desktop)]
    {
        use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
        let handle = app.clone();
        app.dialog()
            .message(tr!(
                "Weile kann die Datenbank nicht öffnen.\n\n{message}",
                "Weile cannot open the database.\n\n{message}"
            ))
            .title("Weile")
            .kind(MessageDialogKind::Error)
            .show(move |_| handle.exit(1));
    }
    #[cfg(not(desktop))]
    app.exit(1);
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// Lesen.
fn with<T>(db: &Db, f: impl FnOnce(&Store) -> Result<T>) -> CmdResult<T> {
    f(&*db.lock()?).map_err(|e| e.to_string())
}

/// Schreiben, wenn das Fenster die offene Bibliothek zeigt (siehe `db`).
fn write<T>(db: &WriteDb, f: impl FnOnce(&mut Store) -> Result<T>) -> WriteResult<T> {
    Ok(f(&mut *db.lock()?).map_err(|e| e.to_string())?)
}

/// Hier wurde `id` geändert: Die anderen Fenster übernehmen es, wie etwas von einem anderen Gerät. Das eigene kennt es
/// schon; seine Oberfläche meldet sich dafür mit ihrer Kennung an (`onDocumentsChanged`).
fn tell_others<R: tauri::Runtime>(window: &tauri::Window<R>, id: &str) {
    use tauri::EventTarget::{AnyLabel, Webview, WebviewWindow, Window};
    let other = |target: &tauri::EventTarget| match target {
        AnyLabel { label } | Window { label } | Webview { label } | WebviewWindow { label } => {
            label != window.label()
        }
        _ => true,
    };
    let _ = tauri::Emitter::emit_filter(window, agent::EVENT_CHANGED, id, other);
}

/// Wie [`write`]; danach erfahren es die anderen Fenster ([`tell_others`]).
fn write_shared<R: tauri::Runtime, T>(
    window: &tauri::Window<R>,
    db: &WriteDb,
    id: &str,
    f: impl FnOnce(&mut Store) -> Result<T>,
) -> WriteResult<T> {
    let result = write(db, f)?;
    tell_others(window, id);
    Ok(result)
}

/// Welche Bibliothek offen ist (`Store::generation`). Die Oberfläche fragt das einmal beim Laden, vor
/// allem anderen, und schickt es mit jedem Befehl mit.
#[tauri::command(async)]
fn library_generation(db: Db) -> CmdResult<u64> {
    with(&db, |s| Ok(s.generation()))
}

#[tauri::command(async)]
fn create_document<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    tz: String,
    anchor_at: Option<i64>,
) -> WriteResult<DocumentMeta> {
    let new = write(&db, |s| s.create_document(now(), &tz, anchor_at))?;
    tell_others(&window, &new.id);
    Ok(new)
}

#[tauri::command(async)]
fn create_canvas<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    tz: String,
) -> WriteResult<DocumentMeta> {
    let new = write(&db, |s| s.create_canvas(now(), &tz, None))?;
    tell_others(&window, &new.id);
    Ok(new)
}

#[tauri::command(async)]
fn create_topic<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    tz: String,
    title: String,
) -> WriteResult<DocumentMeta> {
    let new = write(&db, |s| s.create_topic(now(), &tz, &title))?;
    tell_others(&window, &new.id);
    Ok(new)
}

#[tauri::command(async)]
fn set_kind<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
    kind: DocumentKind,
) -> WriteResult<DocumentMeta> {
    write_shared(&window, &db, &id, |s| s.set_kind(&id, kind, now()))
}

#[tauri::command(async)]
fn list_topics(db: Db) -> CmdResult<Vec<TopicSummary>> {
    with(&db, |s| s.list_topics())
}

/// Ein Dokument mit den Marken zu genau diesem Stand.
#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct LoadedDocument {
    #[serde(flatten)]
    document: Document,
    heads: DocumentHeads,
}

/// Unter der Sperre des Aufrufers, damit Inhalt und Marken zusammengehören.
fn load_document(s: &Store, id: &str) -> Result<LoadedDocument> {
    Ok(LoadedDocument {
        document: s.get_document(id)?,
        heads: s.document_heads(id)?,
    })
}

/// Ohne Inhalt, für Namen.
#[tauri::command(async)]
fn document_meta(db: Db, id: String) -> CmdResult<DocumentMeta> {
    with(&db, |s| s.get_meta(&id))
}

/// `for_editor`: Der Editor dieses Fensters zeigt danach diesen Stand (`OpenDocs::loaded`). Wer nur liest, lässt es weg.
#[tauri::command(async)]
fn get_document<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: Db,
    open: State<open_docs::OpenDocs>,
    id: String,
    for_editor: Option<bool>,
) -> CmdResult<LoadedDocument> {
    with(&db, |s| {
        let loaded = load_document(s, &id)?;
        if for_editor == Some(true) {
            open.loaded(window.label(), &id, &loaded.document.blocks, &loaded.heads);
        }
        Ok(loaded)
    })
}

#[tauri::command(async)]
fn save_document<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    open: State<open_docs::OpenDocs>,
    id: String,
    mut blocks: Vec<Block>,
    base: Option<SaveBase>,
) -> WriteResult<SaveResult> {
    // Erst unter der Sperre: Was ausstand, gilt sonst als von diesem Fenster gespeichert.
    let result = write(&db, |s| {
        // Angehängte Aufgaben, die der Editor dieses Fensters noch nicht kannte, nicht überschreiben.
        let Some(mut base) = base else {
            open.merge_pending(window.label(), &id, &mut blocks);
            return s.save_document(&id, &blocks, now());
        };
        let pending = open.merge_pending_from(window.label(), &id, &mut blocks, &mut base);
        let save = |s: &mut Store| {
            let mut result = s.save_document_from(&id, &blocks, &base, now())?;
            if pending.added && result.merged.is_none() {
                // Der Kern vergleicht mit den ergänzten Blöcken, das Fenster mit seinen.
                let LoadedDocument { document, heads } = load_document(s, &id)?;
                result.merged = Some(MergedDocument {
                    title: document.meta.title,
                    blocks: document.blocks,
                    heads,
                });
            }
            Ok(result)
        };
        let result = save(s);
        match &result {
            Ok(result) => open.saved(window.label(), &id, &pending, result),
            Err(_) => open.save_failed(window.label(), &id, &pending),
        }
        result
    })?;
    let SaveResult {
        created,
        updated,
        deleted,
        structure_changed,
        ..
    } = &result;
    if *structure_changed
        || [created, updated, deleted]
            .iter()
            .any(|ids| !ids.is_empty())
    {
        tell_others(&window, &id);
    }
    Ok(result)
}

/// Payload von `blocks-appended`: Ein offener Editor fügt die Blöcke selbst ein.
#[derive(Clone, serde::Serialize)]
struct BlocksAppended {
    id: String,
    blocks: Vec<Block>,
}

/// Blöcke ans Ende einer Notiz hängen (Dialog „Neue Aufgabe“), auch wenn sie in einem Editor
/// offen ist: Dann sind die Blöcke dort ausstehend (`open_docs`), bis sein Stand sie enthält.
#[tauri::command(async)]
fn append_blocks<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    db: WriteDb,
    open: State<open_docs::OpenDocs>,
    id: String,
    blocks: Vec<Block>,
) -> WriteResult<SaveResult> {
    // Erst ausstehend vermerken, dann speichern: Eine Editor-Speicherung dazwischen bringt die
    // Blöcke sonst nicht zurück.
    let pending = open.add_pending(&id, open_docs::Op::Append(blocks.clone()));
    let result = write(&db, |s| {
        let result = s.append_blocks(&id, &blocks, now())?;
        if let Some(pending) = pending {
            let heads = s.document_heads(&id)?.blocks;
            for block in &result.created {
                if let Some(to) = heads.get(block) {
                    open.note_step(&id, pending, block, None, to.clone());
                }
            }
        }
        Ok(result)
    });
    match &result {
        Ok(_) => {
            let _ = tauri::Emitter::emit(&app, "blocks-appended", BlocksAppended { id, blocks });
        }
        Err(_) => open.cancel_pending(&id, pending),
    }
    result
}

/// Der Titel, den ein Editor zeigte, mit der Marke dazu (`DocumentHeads::meta`). Beide stammen aus demselben Stand.
#[derive(serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct TitleBase {
    before: String,
    heads: Heads,
}

/// Der Stand nach `set_title`. `title` und `heads` sind das nächste Paar für `TitleBase`: beide übernehmen oder beide
/// alten behalten, auch wenn nichts zu schreiben war.
#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct SavedTitle {
    #[serde(flatten)]
    meta: DocumentMeta,
    heads: Heads,
}

#[tauri::command(async)]
fn set_title<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
    title: String,
    base: Option<TitleBase>,
) -> WriteResult<SavedTitle> {
    write_shared(&window, &db, &id, |s| {
        let (meta, heads) = match base {
            Some(b) => s.set_title_from(&id, &title, &b.before, &b.heads, now())?,
            None => {
                let meta = s.set_title(&id, &title, now())?;
                (meta, s.document_heads(&id)?.meta)
            }
        };
        Ok(SavedTitle { meta, heads })
    })
}

#[tauri::command(async)]
fn set_anchor<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
    anchor_at: i64,
    tz: String,
) -> WriteResult<DocumentMeta> {
    write_shared(&window, &db, &id, |s| {
        s.set_anchor(&id, anchor_at, &tz, now())
    })
}

#[tauri::command(async)]
fn list_documents(
    db: Db,
    from: Option<i64>,
    to: Option<i64>,
    tag: Option<String>,
) -> CmdResult<Vec<DocumentMeta>> {
    with(&db, |s| s.list_documents(from, to, tag.as_deref()))
}

#[tauri::command(async)]
fn history(db: Db, id: String) -> CmdResult<Vec<HistoryPoint>> {
    with(&db, |s| s.history(&id))
}

#[tauri::command(async)]
fn document_at(db: Db, id: String, at: i64) -> CmdResult<Vec<Block>> {
    with(&db, |s| s.document_at(&id, at))
}

#[tauri::command(async)]
fn restore_version<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
    at: i64,
) -> WriteResult<SaveResult> {
    write_shared(&window, &db, &id, |s| s.restore_version(&id, at, now()))
}

#[tauri::command(async)]
fn block_history(db: Db, id: String, block_id: String) -> CmdResult<Vec<BlockVersion>> {
    with(&db, |s| s.block_history(&id, &block_id))
}

#[tauri::command(async)]
fn restore_block<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
    version_id: i64,
) -> WriteResult<SaveResult> {
    write_shared(&window, &db, &id, |s| {
        s.restore_block(&id, version_id, now())
    })
}

#[tauri::command(async)]
fn near(db: Db, id: String, window_ms: i64, limit: Option<usize>) -> CmdResult<Vec<NearDocument>> {
    with(&db, |s| s.near(&id, window_ms, limit.unwrap_or(50)))
}

#[tauri::command(async)]
fn parallel(db: Db, id: String) -> CmdResult<Vec<ParallelDocument>> {
    with(&db, |s| s.parallel(&id, PARALLEL_MARGIN_MS, 20))
}

#[tauri::command(async)]
fn backlinks(db: Db, id: String) -> CmdResult<Vec<DocumentMeta>> {
    with(&db, |s| s.backlinks(&id))
}

/// Alles für die Graphansicht (Dokumente, Personen, Links, Tags, Erwähnungen).
#[tauri::command(async)]
fn graph(db: Db) -> CmdResult<Graph> {
    with(&db, |s| s.graph())
}

#[tauri::command(async)]
fn search(db: Db, query: String, limit: Option<usize>) -> CmdResult<Vec<SearchHit>> {
    with(&db, |s| s.search(&query, limit.unwrap_or(100)))
}

#[tauri::command(async)]
fn suggest_documents(
    db: Db,
    query: String,
    around: i64,
    exclude: Option<String>,
) -> CmdResult<Vec<DocumentMeta>> {
    with(&db, |s| {
        s.suggest_documents(&query, around, exclude.as_deref(), 10)
    })
}

#[tauri::command(async)]
fn all_tags(db: Db) -> CmdResult<Vec<(String, i64)>> {
    with(&db, |s| s.all_tags())
}

/// Payload von `task-edited`: Ein offener Editor übernimmt die Änderung selbst.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskEdited {
    id: String,
    block_id: String,
    edit: weile_core::blocks::TaskEdit,
}

/// Phase oder Fälligkeit aus Aufgabenliste oder Board, Titel und Beschreibung aus der Ansicht „Links“. Ist das Dokument in einem Editor offen,
/// steht die Änderung dort aus (`open_docs`), bis sein Stand sie enthält – sonst würde seine
/// nächste Speicherung sie zurückdrehen.
fn edit_task<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: &WriteDb,
    open: &open_docs::OpenDocs,
    document_id: String,
    block_id: String,
    edit: weile_core::blocks::TaskEdit,
) -> WriteResult<SaveResult> {
    let pending = open.add_pending(
        &document_id,
        open_docs::Op::Task {
            block_id: block_id.clone(),
            edit: edit.clone(),
        },
    );
    let result = write(db, |s| {
        let mark = |s: &Store| -> Result<Option<Heads>> {
            Ok(s.document_heads(&document_id)?.blocks.remove(&block_id))
        };
        let from = pending.map(|_| mark(s)).transpose()?.flatten();
        let result = match &edit {
            weile_core::blocks::TaskEdit::Due { due } => {
                s.set_task_due(&document_id, &block_id, due.as_ref(), now())
            }
            weile_core::blocks::TaskEdit::Status { status } => {
                s.set_task_status(&document_id, &block_id, *status, now())
            }
            weile_core::blocks::TaskEdit::Link { .. } => {
                s.edit_task(&document_id, &block_id, &edit, now())
            }
        }?;
        if let Some(pending) = pending {
            if let Some(to) = mark(s)? {
                open.note_step(&document_id, pending, &block_id, from, to);
            }
        }
        Ok(result)
    });
    match &result {
        Ok(_) if pending.is_some() => {
            let payload = TaskEdited {
                id: document_id,
                block_id,
                edit,
            };
            let _ = tauri::Emitter::emit(app, "task-edited", payload);
        }
        Ok(_) => {}
        Err(_) => open.cancel_pending(&document_id, pending),
    }
    result
}

#[tauri::command(async)]
fn set_task_due(
    app: tauri::AppHandle,
    db: WriteDb,
    open: State<open_docs::OpenDocs>,
    document_id: String,
    block_id: String,
    due: Option<DueInput>,
) -> WriteResult<SaveResult> {
    let edit = weile_core::blocks::TaskEdit::Due { due };
    edit_task(&app, &db, &open, document_id, block_id, edit)
}

#[tauri::command(async)]
fn list_links(db: Db) -> CmdResult<Vec<SavedLink>> {
    with(&db, |s| s.list_links())
}

/// Das Thema für neue Links; `title`: sein Name, falls es noch keins gibt.
#[tauri::command(async)]
fn link_collection<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    tz: String,
    title: String,
) -> WriteResult<DocumentMeta> {
    let topic = write(&db, |s| s.link_collection(now(), &tz, &title))?;
    tell_others(&window, &topic.id);
    Ok(topic)
}

#[tauri::command(async)]
fn edit_link(
    app: tauri::AppHandle,
    db: WriteDb,
    open: State<open_docs::OpenDocs>,
    document_id: String,
    block_id: String,
    link: weile_core::blocks::LinkEdit,
) -> WriteResult<SaveResult> {
    let edit = weile_core::blocks::TaskEdit::Link { link };
    edit_task(&app, &db, &open, document_id, block_id, edit)
}

/// Nur, wenn das Dokument nirgends offen ist: Der Editor brächte den Link mit seiner nächsten Speicherung zurück. Er meldet
/// sich an, bevor er lädt, und laden kann er erst nach dieser Sperre (wie bei Agenten, ARCHITECTURE.md 6.9).
#[tauri::command(async)]
fn delete_link<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    open: State<open_docs::OpenDocs>,
    document_id: String,
    block_id: String,
) -> WriteResult<SaveResult> {
    write_shared(&window, &db, &document_id, |s| {
        if open.is_open(&document_id) {
            return Err(weile_core::Error::Invalid(tr!(
                "Die Notiz ist gerade geöffnet. Bitte den Link dort löschen",
                "The note is open right now. Please delete the link there"
            )));
        }
        s.delete_link(&document_id, &block_id, now())
    })
}

/// Höchstens so viele erledigte Aufgaben liefert `list_tasks`.
const DONE_TASKS_LIMIT: usize = 100;

#[tauri::command(async)]
fn list_tasks(db: Db, include_done: bool) -> CmdResult<Vec<Task>> {
    with(&db, |s| s.list_tasks(include_done, DONE_TASKS_LIMIT))
}

#[tauri::command(async)]
fn set_task_checked(
    app: tauri::AppHandle,
    db: WriteDb,
    open: State<open_docs::OpenDocs>,
    document_id: String,
    block_id: String,
    checked: bool,
) -> WriteResult<SaveResult> {
    let status = if checked {
        TaskStatus::Closed
    } else {
        TaskStatus::Open
    };
    let edit = weile_core::blocks::TaskEdit::Status { status };
    edit_task(&app, &db, &open, document_id, block_id, edit)
}

#[tauri::command(async)]
fn set_task_status(
    app: tauri::AppHandle,
    db: WriteDb,
    open: State<open_docs::OpenDocs>,
    document_id: String,
    block_id: String,
    status: TaskStatus,
) -> WriteResult<SaveResult> {
    let edit = weile_core::blocks::TaskEdit::Status { status };
    edit_task(&app, &db, &open, document_id, block_id, edit)
}

/// Höchstens so viele archivierte Aufgaben liefert `list_archived_tasks`.
const ARCHIVED_TASKS_LIMIT: usize = 200;

#[tauri::command(async)]
fn list_archived_tasks(db: Db) -> CmdResult<Vec<Task>> {
    with(&db, |s| s.list_archived_tasks(ARCHIVED_TASKS_LIMIT))
}

#[tauri::command(async)]
fn archive_closed_tasks<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    db: WriteDb,
    open: State<open_docs::OpenDocs>,
) -> WriteResult<usize> {
    let archived = weile_core::blocks::TaskEdit::Status {
        status: TaskStatus::Archived,
    };
    // Je Dokument vor dem Speichern vermerken (wie `edit_task`); gemeldet wird erst danach.
    let mut noted: Vec<(String, String, Option<u64>)> = Vec::new();
    let result = write(&db, |s| {
        let marks = |s: &Store, doc: &str| s.document_heads(doc).map(|h| h.blocks);
        // Auch Personen melden sich als offen an; sie haben keine Blöcke.
        let docs = open.open_ids().into_iter();
        let before: HashMap<String, _> = docs
            .filter_map(|d| marks(s, &d).ok().map(|m| (d, m)))
            .collect();
        let count = s.archive_closed_tasks_with(now(), &mut |doc, block_ids| {
            for b in block_ids {
                let op = open_docs::Op::Task {
                    block_id: b.clone(),
                    edit: archived.clone(),
                };
                noted.push((doc.into(), b.clone(), open.add_pending(doc, op)));
            }
        });
        // Auch nach einem Fehler: Die Dokumente davor sind gespeichert.
        for (doc, from) in before {
            let Ok(after) = marks(s, &doc) else { continue };
            for (_, block, pending) in noted.iter().filter(|n| n.0 == doc) {
                if let (Some(pending), Some(to)) = (pending, after.get(block)) {
                    open.note_step(&doc, *pending, block, from.get(block).cloned(), to.clone());
                }
            }
        }
        count
    });
    // Bei einem Fehler war das zuletzt vermerkte Dokument das, dessen Speichern scheiterte.
    let failed = result.as_ref().err().and(noted.last().map(|n| n.0.clone()));
    for (doc, block_id, pending) in noted {
        if Some(&doc) == failed.as_ref() {
            open.cancel_pending(&doc, pending);
        } else if pending.is_some() {
            let payload = TaskEdited {
                id: doc,
                block_id,
                edit: archived.clone(),
            };
            let _ = tauri::Emitter::emit(&app, "task-edited", payload);
        }
    }
    result
}

/// Im Papierkorb steht nichts zur Wahl: Hinein und heraus ändert sich, wie viel zu entscheiden ist. Ohne laufenden
/// Abgleich meldet das sonst niemand.
fn conflicts_changed<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let _ = tauri::Emitter::emit(app, sync::EVENT_CHANGED, ());
}

/// Im Papierkorb zählt eine Notiz zu keinem Termin.
fn event_notes_changed<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let _ = tauri::Emitter::emit(app, calendar::EVENT_CHANGED, ());
}

#[tauri::command(async)]
fn trash<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
) -> WriteResult<DocumentMeta> {
    let result = write_shared(&window, &db, &id, |s| s.trash(&id, now()))?;
    conflicts_changed(&app);
    event_notes_changed(&app);
    Ok(result)
}

#[tauri::command(async)]
fn restore<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
) -> WriteResult<DocumentMeta> {
    let result = write_shared(&window, &db, &id, |s| s.restore(&id, now()))?;
    conflicts_changed(&app);
    event_notes_changed(&app);
    Ok(result)
}

#[tauri::command(async)]
fn list_trash(db: Db) -> CmdResult<Vec<DocumentMeta>> {
    with(&db, |s| s.list_trash())
}

#[tauri::command(async)]
fn purge<R: tauri::Runtime>(window: tauri::Window<R>, db: WriteDb, id: String) -> WriteResult<()> {
    write_shared(&window, &db, &id, |s| s.purge(&id, now()))
}

#[tauri::command(async)]
fn empty_trash<R: tauri::Runtime>(window: tauri::Window<R>, db: WriteDb) -> WriteResult<usize> {
    write_shared(&window, &db, "", |s| s.empty_trash(now()))
}

#[tauri::command(async)]
fn get_setting(db: Db, key: String) -> CmdResult<Option<Value>> {
    with(&db, |s| s.get_setting(&key))
}

/// Einstellungen, die die Oberfläche nicht über `set_setting` ändern darf: Sie haben eigene Befehle
/// oder gehören (wie `libraryId` und die zuletzt benutzte Gerätekennung) der Bibliothek selbst.
fn is_protected(key: &str) -> bool {
    #[cfg(desktop)]
    if mail::is_protected(key) || sync::is_protected(key) {
        return true;
    }
    export_dir::is_protected(key)
        || key == weile_core::backup::DIR_SETTING
        || key == weile_core::second::DIR_SETTING
        || weile_core::library::LIBRARY_SETTINGS.contains(&key)
}

#[tauri::command(async)]
fn set_setting(db: WriteDb, key: String, value: Value) -> WriteResult<()> {
    if is_protected(&key) {
        return Err(tr!(
            "Einstellung {key} lässt sich so nicht ändern",
            "Setting {key} cannot be changed this way"
        )
        .into());
    }
    write(&db, |s| s.set_setting(&key, &value))
}

/// Eine geteilte Einstellung hat sich geändert, hier oder auf einem anderen Gerät: Wer eine zeigt, lädt sie neu.
pub(crate) const SETTINGS_CHANGED: &str = "settings-changed";

/// Wie [`write`]; danach erfahren es alle Fenster, auch das eigene.
fn write_setting<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: &WriteDb,
    f: impl FnOnce(&mut Store) -> Result<()>,
) -> WriteResult<()> {
    write(db, f)?;
    settings_changed(app);
    Ok(())
}

fn settings_changed<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let _ = tauri::Emitter::emit(app, SETTINGS_CHANGED, ());
}

/// Zeitfenster der Seitenleiste in Stunden.
const CONTEXT_WINDOW_KEY: &str = "contextWindowHours";

/// Geteilte Einstellungen, die die Oberfläche direkt liest (`weile_core::sync::settings`). Geändert
/// werden sie einzeln: Eine Ansicht mit altem Stand überschriebe sonst, was inzwischen vom anderen
/// Gerät kam.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SharedSettings {
    /// Zeitfenster der Seitenleiste; `null`: nie gewählt.
    context_window_hours: Option<u32>,
    /// Eigene E-Mail-Adressen, klein geschrieben und sortiert.
    my_emails: Vec<String>,
    /// Ausgeblendete Namensvorschläge: Dokument → Personen.
    unlinked_hidden: std::collections::BTreeMap<String, Vec<String>>,
}

#[tauri::command(async)]
fn shared_settings(db: Db) -> CmdResult<SharedSettings> {
    with(&db, |s| {
        let hours = s.shared_setting(CONTEXT_WINDOW_KEY)?;
        Ok(SharedSettings {
            context_window_hours: hours
                .and_then(|v| v.as_u64())
                .and_then(|h| h.try_into().ok()),
            my_emails: s.my_emails()?,
            unlinked_hidden: s.unlinked_hidden()?,
        })
    })
}

#[tauri::command(async)]
fn set_context_window<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    db: WriteDb,
    hours: u32,
) -> WriteResult<()> {
    let hours = Value::from(hours);
    write_setting(&app, &db, |s| {
        s.set_shared_setting(CONTEXT_WINDOW_KEY, &hours, now())
    })
}

/// Ergänzt (`mine`) oder entfernt eine eigene Adresse.
#[tauri::command(async)]
fn set_my_email<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    db: WriteDb,
    address: String,
    mine: bool,
) -> WriteResult<()> {
    write_setting(&app, &db, |s| s.set_my_email(&address, mine, now()))
}

/// Blendet den Vorschlag, die Person im Dokument zu verknüpfen, aus.
#[tauri::command(async)]
fn hide_unlinked<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    db: WriteDb,
    document_id: String,
    person_id: String,
) -> WriteResult<()> {
    write_setting(&app, &db, |s| {
        s.hide_unlinked(&document_id, &person_id, now())
    })
}

/// Zielordner für Exporte: der gewählte (`export_dir`), sonst Downloads, Dokumente oder Home.
fn export_base(app: &tauri::AppHandle, db: &SharedStore) -> CmdResult<std::path::PathBuf> {
    let p = app.path();
    let defaults = [
        p.download_dir().ok(),
        p.document_dir().ok(),
        p.home_dir().ok(),
    ];
    let store = db
        .lock()
        .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))?;
    export_dir::base(&store, &defaults).ok_or_else(|| {
        tr!(
            "Kein Zielordner für den Export gefunden",
            "No target folder for the export found"
        )
    })
}

/// Export in einen neuen Unterordner `<folder>` des Zielordners; gibt den Ordnerpfad zurück.
#[tauri::command]
fn export_all(
    app: tauri::AppHandle,
    db: Db,
    folder: String,
    files: Vec<ExportFile>,
    vcard: Option<String>,
) -> CmdResult<String> {
    let base = export_base(&app, db.shared())?;
    with(&db, |s| {
        export::write_export(s, &base, &folder, &files, vcard.as_deref())
    })
    .map(|dir| dir.display().to_string())
}

/// Öffnet den Ordnerdialog (im zuletzt gewählten Ordner) und merkt sich die Wahl. `None` bei Abbruch.
/// `async`, damit der Dialog nicht auf dem Hauptthread blockiert (dort würde die App einfrieren).
#[cfg(desktop)]
#[tauri::command]
async fn choose_export_dir(app: tauri::AppHandle, db: WriteDb<'_>) -> WriteResult<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let start = {
        let store = db.lock()?;
        let p = app.path();
        export_dir::base(&store, &[p.download_dir().ok(), p.home_dir().ok()])
    };
    let mut dialog = app.dialog().file().set_title(&tr!(
        "Zielordner für den Export wählen",
        "Choose target folder for the export"
    ));
    if let Some(dir) = start {
        dialog = dialog.set_directory(dir);
    }
    if let Some(w) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&w);
    }
    let Some(picked) = dialog.blocking_pick_folder() else {
        return Ok(None);
    };
    let dir = picked.into_path().map_err(|e| e.to_string())?;
    let mut store = db.lock()?;
    export_dir::remember(&mut store, &dir)?;
    Ok(Some(dir.display().to_string()))
}

// ---------------------------------------------------------------- Notizfenster

/// Notiz in eigenem Fenster öffnen (oder das vorhandene nach vorn holen). `async`: Fenster dürfen
/// unter Windows nicht aus einem synchronen Befehl angelegt werden.
#[tauri::command]
async fn open_doc_window<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    window: tauri::Window<R>,
    id: String,
) -> WriteResult<()> {
    // Gleich steht hier womöglich eine andere Bibliothek.
    sync::idle(&app)?;
    windows::open(&app, &id)?;
    if let Err(busy) = sync::idle(&app) {
        // Hat eben erst begonnen und dieses Fenster vielleicht noch nicht gesehen.
        windows::close(&app, &id);
        return Err(busy.into());
    }
    if window.label() != "main" {
        windows::tell_main(&app, &id);
    }
    Ok(())
}

/// Holt das Fenster einer Notiz nach vorn; `false`, wenn sie in keinem eigenen Fenster offen ist.
#[tauri::command]
fn focus_doc_window(app: tauri::AppHandle, id: String) -> CmdResult<bool> {
    windows::focus(&app, &id)
}

/// Ist die Notiz in einem eigenen Fenster offen?
#[tauri::command]
fn doc_window_open<R: tauri::Runtime>(app: tauri::AppHandle<R>, id: String) -> CmdResult<bool> {
    Ok(app.get_webview_window(&windows::label(&id)?).is_some())
}

/// Aus einem Notizfenster: im Hauptfenster öffnen (Link, Person).
#[tauri::command]
fn show_in_main<R: tauri::Runtime>(app: tauri::AppHandle<R>, route: Value) -> WriteResult<()> {
    // Dort lässt sich gerade nichts öffnen; das Notizfenster soll es wissen und bleiben.
    sync::idle(&app)?;
    Ok(windows::show_in_main(&app, route)?)
}

#[tauri::command]
fn set_window_title(window: tauri::Window, title: String) -> CmdResult<()> {
    window.set_title(&title).map_err(|e| e.to_string())
}

/// Verwirft ein Dokument, das nie Inhalt hatte (beim Verlassen nach „+ Neu“). `true`, wenn gelöscht.
#[tauri::command(async)]
fn discard_if_empty<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
) -> WriteResult<bool> {
    let discarded = write(&db, |s| s.discard_if_empty(&id))?;
    if discarded {
        tell_others(&window, &id);
    }
    Ok(discarded)
}

// ---------------------------------------------------------------- Anhänge (F23)

/// Nimmt eine Datei als Anhang an: Inhalt als Rohdaten, Name (`x-name`) und Typ (`x-mime`)
/// URL-kodiert als Kopfzeilen. `async`, damit große Dateien den Hauptthread nicht blockieren.
#[tauri::command]
async fn add_attachment(
    db: WriteDb<'_>,
    request: tauri::ipc::Request<'_>,
) -> WriteResult<weile_core::attachments::Added> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(tr!(
            "Erwartet: Dateiinhalt als Rohdaten",
            "Expected: file content as raw bytes"
        )
        .into());
    };
    let header = |k: &str| {
        request
            .headers()
            .get(k)
            .and_then(|v| v.to_str().ok())
            .map(attachments::percent_decode)
            .unwrap_or_default()
    };
    let (name, mime) = (header("x-name"), header("x-mime"));
    attachments::add(&db, &name, &mime, bytes, now())
}

/// Öffnet einen Anhang im zugehörigen Programm (über eine Kopie im Temp-Ordner).
#[cfg(desktop)]
#[tauri::command]
async fn open_attachment(app: tauri::AppHandle, hash: String) -> CmdResult<()> {
    attachments::open_with_system(&app, &hash)
}

/// Feste Adressen für „Über Weile“. Die Oberfläche nennt nur einen Schlüssel, nie eine URL: So
/// kann die Webansicht keine beliebigen Adressen im Browser öffnen lassen.
fn project_link(which: &str) -> Option<&'static str> {
    match which {
        "website" => Some("https://weile.io"),
        "source" => Some("https://github.com/weile-io/weile"),
        "license" => Some("https://www.gnu.org/licenses/agpl-3.0.html"),
        _ => None,
    }
}

/// Öffnet eine der festen Projektadressen (`project_link`) im Standardbrowser.
#[tauri::command]
fn open_project_link(app: tauri::AppHandle, which: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let url = project_link(&which).ok_or_else(|| format!("Unbekannter Link: {which}"))?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- Bibliotheksordner (F22)

#[tauri::command]
fn library_status(app: tauri::AppHandle) -> library::Status {
    library::status(&app)
}

/// Ordnerdialog des Systems (blockierend, darum nur aus `async`-Befehlen).
#[cfg(desktop)]
fn pick_folder(app: &tauri::AppHandle, title: &str) -> Option<std::path::PathBuf> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file().set_title(title);
    if let Some(w) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&w);
    }
    dialog
        .blocking_pick_folder()
        .and_then(|p| p.into_path().ok())
}

/// Bibliothek in einen leeren Ordner verschieben. `None` bei Abbruch. Danach lädt die Oberfläche neu.
#[cfg(desktop)]
#[tauri::command]
async fn move_library(
    app: tauri::AppHandle,
    db: WriteDb<'_>,
) -> WriteResult<Option<library::Status>> {
    let Some(target) = pick_folder(
        &app,
        &tr!(
            "Leeren Ordner für die Bibliothek wählen",
            "Choose an empty folder for the library"
        ),
    ) else {
        return Ok(None);
    };
    move_library_to(&app, &db, &target).await.map(Some)
}

#[cfg(desktop)]
async fn move_library_to<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: &WriteDb<'_>,
    target: &std::path::Path,
) -> WriteResult<library::Status> {
    let mut alone = sync::exclusive(app)?;
    close_doc_windows(app).await?;
    alone.rest().await;
    let mut store = db.lock()?;
    library::move_to(app, &mut store, target)?;
    // Die verschobene Bibliothek nimmt ihre Sicherungen mit (auch die „vor Umzug“).
    second_backup::kick(app);
    Ok(library::status(app))
}

/// Vorhandene Bibliothek öffnen (`default`: die im Standardordner, sonst Ordnerdialog).
#[cfg(desktop)]
#[tauri::command]
async fn open_library(
    app: tauri::AppHandle,
    db: WriteDb<'_>,
    default: bool,
) -> WriteResult<library::OpenResult> {
    let target = if default {
        library::default_dir(&app)
    } else {
        match pick_folder(
            &app,
            &tr!(
                "Ordner mit einer Weile-Bibliothek wählen",
                "Choose a folder with a Weile library"
            ),
        ) {
            Some(p) => p,
            None => return Ok(library::OpenResult::Cancelled),
        }
    };
    switch_library(&app, &db, sync::exclusive(&app)?, &target, false).await
}

/// Wechselt zur Bibliothek in `target`; bei einer fremden Sperre erst nach Rückfrage (`force`).
#[cfg(desktop)]
async fn switch_library<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: &WriteDb<'_>,
    mut alone: sync::Exclusive,
    target: &std::path::Path,
    force: bool,
) -> WriteResult<library::OpenResult> {
    close_doc_windows(app).await?;
    alone.rest().await;
    let mut store = db.lock()?;
    let old = second_backup::paths(app, &mut store);
    let result = library::open_other(app, &mut store, target, force, library::Origin::Existing)?;
    if matches!(result, library::OpenResult::Opened { .. }) {
        second_backup::sync_closed(app, old);
        second_backup::kick(app);
    }
    Ok(result)
}

/// Nach der Rückfrage wegen einer fremden Sperre: trotzdem öffnen.
#[tauri::command]
async fn confirm_open_library<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    db: WriteDb<'_>,
) -> WriteResult<library::OpenResult> {
    let alone = sync::exclusive(&app)?;
    let target = library::take_pending(&app)?;
    switch_library(&app, &db, alone, &target, true).await
}

#[tauri::command]
fn delete_previous_library(app: tauri::AppHandle) -> CmdResult<library::Status> {
    library::delete_previous(&app)
}

/// Bibliothek im Finder/Explorer zeigen.
#[cfg(desktop)]
#[tauri::command]
fn reveal_library(app: tauri::AppHandle) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let d = library::dir(&app);
    let target = if d.join(weile_core::library::DB_FILE).is_file() {
        d.join(weile_core::library::DB_FILE)
    } else {
        d
    };
    app.opener()
        .reveal_item_in_dir(target)
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- Backups (F21)

#[tauri::command]
fn backup_status(app: tauri::AppHandle, db: Db) -> CmdResult<backups::Status> {
    let store = db.lock()?;
    backups::status(&app, &store)
}

#[tauri::command]
fn backup_now(app: tauri::AppHandle, db: Db) -> CmdResult<backups::Status> {
    let store = db.lock()?;
    let status = backups::backup_now(&app, &store, now());
    second_backup::kick(&app);
    status
}

/// Vor dem Wiederherstellen: siehe [`backups::is_other_library`].
#[tauri::command]
fn backup_is_other_library(app: tauri::AppHandle, db: Db, file_name: String) -> CmdResult<bool> {
    let store = db.lock()?;
    backups::is_other_library(&store, &backups::default_dir(&app)?, &file_name)
}

/// Schließt alle Notizfenster und wartet, bis sie gespeichert haben und weg sind.
async fn close_doc_windows<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> CmdResult<()> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || windows::close_all_blocking(&app))
        .await
        .map_err(|e| e.to_string())?
}

/// Spielt ein Backup zurück. Die Oberfläche lädt danach neu. Notizfenster werden vorher
/// geschlossen; was sie noch speichern, landet im Backup „vor Wiederherstellung“. Der Abgleich ist
/// danach aus: Die Bibliothek ist ein neues Gerät außerhalb jedes Verbunds. Scheitert etwas erst, wenn
/// der Inhalt schon ersetzt ist, gilt das als gelungen, damit die Oberfläche neu lädt; der Fehler steht
/// danach als Meldung bei den Backups.
#[tauri::command]
async fn restore_backup<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    db: WriteDb<'_>,
    file_name: String,
) -> WriteResult<()> {
    let mut alone = sync::exclusive(&app)?;
    close_doc_windows(&app).await?;
    alone.rest().await;
    let mut store = db.lock()?;
    let (before, generation) = (sync::Before::of(&store), store.generation());
    if let Err(reason) = backups::restore(&app, &mut store, &file_name, now()) {
        if store.generation() == generation {
            return Err(reason.into());
        }
        backups::add_warning(
            &app,
            tr!(
                "Die Sicherung wurde zurückgespielt, aber danach ist etwas gescheitert. Bitte Weile ganz beenden, wieder öffnen und prüfen, ob alles da ist. {reason}",
                "The backup was restored, but something failed afterwards. Please quit Weile completely, open it again and check that everything is there. {reason}"
            ),
        );
    }
    alone.restored(&mut store, before);
    // Die Sicherung „vor Wiederherstellung“ gleich mitnehmen.
    second_backup::kick(&app);
    Ok(())
}

#[tauri::command]
fn clear_backup_warnings(app: tauri::AppHandle) {
    backups::clear_warnings(&app);
}

#[tauri::command]
fn reset_backup_dir(app: tauri::AppHandle, db: WriteDb) -> WriteResult<backups::Status> {
    let mut store = db.lock()?;
    backups::set_dir(&mut store, None)?;
    Ok(backups::status(&app, &store)?)
}

/// Ordnerdialog für den Zielordner der Backups. `None` bei Abbruch.
#[cfg(desktop)]
#[tauri::command]
async fn choose_backup_dir(
    app: tauri::AppHandle,
    db: WriteDb<'_>,
) -> WriteResult<Option<backups::Status>> {
    use tauri_plugin_dialog::DialogExt;
    let start = {
        let store = db.lock()?;
        store.backup_dir(&backups::default_dir(&app)?)
    };
    let mut dialog = app.dialog().file().set_title(&tr!(
        "Zielordner für Backups wählen",
        "Choose target folder for backups"
    ));
    if start.is_dir() {
        dialog = dialog.set_directory(start);
    }
    if let Some(w) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&w);
    }
    let Some(picked) = dialog.blocking_pick_folder() else {
        return Ok(None);
    };
    let dir = picked.into_path().map_err(|e| e.to_string())?;
    let mut store = db.lock()?;
    // Der Backup-Ordner darf nicht im zweiten Sicherungsort liegen (und umgekehrt).
    if let Some(second) = store.second_backup_dir() {
        second_backup::validate_second_dir(&second, &dir, &library::dir(&app))?;
    }
    backups::set_dir(&mut store, Some(&dir))?;
    // Gleich in den neuen Ordner sichern: zeigt, dass er beschreibbar ist.
    store
        .backup_now(
            &backups::default_dir(&app)?,
            weile_core::backup::Reason::Manual,
            now(),
        )
        .map_err(|e| e.to_string())?;
    second_backup::kick(&app);
    Ok(Some(backups::status(&app, &store)?))
}

/// Ordnerdialog für den zweiten Sicherungsort. `None` bei Abbruch. Legt gleich eine Sicherung an
/// (mit Kennung der Bibliothek) und stößt die Kopie an.
#[cfg(desktop)]
#[tauri::command]
async fn choose_second_backup_dir(
    app: tauri::AppHandle,
    db: WriteDb<'_>,
) -> WriteResult<Option<backups::Status>> {
    let Some(dir) = pick_folder(
        &app,
        &tr!(
            "Zweiten Sicherungsort wählen (z. B. einen Cloud-Ordner)",
            "Choose a second backup location (e.g. a cloud folder)"
        ),
    ) else {
        return Ok(None);
    };
    let mut store = db.lock()?;
    let default = backups::default_dir(&app)?;
    second_backup::validate_second_dir(&dir, &store.backup_dir(&default), &library::dir(&app))?;
    second_backup::set_dir(&mut store, Some(&dir))?;
    store
        .backup_now(&default, weile_core::backup::Reason::Manual, now())
        .map_err(|e| e.to_string())?;
    second_backup::kick(&app);
    Ok(Some(backups::status(&app, &store)?))
}

/// Zweiten Sicherungsort abschalten. Die Dateien dort bleiben.
#[tauri::command]
fn reset_second_backup_dir(app: tauri::AppHandle, db: WriteDb) -> WriteResult<backups::Status> {
    let mut store = db.lock()?;
    second_backup::set_dir(&mut store, None)?;
    Ok(backups::status(&app, &store)?)
}

/// „Bibliothek aus Sicherung anlegen …“: Sicherungsdatei und leeren Ordner wählen, dort eine
/// Bibliothek aus der Sicherung anlegen und zu ihr wechseln.
#[cfg(desktop)]
#[tauri::command]
async fn create_library_from_backup(
    app: tauri::AppHandle,
    db: WriteDb<'_>,
) -> WriteResult<library::OpenResult> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app
        .dialog()
        .file()
        .set_title(&tr!("Sicherung wählen", "Choose a backup"))
        .add_filter("Weile", &["db"]);
    if let Some(w) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&w);
    }
    let Some(file) = dialog.blocking_pick_file().and_then(|p| p.into_path().ok()) else {
        return Ok(library::OpenResult::Cancelled);
    };
    let Some(target) = pick_folder(
        &app,
        &tr!(
            "Leeren Ordner für die neue Bibliothek wählen",
            "Choose an empty folder for the new library"
        ),
    ) else {
        return Ok(library::OpenResult::Cancelled);
    };
    create_library_at(&app, &db, &file, &target).await
}

#[cfg(desktop)]
async fn create_library_at<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: &WriteDb<'_>,
    file: &std::path::Path,
    target: &std::path::Path,
) -> WriteResult<library::OpenResult> {
    // Vor dem Anlegen: „Beschäftigt“ soll keinen Ordner hinterlassen.
    let mut alone = sync::exclusive(app)?;
    // Pfade des alten Rechners gelten hier nicht (der zweite Sicherungsort bleibt: Er ist der Sinn).
    let reset = [
        weile_core::backup::DIR_SETTING,
        export_dir::SETTING,
        agent::KEY_IMPORT_DIR,
    ];
    let report =
        weile_core::library::create_from_backup(file, target, &reset).map_err(|e| e.to_string())?;
    let opened = match close_doc_windows(app).await {
        Ok(()) => {
            alone.rest().await;
            open_created_library(app, db, target)
        }
        Err(e) => Err(e.into()),
    };
    let (result, old) = opened.inspect_err(|_| {
        // Nicht geöffnet: Der Ordner soll nicht wie eine Bibliothek aussehen.
        if let Err(e) = weile_core::library::remove_created(target, report.dir_existed) {
            eprintln!("weile: Angelegte Bibliothek nicht aufgeräumt: {e}");
        }
    })?;
    second_backup::sync_closed(app, old);
    second_backup::kick(app);
    if report.attachments_missing {
        backups::add_warning(
            app,
            tr!(
                "Neben der Sicherung lag kein Ordner attachments/. Anhänge fehlen in der neuen Bibliothek.",
                "There was no attachments/ folder next to the backup. Attachments are missing in the new library."
            ),
        );
    }
    Ok(result)
}

/// Wechselt zur gerade angelegten Bibliothek; dazu, was für den zweiten Sicherungsort der bisherigen
/// noch zu tun ist. Bei einem Fehler ist die bisherige noch offen.
#[cfg(desktop)]
fn open_created_library<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: &WriteDb,
    target: &std::path::Path,
) -> WriteResult<(library::OpenResult, second_backup::Paths)> {
    let mut store = db.lock()?;
    let old = second_backup::paths(app, &mut store);
    let origin = library::Origin::Backup;
    let result = library::open_other(app, &mut store, target, true, origin)?;
    Ok((result, old))
}

/// Eine Textdatei (z. B. `.vcf`) in den Zielordner für Exporte schreiben; gibt den Pfad zurück.
#[tauri::command]
fn save_download(app: tauri::AppHandle, db: Db, name: String, text: String) -> CmdResult<String> {
    let base = export_base(&app, db.shared())?;
    export::write_file(&base, &name, &text)
        .map(|p| p.display().to_string())
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- Personen

#[tauri::command(async)]
fn create_person<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    data: PersonData,
) -> WriteResult<Person> {
    let new = write(&db, |s| s.create_person(&data, now()))?;
    tell_others(&window, &new.id);
    Ok(new)
}

/// Eine Person mit der Marke zu genau diesem Stand. Die Angaben und `heads` sind das nächste Paar für `PersonBase`:
/// beide übernehmen oder beide alten behalten, auch wenn beim Speichern nichts zu schreiben war.
#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct LoadedPerson {
    #[serde(flatten)]
    person: Person,
    heads: Heads,
}

/// Die Angaben, die ein Formular zeigte, mit der Marke dazu. Beide stammen aus demselben Stand.
#[derive(serde::Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct PersonBase {
    before: PersonData,
    heads: Heads,
}

#[tauri::command(async)]
fn get_person(db: Db, id: String) -> CmdResult<LoadedPerson> {
    with(&db, |s| {
        Ok(LoadedPerson {
            person: s.get_person(&id)?,
            heads: s.person_heads(&id)?,
        })
    })
}

#[tauri::command(async)]
fn update_person<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
    data: PersonData,
    base: Option<PersonBase>,
) -> WriteResult<LoadedPerson> {
    write_shared(&window, &db, &id, |s| {
        let (person, heads) = match base {
            Some(b) => s.update_person_from(&id, &data, &b.before, &b.heads, now())?,
            None => {
                let person = s.update_person(&id, &data, now())?;
                (person, s.person_heads(&id)?)
            }
        };
        Ok(LoadedPerson { person, heads })
    })
}

#[tauri::command(async)]
fn list_people(db: Db, query: Option<String>, company: Option<String>) -> CmdResult<Vec<Person>> {
    with(&db, |s| s.list_people(query.as_deref(), company.as_deref()))
}

#[tauri::command(async)]
fn companies(db: Db) -> CmdResult<Vec<(String, i64)>> {
    with(&db, |s| s.companies())
}

#[tauri::command(async)]
fn departments(db: Db, company: Option<String>) -> CmdResult<Vec<(String, i64)>> {
    with(&db, |s| s.departments(company.as_deref()))
}

#[tauri::command(async)]
fn person_history(db: Db, id: String) -> CmdResult<Vec<PersonVersion>> {
    with(&db, |s| s.person_history(&id))
}

#[tauri::command(async)]
fn person_documents(db: Db, id: String) -> CmdResult<Vec<DocumentMeta>> {
    with(&db, |s| s.person_documents(&id))
}

#[tauri::command(async)]
fn document_people(db: Db, id: String) -> CmdResult<Vec<MentionedPerson>> {
    with(&db, |s| s.document_people(&id))
}

#[tauri::command(async)]
fn trash_person<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
) -> WriteResult<Person> {
    let result = write_shared(&window, &db, &id, |s| s.trash_person(&id, now()))?;
    conflicts_changed(&app);
    Ok(result)
}

#[tauri::command(async)]
fn restore_person<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
) -> WriteResult<Person> {
    let result = write_shared(&window, &db, &id, |s| s.restore_person(&id, now()))?;
    conflicts_changed(&app);
    Ok(result)
}

#[tauri::command(async)]
fn list_trashed_people(db: Db) -> CmdResult<Vec<Person>> {
    with(&db, |s| s.list_trashed_people())
}

#[tauri::command(async)]
fn purge_person<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    id: String,
) -> WriteResult<()> {
    write_shared(&window, &db, &id, |s| s.purge_person(&id, now()))
}

#[tauri::command(async)]
fn import_people<R: tauri::Runtime>(
    window: tauri::Window<R>,
    db: WriteDb,
    people: Vec<PersonData>,
) -> WriteResult<ImportResult> {
    let result = write(&db, |s| s.import_people(&people, now()))?;
    if !result.created.is_empty() {
        tell_others(&window, "");
    }
    Ok(result)
}

// ---------------------------------------------------------------- Schnellnotiz und -aufgabe (systemweit)

/// Systemweite Tastenkürzel: holen das Fenster nach vorn und melden dem Frontend den Zeitpunkt
/// des Tastendrucks (`quick-note` bzw. `quick-task`, Unix-ms). Das Frontend legt das Dokument an
/// bzw. zeigt den Aufgaben-Dialog, weil nur es die lokale IANA-Zeitzone kennt.
#[cfg(desktop)]
mod quick_note {
    use std::sync::Mutex;

    use serde::Serialize;
    use tauri::{AppHandle, Emitter, Manager, Runtime};
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
    use weile_core::tr;

    /// Was das Kürzel auslöst.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Kind {
        /// Neues Dokument zum Zeitpunkt des Tastendrucks.
        Note,
        /// Dialog „Neue Aufgabe“.
        Task,
    }

    const NOTE_SETTING: &str = "quickNoteShortcut";
    const TASK_SETTING: &str = "quickTaskShortcut";

    impl Kind {
        pub fn default_shortcut(self) -> &'static str {
            match self {
                Self::Note => "CommandOrControl+Alt+N",
                Self::Task => "CommandOrControl+Alt+Shift+N",
            }
        }

        pub fn setting(self) -> &'static str {
            match self {
                Self::Note => NOTE_SETTING,
                Self::Task => TASK_SETTING,
            }
        }

        pub fn event(self) -> &'static str {
            match self {
                Self::Note => "quick-note",
                Self::Task => "quick-task",
            }
        }
    }

    #[derive(Debug, Clone, Default, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Status {
        pub shortcut: String,
        pub active: bool,
        pub error: Option<String>,
        /// Hinweis zur Plattform, z. B. dass Wayland nicht unterstützt wird.
        pub note: Option<String>,
    }

    /// Das Plugin (global-hotkey) kann unter Linux nur X11; unter Wayland greift das Kürzel
    /// höchstens, solange ein X11-Fenster den Fokus hat.
    pub fn platform_note(session_type: Option<&str>, wayland_display: bool) -> Option<String> {
        let wayland =
            session_type.is_some_and(|t| t.eq_ignore_ascii_case("wayland")) || wayland_display;
        (cfg!(target_os = "linux") && wayland).then(|| {
            "Unter Wayland funktionieren systemweite Kürzel nicht (nur X11). Alternative: in den \
             Systemeinstellungen ein Kürzel anlegen, das die App startet bzw. nach vorn holt."
                .to_string()
        })
    }

    fn current_note() -> Option<String> {
        platform_note(
            std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
            std::env::var_os("WAYLAND_DISPLAY").is_some(),
        )
    }

    /// Status beider Kürzel.
    #[derive(Default)]
    pub struct State {
        note: Mutex<Status>,
        task: Mutex<Status>,
    }

    impl State {
        pub fn get(&self, kind: Kind) -> &Mutex<Status> {
            match kind {
                Kind::Note => &self.note,
                Kind::Task => &self.task,
            }
        }
    }

    /// Auch aus dem Tray-Menü („Neue Notiz“, „Neue Aufgabe“) aufgerufen.
    pub fn trigger<R: Runtime>(app: &AppHandle<R>, kind: Kind) {
        if super::background::is_quitting(app) {
            return;
        }
        let at = super::now();
        super::background::show_main(app);
        let _ = app.emit(kind.event(), at);
    }

    /// Kürzel registrieren; ein vorher aktives eigenes Kürzel wird erst danach freigegeben,
    /// damit bei einem Fehler das alte erhalten bleibt.
    pub fn register<R: Runtime>(app: &AppHandle<R>, kind: Kind, shortcut: &str) -> Status {
        let state = app.state::<State>();
        let mut st = state.get(kind).lock().expect("Kürzel-Status");
        let gs = app.global_shortcut();
        let same = st.active && st.shortcut.eq_ignore_ascii_case(shortcut);
        if same {
            return st.clone();
        }
        match gs.on_shortcut(shortcut, move |app, _sc, ev| {
            if ev.state() == ShortcutState::Pressed {
                trigger(app, kind);
            }
        }) {
            Ok(()) => {
                if st.active {
                    let _ = gs.unregister(st.shortcut.as_str());
                }
                *st = Status {
                    shortcut: shortcut.to_string(),
                    active: true,
                    error: None,
                    note: current_note(),
                };
            }
            Err(e) => {
                if !st.active {
                    st.shortcut = shortcut.to_string();
                }
                st.error = Some(tr!(
                    "„{shortcut}“ ist nicht verfügbar: {e}",
                    "“{shortcut}” is not available: {e}"
                ));
                st.note = current_note();
            }
        }
        st.clone()
    }

    /// Gespeichertes Kürzel oder das Standardkürzel.
    pub fn stored(store: &weile_core::Store, kind: Kind) -> String {
        store
            .get_setting(kind.setting())
            .ok()
            .flatten()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| kind.default_shortcut().to_string())
    }
}

// Die Commands sind bewusst synchron: Tauri führt sie auf dem Hauptthread aus, und unter macOS
// muss das Plugin dort registrieren (es leitet sonst dorthin um und blockiert).
#[cfg(desktop)]
fn shortcut_status(
    state: &quick_note::State,
    kind: quick_note::Kind,
) -> CmdResult<quick_note::Status> {
    state
        .get(kind)
        .lock()
        .map(|s| s.clone())
        .map_err(|e| e.to_string())
}

/// Neues Kürzel setzen; gespeichert wird es nur, wenn die Registrierung klappt.
#[cfg(desktop)]
fn set_shortcut(
    app: &tauri::AppHandle,
    db: &WriteDb,
    kind: quick_note::Kind,
    shortcut: &str,
) -> WriteResult<quick_note::Status> {
    let shortcut = shortcut.trim();
    if shortcut.is_empty() {
        return Err(tr!("Kein Tastenkürzel angegeben", "No shortcut given").into());
    }
    let status = quick_note::register(app, kind, shortcut);
    if status.active && status.error.is_none() {
        write(db, |s| {
            s.set_setting(kind.setting(), &Value::String(shortcut.into()))
        })?;
    }
    Ok(status)
}

#[cfg(desktop)]
#[tauri::command]
fn quick_note_status(state: tauri::State<quick_note::State>) -> CmdResult<quick_note::Status> {
    shortcut_status(&state, quick_note::Kind::Note)
}

#[cfg(desktop)]
#[tauri::command]
fn set_quick_note_shortcut(
    app: tauri::AppHandle,
    db: WriteDb,
    shortcut: String,
) -> WriteResult<quick_note::Status> {
    set_shortcut(&app, &db, quick_note::Kind::Note, &shortcut)
}

#[cfg(desktop)]
#[tauri::command]
fn quick_task_status(state: tauri::State<quick_note::State>) -> CmdResult<quick_note::Status> {
    shortcut_status(&state, quick_note::Kind::Task)
}

#[cfg(desktop)]
#[tauri::command]
fn set_quick_task_shortcut(
    app: tauri::AppHandle,
    db: WriteDb,
    shortcut: String,
) -> WriteResult<quick_note::Status> {
    set_shortcut(&app, &db, quick_note::Kind::Task, &shortcut)
}

// ---------------------------------------------------------------- Zugang für KI-Agenten (MCP)

#[cfg(desktop)]
#[tauri::command]
fn agent_status(app: tauri::AppHandle) -> CmdResult<agent::Status> {
    agent::status(&app)
}

#[cfg(desktop)]
#[tauri::command]
fn set_agent_access(
    _current: Checked,
    app: tauri::AppHandle,
    enabled: bool,
) -> CmdResult<agent::Status> {
    agent::set_enabled(&app, enabled)
}

#[cfg(desktop)]
#[tauri::command]
fn set_agent_allow_write(
    _current: Checked,
    app: tauri::AppHandle,
    allowed: bool,
) -> CmdResult<agent::Status> {
    agent::set_allow_write(&app, allowed)
}

#[cfg(desktop)]
#[tauri::command]
fn set_agent_allow_people(
    _current: Checked,
    app: tauri::AppHandle,
    allowed: bool,
) -> CmdResult<agent::Status> {
    agent::set_allow_people(&app, allowed)
}

#[cfg(desktop)]
#[tauri::command]
fn set_agent_allow_edit(
    _current: Checked,
    app: tauri::AppHandle,
    allowed: bool,
) -> CmdResult<agent::Status> {
    agent::set_allow_edit(&app, allowed)
}

/// Ein Editor lädt gleich ein Dokument (vorher melden, siehe `open_docs`).
#[tauri::command]
fn document_opened(window: tauri::Window, open: State<open_docs::OpenDocs>, id: String) {
    open.open(window.label(), &id);
}

/// Der Editor ist zu und hat fertig gespeichert.
#[tauri::command]
fn document_closed(window: tauri::Window, open: State<open_docs::OpenDocs>, id: String) {
    open.close(window.label(), &id);
}

#[cfg(desktop)]
#[tauri::command]
fn set_agent_permission(
    _current: Checked,
    app: tauri::AppHandle,
    name: String,
    allowed: bool,
) -> CmdResult<agent::Status> {
    agent::set_permission(&app, &name, allowed)
}

/// Ordner wählen, aus dem Agenten Dateien anhängen dürfen; bei Abbruch bleibt alles, wie es war.
#[cfg(desktop)]
#[tauri::command]
async fn choose_agent_import_dir(
    _current: Checked,
    app: tauri::AppHandle,
) -> CmdResult<agent::Status> {
    match pick_folder(
        &app,
        &tr!(
            "Ordner für Dateien von KI-Agenten wählen",
            "Choose a folder for files from AI agents"
        ),
    ) {
        Some(dir) => agent::set_import_dir(&app, Some(dir)),
        None => agent::status(&app),
    }
}

#[cfg(desktop)]
#[tauri::command]
fn clear_agent_import_dir(_current: Checked, app: tauri::AppHandle) -> CmdResult<agent::Status> {
    agent::set_import_dir(&app, None)
}

#[cfg(desktop)]
#[tauri::command]
fn set_agent_people_details(
    _current: Checked,
    app: tauri::AppHandle,
    allowed: bool,
) -> CmdResult<agent::Status> {
    agent::set_people_details(&app, allowed)
}

#[cfg(desktop)]
#[tauri::command]
fn renew_agent_token(_current: Checked, app: tauri::AppHandle) -> CmdResult<agent::Status> {
    agent::renew_token(&app)
}

#[cfg(desktop)]
#[tauri::command]
fn add_to_claude_desktop(app: tauri::AppHandle) -> CmdResult<agent::Status> {
    agent::add_to_claude_desktop(&app)
}

/// Zugriffsprotokoll der KI-Agenten, neueste Einträge zuerst.
#[tauri::command(async)]
fn agent_log(db: Db, limit: usize) -> CmdResult<Vec<weile_core::AgentLogEntry>> {
    with(&db, |s| s.agent_log(limit.min(2000)))
}

#[tauri::command(async)]
fn clear_agent_log(db: WriteDb) -> WriteResult<()> {
    write(&db, |s| s.clear_agent_log())
}

#[cfg(desktop)]
#[tauri::command]
fn set_agent_port(_current: Checked, app: tauri::AppHandle, port: u16) -> CmdResult<agent::Status> {
    agent::set_port(&app, port)
}

// ---------------------------------------------------------------- Hintergrund und Beenden

#[cfg(desktop)]
#[tauri::command]
fn background_status(state: tauri::State<background::State>) -> CmdResult<background::Status> {
    state.lock().map(|s| *s).map_err(|e| e.to_string())
}

/// Einstellung „Beim Schließen im Hintergrund weiterlaufen“.
#[cfg(desktop)]
#[tauri::command]
fn set_run_in_background(
    _current: Checked,
    app: tauri::AppHandle,
    enabled: bool,
) -> CmdResult<background::Status> {
    background::set_enabled(&app, enabled)
}

/// Antwort auf die einmalige Frage beim ersten Schließen: `background`, `quit` oder `cancel`.
#[cfg(desktop)]
#[tauri::command]
fn answer_close(app: tauri::AppHandle, choice: String) -> CmdResult<background::Status> {
    match choice.as_str() {
        "background" => {
            let st = background::set_enabled(&app, true)?;
            background::hide_main(&app);
            Ok(st)
        }
        "quit" => {
            let st = background::set_enabled(&app, false)?;
            background::request_quit(&app);
            Ok(st)
        }
        "cancel" => {
            let state = app.state::<background::State>();
            let mut st = state.lock().map_err(|e| e.to_string())?;
            st.asking = false;
            Ok(*st)
        }
        other => Err(tr!(
            "Unbekannte Antwort: {other}",
            "Unknown answer: {other}"
        )),
    }
}

/// Einstellungen für Erinnerungen an fällige Aufgaben.
#[cfg(desktop)]
#[tauri::command(async)]
fn reminder_settings(db: Db) -> CmdResult<reminders::Settings> {
    with(&db, |s| Ok(reminders::load(s)))
}

#[cfg(desktop)]
#[tauri::command]
fn set_reminder_settings<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    db: WriteDb,
    enabled: Option<bool>,
    all_day_time: Option<String>,
) -> WriteResult<reminders::Settings> {
    let time = all_day_time.as_deref();
    let saved = reminders::change(&mut *db.lock()?, enabled, time, now())?;
    settings_changed(&app);
    Ok(saved)
}

/// Autostart beim Anmelden (Eintrag beim Betriebssystem).
#[cfg(desktop)]
#[tauri::command]
fn autostart_status(app: tauri::AppHandle) -> CmdResult<autostart::Status> {
    autostart::status(&app)
}

#[cfg(desktop)]
#[tauri::command]
fn set_autostart(
    _current: Checked,
    app: tauri::AppHandle,
    enabled: bool,
) -> CmdResult<autostart::Status> {
    autostart::set(&app, enabled)
}

/// Probemeldung, um zu sehen, ob das System Benachrichtigungen von Weile zeigt.
#[cfg(desktop)]
#[tauri::command]
fn test_notification(app: tauri::AppHandle) -> CmdResult<()> {
    reminders::show(
        &app,
        &tr!("Weile: Probe", "Weile: test"),
        &tr!(
            "So sehen Erinnerungen an fällige Aufgaben aus.",
            "This is what reminders for due tasks look like."
        ),
    )
}

/// Beenden anfordern (Strg/⌘+Q, Befehlspalette); alle Fenster speichern und rufen `quit_ready`.
#[cfg(desktop)]
#[tauri::command]
fn request_quit(app: tauri::AppHandle) {
    background::request_quit_from_window(&app);
}

/// Ein Fenster ist zu oder lädt neu: Beim Beenden wird nicht darauf gewartet.
#[cfg(desktop)]
fn forget_window<R: tauri::Runtime>(app: &impl Manager<R>, label: &str) {
    if let Some(answers) = app.try_state::<background::Answers>() {
        answers.forget(label);
    }
}

/// Ein Fenster hört auf `quit-requested`. Liefert die Nummer des Versuchs, und ob das Beenden schon läuft: Dann ging das
/// Ereignis womöglich an ihm vorbei.
#[cfg(desktop)]
#[tauri::command]
fn quit_listening(
    window: tauri::WebviewWindow,
    _answers: tauri::State<background::Answers>, // fehlt, solange die Bibliothek nicht offen ist
) -> (u64, bool) {
    background::listen(window.app_handle(), window.label())
}

/// Antwort eines Fensters auf `quit-requested`: Es hat gespeichert, was ging; `unsaved`: Etwas blieb übrig.
#[cfg(desktop)]
#[tauri::command]
fn quit_ready(
    window: tauri::WebviewWindow,
    answers: tauri::State<background::Answers>,
    unsaved: bool,
    texts: Vec<background::UnsavedText>,
    retrying: bool,
    round: u64,
) {
    answers.answer(window.label(), round, unsaved, texts, retrying);
}

/// Die Frage vor dem Beenden ist in einem Fenster zu sehen.
#[cfg(desktop)]
#[tauri::command]
fn quit_question_shown(answers: tauri::State<background::Answers>, ask: u64) {
    answers.shown(ask);
}

/// Antwort auf diese Frage: „Trotzdem beenden“ (oder „Beenden“, wenn inzwischen alles gespeichert ist).
#[cfg(desktop)]
#[tauri::command]
fn quit_anyway(app: tauri::AppHandle) {
    app.exit(0);
}

/// Antwort auf diese Frage: „Abbrechen“.
#[cfg(desktop)]
#[tauri::command]
fn cancel_quit(app: tauri::AppHandle) {
    background::cancel_quit(&app);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Umgebung zuerst: Der Identifier bestimmt Ordner und Einzelinstanz (env.rs).
    let mut context = tauri::generate_context!();
    env::configure(&mut context);
    // Als Brücke für Claude Desktop: kein Fenster, keine Einzelinstanz. `exit`, weil ein noch offenes
    // stdin die Laufzeit sonst aufhielte.
    #[cfg(desktop)]
    if mcp_stdio::requested() {
        std::process::exit(mcp_stdio::run(&context.config().identifier));
    }
    let builder = tauri::Builder::default();
    // Einzelinstanz zuerst registrieren (Plugin-Doku). Ein zweiter Start holt das vorhandene
    // Fenster nach vorn, statt einen zweiten Prozess auf derselben Datenbank zu starten.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Vorher steht dort nur der Dialog, der beim Start fragt.
            if db::is_open(app) {
                background::show_main(app)
            }
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // Anhänge anzeigen (F23); eigener Thread, damit große Dateien nichts blockieren.
        .register_asynchronous_uri_scheme_protocol("weile-file", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            std::thread::spawn(move || responder.respond(attachments::serve(&app, &req)));
        })
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .arg(autostart::ARG)
                .build(),
        )
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                background::on_close_requested(window, api);
            }
            if let tauri::WindowEvent::Destroyed = event {
                if let Some(open) = window.try_state::<open_docs::OpenDocs>() {
                    open.close_window(window.label());
                }
                forget_window(window, window.label());
            }
        })
        // Eine Seite, die neu lädt, hört erst wieder auf das Beenden, wenn sie da ist.
        .on_page_load(|webview, page| {
            if page.event() == tauri::webview::PageLoadEvent::Started {
                forget_window(webview, webview.label());
            }
        })
        .on_menu_event(|app, event| background::on_menu(app, event.id().as_ref()));
    let app = builder
        .setup(|app| {
            // Sprache zuerst: Die Dialoge beim Start (Bibliothek, Datenbank) sprechen sie schon.
            language::init(app.handle());
            let environment = env::Env::of(app.config());
            if environment != env::Env::Prod {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_title(&env::title(environment));
                }
            }
            app.manage(backups::State::default());
            app.manage(second_backup::State::default());
            app.manage(open_docs::OpenDocs::default());
            #[cfg(desktop)]
            app.manage(mail::Unseen::default());
            app.manage(library::State::new(app.handle())?);
            // Bibliotheksordner prüfen (F22). Gibt es ein Problem, fragt ein Dialog in einem
            // eigenen Thread; die App startet danach weiter.
            match library::check(app.handle()) {
                None => open_and_start(app.handle()),
                #[cfg(desktop)]
                Some(problem) => {
                    let handle = app.handle().clone();
                    std::thread::spawn(move || {
                        if !library::resolve_blocking(&handle, problem) {
                            handle.exit(0);
                            return;
                        }
                        let h = handle.clone();
                        let _ = handle.run_on_main_thread(move || {
                            open_and_start(&h);
                            // Die Oberfläche lief schon ohne Datenbank: neu laden.
                            if let Some(w) = h.get_webview_window("main") {
                                let _ = w.eval("window.location.reload()");
                            }
                        });
                    });
                }
                #[cfg(not(desktop))]
                Some(_) => open_and_start(app.handle()),
            }
            Ok(())
        })
        .invoke_handler(db::when_open(tauri::generate_handler![
            library_generation,
            append_blocks,
            calendar::add_calendar,
            calendar::refresh_calendars,
            calendar::list_calendars,
            calendar::rename_calendar,
            calendar::remove_calendar,
            calendar::calendar_events,
            calendar::link_event_note,
            calendar::event_note_siblings,
            #[cfg(desktop)]
            mail::mail_inbox_info,
            #[cfg(desktop)]
            mail::mail_inbox_save,
            #[cfg(desktop)]
            mail::mail_inbox_test,
            #[cfg(desktop)]
            mail::mail_inbox_check,
            #[cfg(desktop)]
            mail::mail_inbox_remove,
            #[cfg(desktop)]
            mail::mail_inbox_turned_off,
            language::get_language,
            language::set_language,
            create_document,
            document_meta,
            get_document,
            save_document,
            set_title,
            set_anchor,
            list_documents,
            create_topic,
            create_canvas,
            set_kind,
            list_topics,
            history,
            document_at,
            restore_version,
            block_history,
            restore_block,
            near,
            parallel,
            backlinks,
            graph,
            search,
            suggest_documents,
            all_tags,
            list_tasks,
            set_task_checked,
            set_task_due,
            set_task_status,
            list_archived_tasks,
            archive_closed_tasks,
            trash,
            restore,
            list_trash,
            purge,
            empty_trash,
            get_setting,
            set_setting,
            shared_settings,
            set_context_window,
            set_my_email,
            hide_unlinked,
            export_all,
            save_download,
            create_person,
            get_person,
            update_person,
            list_people,
            companies,
            departments,
            person_history,
            person_documents,
            document_people,
            trash_person,
            restore_person,
            list_trashed_people,
            purge_person,
            import_people,
            #[cfg(desktop)]
            choose_export_dir,
            discard_if_empty,
            open_doc_window,
            focus_doc_window,
            doc_window_open,
            show_in_main,
            set_window_title,
            add_attachment,
            open_attachment,
            sync::attachment_state,
            open_project_link,
            #[cfg(desktop)]
            links::open_link,
            links::fetch_page,
            list_links,
            link_collection,
            edit_link,
            delete_link,
            library_status,
            move_library,
            open_library,
            confirm_open_library,
            delete_previous_library,
            reveal_library,
            backup_status,
            backup_is_other_library,
            backup_now,
            restore_backup,
            clear_backup_warnings,
            reset_backup_dir,
            choose_backup_dir,
            choose_second_backup_dir,
            reset_second_backup_dir,
            create_library_from_backup,
            #[cfg(desktop)]
            autostart_status,
            #[cfg(desktop)]
            set_autostart,
            #[cfg(desktop)]
            reminder_settings,
            #[cfg(desktop)]
            set_reminder_settings,
            #[cfg(desktop)]
            test_notification,
            #[cfg(desktop)]
            quick_note_status,
            #[cfg(desktop)]
            set_quick_note_shortcut,
            #[cfg(desktop)]
            quick_task_status,
            #[cfg(desktop)]
            set_quick_task_shortcut,
            #[cfg(desktop)]
            background_status,
            #[cfg(desktop)]
            set_run_in_background,
            #[cfg(desktop)]
            answer_close,
            #[cfg(desktop)]
            request_quit,
            #[cfg(desktop)]
            quit_listening,
            #[cfg(desktop)]
            quit_ready,
            #[cfg(desktop)]
            quit_question_shown,
            #[cfg(desktop)]
            quit_anyway,
            #[cfg(desktop)]
            cancel_quit,
            #[cfg(desktop)]
            agent_status,
            #[cfg(desktop)]
            set_agent_access,
            #[cfg(desktop)]
            set_agent_allow_write,
            #[cfg(desktop)]
            set_agent_allow_people,
            #[cfg(desktop)]
            set_agent_allow_edit,
            document_opened,
            document_closed,
            #[cfg(desktop)]
            set_agent_people_details,
            #[cfg(desktop)]
            set_agent_permission,
            #[cfg(desktop)]
            choose_agent_import_dir,
            #[cfg(desktop)]
            clear_agent_import_dir,
            #[cfg(desktop)]
            renew_agent_token,
            add_to_claude_desktop,
            #[cfg(desktop)]
            set_agent_port,
            agent_log,
            clear_agent_log,
            #[cfg(desktop)]
            sync::sync_status,
            #[cfg(desktop)]
            sync::sync_enable,
            #[cfg(desktop)]
            sync::sync_retry,
            #[cfg(desktop)]
            sync::sync_new_key,
            #[cfg(desktop)]
            sync::sync_set_paused,
            #[cfg(desktop)]
            sync::sync_set_port,
            #[cfg(desktop)]
            sync::sync_set_name,
            #[cfg(desktop)]
            sync::sync_allow_pairing,
            #[cfg(desktop)]
            sync::sync_connect,
            #[cfg(desktop)]
            sync::sync_answer_pairing,
            #[cfg(desktop)]
            sync::sync_cancel_connect,
            #[cfg(desktop)]
            sync::sync_remove_peer,
            #[cfg(desktop)]
            sync::sync_leave,
            #[cfg(desktop)]
            sync::sync_check,
            #[cfg(desktop)]
            sync::sync_resync,
            #[cfg(desktop)]
            sync::sync_save_diagnostic,
            #[cfg(desktop)]
            sync::sync_conflicts,
            sync::sync_replaced,
            #[cfg(desktop)]
            sync::sync_resolve_conflict,
            #[cfg(desktop)]
            sync::sync_questions,
            #[cfg(desktop)]
            sync::sync_answer_question,
            #[cfg(desktop)]
            sync::sync_adopted_from
        ]))
        .build(context)
        .expect("Fehler beim Start von Weile");
    app.run(|_app, _event| {
        // Abgleich anhalten; danach Stand der Gerätekennung festhalten, Sperre der Bibliothek
        // freigeben (F22).
        if let tauri::RunEvent::Exit = _event {
            #[cfg(desktop)]
            {
                agent::shutdown(_app);
                sync::shutdown(_app);
            }
            library::release(_app);
        }
        // macOS: Klick aufs Dock-Symbol, während das Fenster versteckt ist.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } = _event
        {
            if db::is_open(_app) {
                background::show_main(_app);
            }
        }
    });
}

#[cfg(all(test, desktop))]
mod tests {
    use super::quick_note;
    use std::str::FromStr;
    use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

    #[test]
    fn default_shortcut_parses() {
        let s = Shortcut::from_str(quick_note::Kind::Note.default_shortcut()).unwrap();
        assert_eq!(s.key, Code::KeyN);
        assert!(s.mods.contains(Modifiers::ALT));
        let t = Shortcut::from_str(quick_note::Kind::Task.default_shortcut()).unwrap();
        assert_eq!(t.key, Code::KeyN);
        assert!(t.mods.contains(Modifiers::ALT | Modifiers::SHIFT));
        assert_ne!(s, t, "zwei verschiedene Kürzel");
        // Vom Frontend aufgezeichnete Kombinationen nutzen KeyboardEvent.code.
        let r = Shortcut::from_str("Control+Shift+Digit1").unwrap();
        assert_eq!(r.key, Code::Digit1);
        assert!(r.mods.contains(Modifiers::CONTROL | Modifiers::SHIFT));
        assert!(Shortcut::from_str("Control+Gibtsnicht").is_err());
    }

    #[test]
    fn wayland_note_only_on_linux_wayland() {
        let w = quick_note::platform_note(Some("wayland"), false);
        assert_eq!(w.is_some(), cfg!(target_os = "linux"));
        assert_eq!(
            quick_note::platform_note(Some("x11"), true).is_some(),
            cfg!(target_os = "linux")
        );
        assert!(quick_note::platform_note(Some("x11"), false).is_none());
        assert!(quick_note::platform_note(None, false).is_none());
    }
}

#[cfg(test)]
mod link_tests {
    use super::project_link;

    #[test]
    fn project_links_are_fixed() {
        assert_eq!(project_link("website"), Some("https://weile.io"));
        assert_eq!(
            project_link("source"),
            Some("https://github.com/weile-io/weile")
        );
        assert_eq!(
            project_link("license"),
            Some("https://www.gnu.org/licenses/agpl-3.0.html")
        );
        // Keine freien Adressen aus der Webansicht.
        assert_eq!(project_link("https://example.com"), None);
        assert_eq!(project_link(""), None);
    }
}

#[cfg(test)]
mod setting_tests {
    use super::is_protected;

    /// Was der Bibliothek selbst gehört, ändert die Oberfläche nie.
    #[test]
    fn library_settings_are_protected() {
        for key in weile_core::library::LIBRARY_SETTINGS {
            assert!(is_protected(key), "{key}");
        }
        assert!(is_protected(weile_core::sync::device::LAST_DEVICE_SETTING));
        assert!(!is_protected("language"));
    }

    /// Diese Einstellungen haben eigene Befehle, die auch den Knoten richten.
    #[test]
    fn sync_settings_are_protected() {
        for key in ["syncEnabled", "syncPaused", "syncPort", "syncName"] {
            assert!(is_protected(key), "{key}");
        }
    }
}
