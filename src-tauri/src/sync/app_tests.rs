//! Beitritt und Bibliotheksbefehle in einer App ohne Fenster (`tauri::test`), mit den echten Diensten:
//! Agent, Mail-Eingang, Sperrdatei, Sicherungen.
//!
//! Die Attrappe von Tauri meldet nie, dass ein Fenster zerstört ist; [`app`] ahmt das nach, sobald
//! eines geschlossen werden soll. Was ein echtes Notizfenster beim Schließen noch speichert, zeigt sie
//! nicht, und native Ordnerdialoge gibt es nicht: Geprüft wird, was nach der Auswahl geschieht.

use std::sync::atomic::Ordering::SeqCst;

use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{get_ipc_response, mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::webview::InvokeRequest;
use tauri::{AppHandle, Manager as _, RunEvent, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use weile_core::backup::Reason;
use weile_core::sync::device;
use weile_core::{Store, SyncPeer};
use weile_sync::TestHooks;

use super::super::failure::SyncFailureKind as Kind;
use super::super::keys::MemoryKeys;
use super::super::{AppSink, ConnectMode, SyncConnected};
use super::tests::{ends, free_port, local, rig, wait, Dir, Rig};
use super::*;
use crate::db::{CmdError, WriteDb};
use crate::{agent, backups, library, mail, open_docs, second_backup};

const TZ: &str = "Europe/Berlin";

struct App {
    handle: AppHandle<MockRuntime>,
    manager: Arc<Manager>,
    keys: Arc<MemoryKeys>,
    main: WebviewWindow<MockRuntime>,
    thread: Option<std::thread::JoinHandle<()>>,
    dir: Dir,
}

impl Drop for App {
    fn drop(&mut self) {
        // Ohne Fenster endet die App. Die Schleife der Attrappe schläft bis zu 1 s; niemand wartet darauf.
        let _ = self.main.destroy();
        drop(self.thread.take());
    }
}

impl App {
    fn store(&self) -> SharedStore {
        self.handle.state::<SharedStore>().inner().clone()
    }

    fn generation(&self) -> u64 {
        self.store().lock().unwrap().generation()
    }

    /// Wie ein Befehl aus einem Fenster, das jetzt geladen hat.
    fn db(&self) -> WriteDb<'_> {
        WriteDb::new(self.handle.state(), Some(self.generation()))
    }

    fn agent(&self) -> agent::Status {
        agent::status(&self.handle).unwrap()
    }

    fn open_note(&self, id: &str) {
        crate::windows::open(&self.handle, id).unwrap();
    }

    fn notes_open(&self) -> usize {
        let windows = self.handle.webview_windows();
        windows.keys().filter(|l| l.starts_with("doc-")).count()
    }

    /// Der Abgleich läuft (wieder) mit der offenen Bibliothek.
    async fn syncs(&self) {
        wait("Abgleich läuft", || {
            let s = self.manager.status();
            s.running && !s.busy && s.generation == Some(self.generation())
        })
        .await;
    }

    /// Ruft einen Befehl wie die Oberfläche auf, mit der Zahl `library` als Kopfzeile.
    fn invoke(&self, cmd: &str, args: Value, library: Option<u64>) -> Result<Value, Value> {
        let mut headers = tauri::http::HeaderMap::new();
        if let Some(n) = library {
            headers.insert(crate::db::HEADER, n.to_string().parse().unwrap());
        }
        let url = if cfg!(any(windows, target_os = "android")) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        let request = InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: url.parse().unwrap(),
            body: InvokeBody::Json(args),
            headers,
            invoke_key: tauri::test::INVOKE_KEY.into(),
        };
        get_ipc_response(&self.main, request).map(|b| b.deserialize().unwrap())
    }
}

