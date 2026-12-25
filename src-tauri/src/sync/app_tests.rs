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
use tauri::{
    AppHandle, Listener as _, Manager as _, RunEvent, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use weile_core::backup::Reason;
use weile_core::sync::device;
use weile_core::{PersonData, Store, SyncPeer};
use weile_sync::TestHooks;

use super::super::failure::SyncFailureKind as Kind;
use super::super::keys::MemoryKeys;
use super::super::{AppSink, ConnectMode, SyncConnected};
use super::tests::{ends, free_port, local, rig, rig_with, wait, Dir, Rig};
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
        self.invoke_in("main", cmd, args, library)
    }

    /// Wie `invoke`, aus dem Fenster `label` (bei Bedarf geöffnet).
    fn invoke_in(
        &self,
        label: &str,
        cmd: &str,
        args: Value,
        library: Option<u64>,
    ) -> Result<Value, Value> {
        let window = self.handle.get_webview_window(label).unwrap_or_else(|| {
            let new = WebviewWindowBuilder::new(&self.handle, label, WebviewUrl::default());
            new.build().unwrap()
        });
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
        get_ipc_response(&window, request).map(|b| b.deserialize().unwrap())
    }
}

/// App mit offener Bibliothek, eingeschaltetem Agenten und einem Hauptfenster.
fn app(hooks: TestHooks) -> App {
    app_in(Env::Dev, hooks)
}

fn app_in(env: Env, hooks: TestHooks) -> App {
    app_with(env, Net { hooks, ..local() })
}

