//! Tauri-Hülle: dünne Commands, die an `context_core::Store` delegieren.
//!
//! Die gesamte Logik liegt in `context-core`; hier wird nur die Datenbank geöffnet,
//! die aktuelle Zeit eingesetzt und Fehler in Strings übersetzt.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use context_core::*;
use serde_json::Value;
use tauri::{Manager, State};

/// Standard-Fenster (± ms) für die Suche nach "parallel bearbeitet".
const PARALLEL_MARGIN_MS: i64 = 5 * 60_000;

type Db<'a> = State<'a, Mutex<Store>>;
type CmdResult<T> = std::result::Result<T, String>;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

fn with<T>(db: &Db, f: impl FnOnce(&mut Store) -> Result<T>) -> CmdResult<T> {
    let mut store = db.lock().map_err(|_| "Datenbank gesperrt".to_string())?;
    f(&mut store).map_err(|e| e.to_string())
}

#[tauri::command]
fn create_document(db: Db, tz: String, anchor_at: Option<i64>) -> CmdResult<DocumentMeta> {
    with(&db, |s| s.create_document(now(), &tz, anchor_at))
}

#[tauri::command]
fn get_document(db: Db, id: String) -> CmdResult<Document> {
    with(&db, |s| s.get_document(&id))
}

#[tauri::command]
fn save_document(db: Db, id: String, blocks: Vec<Block>) -> CmdResult<SaveResult> {
    with(&db, |s| s.save_document(&id, &blocks, now()))
}

#[tauri::command]
fn set_title(db: Db, id: String, title: String) -> CmdResult<DocumentMeta> {
    with(&db, |s| s.set_title(&id, &title, now()))
}

#[tauri::command]
fn set_anchor(db: Db, id: String, anchor_at: i64, tz: String) -> CmdResult<DocumentMeta> {
    with(&db, |s| s.set_anchor(&id, anchor_at, &tz, now()))
}

#[tauri::command]
fn list_documents(
    db: Db,
    from: Option<i64>,
    to: Option<i64>,
    tag: Option<String>,
) -> CmdResult<Vec<DocumentMeta>> {
    with(&db, |s| s.list_documents(from, to, tag.as_deref()))
}

#[tauri::command]
fn history(db: Db, id: String) -> CmdResult<Vec<HistoryPoint>> {
    with(&db, |s| s.history(&id))
}

#[tauri::command]
fn document_at(db: Db, id: String, at: i64) -> CmdResult<Vec<Block>> {
    with(&db, |s| s.document_at(&id, at))
}

#[tauri::command]
fn restore_version(db: Db, id: String, at: i64) -> CmdResult<SaveResult> {
    with(&db, |s| s.restore_version(&id, at, now()))
}

#[tauri::command]
fn near(db: Db, id: String, window_ms: i64, limit: Option<usize>) -> CmdResult<Vec<NearDocument>> {
    with(&db, |s| s.near(&id, window_ms, limit.unwrap_or(50)))
}

#[tauri::command]
fn parallel(db: Db, id: String) -> CmdResult<Vec<ParallelDocument>> {
    with(&db, |s| s.parallel(&id, PARALLEL_MARGIN_MS, 20))
}

#[tauri::command]
fn backlinks(db: Db, id: String) -> CmdResult<Vec<DocumentMeta>> {
    with(&db, |s| s.backlinks(&id))
}

#[tauri::command]
fn search(db: Db, query: String, limit: Option<usize>) -> CmdResult<Vec<SearchHit>> {
    with(&db, |s| s.search(&query, limit.unwrap_or(100)))
}

#[tauri::command]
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

#[tauri::command]
fn all_tags(db: Db) -> CmdResult<Vec<(String, i64)>> {
    with(&db, |s| s.all_tags())
}

#[tauri::command]
fn trash(db: Db, id: String) -> CmdResult<DocumentMeta> {
    with(&db, |s| s.trash(&id, now()))
}

#[tauri::command]
fn restore(db: Db, id: String) -> CmdResult<DocumentMeta> {
    with(&db, |s| s.restore(&id, now()))
}

#[tauri::command]
fn list_trash(db: Db) -> CmdResult<Vec<DocumentMeta>> {
    with(&db, |s| s.list_trash())
}

#[tauri::command]
fn purge(db: Db, id: String) -> CmdResult<()> {
    with(&db, |s| s.purge(&id))
}

#[tauri::command]
fn empty_trash(db: Db) -> CmdResult<usize> {
    with(&db, |s| s.empty_trash())
}

#[tauri::command]
fn get_setting(db: Db, key: String) -> CmdResult<Option<Value>> {
    with(&db, |s| s.get_setting(&key))
}

#[tauri::command]
fn set_setting(db: Db, key: String, value: Value) -> CmdResult<()> {
    with(&db, |s| s.set_setting(&key, &value))
}

/// Export nach `Downloads/<folder>` (sonst Dokumente, sonst Home); gibt den Ordnerpfad zurück.
#[tauri::command]
fn export_all(
    app: tauri::AppHandle,
    db: Db,
    folder: String,
    files: Vec<ExportFile>,
) -> CmdResult<String> {
    let p = app.path();
    let base = p
        .download_dir()
        .or_else(|_| p.document_dir())
        .or_else(|_| p.home_dir())
        .map_err(|e| e.to_string())?;
    with(&db, |s| export::write_export(s, &base, &folder, &files))
        .map(|dir| dir.display().to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let store = Store::open(&dir.join("context.db"))?;
            app.manage(Mutex::new(store));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            create_document,
            get_document,
            save_document,
            set_title,
            set_anchor,
            list_documents,
            history,
            document_at,
            restore_version,
            near,
            parallel,
            backlinks,
            search,
            suggest_documents,
            all_tags,
            trash,
            restore,
            list_trash,
            purge,
            empty_trash,
            get_setting,
            set_setting,
            export_all
        ])
        .run(tauri::generate_context!())
        .expect("Fehler beim Start von context");
}