/// App mit offener Bibliothek, eingeschaltetem Agenten und einem Hauptfenster.
fn app(hooks: TestHooks) -> App {
    let dir = std::env::temp_dir().join(format!("weile-app-{}", device::new_id()));
    let (lib, cfg) = (dir.join("lib"), dir.join("cfg"));
    std::fs::create_dir_all(&lib).unwrap();
    let opened = device::open_library_store(&lib, &lib.join("backups"), &cfg, crate::now());
    let mut store = opened
        .unwrap()
        .0
        .with_attachments_dir(lib.join("attachments"));
    store
        .set_setting("agentAccess", &Value::Bool(true))
        .unwrap();
    store
        .set_setting("agentPort", &Value::from(free_port()))
        .unwrap();
    let store: SharedStore = Arc::new(Mutex::new(store));
    let (tx, rx) = std::sync::mpsc::channel();
    let shared = store.clone();
    let thread = std::thread::spawn(move || {
        let mut context = mock_context(noop_assets());
        context.config_mut().identifier = "io.weile.desktop.dev".into();
        let app = mock_builder()
            .invoke_handler(tauri::generate_handler![
                crate::library_generation,
                crate::create_document,
                crate::save_document,
                crate::get_document,
                crate::set_title,
                crate::create_person,
                crate::get_person,
                crate::update_person,
                crate::append_blocks,
                crate::archive_closed_tasks,
                crate::set_setting,
                crate::open_doc_window,
                crate::show_in_main
            ])
            .build(context)
            .unwrap();
        app.manage(shared);
        app.manage(library::State::at(lib, cfg));
        app.manage(backups::State::default());
        app.manage(second_backup::State::default());
        app.manage(open_docs::OpenDocs::default());
        app.manage(agent::State::default());
        agent::init(app.handle());
        let main = WebviewWindowBuilder::new(&app, "main", WebviewUrl::default());
        tx.send((app.handle().clone(), main.build().unwrap()))
            .unwrap();
        app.run(|app, event| {
            if let RunEvent::WindowEvent {
                label,
                event: tauri::WindowEvent::CloseRequested { .. },
                ..
            } = event
            {
                if let Some(w) = app.get_webview_window(&label) {
                    let _ = AsRef::<tauri::Webview<MockRuntime>>::as_ref(&w).close();
                }
            }
        });
    });
    let (handle, main) = rx.recv().unwrap();
    let keys = Arc::new(MemoryKeys::default());
    let paths = handle.clone();
    let net = Net { hooks, ..local() };
    let manager = Manager::with_net(
        store,
        keys.clone(),
        Arc::new(AppSink::new(&handle)),
        Box::new(move || super::super::paths(&paths)),
        Env::Dev,
        net,
    );
    handle.manage::<super::super::State>(manager.clone());
    App {
        handle,
        manager,
        keys,
        main,
        thread: Some(thread),
        dir: Dir(dir),
    }
}

fn kind(e: CmdError) -> Kind {
    match e {
        CmdError::Typed(e) => e.kind,
        CmdError::Text(e) => panic!("{e}"),
    }
}

/// `b` tritt `a` bei; beide bestätigen. `during`: sobald der Code dasteht.
async fn join(b: &App, a: &Rig, during: impl FnOnce()) -> Result<SyncConnected, SyncFailure> {
    a.manager.allow_pairing(true).await.unwrap();
    let (m, target) = (b.manager.clone(), a.target());
    let joining =
        tokio::spawn(async move { m.connect_new(target, ConnectMode::Join, Some(100)).await });
    wait("Code", || b.manager.status().pairing.is_some()).await;
    during();
    a.answer(true).await;
    b.manager.answer_pairing(true);
    ends(joining).await.unwrap()
}

/// Um einen Beitritt herum: Notizfenster zu, kein Mail-Abruf, Agent aus; danach alles wieder da, ob er
/// gelang oder nicht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn services_rest_during_a_join() {
    let _one = mail::ONE_TEST.lock().await;
    for fails in [true, false] {
        let hooks = TestHooks {
            before_replace: fails.then(|| {
                let fail = || Err("Platte voll".to_string());
                Arc::new(fail) as Arc<dyn Fn() -> Result<(), String> + Send + Sync>
            }),
            ..Default::default()
        };
        let (a, b) = (rig(), app(hooks));
        a.manager.enable().await.unwrap();
        b.manager.enable().await.unwrap();
        b.open_note("0193a1b2-c3d4");
        assert!(b.agent().running);
        let before = b.generation();
        let lock = b.dir.0.join("lib").join(weile_core::library::LOCK_FILE);
        assert!(!lock.exists());
        let done = join(&b, &a, || {
            assert_eq!(b.notes_open(), 0, "Notizfenster offen");
            assert!(!b.agent().running, "Agent läuft");
            assert!(mail::paused(), "Mail wird abgerufen");
            // Auch über die Oberfläche geht jetzt kein Notizfenster auf.
            let id = serde_json::json!({"id": "0193a1b2-c3d4"});
            let e = b.invoke("open_doc_window", id, Some(before)).unwrap_err();
            assert_eq!(e["kind"], "busy");
            assert_eq!(b.notes_open(), 0);
            // Ein Notizfenster, das ins Hauptfenster will, erfährt es und bleibt.
            let route = serde_json::json!({"route": {"view": "doc", "id": "x", "moved": true}});
            let e = b.invoke("show_in_main", route, None).unwrap_err();
            assert_eq!(e["kind"], "busy");
        })
        .await;
        assert_eq!(done.is_err(), fails, "{done:?}");
        assert!(b.agent().running, "Agent aus");
        assert!(!mail::paused());
        assert!(lock.exists());
        assert_eq!(b.generation() == before, fails);
        b.syncs().await;
        // Eine andere: Die Attrappe gibt die Kennung eines Fensters nie wieder frei.
        b.open_note("0193a1b2-c3d5");
        assert_eq!(b.notes_open(), 1);
    }
}