fn app_with(env: Env, net: Net) -> App {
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
        context.config_mut().identifier = match env {
            Env::Dev => "io.weile.desktop.dev",
            Env::Test => "io.weile.desktop.test",
            Env::Prod => "io.weile.desktop",
            Env::NoSync => "io.weile.desktop.nosync",
        }
        .into();
        let app = mock_builder()
            .invoke_handler(tauri::generate_handler![
                crate::library_generation,
                crate::create_document,
                crate::create_topic,
                crate::save_document,
                crate::get_document,
                crate::restore_version,
                crate::set_title,
                crate::trash,
                crate::restore,
                crate::set_kind,
                crate::set_anchor,
                crate::restore_block,
                crate::purge,
                crate::empty_trash,
                crate::discard_if_empty,
                crate::purge_person,
                crate::doc_window_open,
                crate::create_person,
                crate::import_people,
                crate::get_person,
                crate::update_person,
                crate::trash_person,
                crate::restore_person,
                crate::append_blocks,
                crate::archive_closed_tasks,
                crate::get_setting,
                crate::set_setting,
                crate::shared_settings,
                crate::set_context_window,
                crate::set_my_email,
                crate::hide_unlinked,
                crate::set_reminder_settings,
                super::super::attachment_state,
                crate::calendar::event_note_siblings,
                crate::open_doc_window,
                crate::show_in_main,
                mail::mail_inbox_info,
                mail::mail_inbox_save,
                mail::mail_inbox_check,
                mail::mail_inbox_remove,
                mail::mail_inbox_turned_off,
                super::super::sync_conflicts,
                super::super::sync_replaced,
                super::super::sync_resolve_conflict,
                super::super::sync_questions,
                super::super::sync_answer_question,
                super::super::sync_adopted_from
            ])
            .build(context)
            .unwrap();
        app.manage(shared);
        app.manage(library::State::at(lib, cfg));
        app.manage(backups::State::default());
        app.manage(second_backup::State::default());
        app.manage(open_docs::OpenDocs::default());
        app.manage(agent::State::default());
        app.manage(mail::Unseen::default());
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
    let manager = Manager::with_net(
        store,
        keys.clone(),
        Arc::new(AppSink::new(&handle)),
        Box::new(move || super::super::paths(&paths)),
        env,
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
    other: std::cell::RefCell<Store>,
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
    shared_in(Env::Dev, blocks)
}

fn shared_in(env: Env, blocks: Value) -> Shared {
    let app = app_in(env, TestHooks::default());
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
    let other = other.into();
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
    fn there(&self, change: impl FnOnce(&mut Store, &str)) {
        let store = self.app.store();
        let mut s = store.lock().unwrap();
        let pull = |from: &Store, to: &mut Store| {
            let pkg = from.export_changes(&to.version_vector().unwrap(), usize::MAX);
            to.import_changes(&pkg.unwrap(), crate::now()).unwrap();
        };
        let mut other = self.other.borrow_mut();
        pull(&s, &mut other);
        change(&mut other, &self.id);
        pull(&other, &mut s);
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

/// Ansehen und wählen geht auch aus einem Notizfenster; ein veraltetes Fenster wird abgewiesen.
#[test]
fn conflicts_are_shown_and_chosen_by_command() {
    let x = shared(serde_json::json!([para("a", "eins")]));
    let loaded = x.load();
    x.there(|s, id| {
        let mut blocks = s.get_document(id).unwrap().blocks;
        blocks[0].content = Some(text("von B"));
        s.save_document(id, &blocks, crate::now()).unwrap();
    });
    assert_eq!(
        x.call("sync_conflicts", serde_json::json!({})).unwrap(),
        serde_json::json!([])
    );
    let sent = serde_json::json!([para("a", "von hier")]);
    x.save(sent, base(&loaded, vec![edited(&loaded, "a")]));
    let args = serde_json::json!({"objectId": x.id});
    let library = Some(x.app.generation());
    let note = |cmd: &str, args: Value, library| x.app.invoke_in("doc-1", cmd, args, library);
    let list = note("sync_conflicts", args, library).unwrap();
    let v = &list[0];
    assert_eq!(
        (
            v["sides"][0]["device"].clone(),
            v["sides"][1]["device"].clone()
        ),
        (Value::Null, "B".into())
    );
    assert_eq!(v["sides"][1]["block"]["content"], text("von B"));
    assert_eq!(v["fields"], serde_json::json!(["content"]));
    let choice = serde_json::json!({"conflict": v["conflict"], "seen": v["seen"], "uid": v["sides"][1]["uid"]});
    let e = note("sync_resolve_conflict", choice.clone(), Some(0)).unwrap_err();
    assert_eq!(e["kind"], "library_replaced");
    note("sync_resolve_conflict", choice.clone(), library).unwrap();
    assert_eq!(x.load()["blocks"][0]["content"], text("von B"));
    let e = note("sync_resolve_conflict", choice, library).unwrap_err();
    assert_eq!(e["kind"], "settled");
}

/// Auch das Notizfenster fragt danach; ohne anderes Gerät fehlt die Datei einfach, und ein Pfad ist kein Anhang.
#[test]
fn attachment_state_by_command() {
    let app = app(TestHooks::default());
    let hash = {
        let store = app.store();
        let mut s = store.lock().unwrap();
        let added = s.add_attachment("a.txt", "", b"Inhalt", crate::now());
        added.unwrap().attachment.hash
    };
    let ask = |hash: &str| {
        let args = serde_json::json!({ "hash": hash });
        app.invoke_in("doc-1", "attachment_state", args, None)
    };
    let state = |present, source: Value, device: Value| serde_json::json!({"present": present, "source": source, "device": device});
    let there = ask(&hash).unwrap();
    assert_eq!(there, state(true, Value::Null, Value::Null));
    let path = app.store().lock().unwrap().attachment_path(&hash);
    std::fs::remove_file(path.unwrap().1).unwrap();
    let lone = state(false, Value::Null, Value::Null);
    assert_eq!(ask(&hash).unwrap(), lone);
    assert_eq!(ask(&"0".repeat(64)).unwrap(), lone); // ohne Metadaten
    let peer = SyncPeer {
        device_id: "dev-b".into(),
        name: "Mac".into(),
        fingerprint: "b".repeat(64),
        address: String::new(),
        acked: Default::default(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        app_version: String::new(),
        schema_version: 18,
        paired_at: 1,
        last_check: None,
    };
    app.store().lock().unwrap().add_sync_peer(&peer).unwrap();
    // Gekoppelt, aber der Abgleich ist aus: Es kommt nichts.
    let off = state(false, "nowhere".into(), "Mac".into());
    assert_eq!(ask(&hash).unwrap(), off);
    for bad in ["../../weile.db", "", "a"] {
        assert!(ask(bad).is_err(), "{bad}");
    }
}

/// Auch aus dem Notizfenster; was im Papierkorb liegt, zählt nicht.
#[test]
fn event_note_siblings_by_command() {
    let app = app(TestHooks::default());
    let (a, b, other) = {
        let store = app.store();
        let mut s = store.lock().unwrap();
        let url = "https://example.org/k.ics";
        let cal = s.add_calendar("Arbeit", url, crate::now()).unwrap().id;
        let mut note = |title: &str, instance: i64| {
            let id = s.create_topic(crate::now(), TZ, title).unwrap().id;
            s.link_event_note(&cal, "serie", instance, &id, crate::now())
                .unwrap();
            id
        };
        (note("A", 0), note("B", 0), note("Nächste Woche", 7))
    };
    let ask = |id: &str| {
        let args = serde_json::json!({ "id": id });
        let list = app.invoke_in("doc-1", "event_note_siblings", args, None);
        let list = list.unwrap();
        let of = |m: &Value| (m["id"].clone(), m["title"].clone());
        list.as_array().unwrap().iter().map(of).collect::<Vec<_>>()
    };
    assert_eq!(ask(&a), [(b.as_str().into(), "B".into())]);
    assert_eq!(ask(&b), [(a.as_str().into(), "A".into())]);
    assert_eq!(ask(&other), []);
    let store = app.store();
    store.lock().unwrap().trash(&a, crate::now()).unwrap();
    assert_eq!(ask(&b), []);
    assert_eq!(ask(&a), []);
}

#[test]
fn questions_are_shown_and_answered_by_command() {
    let x = shared(serde_json::json!([para("a", "eins")]));
    {
        let store = x.app.store();
        let mut s = store.lock().unwrap();
        s.trash(&x.id, crate::now()).unwrap();
        s.purge(&x.id, crate::now()).unwrap();
        let mut other = x.other.borrow_mut();
        let mut blocks = other.get_document(&x.id).unwrap().blocks;
        blocks[0].content = Some(text("von B"));
        other.save_document(&x.id, &blocks, crate::now()).unwrap();
        let pkg = other.export_changes(&s.version_vector().unwrap(), usize::MAX);
        s.import_changes(&pkg.unwrap(), crate::now()).unwrap();
    }
    let list = x.call("sync_questions", serde_json::json!({})).unwrap();
    let q = &list[0];
    assert_eq!(
        q["question"]["target"],
        serde_json::json!({"kind": "document", "id": x.id})
    );
    assert_eq!(
        (&q["question"]["title"], &q["question"]["presentHere"]),
        (&"".into(), &false.into())
    );
    assert_eq!(
        (&q["deletedBy"], &q["editedBy"]),
        (&Value::Null, &serde_json::json!(["B"]))
    );
    let answer = serde_json::json!({"question": q["question"], "seen": q["seen"], "keep": false});
    x.call("sync_answer_question", answer.clone()).unwrap();
    assert_eq!(
        x.call("sync_questions", serde_json::json!({})).unwrap(),
        serde_json::json!([])
    );
    let e = x.call("sync_answer_question", answer).unwrap_err();
    assert_eq!(e["kind"], "settled");
}

/// Wahl und Antwort über die Befehle: Die Fenster erfahren es sofort, das andere Gerät in Sekunden. Von selbst sähe hier
/// eine Sitzung nur jede Stunde nach.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn decisions_by_command_reach_windows_and_the_other_device() {
    let _one = mail::ONE_TEST.lock().await;
    let hourly = || Net {
        poll_ms: 3_600_000,
        ..local()
    };
    let (a, b) = (
        rig_with(Env::Dev, hourly(), |_| {}),
        app_with(Env::Dev, hourly()),
    );
    let person = |note: &str| PersonData {
        first_name: "Erika".into(),
        note: note.into(),
        ..PersonData::default()
    };
    let blocks = |s: &str| -> Vec<weile_core::Block> {
        serde_json::from_value(serde_json::json!([para("x", s)])).unwrap()
    };
    // Je eine Notiz und eine Person mit Konflikt und mit Löschfrage.
    let (docs, people) = {
        let mut s = a.store.lock().unwrap();
        let docs = [(); 2].map(|_| {
            let id = s.create_topic(crate::now(), TZ, "Notiz").unwrap().id;
            s.save_document(&id, &blocks("eins"), crate::now()).unwrap();
            id
        });
        let people = [(); 2].map(|_| s.create_person(&person(""), crate::now()).unwrap().id);
        (docs, people)
    };
    let edit = |s: &mut Store, text: &str, n: usize| {
        for (d, p) in docs.iter().zip(&people).take(n) {
            s.save_document(d, &blocks(text), crate::now()).unwrap();
            s.update_person(p, &person(text), crate::now()).unwrap();
        }
    };
    a.manager.enable().await.unwrap();
    join(&b, &a, || {}).await.unwrap();
    b.syncs().await;
    b.manager.suspend().await;
    {
        let mut s = a.store.lock().unwrap();
        edit(&mut s, "von A", 1);
        s.trash(&docs[1], crate::now()).unwrap();
        s.purge(&docs[1], crate::now()).unwrap();
        s.trash_person(&people[1], crate::now()).unwrap();
        s.purge_person(&people[1], crate::now()).unwrap();
    }
    edit(&mut b.store().lock().unwrap(), "von B", 2);
    b.manager.start_if_enabled().await;
    let open = |s: &SharedStore| {
        let s = s.lock().unwrap();
        let conflicts = s.conflict_views(None).unwrap().len();
        (conflicts, s.purge_questions().unwrap().len())
    };
    wait("alles offen", || {
        open(&a.store) == (2, 2) && open(&b.store()) == (2, 2)
    })
    .await;
    // Bis das Einspielen gemeldet und nichts mehr unterwegs ist.
    tokio::time::sleep(CHANGES_EVERY * 3).await;
    let events = Arc::new(Mutex::new(Vec::new()));
    for name in [agent::EVENT_CHANGED, super::super::EVENT_CHANGED] {
        let events = events.clone();
        b.handle.listen_any(name, move |e| {
            let payload: Value = serde_json::from_str(e.payload()).unwrap();
            events.lock().unwrap().push((name, payload));
        });
    }
    let ask = |cmd: &str, args: Value| b.invoke(cmd, args, Some(b.generation())).unwrap();
    let mut left = (2, 2);
    for (person, object) in [(false, &docs[0]), (true, &people[0])] {
        let list = ask("sync_conflicts", serde_json::json!({"objectId": object}));
        let v = &list[0];
        let uid = &v["sides"][1]["uid"];
        let args = serde_json::json!({"conflict": v["conflict"], "seen": v["seen"], "uid": uid});
        decide(&b, &events, "sync_resolve_conflict", args, person, object);
        left.0 -= 1;
        wait("Wahl drüben", || open(&a.store) == left).await;
        tokio::time::sleep(CHANGES_EVERY).await;
    }
    for (kind, object) in [("document", &docs[1]), ("person", &people[1])] {
        let list = ask("sync_questions", serde_json::json!({}));
        let target = serde_json::json!({"kind": kind, "id": object});
        let mut all = list.as_array().unwrap().iter();
        let q = all.find(|q| q["question"]["target"] == target).unwrap();
        let args = serde_json::json!({"question": q["question"], "seen": q["seen"], "keep": true});
        let person = kind == "person";
        decide(&b, &events, "sync_answer_question", args, person, object);
        left.1 -= 1;
        wait("Antwort drüben", || open(&a.store) == left).await;
        tokio::time::sleep(CHANGES_EVERY).await;
    }
    let s = a.store.lock().unwrap();
    assert_eq!(s.get_document(&docs[0]).unwrap().blocks, blocks("von A"));
    assert_eq!(s.get_document(&docs[1]).unwrap().blocks, blocks("von B"));
    assert_eq!(s.get_person(&people[1]).unwrap().data.note, "von B");
}

/// Was im Papierkorb liegt, steht nicht zur Wahl: Hinein und heraus ändert sich die Zahl. Das erfahren die Fenster
/// auch, wenn kein Abgleich läuft.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_trash_reports_a_changed_number_of_conflicts() {
    let _one = mail::ONE_TEST.lock().await;
    let b = app(TestHooks::default());
    let (doc, person) = {
        let store = b.store();
        let mut s = store.lock().unwrap();
        let person = PersonData {
            first_name: "Erika".into(),
            ..PersonData::default()
        };
        (
            s.create_topic(crate::now(), TZ, "Notiz").unwrap().id,
            s.create_person(&person, crate::now()).unwrap().id,
        )
    };
    assert!(!b.manager.status().running);
    let reported = Arc::new(Mutex::new(0));
    let count = reported.clone();
    b.handle.listen_any(super::super::EVENT_CHANGED, move |_| {
        *count.lock().unwrap() += 1;
    });
    // Zu welchem Termin es eine Notiz gibt, ändert sich nur mit einer Notiz.
    let events = Arc::new(Mutex::new(0));
    let count = events.clone();
    b.handle
        .listen_any(crate::calendar::EVENT_CHANGED, move |_| {
            *count.lock().unwrap() += 1;
        });
    let commands = [
        ("trash", &doc),
        ("restore", &doc),
        ("trash_person", &person),
        ("restore_person", &person),
    ];
    for (n, (cmd, id)) in commands.into_iter().enumerate() {
        b.invoke(cmd, serde_json::json!({"id": id}), Some(b.generation()))
            .unwrap();
        assert_eq!(*reported.lock().unwrap(), n + 1, "{cmd}");
    }
    // Was nicht gelang, meldet nichts.
    b.invoke(
        "trash",
        serde_json::json!({"id": "fehlt"}),
        Some(b.generation()),
    )
    .unwrap_err();
    assert_eq!(*reported.lock().unwrap(), 4);
    assert_eq!(*events.lock().unwrap(), 2);
}

fn line(text: &str) -> Vec<weile_core::Block> {
    let content = serde_json::json!([{"type": "text", "text": text, "styles": {}}]);
    let block = serde_json::json!({"id": "a", "type": "paragraph", "props": {}, "content": content, "children": []});
    vec![serde_json::from_value(block).unwrap()]
}

/// Was ein Fenster an einer Notiz oder Person ändert, erfahren alle anderen, auch ohne Abgleich; es selbst nicht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn other_windows_learn_of_every_change() {
    use serde_json::json;
    let _one = mail::ONE_TEST.lock().await;
    let b = app_with(Env::Prod, local());
    let args = json!({"tz": TZ, "anchorAt": null});
    let doc = b
        .invoke("create_document", args, Some(b.generation()))
        .unwrap();
    let id = doc["id"].as_str().unwrap();
    let note = format!("doc-{id}");
    let library = Some(b.generation());
    b.invoke_in(&note, "library_generation", json!({}), None)
        .unwrap();
    let heard = Arc::new(Mutex::new(Vec::new()));
    for label in ["main", &note] {
        let heard = heard.clone();
        let window = b.handle.get_webview_window(label).unwrap();
        let name = label.split('-').next().unwrap().to_string();
        window.listen(agent::EVENT_CHANGED, move |e| {
            let id: String = serde_json::from_str(e.payload()).unwrap();
            heard.lock().unwrap().push((name.clone(), id));
        });
    }
    let told = || std::mem::take(&mut *heard.lock().unwrap());
    let to = |window: &str, id: &str| vec![(window.to_string(), id.to_string())];
    let person =
        json!({"data": PersonData { first_name: "Erika".into(), ..PersonData::default() }});
    let person = b.invoke("create_person", person, library).unwrap();
    let person = person["id"].as_str().unwrap();
    assert_eq!(told(), to("doc", person));
    // Auch Neues, aus jedem Fenster. Mehrere Personen auf einmal: eine Meldung, und keine, wenn keine dazukam.
    for (cmd, args) in [
        ("create_document", json!({"tz": TZ, "anchorAt": null})),
        ("create_topic", json!({"tz": TZ, "title": "Garten"})),
        ("create_person", json!({"data": {"firstName": "Max"}})),
    ] {
        let new = b.invoke_in(&note, cmd, args, library).unwrap();
        assert_eq!(told(), to("main", new["id"].as_str().unwrap()), "{cmd}");
    }
    let people = json!({"people": [{"firstName": "Ada"}, {"firstName": "Grace"}]});
    for want in [to("main", ""), vec![]] {
        b.invoke_in(&note, "import_people", people.clone(), library)
            .unwrap();
        assert_eq!(told(), want);
    }

    let save = |window: &str, text: &str| {
        let args = json!({"id": id, "blocks": line(text), "base": null});
        b.invoke_in(window, "save_document", args, library).unwrap()
    };
    save("main", "eins");
    assert_eq!(told(), to("doc", id));
    save(&note, "zwei");
    assert_eq!(told(), to("main", id));
    // Nichts zu schreiben: Es gibt nichts zu melden.
    save(&note, "zwei");
    assert_eq!(told(), []);

    let at = b.store().lock().unwrap().history(id).unwrap()[0].at;
    let block = "a";
    let versions = b.store().lock().unwrap().block_history(id, block).unwrap();
    let mut data = b.invoke("get_person", json!({"id": person}), None).unwrap();
    data["note"] = "neu".into();
    for (cmd, args, id) in [
        ("set_title", json!({"id": id, "title": "Neu"}), id),
        ("set_anchor", json!({"id": id, "anchorAt": 1, "tz": TZ}), id),
        ("set_kind", json!({"id": id, "kind": "topic"}), id),
        ("restore_version", json!({"id": id, "at": at}), id),
        (
            "restore_block",
            json!({"id": id, "versionId": versions[0].version_id}),
            id,
        ),
        ("trash", json!({"id": id}), id),
        ("restore", json!({"id": id}), id),
        ("trash", json!({"id": id}), id),
        ("purge", json!({"id": id}), id),
        ("empty_trash", json!({}), ""),
        ("update_person", json!({"id": person, "data": data}), person),
        ("trash_person", json!({"id": person}), person),
        ("restore_person", json!({"id": person}), person),
        ("trash_person", json!({"id": person}), person),
        ("purge_person", json!({"id": person}), person),
    ] {
        b.invoke(cmd, args, library).unwrap();
        assert_eq!(told(), to("doc", id), "{cmd}");
    }
    // Gescheitert oder nichts verworfen: keine Meldung.
    b.invoke("trash", json!({"id": "fehlt"}), library)
        .unwrap_err();
    let args = json!({"tz": TZ, "anchorAt": null});
    let empty = b.invoke("create_document", args, library).unwrap();
    let empty = empty["id"].as_str().unwrap();
    assert_eq!(told(), to("doc", empty));
    for want in [to("main", empty), vec![]] {
        b.invoke_in(&note, "discard_if_empty", json!({"id": empty}), library)
            .unwrap();
        assert_eq!(told(), want);
    }
}

/// Ob eine Notiz ihr eigenes Fenster hat, lässt sich fragen, ohne es nach vorn zu holen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn knows_which_notes_have_a_window() {
    let _one = mail::ONE_TEST.lock().await;
    let b = app(TestHooks::default());
    let open = |id: &str| b.invoke("doc_window_open", serde_json::json!({"id": id}), None);
    assert_eq!(open("abc").unwrap(), false);
    b.invoke_in("doc-abc", "library_generation", serde_json::json!({}), None)
        .unwrap();
    assert_eq!(open("abc").unwrap(), true);
    assert_eq!(open("abd").unwrap(), false);
    open("../x").unwrap_err();
}

