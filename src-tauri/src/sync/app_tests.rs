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