/// Der gemeldete Fall: Das Fenster zeigt noch die alte Bibliothek, das Dokument gibt es aber auch in der
/// neuen. Sein Speichern löschte dort sonst, was es nie gesehen hat.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stale_windows_cannot_write_into_the_new_library() {
    let _one = mail::ONE_TEST.lock().await;
    let (a, b) = (rig(), app(TestHooks::default()));
    a.manager.enable().await.unwrap();
    join(&b, &a, || {}).await.unwrap();
    let loaded = b.invoke("library_generation", Value::Null, None).unwrap();
    let loaded = loaded.as_u64().unwrap();
    let args = serde_json::json!({"tz": TZ, "anchorAt": null});
    let doc = b.invoke("create_document", args.clone(), Some(loaded));
    let id = doc.unwrap()["id"].as_str().unwrap().to_string();
    let block = |id: &str, text: &str| {
        serde_json::json!({"id": id, "type": "paragraph", "props": {}, "children": [],
            "content": [{"type": "text", "text": text, "styles": {}}]})
    };
    let save = |blocks: Value, library| {
        let args = serde_json::json!({"id": id, "blocks": blocks});
        b.invoke("save_document", args, library)
    };
    save(serde_json::json!([block("x", "alt")]), Some(loaded)).unwrap();
    wait("bei A", || a.has(&id)).await;
    b.manager.leave().await.unwrap();
    // A schreibt weiter, B tritt noch einmal bei.
    {
        let mut s = a.store.lock().unwrap();
        let blocks = serde_json::json!([block("x", "neu"), block("y", "dazu")]);
        let blocks: Vec<weile_core::Block> = serde_json::from_value(blocks).unwrap();
        s.save_document(&id, &blocks, crate::now() + 1).unwrap();
    }
    join(&b, &a, || {}).await.unwrap();
    let old_state = serde_json::json!([block("x", "alt")]);
    for library in [Some(loaded), None] {
        let e = save(old_state.clone(), library).unwrap_err();
        assert_eq!(e["kind"], "library_replaced", "{e}");
        assert!(!e["message"].as_str().unwrap().is_empty());
        let e = b
            .invoke("create_document", args.clone(), library)
            .unwrap_err();
        assert_eq!(e["kind"], "library_replaced");
    }
    // Lesen geht weiter, und es ist noch alles da.
    let get = || {
        let doc = b.invoke("get_document", serde_json::json!({"id": id}), Some(loaded));
        doc.unwrap()["blocks"].as_array().unwrap().len()
    };
    assert_eq!(get(), 2);
    // Neu geladen: Speichern geht wieder.
    let now = b.invoke("library_generation", Value::Null, None).unwrap();
    assert_eq!(now, serde_json::json!(b.manager.status().generation));
    save(
        serde_json::json!([block("x", "nach dem Laden")]),
        now.as_u64(),
    )
    .unwrap();
    assert_eq!(get(), 1);
}