/// Öffnet ein Notizfenster eine andere Notiz in einem eigenen Fenster, erfährt es das Hauptfenster: Es zeigt sie dann
/// nicht mehr. Öffnet es sie selbst, weiß es das schon.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_main_window_learns_of_a_window_opened_elsewhere() {
    let _one = mail::ONE_TEST.lock().await;
    let b = app(TestHooks::default());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let told = heard.clone();
    b.main.listen(crate::windows::EVENT_DOC_WINDOW, move |e| {
        let id: String = serde_json::from_str(e.payload()).unwrap();
        told.lock().unwrap().push(id);
    });
    let library = Some(b.generation());
    let open = |window: &str, id: &str| {
        let args = serde_json::json!({"id": id});
        b.invoke_in(window, "open_doc_window", args, library)
    };
    open("main", "abc").unwrap();
    assert!(heard.lock().unwrap().is_empty());
    open("doc-abc", "../x").unwrap_err();
    assert!(heard.lock().unwrap().is_empty());
    open("doc-abc", "abd").unwrap();
    assert_eq!(*heard.lock().unwrap(), ["abd"]);
}

/// Ohne Abgleich gibt es keine Wahl zwischen Fassungen: Dort sagt `sync_replaced`, was ersetzt wurde, sonst nichts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_a_choice_replaced_versions_are_named() {
    use serde_json::json;
    let _one = mail::ONE_TEST.lock().await;
    for env in [Env::NoSync, Env::Prod] {
        let b = app_with(env, local());
        let library = Some(b.generation());
        let args = json!({"tz": TZ, "title": "Alt"});
        let doc = b.invoke("create_topic", args, library).unwrap();
        let id = doc["id"].as_str().unwrap();
        let args = json!({"id": id, "blocks": line("Einkauf:"), "base": null});
        b.invoke("save_document", args, library).unwrap();
        let loaded = b.invoke("get_document", json!({"id": id}), None).unwrap();
        let block = loaded["blocks"][0].clone();
        let mark = &loaded["heads"]["blocks"][block["id"].as_str().unwrap()];
        for (window, text) in [("main", "Milch"), ("doc-x", "Eier")] {
            let edited = json!([{"id": block["id"], "heads": mark, "before": block}]);
            let meta = &loaded["heads"]["meta"];
            let base = json!({"meta": meta, "structure": null, "edited": edited, "removed": []});
            let args = json!({"id": id, "blocks": line(text), "base": base});
            b.invoke_in(window, "save_document", args, library).unwrap();
            let base = json!({"before": "Alt", "heads": meta});
            let args = json!({"id": id, "title": text, "base": base});
            b.invoke_in(window, "set_title", args, library).unwrap();
        }
        let open = b.store().lock().unwrap().conflict_views(Some(id)).unwrap();
        assert_eq!(open.len(), 2);
        let replaced = b.invoke("sync_replaced", json!({"id": id}), None).unwrap();
        let shown = b.invoke("sync_conflicts", json!({"objectId": id}), None);
        let shown = shown.unwrap().as_array().unwrap().len();
        if env == Env::Prod {
            assert_eq!((replaced, shown), (json!([]), 2));
            continue;
        }
        let uid = |n: usize| open[n].sides[1].uid.clone();
        let title = json!({"target": "title", "uid": uid(0), "title": open[0].sides[1].text});
        let text = json!({"target": block["id"], "uid": uid(1), "title": null});
        let mut replaced = replaced.as_array().unwrap().clone();
        replaced.sort_by_key(|r| r["title"].is_null());
        assert_eq!((replaced, shown), (vec![title, text], 0));
    }
}

/// Ein Fenster löscht eine Zeile, das andere ändert sie: Sie bleibt, wie sie geändert wurde. Ersetzt wurde nichts, und
/// verschwunden ist auch nichts. Gleichzeitig Geändertes in einer anderen Zeile wird trotzdem genannt.
#[test]
fn a_line_that_stays_was_not_replaced() {
    use serde_json::json;
    for edit_first in [true, false] {
        let lines = json!([para("a", "eins"), para("b", "zwei"), para("c", "drei")]);
        let x = shared_in(Env::NoSync, lines);
        let loaded = x.load();
        let structure = &loaded["heads"]["structure"];
        let edit = || {
            let sent = json!([para("a", "eins"), para("b", "zwei B"), para("c", "drei B")]);
            let both = vec![edited(&loaded, "b"), edited(&loaded, "c")];
            x.save(sent, base(&loaded, both));
        };
        let delete = || {
            let mut b = base(&loaded, vec![edited(&loaded, "c")]);
            b["removed"] = json!([edited(&loaded, "b")]);
            b["structure"] = structure.clone();
            x.save(json!([para("a", "eins"), para("c", "drei C")]), b);
        };
        if edit_first {
            edit();
            delete();
        } else {
            delete();
            edit();
        }
        assert_eq!(x.load()["blocks"][1], para("b", "zwei B"));
        assert_eq!(x.conflicts(), 2);
        let replaced = x.call("sync_replaced", json!({"id": x.id})).unwrap();
        let targets: Vec<_> = replaced.as_array().unwrap().iter().collect();
        assert_eq!(targets.len(), 1, "{targets:?}");
        assert_eq!(targets[0]["target"], "c");
    }
}

/// Ruft den Befehl auf; danach wissen es alle Fenster: Person `""`, Notiz ihre Kennung.
#[track_caller]
fn decide(
    b: &App,
    events: &Mutex<Vec<(&'static str, Value)>>,
    cmd: &str,
    args: Value,
    person: bool,
    object: &str,
) {
    events.lock().unwrap().clear();
    b.invoke(cmd, args, Some(b.generation())).unwrap();
    let id = if person { "" } else { object };
    let want = [
        (agent::EVENT_CHANGED, id.into()),
        (super::super::EVENT_CHANGED, Value::Null),
    ];
    assert!(events.lock().unwrap().starts_with(&want), "{events:?}");
}

/// Ohne Abgleich gibt es nichts zu entscheiden; woher Übernommenes kam, erfährt die Notiz trotzdem.
#[test]
fn without_sync_no_conflicts_but_the_other_window_is_named() {
    let x = shared_in(Env::NoSync, serde_json::json!([para("a", "eins")]));
    let loaded = x.load();
    for s in ["Fenster zwei", "Fenster eins"] {
        let sent = serde_json::json!([para("a", s)]);
        x.save(sent, base(&loaded, vec![edited(&loaded, "a")]));
    }
    assert_eq!(x.conflicts(), 1);
    assert_eq!(
        x.call("sync_conflicts", serde_json::json!({})).unwrap(),
        serde_json::json!([])
    );
    assert_eq!(
        x.call("sync_questions", serde_json::json!({})).unwrap(),
        serde_json::json!([])
    );
    let c = {
        let store = x.app.store();
        let c = store.lock().unwrap().sync_conflicts().unwrap().remove(0);
        c
    };
    let args = serde_json::json!({"conflict": c, "seen": "", "uid": c.winner_uid});
    assert_eq!(
        x.call("sync_resolve_conflict", args).unwrap_err()["kind"],
        "not_available"
    );
    let from = |over: Value| {
        let object = serde_json::json!({"kind": "document", "id": x.id});
        x.call(
            "sync_adopted_from",
            serde_json::json!({"object": object, "over": over}),
        )
    };
    let over = serde_json::json!({"blocks": {"a": loaded["heads"]["blocks"]["a"]}});
    assert_eq!(from(over).unwrap(), Value::Null);
    let loaded = x.load();
    x.there(|s, id| {
        s.set_title(id, "Titel von B", crate::now()).unwrap();
    });
    assert_eq!(
        from(serde_json::json!({"meta": loaded["heads"]["meta"]})).unwrap(),
        "B"
    );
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
    let x = shared(serde_json::json!([para("a", "eins"), para("b", "zwei")]));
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
    let x = shared(serde_json::json!([para("a", "eins"), para("b", "zwei")]));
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
    let x = shared(serde_json::json!([task("t", text("Milch"), false)]));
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
    let x = shared(serde_json::json!([task("t", text("Milch"), false)]));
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
    let x = shared(serde_json::json!([para("a", "eins")]));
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
    let x = shared(serde_json::json!([]));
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

/// Der Editor eines Fensters nach den Regeln für `SaveBase` und `SaveResult`: Marke und `before` sind ein Paar.
struct Pane<'a> {
    x: &'a Shared,
    id: String,
    window: &'static str,
    /// Was er gerade zeigt (ohne Einrückung).
    blocks: Vec<Value>,
    /// Je Block Marke und Inhalt (`null`: gelöscht).
    known: std::collections::BTreeMap<String, (Value, Value)>,
    order: Vec<String>,
    heads: Value,
}

fn block_id(b: &Value) -> String {
    b["id"].as_str().unwrap().into()
}

impl<'a> Pane<'a> {
    fn open(x: &'a Shared, window: &'static str) -> Self {
        Self::open_doc(x, window, &x.id)
    }

    fn open_doc(x: &'a Shared, window: &'static str, id: &str) -> Self {
        x.app.handle.state::<open_docs::OpenDocs>().open(window, id);
        let mut pane = Pane {
            x,
            id: id.into(),
            window,
            blocks: vec![],
            known: Default::default(),
            order: vec![],
            heads: Value::Null,
        };
        pane.reload();
        pane
    }

    /// Zurück aus der Historie: Der Editor zeigt den gespeicherten Stand.
    fn reload(&mut self) {
        let args = serde_json::json!({"id": self.id, "forEditor": true});
        let library = Some(self.x.app.generation());
        let stand = self
            .x
            .app
            .invoke_in(self.window, "get_document", args, library);
        self.adopt(&stand.unwrap());
    }

    /// Aus dem Laden oder aus `merged`.
    fn adopt(&mut self, stand: &Value) {
        self.blocks = stand["blocks"].as_array().unwrap().clone();
        self.heads = stand["heads"].clone();
        let pair = |b: &Value| (self.heads["blocks"][block_id(b)].clone(), b.clone());
        self.known = self.blocks.iter().map(|b| (block_id(b), pair(b))).collect();
        self.order = self.blocks.iter().map(block_id).collect();
    }

    fn base(&self) -> Value {
        let entry = |id: &String| {
            let (heads, before) = self.known.get(id).cloned().unwrap_or_default();
            serde_json::json!({"id": id, "heads": heads, "before": before})
        };
        let shown = |id: &String| self.known.get(id).map_or(&Value::Null, |k| &k.1);
        let ids: Vec<String> = self.blocks.iter().map(block_id).collect();
        let changed = self.blocks.iter().filter(|b| shown(&block_id(b)) != *b);
        let gone = self.known.keys();
        let gone = gone.filter(|id| !shown(id).is_null() && !ids.contains(id));
        serde_json::json!({
            "meta": self.heads["meta"],
            "edited": changed.map(|b| entry(&block_id(b))).collect::<Vec<_>>(),
            "removed": gone.map(entry).collect::<Vec<_>>(),
            "structure": if ids == self.order { Value::Null } else { self.heads["structure"].clone() },
        })
    }

    fn send(&self, base: Value) -> Result<Value, Value> {
        let args = serde_json::json!({"id": self.id, "blocks": self.blocks, "base": base});
        let library = Some(self.x.app.generation());
        self.x
            .app
            .invoke_in(self.window, "save_document", args, library)
    }

    /// Speichert `blocks` und bleibt bei diesem Inhalt.
    fn save(&mut self, blocks: &[Value]) -> Value {
        self.blocks = blocks.to_vec();
        let base = self.base();
        let r = self.send(base.clone()).unwrap();
        for e in base["removed"].as_array().unwrap() {
            // Nennt `saved` sie nicht, gab es sie schon nicht mehr.
            let pair = (e["heads"].clone(), Value::Null);
            self.known.insert(block_id(e), pair);
        }
        for (id, mark) in r["saved"].as_object().into_iter().flatten() {
            let sent = blocks.iter().find(|b| block_id(b) == *id);
            let pair = (mark.clone(), sent.cloned().unwrap_or_default());
            self.known.insert(id.clone(), pair);
        }
        if let Some(h) = r.get("savedStructure") {
            self.heads["structure"] = h.clone();
            self.order = blocks.iter().map(block_id).collect();
        }
        r
    }

    /// Eine Speicherung, die im Kern scheitert: Nichts ist gespeichert, alle Paare bleiben.
    fn fail(&mut self, blocks: &[Value]) {
        self.blocks = blocks.to_vec();
        let mut base = self.base();
        base["meta"] = "kaputt".into();
        self.send(base).unwrap_err();
    }

    fn stored(&self) -> Value {
        let args = serde_json::json!({"id": self.id});
        self.x.call("get_document", args).unwrap()["blocks"].clone()
    }
}

fn milk(checked: bool) -> Value {
    task("t", text("Milch"), checked)
}

const CLOSED: weile_core::TaskStatus = weile_core::TaskStatus::Closed;

#[test]
fn a_tick_adopted_in_a_failed_save_can_be_taken_back() {
    let x = shared(serde_json::json!([milk(false)]));
    let mut e = Pane::open(&x, "main");
    x.edit_task("t", status(CLOSED));
    e.fail(&[milk(true)]);
    let r = e.save(&[milk(true)]);
    assert_eq!(r["saved"]["t"], x.load()["heads"]["blocks"]["t"]);
    e.save(&[milk(false)]);
    assert_eq!(e.stored(), serde_json::json!([milk(false)]));
    assert_eq!(x.conflicts(), 0);
}

/// Zurückgenommen, bevor die Wiederholung kam: Der Inhalt ist wieder der des Ausgangsstands, der Block also in `base`
/// nicht genannt.
#[test]
fn a_tick_taken_back_before_the_retry_is_not_set_again() {
    for typed in [false, true] {
        let x = shared(serde_json::json!([para("a", "eins"), milk(false)]));
        let mut e = Pane::open(&x, "main");
        x.edit_task("t", status(CLOSED));
        e.fail(&[para("a", "eins"), milk(true)]);
        let text = text(if typed { "Milch und Brot" } else { "Milch" });
        let sent = [para("a", "zwei"), task("t", text, false)];
        e.save(&sent);
        assert_eq!(e.stored(), serde_json::json!(sent));
        // Danach steht nichts mehr aus.
        let sent = [para("a", "drei"), sent[1].clone()];
        assert_eq!(e.save(&sent).get("merged"), None);
        assert_eq!(e.stored(), serde_json::json!(sent));
        assert_eq!(x.conflicts(), 0);
    }
}

/// Ohne Fehler: Die erste Speicherung enthält nur eine der beiden Änderungen.
#[test]
fn two_pending_edits_adopted_one_after_the_other_can_be_taken_back() {
    let both = task("t", with_due("Milch"), true);
    let only_due = task("t", with_due("Milch"), false);
    for early in [false, true] {
        let x = shared(serde_json::json!([milk(false)]));
        let mut e = Pane::open(&x, "main");
        x.edit_task("t", status(CLOSED));
        x.edit_task("t", due());
        e.save(&[milk(true)]);
        assert_eq!(e.stored(), serde_json::json!([both]));
        // `early`: Der Haken geht schon weg, bevor der Editor die Fälligkeit übernimmt.
        if early {
            e.save(&[milk(false)]);
        } else {
            e.save(std::slice::from_ref(&both));
        }
        e.save(std::slice::from_ref(&only_due));
        assert_eq!(e.stored(), serde_json::json!([only_due]));
        assert_eq!(x.conflicts(), 0);
    }
}

#[test]
fn an_appended_block_can_be_deleted_after_a_failed_save() {
    for before_retry in [false, true] {
        let x = shared(serde_json::json!([para("a", "eins")]));
        let mut e = Pane::open(&x, "main");
        let args = serde_json::json!({"id": x.id, "blocks": [milk(false)]});
        x.call("append_blocks", args).unwrap();
        e.fail(&[para("a", "eins"), milk(false)]);
        if !before_retry {
            e.save(&[para("a", "eins"), milk(false)]);
        }
        e.save(&[para("a", "eins")]);
        e.save(&[para("a", "zwei")]);
        assert_eq!(e.stored(), serde_json::json!([para("a", "zwei")]));
        assert_eq!(x.conflicts(), 0);
    }
}

#[test]
fn a_due_date_and_typed_text_after_a_failed_save_make_no_conflict() {
    let x = shared(serde_json::json!([milk(false)]));
    let mut e = Pane::open(&x, "main");
    x.edit_task("t", due());
    e.fail(&[task("t", with_due("Milch"), false)]);
    let typed = task("t", with_due("Milch und Brot"), false);
    e.save(std::slice::from_ref(&typed));
    assert_eq!(e.stored(), serde_json::json!([typed]));
    assert_eq!(x.conflicts(), 0);
}

/// Der Editor übernimmt aus `merged`, was das andere Gerät zurücknahm, und tippt dort weiter.
#[test]
fn a_tick_taken_back_there_and_adopted_from_merged_is_not_set_again() {
    let x = shared(serde_json::json!([para("a", "eins"), milk(false)]));
    let loaded = x.load();
    x.edit_task("t", status(CLOSED));
    x.there(|s, id| {
        let mut blocks = s.get_document(id).unwrap().blocks;
        blocks[1] = serde_json::from_value(task("t", text("Milch von B"), false)).unwrap();
        s.save_document(id, &blocks, crate::now()).unwrap();
    });
    let sent = serde_json::json!([para("a", "zwei"), milk(false)]);
    let r = x.save(sent, base(&loaded, vec![edited(&loaded, "a")]));
    let mut e = Pane::open(&x, "main");
    e.adopt(&r["merged"]);
    let typed = [para("a", "zwei"), task("t", text("Milch von B!"), false)];
    e.save(&typed);
    assert_eq!(e.stored(), serde_json::json!(typed));
    assert_eq!(x.conflicts(), 0);
}

/// Nach dem Haken folgte mit `then` noch etwas auf dem Block, und das Fenster hat beides neu geladen: Der Haken steht dort
/// nicht mehr aus, und `typed` ohne Haken gilt.
fn after_loading(then: impl FnOnce(&Shared), typed: &str) {
    let x = shared(serde_json::json!([milk(false)]));
    let mut e = Pane::open(&x, "main");
    x.edit_task("t", status(CLOSED));
    then(&x);
    e.reload();
    let sent = [task("t", text(typed), false)];
    let r = e.save(&sent);
    assert_eq!(e.stored(), serde_json::json!(sent));
    assert_eq!(r.get("merged"), None);
    assert_eq!(x.conflicts(), 0);
}

fn saved_there(x: &Shared, block: Value) {
    let block = serde_json::from_value(block).unwrap();
    x.there(|s, id| {
        s.save_document(id, &[block], crate::now()).unwrap();
    });
}

/// Die Fassung aus `shared`, vor allem, was der Test tat.
fn restore_first(x: &Shared) {
    let args = serde_json::json!({"id": x.id, "at": crate::now() - 1_800_000});
    x.call("restore_version", args).unwrap();
}

#[test]
fn a_tick_taken_back_there_and_loaded_is_not_set_again() {
    after_loading(|x| saved_there(x, milk(false)), "Milch und Brot");
}

#[test]
fn a_tick_undone_by_restoring_a_version_is_not_set_again() {
    after_loading(restore_first, "Milch und Brot");
}

#[test]
fn a_tick_loaded_with_text_from_there_can_be_taken_back() {
    let there = task("t", text("Milch von B"), true);
    after_loading(|x| saved_there(x, there), "Milch von B");
}

/// Dasselbe mit einem angehängten Block, den eine ältere Fassung nicht enthält.
#[test]
fn an_appended_block_gone_after_loading_stays_away() {
    let x = shared(serde_json::json!([para("a", "eins")]));
    let mut e = Pane::open(&x, "main");
    let args = serde_json::json!({"id": x.id, "blocks": [milk(false)]});
    x.call("append_blocks", args).unwrap();
    restore_first(&x);
    e.reload();
    let sent = [para("a", "zwei"), para("b", "neu")];
    e.save(&sent);
    assert_eq!(e.stored(), serde_json::json!(sent));
    assert_eq!(x.conflicts(), 0);
}

/// Export, Vorschau oder ein anderes Fenster lesen nur: Dem Editor fehlt der Haken danach weiter.
#[test]
fn reading_for_something_else_notes_nothing() {
    let x = shared(serde_json::json!([milk(false)]));
    let mut e = Pane::open(&x, "main");
    let _other = Pane::open(&x, "doc-1");
    x.edit_task("t", status(CLOSED));
    x.load();
    let mut other = Pane::open(&x, "doc-1");
    let typed = [task("t", text("Milch und Brot"), false)];
    e.save(&typed);
    let both = serde_json::json!([task("t", text("Milch und Brot"), true)]);
    assert_eq!(e.stored(), both);
    // Das zweite Fenster hat ihn geladen und darf ihn zurücknehmen.
    other.save(&[milk(false)]);
    assert_eq!(e.stored()[0]["props"]["checked"], false);
}

/// Gelöscht in beiden Fenstern: Das zweite bekommt keine Marke, stellt aber `before` auf nichts. Rückgängig ist dort dann
/// eine Eingabe.
#[test]
fn a_block_deleted_in_both_windows_comes_back_with_undo() {
    let x = shared(serde_json::json!([para("a", "eins"), milk(false)]));
    let mut e = Pane::open(&x, "main");
    let mut other = Pane::open(&x, "doc-1");
    e.save(&[para("a", "eins")]);
    let r = other.save(&[para("a", "eins")]);
    assert_eq!((r.get("saved"), r.get("merged")), (None, None));
    let back = [para("a", "eins"), milk(false)];
    other.save(&back);
    assert_eq!(e.stored(), serde_json::json!(back));
    assert_eq!(x.conflicts(), 0);
}

/// Dasselbe, wenn das andere Gerät löschte, auch nach einer Textänderung dort.
#[test]
fn a_block_deleted_on_both_devices_comes_back_with_undo() {
    for text_first in [false, true] {
        let x = shared(serde_json::json!([para("a", "eins"), milk(false)]));
        let mut e = Pane::open(&x, "main");
        x.there(|s, id| {
            let mut blocks = s.get_document(id).unwrap().blocks;
            if text_first {
                blocks[1].content = Some(text("Milch von B"));
                s.save_document(id, &blocks, crate::now()).unwrap();
            }
            blocks.truncate(1);
            s.save_document(id, &blocks, crate::now() + 1).unwrap();
        });
        e.save(&[para("a", "eins")]);
        let back = [para("a", "eins"), milk(false)];
        e.save(&back);
        assert_eq!(e.stored(), serde_json::json!(back));
        // Der Text von dort steht noch in der Historie.
        let store = x.app.store();
        let history = store.lock().unwrap().block_history(&x.id, "t").unwrap();
        let texts = history.iter().filter_map(|v| v.block.as_ref());
        let there = texts.filter(|b| b.content == Some(text("Milch von B")));
        assert_eq!(there.count() > 0, text_first);
    }
}

/// Kommt der Block mit fremdem Text zurück, bevor er hier wieder eingefügt wird, bleibt der Text wählbar.
#[test]
fn undoing_a_deletion_keeps_text_restored_there() {
    let x = shared(serde_json::json!([para("a", "eins"), milk(false)]));
    let mut e = Pane::open(&x, "main");
    let there = |blocks: Value| {
        x.there(|s, id| {
            let blocks: Vec<weile_core::Block> = serde_json::from_value(blocks).unwrap();
            s.save_document(id, &blocks, crate::now()).unwrap();
        });
    };
    there(serde_json::json!([para("a", "eins")]));
    e.save(&[para("a", "eins")]);
    let from_b = task("t", text("Milch von B"), false);
    there(serde_json::json!([para("a", "eins"), from_b]));
    e.save(&[para("a", "eins"), milk(false)]);
    assert_eq!(e.stored()[1], milk(false));
    assert_eq!(x.conflicts(), 1);
}

/// Fremder Text im selben Block vor dem Haken oder nach der gescheiterten Speicherung, der Haken danach mit oder ohne
/// Wiederholung zurückgenommen: Beides gilt.
#[test]
fn a_foreign_version_beside_a_failed_save() {
    for (before_tick, retry) in [(false, false), (false, true), (true, false), (true, true)] {
        let x = shared(serde_json::json!([milk(false)]));
        let mut e = Pane::open(&x, "main");
        let from_b = || {
            x.there(|s, id| {
                let mut blocks = s.get_document(id).unwrap().blocks;
                blocks[0].content = Some(text("Milch von B"));
                s.save_document(id, &blocks, crate::now()).unwrap();
            });
        };
        if before_tick {
            from_b();
        }
        x.edit_task("t", status(CLOSED));
        e.fail(&[milk(true)]);
        if !before_tick {
            from_b();
        }
        if retry {
            e.save(&[milk(true)]);
        }
        e.save(&[milk(false)]);
        let want = serde_json::json!([task("t", text("Milch von B"), false)]);
        assert_eq!(e.stored(), want, "{before_tick} {retry}");
        if !before_tick {
            assert_eq!(x.conflicts(), 0);
        }
    }
}

/// Jedes Fenster für sich: Was das eine übernommen und zurückgenommen hat, sagt nichts über das andere.
#[test]
fn a_pending_tick_in_two_windows() {
    let x = shared(serde_json::json!([para("a", "eins"), milk(false)]));
    let mut e = Pane::open(&x, "main");
    let mut other = Pane::open(&x, "doc-1");
    x.edit_task("t", status(CLOSED));
    e.fail(&[para("a", "eins"), milk(true)]);
    // Das andere kennt den Haken noch nicht: Er bleibt, und es erfährt davon.
    let r = other.save(&[para("a", "zwei"), milk(false)]);
    let ticked = serde_json::json!([para("a", "zwei"), milk(true)]);
    assert_eq!(r["merged"]["blocks"], ticked);
    other.adopt(&r["merged"]);
    e.save(&[para("a", "eins"), milk(true)]);
    assert_eq!(e.stored(), ticked);
    e.save(&[para("a", "eins"), milk(false)]);
    let open = serde_json::json!([para("a", "zwei"), milk(false)]);
    assert_eq!(e.stored(), open);
    // Das andere zeigt ihn noch und tippt woanders: Das setzt ihn nicht wieder.
    other.save(&[para("a", "drei"), milk(true)]);
    let open = serde_json::json!([para("a", "drei"), milk(false)]);
    assert_eq!(e.stored(), open);
    assert_eq!(x.conflicts(), 0);
}

/// Scheitert das Archivieren bei einem späteren Dokument, ist das davor trotzdem gespeichert.
#[test]
fn archiving_that_fails_halfway_makes_no_conflict() {
    let x = shared(serde_json::json!([milk(true)]));
    let other = {
        let store = x.app.store();
        let mut s = store.lock().unwrap();
        let other = s.create_document(1, TZ, None).unwrap().id;
        let block = serde_json::from_value(milk(true)).unwrap();
        s.save_document(&other, &[block], 1).unwrap();
        other
    };
    let (first, second) = if other < x.id {
        (&other, &x.id)
    } else {
        (&x.id, &other)
    };
    let db = std::fs::read_dir(x.app.dir.0.join("lib")).unwrap();
    let mut db = db.map(|f| f.unwrap().path());
    let db = db.find(|f| f.extension().is_some_and(|e| e == "db"));
    let trigger = format!(
        "CREATE TRIGGER kaputt BEFORE UPDATE ON blocks WHEN NEW.document_id = '{second}' \
         BEGIN SELECT RAISE(ABORT, 'kaputt'); END"
    );
    let conn = rusqlite::Connection::open(db.unwrap()).unwrap();
    conn.execute_batch(&trigger).unwrap();
    let mut e = Pane::open_doc(&x, "main", first);
    x.call("archive_closed_tasks", serde_json::json!({}))
        .unwrap_err();
    e.save(&[task("t", text("Milch und Brot"), true)]);
    let store = x.app.store();
    let archived = store.lock().unwrap().list_archived_tasks(9).unwrap();
    let archived: Vec<&str> = archived.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(archived, ["Milch und Brot"]);
    assert_eq!(x.conflicts(), 0);
}

/// Legt ein KI-Agent etwas in den Papierkorb, ändert sich die Zahl der Konflikte ebenso.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_using_the_trash_reports_a_changed_number_of_conflicts() {
    let _one = mail::ONE_TEST.lock().await;
    let b = app(TestHooks::default());
    let id = {
        let store = b.store();
        let mut s = store.lock().unwrap();
        s.create_topic(crate::now(), TZ, "Notiz").unwrap().id
    };
    let status = agent::set_permission(&b.handle, "trash", true).unwrap();
    let reported = Arc::new(Mutex::new(0));
    let count = reported.clone();
    b.handle.listen_any(super::super::EVENT_CHANGED, move |_| {
        *count.lock().unwrap() += 1;
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut session: Option<String> = None;
    for body in [
        serde_json::json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}),
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "move_to_trash", "arguments": {"id": id}}}),
    ] {
        let mut request = client
            .post(status.url.as_ref().unwrap())
            .bearer_auth(status.token.as_ref().unwrap())
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .body(body.to_string());
        if let Some(id) = &session {
            request = request.header("mcp-session-id", id);
        }
        let answer = request.send().await.unwrap();
        assert!(answer.status().is_success(), "{}", answer.status());
        let given = answer.headers().get("mcp-session-id");
        session = session.or(given.map(|v| v.to_str().unwrap().to_string()));
        answer.text().await.unwrap();
    }
    let store = b.store();
    let trashed = store.lock().unwrap().get_document(&id).unwrap();
    assert!(trashed.meta.deleted_at.is_some());
    assert_eq!(*reported.lock().unwrap(), 1);
}