/// Jeder Befehl, der die Bibliothek wechselt: Er schließt die Notizfenster, und danach läuft der
/// Abgleich wieder, auch nach einem Fehler.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn library_commands_resume_sync() {
    let b = app(TestHooks::default());
    b.manager.enable().await.unwrap();
    b.syncs().await;
    let h = &b.handle;
    let (std, moved) = (b.dir.0.join("lib"), b.dir.0.join("verschoben"));
    let nowhere = b.dir.0.join("gibtsnicht");

    // Verschieben: Fehler (liegt in der Bibliothek), dann richtig.
    let before = b.generation();
    b.open_note("0193a1b2-c3d4");
    crate::move_library_to(h, &b.db(), &std.join("drin"))
        .await
        .unwrap_err();
    assert_eq!((b.notes_open(), b.generation()), (0, before));
    b.syncs().await;
    std::fs::create_dir_all(&moved).unwrap();
    let fp = b.keys.keys.lock().unwrap().clone();
    crate::move_library_to(h, &b.db(), &moved).await.unwrap();
    assert_ne!(b.generation(), before);
    b.syncs().await;
    assert_eq!(*b.keys.keys.lock().unwrap(), fp, "gleicher Schlüssel");
    assert_eq!(library::dir(h), moved);

    // Andere Bibliothek öffnen: Fehler, dann die zurückgelassene. Sie ist jetzt eine zweite Kopie.
    let alone = || super::super::exclusive(h).unwrap();
    crate::switch_library(h, &b.db(), alone(), &nowhere, false)
        .await
        .unwrap_err();
    b.syncs().await;
    crate::switch_library(h, &b.db(), alone(), &std, false)
        .await
        .unwrap();
    wait("angelaufen", || !b.manager.status().busy).await;
    assert_eq!(b.manager.status().generation, Some(b.generation()));
    b.manager.enable().await.unwrap();
    b.syncs().await;

    // Nach der Rückfrage: ohne vorgemerkte ein Fehler; dann mit.
    let e = crate::confirm_open_library(h.clone(), b.db()).await;
    e.unwrap_err();
    b.syncs().await;
    let foreign = weile_core::library::write_lock(&moved, "woanders", crate::now());
    foreign.unwrap();
    let asked = crate::switch_library(h, &b.db(), alone(), &moved, false).await;
    assert!(matches!(asked, Ok(library::OpenResult::Locked { .. })));
    b.syncs().await;
    crate::confirm_open_library(h.clone(), b.db())
        .await
        .unwrap();
    assert_eq!(library::dir(h), moved);
    wait("angelaufen", || !b.manager.status().busy).await;
    b.manager.enable().await.unwrap();
    b.syncs().await;

    // Sicherung zurückspielen: Fehler, dann richtig. Danach ist der Abgleich mit Absicht aus.
    crate::restore_backup(h.clone(), b.db(), "weile-gibtsnicht.db".into())
        .await
        .unwrap_err();
    b.syncs().await;
    let backup = {
        let store = b.store();
        let s = store.lock().unwrap();
        s.backup_now(&moved.join("backups"), Reason::Manual, crate::now())
            .unwrap()
    };
    let file = moved.join("backups").join(&backup.file_name);
    let before = b.generation();
    crate::restore_backup(h.clone(), b.db(), backup.file_name)
        .await
        .unwrap();
    assert_ne!(b.generation(), before);
    wait("angelaufen", || !b.manager.status().busy).await;
    assert!(!b.manager.status().enabled);
    b.manager.enable().await.unwrap();
    b.syncs().await;

    // Aus einer Sicherung anlegen: Fehler (Ordner nicht leer), dann richtig.
    crate::create_library_at(h, &b.db(), &file, &std)
        .await
        .unwrap_err();
    b.syncs().await;
    let fresh = b.dir.0.join("neu");
    std::fs::create_dir_all(&fresh).unwrap();
    crate::create_library_at(h, &b.db(), &file, &fresh)
        .await
        .unwrap();
    assert_eq!(library::dir(h), fresh);
    wait("angelaufen", || !b.manager.status().busy).await;
    b.manager.enable().await.unwrap();
    b.syncs().await;

    // Mit einem veralteten Fenster geschieht nichts, und auch dann läuft er weiter.
    let stale = || WriteDb::new(h.state(), Some(before));
    let e = crate::restore_backup(h.clone(), stale(), "x".into()).await;
    assert_eq!(kind(e.unwrap_err()), Kind::LibraryReplaced);
    let e = crate::move_library_to(h, &stale(), &nowhere).await;
    assert_eq!(kind(e.unwrap_err()), Kind::LibraryReplaced);
    b.syncs().await;
    // Läuft schon etwas, kommt jeder sofort zurück.
    let running = alone();
    let e = crate::move_library_to(h, &b.db(), &nowhere).await;
    assert_eq!(kind(e.unwrap_err()), Kind::Busy);
    let e = crate::restore_backup(h.clone(), b.db(), "x".into()).await;
    assert_eq!(kind(e.unwrap_err()), Kind::Busy);
    drop(running);
    b.syncs().await;
    assert!(b.keys.loads.load(SeqCst) > 0);
}

/// Scheitert das Zurückspielen erst, wenn der Inhalt schon ersetzt ist, zeigt das Fenster eine Bibliothek,
/// die es nicht mehr gibt: Es muss neu laden, und der Fehler steht danach als Meldung da.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restore_failing_after_the_replacement_reloads_with_a_warning() {
    let b = app(TestHooks::default());
    b.manager.enable().await.unwrap();
    b.syncs().await;
    let lib = b.dir.0.join("lib");
    let backup = {
        let store = b.store();
        let mut s = store.lock().unwrap();
        s.add_attachment("a.txt", "text/plain", b"Anhang", crate::now())
            .unwrap();
        s.backup_now(&lib.join("backups"), Reason::Manual, crate::now())
            .unwrap()
    };
    // Der Anhang lässt sich nicht zurückholen: Statt des Ordners liegt dort eine Datei.
    let attachments = lib.join("attachments");
    std::fs::remove_dir_all(&attachments).unwrap();
    std::fs::write(&attachments, "im Weg").unwrap();
    let before = b.generation();
    crate::restore_backup(b.handle.clone(), b.db(), backup.file_name)
        .await
        .unwrap();
    assert_ne!(b.generation(), before);
    let state = b.handle.state::<backups::State>();
    let warnings = state.warnings.lock().unwrap().clone();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("zurückgespielt"), "{warnings:?}");
    wait("angelaufen", || !b.manager.status().busy).await;
    // Ein neues Gerät außerhalb des Verbunds, wie nach jedem Zurückspielen.
    assert!(!b.manager.status().enabled);
}