/// `agent.json` für die Brücke (`weile --mcp-stdio`) folgt dem Server: Token, Pause, aus, Beenden.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn endpoint_file_follows_the_agent() {
    // Der Agent startet seinen Server blockierend, wie aus einem Befehl der Oberfläche.
    tokio::task::block_in_place(check_endpoint_file);
}

fn check_endpoint_file() {
    use weile_mcp::endpoint::Endpoint;
    let b = app(TestHooks::default());
    let cfg = b.dir.0.join("cfg");
    let expected = |s: agent::Status| {
        let (url, token) = (s.url.unwrap(), s.token.unwrap());
        Some(Endpoint { url, token })
    };
    let first = Endpoint::read(&cfg);
    assert_eq!(first, expected(b.agent()));

    agent::renew_token(&b.handle).unwrap();
    assert_ne!(Endpoint::read(&cfg), first);
    assert_eq!(Endpoint::read(&cfg), expected(b.agent()));

    agent::pause(&b.handle).unwrap();
    assert_eq!(Endpoint::read(&cfg), None);
    agent::init(&b.handle);
    assert_eq!(Endpoint::read(&cfg), expected(b.agent()));

    agent::set_enabled(&b.handle, false).unwrap();
    assert_eq!(Endpoint::read(&cfg), None);

    // Rest eines Absturzes: weg, sobald Weile mit ausgeschaltetem Zugang startet.
    first.unwrap().write(&cfg).unwrap();
    agent::init(&b.handle);
    assert_eq!(Endpoint::read(&cfg), None);

    // Port belegt: kein Server, also auch keine Datei.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    agent::set_port(&b.handle, taken.local_addr().unwrap().port()).unwrap();
    agent::set_enabled(&b.handle, true).unwrap();
    assert!(b.agent().error.is_some());
    assert_eq!(Endpoint::read(&cfg), None);

    agent::set_port(&b.handle, free_port()).unwrap();
    assert_eq!(Endpoint::read(&cfg), expected(b.agent()));
    agent::shutdown(&b.handle);
    assert_eq!(Endpoint::read(&cfg), None);
}