/// Eine geöffnete Notiz im Hauptfenster und ein zweites Gerät mit derselben Bibliothek.
struct Shared {
    app: App,
    other: Store,
    id: String,
}

fn text(s: &str) -> Value {
    serde_json::json!([{"type": "text", "text": s, "styles": {}}])
}

fn para(id: &str, s: &str) -> Value {
    serde_json::json!({"id": id, "type": "paragraph", "props": {}, "content": text(s), "children": []})
}

fn task(id: &str, content: Value, checked: bool) -> Value {
    serde_json::json!({"id": id, "type": "checkListItem", "props": {"checked": checked},
        "content": content, "children": []})
}

fn shared(blocks: Value) -> Shared {
    let app = app(TestHooks::default());
    let store = app.store();
    let mut s = store.lock().unwrap();
    s.ensure_library_id().unwrap();
    let peer = SyncPeer {
        device_id: "dev-b".into(),
        name: "B".into(),
        fingerprint: "f".repeat(64),
        address: String::new(),
        acked: Default::default(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        app_version: String::new(),
        schema_version: 0,
        paired_at: 1,
        last_check: None,
    };
    s.add_sync_peer(&peer).unwrap();
    // Weit genug zurück, dass nichts davon mit späteren Eingaben zusammengefasst wird.
    let at = crate::now() - 3_600_000;
    let id = s.create_document(at, TZ, None).unwrap().id;
    let blocks: Vec<weile_core::Block> = serde_json::from_value(blocks).unwrap();
    s.save_document(&id, &blocks, at).unwrap();
    let info = s.backup_now(&app.dir.0, Reason::Manual, at).unwrap();
    let file = app.dir.0.join("b.db");
    std::fs::rename(s.backup_dir(&app.dir.0).join(&info.file_name), &file).unwrap();
    let other = Store::open(&file).unwrap().with_device("dev-b").unwrap();
    drop(s);
    app.handle.state::<open_docs::OpenDocs>().open("main", &id);
    Shared { app, other, id }
}

impl Shared {
    fn call(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        self.app.invoke(cmd, args, Some(self.app.generation()))
    }

    fn load(&self) -> Value {
        self.call("get_document", serde_json::json!({"id": self.id}))
            .unwrap()
    }

    fn save(&self, blocks: Value, base: Value) -> Value {
        let args = serde_json::json!({"id": self.id, "blocks": blocks, "base": base});
        self.call("save_document", args).unwrap()
    }

    /// Das andere Gerät holt sich den Stand, ändert ihn und schickt ihn zurück.
    fn there(&mut self, change: impl FnOnce(&mut Store, &str)) {
        let store = self.app.store();
        let mut s = store.lock().unwrap();
        let pull = |from: &Store, to: &mut Store| {
            let pkg = from.export_changes(&to.version_vector().unwrap(), usize::MAX);
            to.import_changes(&pkg.unwrap(), crate::now()).unwrap();
        };
        pull(&s, &mut self.other);
        change(&mut self.other, &self.id);
        pull(&self.other, &mut s);
    }

    /// Aufgabenliste oder Board.
    fn edit_task(&self, block: &str, edit: weile_core::blocks::TaskEdit) {
        let open = self.app.handle.state::<open_docs::OpenDocs>();
        let (db, id) = (self.app.db(), self.id.clone());
        crate::edit_task(&self.app.handle, &db, &open, id, block.into(), edit)
            .unwrap_or_else(|_| panic!("Aufgabe nicht geändert"));
    }

    fn conflicts(&self) -> usize {
        let store = self.app.store();
        let s = store.lock().unwrap();
        s.sync_conflicts().unwrap().len()
    }
}

/// Bearbeiteter Block, wie der Editor ihn in `loaded` sah.
fn edited(loaded: &Value, id: &str) -> Value {
    let blocks = loaded["blocks"].as_array().unwrap();
    let before = blocks.iter().find(|b| b["id"] == id).unwrap();
    serde_json::json!({"id": id, "heads": loaded["heads"]["blocks"][id], "before": before})
}

fn base(loaded: &Value, edited: Vec<Value>) -> Value {
    let meta = &loaded["heads"]["meta"];
    serde_json::json!({"meta": meta, "edited": edited, "removed": [], "structure": null})
}

fn status(status: weile_core::TaskStatus) -> weile_core::blocks::TaskEdit {
    weile_core::blocks::TaskEdit::Status { status }
}

fn due() -> weile_core::blocks::TaskEdit {
    let due = serde_json::json!({"kind": "due", "due": {"at": 1_800_000_000_000_i64, "allDay": true, "tz": TZ}});
    serde_json::from_value(due).unwrap()
}

/// Inhalt mit dem Element, das `due` setzt.
fn with_due(s: &str) -> Value {
    let mut b: weile_core::Block = serde_json::from_value(task("t", text(s), false)).unwrap();
    due().apply(&mut b);
    b.content.unwrap()
}

#[test]
fn save_with_base_returns_the_merged_document() {
    let mut x = shared(serde_json::json!([para("a", "eins"), para("b", "zwei")]));
    let loaded = x.load();
    x.there(|s, id| {
        let mut blocks = s.get_document(id).unwrap().blocks;
        blocks[1].content = Some(text("zwei von B"));
        s.save_document(id, &blocks, crate::now()).unwrap();
        s.set_title(id, "Titel von B", crate::now()).unwrap();
    });
    // Der Editor kennt nur den alten Stand von „b“.
    let sent = serde_json::json!([para("a", "eins von hier"), para("b", "zwei")]);
    let r = x.save(sent, base(&loaded, vec![edited(&loaded, "a")]));
    let now = x.load();
    assert_eq!(now["blocks"][0]["content"], text("eins von hier"));
    assert_eq!(now["blocks"][1]["content"], text("zwei von B"));
    // Inhalt, Titel und Marken gehören zu demselben Stand.
    assert_eq!(r["merged"]["blocks"], now["blocks"]);
    assert_eq!(r["merged"]["heads"], now["heads"]);
    assert_eq!(r["merged"]["title"], "Titel von B");
    assert_eq!(
        r["saved"],
        serde_json::json!({"a": now["heads"]["blocks"]["a"]})
    );
    assert_eq!(x.conflicts(), 0);
}

#[test]
fn save_without_base_is_unchanged() {
    let mut x = shared(serde_json::json!([para("a", "eins"), para("b", "zwei")]));
    x.there(|s, id| {
        let mut blocks = s.get_document(id).unwrap().blocks;
        blocks[1].content = Some(text("zwei von B"));
        s.save_document(id, &blocks, crate::now()).unwrap();
    });
    let sent = serde_json::json!([para("a", "eins von hier"), para("b", "zwei")]);
    let args = serde_json::json!({"id": x.id, "blocks": sent});
    let r = x.call("save_document", args).unwrap();
    let expected = serde_json::json!({
        "created": [], "updated": ["a", "b"], "deleted": [], "structureChanged": false});
    assert_eq!(r, expected);
    assert_eq!(x.load()["blocks"], sent);
    assert_eq!(x.conflicts(), 0);
}

#[test]
fn an_unreadable_base_stores_nothing() {
    let x = shared(serde_json::json!([para("a", "eins")]));
    let before = x.load();
    let mut e = edited(&before, "a");
    e["heads"] = "kaputt".into();
    let sent = serde_json::json!([para("a", "neu")]);
    let args = serde_json::json!({"id": x.id, "blocks": sent, "base": base(&before, vec![e])});
    let e = x.call("save_document", args).unwrap_err();
    assert!(e.as_str().unwrap().contains("Ausgangsstand"), "{e}");
    assert_eq!(x.load(), before);
}

/// Der Haken aus der Aufgabenliste ist nicht die Eingabe des Editors, und dessen alter Stand dreht ihn nicht zurück.
#[test]
fn pending_task_edit_survives_a_save_with_base() {
    let mut x = shared(serde_json::json!([task("t", text("Milch"), false)]));
    let loaded = x.load();
    x.edit_task("t", status(weile_core::TaskStatus::Closed));
    let typed = serde_json::json!([task("t", text("Milch und Brot"), false)]);
    let r = x.save(typed.clone(), base(&loaded, vec![edited(&loaded, "t")]));
    let both = serde_json::json!([task("t", text("Milch und Brot"), true)]);
    assert_eq!(x.load()["blocks"], both);
    // Das Gesendete enthielt den Haken nicht.
    assert_eq!(r["merged"]["blocks"], both);
    assert_eq!(x.conflicts(), 0);
    // Das andere Gerät nimmt den Haken zurück. Der Editor kennt weder ihn noch das und tippt weiter.
    x.there(|s, id| {
        s.set_task_status(id, "t", weile_core::TaskStatus::Open, crate::now())
            .unwrap();
    });
    let e = serde_json::json!({"id": "t", "heads": r["saved"]["t"], "before": typed[0]});
    let more = serde_json::json!([task("t", text("Milch und Brot!"), false)]);
    x.save(more.clone(), base(&loaded, vec![e]));
    assert_eq!(x.load()["blocks"], more);
    assert_eq!(x.conflicts(), 0);
}

/// Drüben zurückgenommen, bevor der Editor überhaupt speichert.
#[test]
fn a_pending_tick_taken_back_there_is_not_set_again() {
    let mut x = shared(serde_json::json!([task("t", text("Milch"), false)]));
    let loaded = x.load();
    x.edit_task("t", status(weile_core::TaskStatus::Closed));
    x.there(|s, id| {
        s.set_task_status(id, "t", weile_core::TaskStatus::Open, crate::now())
            .unwrap();
    });
    let typed = serde_json::json!([task("t", text("Milch und Brot"), false)]);
    x.save(typed.clone(), base(&loaded, vec![edited(&loaded, "t")]));
    assert_eq!(x.load()["blocks"], typed);
    assert_eq!(x.conflicts(), 0);
}

/// Fälligkeit und Status-Chip stehen im Inhalt, also im selben Feld wie der Text.
#[test]
fn a_pending_due_date_and_typed_text_make_no_conflict() {
    let x = shared(serde_json::json!([task("t", text("Milch"), false)]));
    let loaded = x.load();
    x.edit_task("t", due());
    let e = || vec![edited(&loaded, "t")];
    let typed = serde_json::json!([task("t", text("Milch und Brot"), false)]);
    x.save(typed, base(&loaded, e()));
    let both = serde_json::json!([task("t", with_due("Milch und Brot"), false)]);
    assert_eq!(x.load()["blocks"], both);
    assert_eq!(x.conflicts(), 0);
}

/// Hat der Editor die Änderung übernommen, bekommt er dafür ein Paar. Sonst gölte sein Zurücknehmen als unverändert.
#[test]
fn an_adopted_pending_edit_can_be_undone() {
    let x = shared(serde_json::json!([task("t", text("Milch"), false)]));
    let loaded = x.load();
    x.edit_task("t", due());
    x.edit_task("t", status(weile_core::TaskStatus::Closed));
    let adopted = serde_json::json!([task("t", with_due("Milch"), true)]);
    let r = x.save(adopted.clone(), base(&loaded, vec![edited(&loaded, "t")]));
    assert_eq!(r.get("merged"), None);
    assert_eq!(r["saved"]["t"], x.load()["heads"]["blocks"]["t"]);
    let e = serde_json::json!({"id": "t", "heads": r["saved"]["t"], "before": adopted[0]});
    x.save(loaded["blocks"].clone(), base(&loaded, vec![e]));
    assert_eq!(x.load()["blocks"], loaded["blocks"]);
    assert_eq!(x.conflicts(), 0);
}

/// Übernimmt der Editor den Haken aus `merged`, steht er für ihn nicht mehr aus: Danach gilt sein Zurücknehmen.
#[test]
fn an_edit_adopted_from_merged_is_not_applied_again() {
    let x = shared(serde_json::json!([
        para("a", "eins"),
        task("t", text("Milch"), false)
    ]));
    let loaded = x.load();
    x.edit_task("t", status(weile_core::TaskStatus::Closed));
    let sent = serde_json::json!([para("a", "zwei"), task("t", text("Milch"), false)]);
    let r = x.save(sent.clone(), base(&loaded, vec![edited(&loaded, "a")]));
    let merged = &r["merged"];
    assert_eq!(merged["blocks"][1], task("t", text("Milch"), true));
    x.save(sent.clone(), base(merged, vec![edited(merged, "t")]));
    assert_eq!(x.load()["blocks"], sent);
}

/// Dasselbe, wenn im Block auch getippt war: `saved` und `merged` nennen dann dieselbe Marke, aber nur zu `merged`
/// gehört der Haken.
#[test]
fn an_edit_adopted_with_typed_text_is_not_applied_again() {
    let x = shared(serde_json::json!([task("t", text("Milch"), false)]));
    let loaded = x.load();
    x.edit_task("t", status(weile_core::TaskStatus::Closed));
    let typed = serde_json::json!([task("t", text("Milch und Brot"), false)]);
    let r = x.save(typed.clone(), base(&loaded, vec![edited(&loaded, "t")]));
    let merged = &r["merged"];
    x.save(typed.clone(), base(merged, vec![edited(merged, "t")]));
    assert_eq!(x.load()["blocks"], typed);
}

/// Zweimal dasselbe Merkmal geändert: Der Weg führt über beide.
#[test]
fn a_pending_edit_changed_again_makes_no_conflict() {
    let x = shared(serde_json::json!([task("t", text("Milch"), false)]));
    let loaded = x.load();
    x.edit_task("t", weile_core::blocks::TaskEdit::Due { due: None });
    x.edit_task("t", due());
    x.edit_task("t", weile_core::blocks::TaskEdit::Due { due: None });
    x.edit_task("t", due());
    let typed = serde_json::json!([task("t", text("Milch und Brot"), false)]);
    x.save(typed, base(&loaded, vec![edited(&loaded, "t")]));
    let both = serde_json::json!([task("t", with_due("Milch und Brot"), false)]);
    assert_eq!(x.load()["blocks"], both);
    assert_eq!(x.conflicts(), 0);
}

#[test]
fn a_task_ticked_elsewhere_can_be_deleted() {
    let x = shared(serde_json::json!([
        para("a", "eins"),
        task("t", text("Milch"), false)
    ]));
    let loaded = x.load();
    x.edit_task("t", status(weile_core::TaskStatus::Closed));
    let mut b = base(&loaded, vec![]);
    b["removed"] = serde_json::json!([edited(&loaded, "t")]);
    b["structure"] = loaded["heads"]["structure"].clone();
    x.save(serde_json::json!([para("a", "eins")]), b);
    assert_eq!(x.load()["blocks"], serde_json::json!([para("a", "eins")]));
    assert_eq!(x.conflicts(), 0);
}

/// Dasselbe beim Archivieren aller erledigten.
#[test]
fn archiving_while_typing_makes_no_conflict() {
    let x = shared(serde_json::json!([task("t", text("Milch"), true)]));
    let loaded = x.load();
    x.call("archive_closed_tasks", serde_json::json!({}))
        .unwrap();
    let typed = serde_json::json!([task("t", text("Milch und Brot"), true)]);
    x.save(typed, base(&loaded, vec![edited(&loaded, "t")]));
    let store = x.app.store();
    let archived = store.lock().unwrap().list_archived_tasks(9).unwrap();
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].text, "Milch und Brot");
    assert_eq!(x.conflicts(), 0);
}