/// Geteilte Einstellungen gehen einzeln über eigene Befehle, die allgemeinen lehnen sie ab.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn shared_settings_have_their_own_commands() {
    use serde_json::json;
    let _one = mail::ONE_TEST.lock().await;
    let b = app(TestHooks::default());
    let library = Some(b.generation());
    let call = |cmd: &str, args: Value| b.invoke(cmd, args, library);
    let none = json!({"contextWindowHours": null, "myEmails": [], "unlinkedHidden": {}});
    assert_eq!(call("shared_settings", Value::Null).unwrap(), none);
    for (cmd, args) in [
        ("set_context_window", json!({"hours": 72})),
        (
            "set_my_email",
            json!({"address": " Ich@Example.org", "mine": true}),
        ),
        (
            "set_my_email",
            json!({"address": "alt@example.org", "mine": true}),
        ),
        (
            "set_my_email",
            json!({"address": "ALT@example.org", "mine": false}),
        ),
        (
            "hide_unlinked",
            json!({"documentId": "d1", "personId": "p1"}),
        ),
        (
            "hide_unlinked",
            json!({"documentId": "d1", "personId": "p2"}),
        ),
    ] {
        call(cmd, args.clone()).unwrap_or_else(|e| panic!("{cmd} {args}: {e}"));
        // Ein Fenster mit einer anderen Bibliothek schreibt nicht.
        let e = b.invoke(cmd, args, Some(b.generation() + 1)).unwrap_err();
        assert_eq!(e["kind"], "library_replaced", "{cmd}");
    }
    let all = json!({
        "contextWindowHours": 72,
        "myEmails": ["ich@example.org"],
        "unlinkedHidden": {"d1": ["p1", "p2"]},
    });
    assert_eq!(call("shared_settings", Value::Null).unwrap(), all);
    for key in weile_core::library::SHARED_SETTINGS {
        call("get_setting", json!({"key": key})).unwrap_err();
        call("set_setting", json!({"key": key, "value": []})).unwrap_err();
    }
    assert_eq!(call("shared_settings", Value::Null).unwrap(), all);
}

/// Eine geteilte Einstellung erfahren alle Fenster, ob sie hier geändert wurde oder vom anderen Gerät kam.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn changed_settings_reach_all_windows() {
    use serde_json::json;
    let _one = mail::ONE_TEST.lock().await;
    let b = app(TestHooks::default());
    let library = Some(b.generation());
    b.invoke_in("doc-a", "library_generation", json!({}), None)
        .unwrap();
    let heard = Arc::new(Mutex::new(Vec::new()));
    for label in ["main", "doc-a"] {
        let heard = heard.clone();
        let window = b.handle.get_webview_window(label).unwrap();
        window.listen(crate::SETTINGS_CHANGED, move |_| {
            heard.lock().unwrap().push(label);
        });
    }
    let told = || {
        let mut heard = std::mem::take(&mut *heard.lock().unwrap());
        heard.sort_unstable();
        heard
    };
    for (cmd, good, bad) in [
        (
            "set_context_window",
            json!({"hours": 72}),
            json!({"hours": -1}),
        ),
        (
            "set_my_email",
            json!({"address": "ich@example.org", "mine": true}),
            json!({"address": " ", "mine": true}),
        ),
        (
            "hide_unlinked",
            json!({"documentId": "d1", "personId": "p1"}),
            json!({"documentId": "", "personId": "p1"}),
        ),
        (
            "set_reminder_settings",
            json!({"enabled": null, "allDayTime": "07:30"}),
            json!({"enabled": null, "allDayTime": "25:00"}),
        ),
    ] {
        b.invoke(cmd, good, library).unwrap();
        assert_eq!(told(), ["doc-a", "main"], "{cmd}");
        // Was nicht gelang, meldet nichts.
        b.invoke(cmd, bad, library).unwrap_err();
        assert_eq!(told(), [""; 0], "{cmd}");
    }
    AppSink::new(&b.handle).emit(SyncEvent::Settings);
    assert_eq!(told(), ["doc-a", "main"]);
}

// ------------------------------------------------------------------------------ Mail-Eingang

/// Eine App mit eingerichtetem Mail-Eingang und was sie meldet. An der Adresse antwortet niemand: Ein Abruf
/// hinterlässt nur einen Fehler im Status.
struct Inbox {
    app: App,
    notices: Arc<Mutex<Vec<Value>>>,
    changed: Arc<std::sync::atomic::AtomicUsize>,
}

fn inbox(app: App) -> Inbox {
    mail::remember_passwords();
    let notices = Arc::new(Mutex::new(Vec::new()));
    let changed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (n, c) = (notices.clone(), changed.clone());
    app.handle.listen_any(super::super::EVENT_NOTICE, move |e| {
        let notice = serde_json::from_str(e.payload()).unwrap();
        n.lock().unwrap().push(notice);
    });
    app.handle.listen_any(mail::EVENT_CHANGED, move |_| {
        c.fetch_add(1, SeqCst);
    });
    Inbox {
        app,
        notices,
        changed,
    }
}

impl Inbox {
    fn call(&self, cmd: &str, args: Value) -> Value {
        self.try_call(cmd, args).unwrap()
    }

    fn info(&self) -> Value {
        self.call("mail_inbox_info", Value::Null)
    }

    fn save(&self, enabled: bool, turn_off: &[String]) -> Value {
        self.try_save("u", enabled, turn_off).unwrap()
    }

    /// Speichert das Konto `user` mit dem Absender `{user}@example.org`.
    fn try_save(&self, user: &str, enabled: bool, turn_off: &[String]) -> Result<Value, Value> {
        self.try_input(user, enabled, turn_off, Value::Null)
    }

    /// Wie `try_save`; `was_enabled`: was die Oberfläche zuletzt sah.
    fn try_input(
        &self,
        user: &str,
        enabled: bool,
        turn_off: &[String],
        was_enabled: Value,
    ) -> Result<Value, Value> {
        let config = serde_json::json!({
            "enabled": enabled, "host": "127.0.0.1", "port": free_port(),
            "username": user, "allowedSenders": [format!("{user}@example.org")],
        });
        let input = serde_json::json!({
            "config": config, "password": "geheim", "turnOff": turn_off, "wasEnabled": was_enabled,
        });
        self.try_call("mail_inbox_save", serde_json::json!({ "input": input }))
    }

    fn try_call(&self, cmd: &str, args: Value) -> Result<Value, Value> {
        let library = Some(self.app.generation());
        self.app.invoke(cmd, args, library)
    }

    /// Ab jetzt lassen sich die Einstellungen des Mail-Eingangs nicht mehr speichern.
    fn break_saving(&self) {
        let db = rusqlite::Connection::open(self.app.dir.0.join("lib").join("weile.db")).unwrap();
        db.execute_batch(
            "CREATE TRIGGER kaputt BEFORE UPDATE ON settings WHEN NEW.key = 'mailInbox' \
             BEGIN SELECT RAISE(ABORT, 'kaputt'); END",
        )
        .unwrap();
    }

    /// Von vorn: Danach zeigt der Status, ob wieder abgerufen wurde.
    fn forget_status(&self) {
        let store = self.app.store();
        weile_mail::config::save_status(&mut store.lock().unwrap(), &Default::default()).unwrap();
    }

    fn device(&self) -> String {
        self.app.store().lock().unwrap().device_id().to_string()
    }

    fn enabled(&self) -> bool {
        weile_mail::config::load(&self.app.store().lock().unwrap()).enabled
    }

    fn notices(&self) -> Vec<Value> {
        self.notices.lock().unwrap().clone()
    }

    /// Wie ein Abruf im Hintergrund.
    async fn check(&self) -> Result<(), CmdError> {
        ends(mail::check(&self.app.handle)).await
    }
}

fn fetches(s: &SharedStore, device: &str) -> Option<bool> {
    let all = s.lock().unwrap().mail_devices().unwrap();
    all.get(device).copied()
}

/// `a` holt den Abruf zu sich und schaltet ihn auf `off` aus.
fn take_over(a: &Rig, off: String) {
    let config = weile_mail::MailConfig {
        enabled: true,
        ..Default::default()
    };
    let mut s = a.store.lock().unwrap();
    weile_mail::config::save_shared(&mut s, &config, None, true, &[off], crate::now()).unwrap();
}

/// `b` ist `a` beigetreten und holt Mails ab, und `a` weiß es.
async fn both_paired() -> (Rig, Inbox) {
    let (a, b) = (rig(), inbox(app(TestHooks::default())));
    a.manager.enable().await.unwrap();
    join(&b.app, &a, || {}).await.unwrap();
    let info = b.save(true, &[]);
    assert_eq!(info["config"]["enabled"], true);
    wait("A weiß es", || {
        fetches(&a.store, &b.device()) == Some(true)
    })
    .await;
    // Der Abruf nach dem Speichern ist vorbei.
    wait("abgerufen", || !b.info()["status"]["checkedAt"].is_null()).await;
    (a, b)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn turned_off_elsewhere_stops_fetching() {
    let _one = mail::ONE_TEST.lock().await;
    let (a, b) = both_paired().await;
    let before = b.info();
    assert_eq!(before["others"], serde_json::json!([]));
    b.forget_status();
    let changed = b.changed.load(SeqCst);
    take_over(&a, b.device());
    wait("gemeldet", || !b.notices().is_empty()).await;
    let want = serde_json::json!({
        "kind": "mailTurnedOff", "object": null, "title": "", "device": a.manager.status().name,
    });
    assert_eq!(b.notices(), [want]);
    wait("Ansicht lädt neu", || b.changed.load(SeqCst) > changed).await;
    // Nur ausgeschaltet; alles andere ist noch da.
    let mut config = before["config"].clone();
    config["enabled"] = false.into();
    let info = b.info();
    assert_eq!(
        (&info["config"], &info["hasPassword"]),
        (&config, &true.into())
    );
    let other = serde_json::json!([{"deviceId": a.device(), "name": a.manager.status().name}]);
    assert_eq!(info["others"], other);
    // Wer erst jetzt zuhört, erfährt es auch, aber nur einer.
    let missed = || b.call("mail_inbox_turned_off", Value::Null);
    assert_eq!([missed(), missed()], [true, false]);
    // Kein Abruf mehr, und keine zweite Meldung.
    b.check().await.unwrap();
    b.call("mail_inbox_check", Value::Null);
    ends(mail::settings_arrived(b.app.handle.clone())).await;
    assert!(b.info()["status"]["checkedAt"].is_null());
    assert_eq!(b.notices().len(), 1);

    // Hier wieder eingeschaltet, und zwar nur hier.
    let info = b.save(true, &[a.device()]);
    assert_eq!(
        (&info["config"]["enabled"], &info["others"]),
        (&true.into(), &serde_json::json!([]))
    );
    wait("A holt nicht mehr ab", || {
        fetches(&a.store, &a.device()) == Some(false)
    })
    .await;
    wait("abgerufen", || !b.info()["status"]["checkedAt"].is_null()).await;
    assert!(b.enabled());
    assert_eq!(b.notices().len(), 1);

    // Noch einmal aus und hier wieder an, bevor jemand die Meldung geholt hat: Sie stimmt nicht mehr.
    wait("A weiß es", || {
        fetches(&a.store, &b.device()) == Some(true)
    })
    .await;
    take_over(&a, b.device());
    wait("gemeldet", || b.notices().len() == 2).await;
    b.save(true, &[]);
    assert_eq!(missed(), false);
}

/// Ob eine Meldung aussteht, passt immer zu dem, was gespeichert ist: Schon wer von der Änderung hört, findet
/// beides zusammen. Sonst träfe ein Speichern dazwischen und nähme die Meldung weg, oder sie käme zu spät dazu.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pending_notice_changes_together_with_the_inbox() {
    let _one = mail::ONE_TEST.lock().await;
    let (a, b) = both_paired().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (list, app, store) = (seen.clone(), b.app.handle.clone(), b.app.store());
    b.app.handle.listen_any(mail::EVENT_CHANGED, move |_| {
        let on = weile_mail::config::load(&store.lock().unwrap()).enabled;
        list.lock().unwrap().push((on, mail::notice_pending(&app)));
    });
    take_over(&a, b.device());
    wait("gemeldet", || !b.notices().is_empty()).await;
    assert_eq!(*seen.lock().unwrap(), [(false, true)]);
    // Wieder an, bevor jemand die Meldung geholt hat.
    b.save(true, &[]);
    assert_eq!(seen.lock().unwrap()[1], (true, false));
}

/// Der Abgleich reicht nur weiter, was kam: Ein laufender Abruf wird zu Ende geführt, erst dann wird
/// ausgeschaltet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_fetch_finishes_before_turning_off() {
    let _one = mail::ONE_TEST.lock().await;
    let (a, b) = both_paired().await;
    let running = ends(mail::run_alone()).await.unwrap();
    take_over(&a, b.device());
    wait("angekommen", || {
        fetches(&b.app.store(), &b.device()) == Some(false)
    })
    .await;
    // Der Abgleich läuft weiter, auch über dieses Ereignis hinaus.
    let id = a
        .store
        .lock()
        .unwrap()
        .create_topic(crate::now(), TZ, "neu")
        .unwrap()
        .id;
    let there = |s: SharedStore| s.lock().unwrap().get_document(&id).is_ok();
    wait("Notiz da", || there(b.app.store())).await;
    assert!(b.enabled());
    assert_eq!(b.notices(), [] as [Value; 0]);
    drop(running);
    wait("gemeldet", || !b.notices().is_empty()).await;
    assert!(!b.enabled());
}

/// Während eines Beitritts bleibt alles, wie es ist; der nächste Abruf holt es nach.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_turned_off_during_a_join() {
    let _one = mail::ONE_TEST.lock().await;
    let (a, b) = both_paired().await;
    let pause = tokio::task::spawn_blocking(mail::pause_blocking).await;
    let pause = pause.unwrap().unwrap();
    take_over(&a, b.device());
    wait("angekommen", || {
        fetches(&b.app.store(), &b.device()) == Some(false)
    })
    .await;
    ends(mail::settings_arrived(b.app.handle.clone())).await;
    assert_eq!(kind(b.check().await.unwrap_err()), Kind::Busy);
    assert!(b.enabled());
    assert_eq!(b.notices(), [] as [Value; 0]);
    drop(pause);
    b.check().await.unwrap();
    assert!(!b.enabled());
    assert_eq!(b.notices().len(), 1);
}