/// Ein angehängter Block kommt ohne Marke in den Editor.
#[test]
fn an_appended_block_can_be_edited() {
    let x = shared(serde_json::json!([para("a", "eins")]));
    let loaded = x.load();
    let args = serde_json::json!({"id": x.id, "blocks": [task("t", text("Milch"), false)]});
    x.call("append_blocks", args).unwrap();
    // Unverändert eingefügt, dann getippt.
    let new = serde_json::json!({"id": "t", "heads": null, "before": null});
    let inserted = serde_json::json!([para("a", "eins"), task("t", text("Milch"), false)]);
    let mut b = base(&loaded, vec![new]);
    b["structure"] = loaded["heads"]["structure"].clone();
    let r = x.save(inserted.clone(), b);
    let e = serde_json::json!({"id": "t", "heads": r["saved"]["t"], "before": inserted[1]});
    let typed = serde_json::json!([para("a", "eins"), task("t", text("Milch und Brot"), false)]);
    x.save(typed.clone(), base(&loaded, vec![e]));
    assert_eq!(x.load()["blocks"], typed);
    assert_eq!(x.conflicts(), 0);
}

#[test]
fn title_with_base_returns_the_title_beside_its_mark() {
    let mut x = shared(serde_json::json!([para("a", "eins")]));
    let loaded = x.load();
    x.there(|s, id| {
        s.set_title(id, "Von B", crate::now()).unwrap();
    });
    let set = |title: &str, base: Value| {
        let args = serde_json::json!({"id": x.id, "title": title, "base": base});
        x.call("set_title", args).unwrap()
    };
    let old = serde_json::json!({"before": "", "heads": loaded["heads"]["meta"]});
    // Nichts eingegeben: Das Paar ist der jetzige Stand.
    let r = set("", old.clone());
    assert_eq!(r["title"], "Von B");
    assert_eq!(r["heads"], x.load()["heads"]["meta"]);
    assert_eq!(x.conflicts(), 0);
    let r = set("Von hier", old);
    assert_eq!(r["title"], "Von hier");
    assert_eq!(r["heads"], x.load()["heads"]["meta"]);
    assert_eq!(x.conflicts(), 1);
}

#[test]
fn person_with_base_keeps_the_other_field() {
    let mut x = shared(serde_json::json!([]));
    let args = serde_json::json!({"data": {"firstName": "Anna", "lastName": "Berg"}});
    let id = x.call("create_person", args).unwrap()["id"].clone();
    let id = id.as_str().unwrap().to_string();
    let get = |x: &Shared| x.call("get_person", serde_json::json!({"id": id})).unwrap();
    let shown = get(&x);
    x.there(|s, _| {
        let mut d = s.get_person(&id).unwrap().data;
        d.company = "Firma B".into();
        s.update_person(&id, &d, crate::now()).unwrap();
    });
    let mut data = shown.clone();
    data["lastName"] = "Berger".into();
    let base = serde_json::json!({"before": shown, "heads": shown["heads"]});
    let args = serde_json::json!({"id": id, "data": data, "base": base});
    let r = x.call("update_person", args).unwrap();
    assert_eq!(
        (&r["lastName"], &r["company"]),
        (&"Berger".into(), &"Firma B".into())
    );
    assert_eq!(r, get(&x));
}