/// Das Ausschalten von dort ist schon da, aber noch nicht umgesetzt: Wer nur etwas anderes speichert, hebt es
/// nicht auf.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saving_does_not_undo_a_pending_turn_off() {
    let _one = mail::ONE_TEST.lock().await;
    let (a, b) = both_paired().await;
    let own = || fetches(&b.app.store(), &b.device());
    let running = ends(mail::run_alone()).await.unwrap();
    take_over(&a, b.device());
    wait("angekommen", || own() == Some(false)).await;
    assert!(b.enabled());
    let info = b.try_save("neu", true, &[]).unwrap();
    assert_eq!(
        (&info["config"]["enabled"], &info["config"]["username"]),
        (&false.into(), &"neu".into())
    );
    assert_eq!(
        info["config"]["allowedSenders"],
        serde_json::json!(["neu@example.org"])
    );
    assert_eq!(info["hasPassword"], true);
    assert_eq!(own(), Some(false));
    wait("gemeldet", || !b.notices().is_empty()).await;
    assert_eq!(b.notices()[0]["kind"], "mailTurnedOff");
    assert_eq!(b.notices()[0]["device"], a.manager.status().name);
    drop(running);
    b.check().await.unwrap();
    assert_eq!(b.notices().len(), 1);
    // Hier war er aus: Das ist ein neues Einschalten und gilt.
    assert_eq!(b.save(true, &[])["config"]["enabled"], true);
    assert_eq!(own(), Some(true));
    wait("abgerufen", || !b.info()["status"]["checkedAt"].is_null()).await;

    // Wer es dort ausschaltet, übernimmt; wer hier selbst ausschaltet, braucht keine Meldung.
    for (on, turn_off) in [(true, vec![a.device()]), (false, vec![])] {
        b.save(true, &[]);
        wait("A weiß es", || {
            fetches(&a.store, &b.device()) == Some(true)
        })
        .await;
        let running = ends(mail::run_alone()).await.unwrap();
        take_over(&a, b.device());
        wait("angekommen", || own() == Some(false)).await;
        assert!(b.enabled());
        assert_eq!(b.save(on, &turn_off)["config"]["enabled"], on);
        assert_eq!(own(), Some(on));
        drop(running);
        assert_eq!(b.notices().len(), 1);
    }
}

/// Zwischen dem Lesen der Oberfläche und dem Speichern hat ein anderes Gerät ausgeschaltet, und es ist schon
/// umgesetzt: Wer ihn für eingeschaltet hielt, schaltet ihn damit nicht wieder ein.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saving_with_an_old_view_does_not_switch_on_again() {
    let _one = mail::ONE_TEST.lock().await;
    let (a, b) = both_paired().await;
    let own = || fetches(&b.app.store(), &b.device());
    take_over(&a, b.device());
    wait("gemeldet", || !b.notices().is_empty()).await;
    assert!(!b.enabled());
    let save = |was: Value, off: &[String]| b.try_input("neu", true, off, was).unwrap();
    let info = save(true.into(), &[]);
    assert_eq!(
        (&info["config"]["enabled"], &info["config"]["username"]),
        (&false.into(), &"neu".into())
    );
    assert_eq!((own(), b.notices().len()), (Some(false), 1));
    // Neu eingeschaltet oder dort ausgeschaltet: Das gilt.
    for (was, off) in [(false, vec![]), (true, vec![a.device()])] {
        assert_eq!(save(was.into(), &off)["config"]["enabled"], true);
        assert_eq!(own(), Some(true));
        b.save(false, &[]);
    }
    assert_eq!(b.notices().len(), 1);
    // Dasselbe, bevor es umgesetzt ist: Dann gehört die Meldung dazu.
    b.save(true, &[]);
    wait("A weiß es", || {
        fetches(&a.store, &b.device()) == Some(true)
    })
    .await;
    let running = ends(mail::run_alone()).await.unwrap();
    take_over(&a, b.device());
    wait("angekommen", || own() == Some(false)).await;
    assert_eq!(save(true.into(), &[])["config"]["enabled"], false);
    drop(running);
    wait("gemeldet", || b.notices().len() == 2).await;
}

/// Erst speichern, dann das alte Passwort löschen: Scheitert das eine, bleibt das andere brauchbar.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_old_password_goes_only_after_saving() {
    let _one = mail::ONE_TEST.lock().await;
    let b = inbox(app(TestHooks::default()));
    // Zu diesem Konto lässt sich das Passwort nicht löschen.
    b.try_save(mail::UNDELETABLE, true, &[]).unwrap();
    let info = b.try_save("neu", true, &[]).unwrap();
    let error = info["oldPasswordError"].to_string();
    assert!(error.contains("klemmt"), "{error}");
    assert_eq!(
        (&info["config"]["username"], &info["hasPassword"]),
        (&"neu".into(), &true.into())
    );
    assert_eq!(info["config"]["enabled"], true);

    b.try_save(mail::UNDELETABLE, true, &[]).unwrap();
    let info = b.call("mail_inbox_remove", Value::Null);
    let error = info["oldPasswordError"].to_string();
    assert!(error.contains("klemmt"), "{error}");
    assert_eq!(info["config"]["host"], "");
    assert_eq!(b.info().get("oldPasswordError"), None);

    // Nur die Schreibweise geändert: Hier sind das zwei Einträge, der alte wird gelöscht. Windows kennt nur einen.
    let service = format!("{}.mail-inbox", b.app.handle.config().identifier);
    let there = |user| {
        let entry = keyring::Entry::new(&service, &format!("{user}@localhost:7")).unwrap();
        entry.get_password().is_ok()
    };
    for user in ["Neu", "neu"] {
        let config = serde_json::json!({
            "enabled": false, "host": "localhost", "port": 7, "username": user, "allowedSenders": [],
        });
        let input = serde_json::json!({"config": config, "password": "geheim"});
        let info = b.call("mail_inbox_save", serde_json::json!({ "input": input }));
        assert_eq!(info["hasPassword"], true);
        assert!(there(user));
    }
    assert_eq!(there("Neu"), cfg!(windows));

    // Das Speichern scheitert: Das bisherige Konto geht weiter.
    b.save(true, &[]);
    b.break_saving();
    let error = b.try_save("neu", true, &[]).unwrap_err();
    assert!(error.to_string().contains("kaputt"), "{error}");
    b.try_call("mail_inbox_remove", Value::Null).unwrap_err();
    let info = b.info();
    assert_eq!(
        (&info["config"]["username"], &info["hasPassword"]),
        (&"u".into(), &true.into())
    );
}

/// „Jetzt abrufen“: Was vor dem Abruf scheitert, steht in keinem Status und kommt als Fehler zurück.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn checking_reports_what_stops_it_before_the_fetch() {
    let _one = mail::ONE_TEST.lock().await;
    let (a, b) = both_paired().await;
    // Der Fehler des Abrufs selbst steht im Status.
    let info = b.call("mail_inbox_check", Value::Null);
    assert_ne!(info["status"]["error"], "");
    let running = ends(mail::run_alone()).await.unwrap();
    take_over(&a, b.device());
    wait("angekommen", || {
        fetches(&b.app.store(), &b.device()) == Some(false)
    })
    .await;
    b.break_saving();
    drop(running);
    let error = b.try_call("mail_inbox_check", Value::Null).unwrap_err();
    assert!(error.to_string().contains("kaputt"), "{error}");
}

/// Der eigene Eintrag folgt jedem Speichern und dem Entfernen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saving_and_removing_keep_the_own_entry() {
    let _one = mail::ONE_TEST.lock().await;
    let b = inbox(app(TestHooks::default()));
    let own = || fetches(&b.app.store(), &b.device());
    assert_eq!(own(), None);
    b.save(true, &["unbekannt".into()]);
    assert_eq!(own(), Some(true));
    b.save(false, &[]);
    assert_eq!((own(), b.enabled()), (Some(false), false));
    b.save(true, &[]);
    assert_eq!(own(), Some(true));
    let info = b.call("mail_inbox_remove", Value::Null);
    assert_eq!(
        (&info["config"]["host"], &info["hasPassword"]),
        (&"".into(), &false.into())
    );
    assert_eq!(own(), Some(false));
    assert_eq!(
        b.app.store().lock().unwrap().mail_devices().unwrap().len(),
        1
    );
}

/// Ohne Abgleich: Nichts wird festgehalten, nichts von selbst ausgeschaltet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_sync_it_fetches_as_before() {
    let _one = mail::ONE_TEST.lock().await;
    let b = inbox(app_with(Env::NoSync, local()));
    let own = || fetches(&b.app.store(), &b.device());
    b.save(true, &[]);
    assert_eq!((own(), b.enabled()), (None, true));
    // Auch mit Resten aus einer Bibliothek, die einmal gekoppelt war.
    {
        let store = b.app.store();
        let mut s = store.lock().unwrap();
        s.save_mail_inbox(&[], Some(false), &[], crate::now())
            .unwrap();
        s.set_shared_setting("mailInbox:weg", &true.into(), crate::now())
            .unwrap();
        s.add_sync_peer(&SyncPeer {
            device_id: "weg".into(),
            name: "Laptop".into(),
            fingerprint: "f".repeat(64),
            address: String::new(),
            acked: Default::default(),
            last_seen: None,
            last_sync: None,
            last_error: String::new(),
            app_version: String::new(),
            schema_version: 19,
            paired_at: 1,
            last_check: None,
        })
        .unwrap();
    }
    b.forget_status();
    b.check().await.unwrap_err();
    let info = b.info();
    assert!(!info["status"]["checkedAt"].is_null());
    assert_eq!(
        (&info["config"]["enabled"], &info["others"]),
        (&true.into(), &serde_json::json!([]))
    );
    b.call("mail_inbox_remove", Value::Null);
    assert_eq!(own(), Some(false));
    assert_eq!(b.notices(), [] as [Value; 0]);
}
