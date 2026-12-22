//! Beitreten per Schnappschuss über 127.0.0.1 (Sync-Etappe 3a, Aufgabe 11).

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use tokio::sync::mpsc;
use weile_core::Store;
use weile_sync::{
    join, join_with, Cancel, Identity, JoinError, JoinOptions, JoinOutcome, JoinPhase,
    PairingRequest, RejectCode, Running, SyncError, TestHooks,
};

/// Beantwortet die Kopplungsanfragen des Beitretenden mit `ok`.
fn confirmer(ok: bool) -> mpsc::Sender<PairingRequest> {
    let (tx, mut rx) = mpsc::channel::<PairingRequest>(1);
    tokio::spawn(async move {
        while let Some(r) = rx.recv().await {
            r.confirm(ok);
        }
    });
    tx
}

/// Der ursprüngliche Fehler eines gescheiterten Beitritts.
fn failure(r: &Result<JoinOutcome, JoinError>) -> Option<&SyncError> {
    r.as_ref().err().map(|e| &e.error)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_takes_over_library() {
    let d = tmp("join");
    let t = now_ms() - 30 * MIN;
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    let a_notes: Vec<String> = (0..50)
        .map(|i| note(&mut sa, &format!("A {i}"), t + i * 10))
        .collect();
    let hashes: Vec<String> = (0..3)
        .map(|i| {
            attach(
                &mut sa,
                &format!("Datei{i}.bin"),
                &bytes(300_000 + i, i as u64),
                t,
            )
        })
        .collect();
    person(&mut sa, "Anna", t);
    person(&mut sa, "Bert", t);
    let library_a = sa.library_id().unwrap();
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    a.allow();

    let mut sb = open_lib(&d.0, "dev-b");
    sb.ensure_library_id().unwrap();
    let b_notes: Vec<String> = (0..3)
        .map(|i| note(&mut sb, &format!("B {i}"), t + i * 10))
        .collect();
    sb.set_setting("language", &serde_json::json!("en"))
        .unwrap();
    let store_b = Arc::new(Mutex::new(sb));
    // Solange die bisherige Bibliothek offen ist, gibt es ihr WAL; SQLite löscht es erst, wenn
    // die letzte Verbindung schließt.
    let wal = d.0.join("dev-b/weile.db-wal");
    assert!(wal.exists());
    let wal_at_replace = Arc::new(Mutex::new(None));
    let seen = wal_at_replace.clone();
    // Die Zwischendateien sind als benutzt gemeldet: Startet jetzt ein Knoten, lässt er sie liegen.
    let files = ["weile.db.sync-part", "weile.db.join.tmp"].map(|f| d.0.join("dev-b").join(f));
    let (part, in_use) = (files[0].clone(), files.clone());
    let hooks = TestHooks {
        before_replace: Some(Arc::new(move || {
            *seen.lock().unwrap() = Some(wal.exists());
            let busy = weile_core::in_use::busy();
            if !part.is_file() || !in_use.iter().all(|f| busy.contains(f)) {
                return Err("Zwischendateien nicht gemeldet".into());
            }
            Ok(())
        })),
        ..Default::default()
    };
    let config_b = config(&d.0, store_b.clone(), "dev-b", hooks);

    let outcome = join(
        &config_b,
        &d.0.join("cfg-b"),
        a.run.addr,
        &confirmer(true),
        None,
    )
    .await
    .unwrap();
    for f in &files {
        assert!(!f.exists() && !weile_core::in_use::busy().contains(f));
    }
    assert_eq!(
        *wal_at_replace.lock().unwrap(),
        Some(false),
        "bisherige Bibliothek vor dem Ersetzen geschlossen"
    );
    // `config.store` enthält jetzt die neue Bibliothek.
    {
        let s = store_b.lock().unwrap();
        assert_eq!(s.library_id().unwrap(), library_a);
        assert_eq!(s.sync_digest().unwrap().root, a.root());
        // Neue Gerätekennung (R23), auch in `device.json`.
        assert_eq!(s.device_id(), outcome.device_id);
        assert!(s.get_document(&b_notes[0]).is_err());
    }
    assert_ne!(outcome.device_id, "dev-b");
    assert_eq!(outcome.report.device_id, outcome.device_id);
    drop(config_b);
    drop(store_b);
    // Nach dem Neustart der App behält sie Kennung und Kopplung, auch ohne eigene Änderung.
    let (dir, bk) = (d.0.join("dev-b"), d.0.join("backups"));
    let restart = || {
        weile_core::sync::device::open_library_store(&dir, &bk, &d.0.join("cfg-b"), now_ms())
            .unwrap()
            .0
    };
    assert_eq!(restart().device_id(), outcome.device_id);
    assert_eq!(restart().sync_peers().unwrap().len(), 1);
    // Auch frisch geöffnet ist alles da (die alte Verbindung hat nichts mehr angerührt).
    let b = open_lib(&d.0, "dev-b");

    assert_eq!(b.library_id().unwrap(), library_a);
    assert_eq!(b.sync_digest().unwrap().root, a.root());
    for id in &a_notes {
        assert!(b.get_document(id).is_ok());
    }
    for id in &b_notes {
        assert!(b.get_document(id).is_err(), "B-Notiz nur in der Sicherung");
    }
    assert_eq!(
        b.get_setting("language").unwrap(),
        Some(serde_json::json!("en"))
    );
    for h in &hashes {
        let got = att_bytes(&b, h).expect("Anhang vorhanden");
        assert_eq!(&sha256_hex(&got), h);
    }
    assert!(b.missing_attachments().unwrap().is_empty());

    // Sicherung „vor-sync“ mit den bisherigen Notizen von B.
    assert_eq!(outcome.report.previous_documents, 3);
    let backup = d.0.join("backups").join(&outcome.report.backup_file);
    let old = Store::open(&backup).unwrap();
    for id in &b_notes {
        assert!(old.get_document(id).is_ok());
    }
    drop(old);

    // Gegenseitig gekoppelt: B kennt A in der neuen Bibliothek, A kennt B.
    assert_eq!(outcome.peer.device_id, "dev-a");
    let peers = b.sync_peers().unwrap();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].device_id, "dev-a");
    assert_eq!(peers[0].fingerprint, outcome.peer.fingerprint);
    assert!(a.peer(&outcome.device_id).is_some());
    // Keine Reste neben der Datenbank.
    assert!(!d.0.join("dev-b/weile.db.sync-part").exists());
    let leftovers: Vec<_> = std::fs::read_dir(&a.db_dir)
        .map(|r| r.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(
        leftovers
            .iter()
            .all(|n| !n.to_string_lossy().contains("snapshot")),
        "{leftovers:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_refused_when_declined() {
    for (a_ok, b_ok) in [(false, true), (true, false)] {
        let d = tmp("join");
        let t = now_ms() - 30 * MIN;
        let mut sa = open_lib(&d.0, "dev-a");
        sa.ensure_library_id().unwrap();
        note(&mut sa, "A", t);
        let a = launch(&d.0, sa, "dev-a", TestHooks::default(), a_ok).await;
        a.allow();

        let mut sb = open_lib(&d.0, "dev-b");
        let library_b = sb.ensure_library_id().unwrap();
        let id_b = note(&mut sb, "B", t);
        let store_b = Arc::new(Mutex::new(sb));
        let config_b = config(&d.0, store_b.clone(), "dev-b", TestHooks::default());

        let r = tokio::time::timeout(
            Duration::from_secs(20),
            join(
                &config_b,
                &d.0.join("cfg-b"),
                a.run.addr,
                &confirmer(b_ok),
                None,
            ),
        )
        .await
        .expect("kein Hängen");
        assert!(
            matches!(failure(&r), Some(SyncError::Rejected { .. })),
            "{:?}",
            r.err()
        );
        drop(config_b);
        drop(store_b);

        let b = open_lib(&d.0, "dev-b");
        assert_eq!(b.library_id().unwrap(), Some(library_b));
        assert!(b.get_document(&id_b).is_ok());
        assert!(b.sync_peers().unwrap().is_empty());
        assert!(a.peer("dev-b").is_none());
        assert!(!d.0.join("dev-b/weile.db.sync-part").exists());
        assert!(
            !d.0.join("backups").exists(),
            "keine Sicherung ohne Beitritt"
        );
    }
}

/// B mit eigener Bibliothek und einer Notiz; A mit einer Notiz.
async fn two(d: &Dir) -> (Node, Arc<Mutex<Store>>, String, Option<String>) {
    let t = now_ms() - 30 * MIN;
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    note(&mut sa, "A", t);
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    a.allow();
    let mut sb = open_lib(&d.0, "dev-b");
    let library_b = sb.ensure_library_id().unwrap();
    let id_b = note(&mut sb, "B", t);
    (a, Arc::new(Mutex::new(sb)), id_b, Some(library_b))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_replace_restores_old_library() {
    let d = tmp("join");
    let (a, store_b, id_b, library_b) = two(&d).await;
    let hooks = TestHooks {
        before_replace: Some(Arc::new(|| Err("Testhaken: Ersetzen scheitert".into()))),
        ..Default::default()
    };
    let config_b = config(&d.0, store_b.clone(), "dev-b", hooks);
    let r = join(
        &config_b,
        &d.0.join("cfg-b"),
        a.run.addr,
        &confirmer(true),
        None,
    )
    .await;
    assert!(
        matches!(failure(&r), Some(SyncError::Io(_))),
        "{:?}",
        r.err()
    );

    // Die bisherige Bibliothek steht wieder in `config.store` und ist benutzbar.
    {
        let mut s = store_b.lock().unwrap();
        assert_eq!(s.library_id().unwrap(), library_b);
        assert!(s.get_document(&id_b).is_ok());
        assert_eq!(s.device_id(), "dev-b");
        note(&mut s, "danach", now_ms());
        assert!(
            s.sync_peers().unwrap().is_empty(),
            "Kopplung zurückgenommen"
        );
    }
    // `device.json` passt zur Bibliothek im Mutex (Testkennungen sind keine UUIDs, darum roh).
    let file = std::fs::read_to_string(d.0.join("cfg-b/device.json")).unwrap();
    let file: serde_json::Value = serde_json::from_str(&file).unwrap();
    assert_eq!(file["deviceId"], "dev-b", "{file}");
    assert!(!d.0.join("dev-b/weile.db.sync-part").exists());
    let e = r.unwrap_err();
    assert!(e.key_given_up);
    assert_eq!((e.still_paired, e.replaced), (None, false));
    assert!(a.store.lock().unwrap().sync_peers().unwrap().is_empty());

    // Der Schlüssel ist verbraucht; mit einem neuen klappt der Beitritt.
    let cfg = d.0.join("cfg-b");
    let again = |key: Vec<u8>| {
        let mut c = config(&d.0, store_b.clone(), "dev-b", TestHooks::default());
        c.identity = Identity::from_pkcs8(&key).unwrap();
        c
    };
    a.allow();
    let old = again(config_b.identity.to_pkcs8().to_vec());
    let e = join(&old, &cfg, a.run.addr, &confirmer(true), None)
        .await
        .unwrap_err();
    let removed = Some(RejectCode::Removed);
    assert!(
        matches!(&e.error, SyncError::Rejected { code, .. } if *code == removed),
        "{e}"
    );
    assert!(!e.key_given_up, "nicht gekoppelt");
    let fresh = again(Identity::generate().unwrap().to_pkcs8().to_vec());
    join(&fresh, &cfg, a.run.addr, &confirmer(true), None)
        .await
        .unwrap();
    assert_eq!(
        store_b.lock().unwrap().sync_digest().unwrap().root,
        a.root()
    );
}

/// Ist A nach der Kopplung weg, bleibt der ursprüngliche Fehler; der Aufrufer erfährt, dass der
/// Schlüssel trotzdem verbraucht und wo das Gerät noch eingetragen ist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_join_names_unreachable_device() {
    let d = tmp("join");
    let (a, store_b, _id_b, _library_b) = two(&d).await;
    let Node { store, run, .. } = a;
    let addr = run.addr;
    let (tell, told) = std::sync::mpsc::channel::<()>();
    let (gone_tx, gone) = std::sync::mpsc::channel::<()>();
    let gone = Mutex::new(gone);
    let tell = Mutex::new(tell);
    let stopper = tokio::spawn(async move {
        tokio::task::spawn_blocking(move || told.recv().unwrap())
            .await
            .unwrap();
        run.stop().await;
        gone_tx.send(()).unwrap();
    });
    let hooks = TestHooks {
        before_replace: Some(Arc::new(move || {
            tell.lock().unwrap().send(()).unwrap();
            gone.lock().unwrap().recv().unwrap();
            Err("Testhaken: Ersetzen scheitert".into())
        })),
        ..Default::default()
    };
    let config_b = config(&d.0, store_b.clone(), "dev-b", hooks);
    let e = join(&config_b, &d.0.join("cfg-b"), addr, &confirmer(true), None)
        .await
        .unwrap_err();
    stopper.await.unwrap();
    assert!(e.error.to_string().contains("Testhaken"), "{e}");
    assert!(e.key_given_up);
    assert_eq!(e.still_paired.as_deref(), Some("dev-a"));
    assert_eq!(store.lock().unwrap().sync_peers().unwrap().len(), 1);
    assert!(store_b.lock().unwrap().sync_peers().unwrap().is_empty());
}

/// N2: Lässt sich die neue Gerätekennung nicht speichern, wird nichts ersetzt; nie die neue
/// Bibliothek mit der alten Kennung.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unwritable_device_file_keeps_old_library() {
    let d = tmp("join");
    let (a, store_b, id_b, library_b) = two(&d).await;
    let cfg = d.0.join("cfg-b");
    std::fs::write(&cfg, b"kein Ordner").unwrap();
    let config_b = config(&d.0, store_b.clone(), "dev-b", TestHooks::default());
    let r = join(&config_b, &cfg, a.run.addr, &confirmer(true), None).await;
    assert!(r.is_err());
    let mut s = store_b.lock().unwrap();
    assert_eq!(s.library_id().unwrap(), library_b);
    assert!(s.get_document(&id_b).is_ok());
    assert_eq!(s.device_id(), "dev-b");
    note(&mut s, "danach", now_ms());
    assert!(!d.0.join("dev-b/weile.db.sync-part").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn oversized_snapshot_rejected() {
    let d = tmp("join");
    let (a, store_b, id_b, library_b) = two(&d).await;
    let hooks = TestHooks {
        max_snapshot: Some(4096),
        ..Default::default()
    };
    let config_b = config(&d.0, store_b.clone(), "dev-b", hooks);
    let r = join(
        &config_b,
        &d.0.join("cfg-b"),
        a.run.addr,
        &confirmer(true),
        None,
    )
    .await;
    assert!(
        matches!(failure(&r), Some(SyncError::Protocol(_))),
        "{:?}",
        r.err()
    );
    let s = store_b.lock().unwrap();
    assert_eq!(s.library_id().unwrap(), library_b);
    assert!(s.get_document(&id_b).is_ok());
    assert!(!d.0.join("dev-b/weile.db.sync-part").exists());
    assert!(!d.0.join("backups").exists());
}

/// Wird der Beitretende entfernt, während seine Sitzung zwischen Begrüßung und Schnappschuss
/// wartet, bekommt er keinen Schnappschuss; A liefert danach weiter an andere.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removed_during_hello_gets_no_snapshot() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let d = tmp("join");
    let t = now_ms() - 30 * MIN;
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    note(&mut sa, "A", t);
    let hold = Arc::new(AtomicBool::new(true));
    let hooks = TestHooks {
        hold_before_snapshot: Some(hold.clone()),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks.clone(), true).await;
    a.allow();
    let mut sb = open_lib(&d.0, "dev-b");
    let library_b = sb.ensure_library_id().unwrap();
    let id_b = note(&mut sb, "B", t);
    let store_b = Arc::new(Mutex::new(sb));
    let config_b = config(&d.0, store_b.clone(), "dev-b", TestHooks::default());
    let addr = a.run.addr;
    let cfg = d.0.join("cfg-b");
    let joining =
        tokio::spawn(async move { join(&config_b, &cfg, addr, &confirmer(true), None).await });
    wait_until(
        Duration::from_secs(10),
        "A hält vor dem Schnappschuss",
        || hooks.stats.held_before_snapshot.load(Ordering::SeqCst) >= 1,
    )
    .await;
    // Die Kopplung steht schon; jetzt entfernt A den Beitretenden.
    // B koppelt unter seiner neuen Kennung (R23).
    let joiner = a.store.lock().unwrap().sync_peers().unwrap()[0]
        .device_id
        .clone();
    a.run.remove_peer(&joiner).unwrap();
    hold.store(false, Ordering::SeqCst);
    let r = tokio::time::timeout(Duration::from_secs(20), joining)
        .await
        .expect("kein Hängen")
        .unwrap();
    assert!(
        matches!(failure(&r), Some(SyncError::Rejected { .. })),
        "{:?}",
        r.err()
    );
    assert_eq!(hooks.stats.snapshot_chunks.load(Ordering::SeqCst), 0);
    {
        let s = store_b.lock().unwrap();
        assert_eq!(s.library_id().unwrap(), Some(library_b));
        assert!(s.get_document(&id_b).is_ok());
    }
    assert!(!d.0.join("dev-b/weile.db.sync-part").exists());

    // Der Platz für Schnappschüsse ist frei: C tritt bei.
    a.allow();
    let sc = open_lib(&d.0, "dev-c");
    let store_c = Arc::new(Mutex::new(sc));
    let config_c = config(&d.0, store_c.clone(), "dev-c", TestHooks::default());
    tokio::time::timeout(
        Duration::from_secs(20),
        join(
            &config_c,
            &d.0.join("cfg-c"),
            a.run.addr,
            &confirmer(true),
            None,
        ),
    )
    .await
    .expect("kein Hängen")
    .unwrap();
    assert_eq!(
        store_c.lock().unwrap().sync_digest().unwrap().root,
        a.root()
    );
}

/// Wird der Beitretende während der Übertragung entfernt, bricht A sie ab.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn removed_during_transfer_aborts_snapshot() {
    use std::sync::atomic::Ordering;
    let d = tmp("join");
    let t = now_ms() - 30 * MIN;
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    // Gut 3 MiB Datenbank: mehrere Stücke.
    for i in 0..3 {
        let text: String = bytes(1_100_000, i)
            .iter()
            .map(|b| char::from(b'a' + b % 26))
            .collect();
        note(&mut sa, &text, t + i as i64);
    }
    let hooks = TestHooks {
        chunk_delay_ms: Some(400),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks.clone(), true).await;
    a.allow();
    let mut sb = open_lib(&d.0, "dev-b");
    let library_b = sb.ensure_library_id().unwrap();
    let store_b = Arc::new(Mutex::new(sb));
    let config_b = config(&d.0, store_b.clone(), "dev-b", TestHooks::default());
    let addr = a.run.addr;
    let cfg = d.0.join("cfg-b");
    let joining =
        tokio::spawn(async move { join(&config_b, &cfg, addr, &confirmer(true), None).await });
    wait_until(Duration::from_secs(20), "erstes Stück gesendet", || {
        hooks.stats.snapshot_chunks.load(Ordering::SeqCst) >= 1
    })
    .await;
    // B koppelt unter seiner neuen Kennung (R23).
    let joiner = a.store.lock().unwrap().sync_peers().unwrap()[0]
        .device_id
        .clone();
    a.run.remove_peer(&joiner).unwrap();
    let r = tokio::time::timeout(Duration::from_secs(20), joining)
        .await
        .expect("kein Hängen")
        .unwrap();
    assert!(r.is_err(), "Beitritt trotz Entfernen");
    assert!(hooks.stats.snapshot_chunks.load(Ordering::SeqCst) < 3);
    assert_eq!(
        store_b.lock().unwrap().library_id().unwrap(),
        Some(library_b)
    );
    assert!(!d.0.join("dev-b/weile.db.sync-part").exists());
}

/// Wird `join` während des Ersetzens fallen gelassen (Abbruch-Knopf, Zeitgrenze), läuft der
/// Abschnitt zu Ende: Im Mutex steht danach eine Bibliothek aus der Datei, kein Platzhalter.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelled_join_leaves_file_backed_store() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let d = tmp("join");
    let (a, store_b, _id_b, _library_b) = two(&d).await;
    let entered = Arc::new(AtomicBool::new(false));
    let seen = entered.clone();
    let hooks = TestHooks {
        before_replace: Some(Arc::new(move || {
            seen.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(800));
            Ok(())
        })),
        ..Default::default()
    };
    let config_b = config(&d.0, store_b.clone(), "dev-b", hooks);
    let cfg = d.0.join("cfg-b");
    let addr = a.run.addr;
    let joining =
        tokio::spawn(async move { join(&config_b, &cfg, addr, &confirmer(true), None).await });
    wait_until(Duration::from_secs(20), "Ersetzen begonnen", || {
        entered.load(Ordering::SeqCst)
    })
    .await;
    joining.abort();
    assert!(joining.await.unwrap_err().is_cancelled());
    // Der Abschnitt läuft weiter und setzt die neue Bibliothek ein (die Sperre hält er so lange).
    let id = {
        let mut s = store_b.lock().unwrap();
        assert_eq!(s.sync_digest().unwrap().root, a.root());
        note(&mut s, "nach dem Abbruch", now_ms())
    };
    // Aus der Datei gelesen: Die Notiz ist wirklich dort.
    let fresh = Store::open(&d.0.join("dev-b/weile.db")).unwrap();
    assert!(fresh.get_document(&id).is_ok());
    assert!(!d.0.join("dev-b/weile.db.sync-part").exists());
}

/// Lässt sich nach gescheitertem Ersetzen auch die bisherige Bibliothek nicht öffnen, bleibt ein
/// schreibgeschützter Platzhalter, und der Fehler sagt „nicht verfügbar“.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn failed_reopen_reports_unavailable() {
    let d = tmp("join");
    let (a, store_b, _id_b, _library_b) = two(&d).await;
    let db = d.0.join("dev-b/weile.db");
    let hooks = TestHooks {
        before_replace: Some(Arc::new(move || {
            std::fs::write(&db, b"kaputt").unwrap();
            Err("Testhaken: Ersetzen scheitert".into())
        })),
        ..Default::default()
    };
    let config_b = config(&d.0, store_b.clone(), "dev-b", hooks);
    let r = join(
        &config_b,
        &d.0.join("cfg-b"),
        a.run.addr,
        &confirmer(true),
        None,
    )
    .await;
    let Some(SyncError::Unavailable(text)) = failure(&r) else {
        panic!("{:?}", r.err())
    };
    assert!(text.contains("Testhaken"), "{text}");
    let mut s = store_b.lock().unwrap();
    assert!(
        s.create_document(now_ms(), TZ, None).is_err(),
        "Platzhalter beschreibbar"
    );
}

/// Scheitert der Beitritt erst nach dem Ersetzen, sagt der Fehler, dass jetzt As Bibliothek da ist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn error_after_replace_says_so() {
    let d = tmp("join");
    let (a, store_b, id_b, _library_b) = two(&d).await;
    let hooks = TestHooks {
        after_replace: Some(Arc::new(|| Err("Testhaken: danach".into()))),
        ..Default::default()
    };
    let config_b = config(&d.0, store_b.clone(), "dev-b", hooks);
    let e = join(
        &config_b,
        &d.0.join("cfg-b"),
        a.run.addr,
        &confirmer(true),
        None,
    )
    .await
    .unwrap_err();
    assert!(e.error.to_string().contains("danach"), "{e}");
    assert!(e.key_given_up && e.replaced);
    assert_eq!(e.still_paired, None);
    let s = store_b.lock().unwrap();
    assert_eq!(
        s.library_id().unwrap(),
        a.store.lock().unwrap().library_id().unwrap()
    );
    assert!(s.get_document(&id_b).is_err());
    assert!(s.sync_peers().unwrap().is_empty());
}

/// Fortschritt eines Beitritts: Phasen in fester Reihenfolge, der Schnappschuss vollständig.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn join_reports_progress() {
    let d = tmp("join-progress");
    let t = now_ms() - 30 * MIN;
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    // Gut 2 MiB Datenbank: mehrere Stücke.
    for i in 0..2 {
        let text: String = bytes(1_100_000, i)
            .iter()
            .map(|b| char::from(b'a' + b % 26))
            .collect();
        note(&mut sa, &text, t + i as i64);
    }
    for i in 0..3 {
        attach(&mut sa, &format!("{i}.bin"), &bytes(MIB, 10 + i), t);
    }
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    a.allow();
    let store_b = Arc::new(Mutex::new(open_lib(&d.0, "dev-b")));
    let phases: Arc<Mutex<Vec<JoinPhase>>> = Arc::default();
    let hooks = TestHooks {
        join_phases: Some(phases.clone()),
        ..Default::default()
    };
    let config_b = config(&d.0, store_b, "dev-b", hooks);
    let (tx, rx) = tokio::sync::watch::channel(JoinPhase::WaitingForCode);
    let cfg = d.0.join("cfg-b");
    join(&config_b, &cfg, a.run.addr, &confirmer(true), Some(&tx))
        .await
        .unwrap();

    // `watch` behält nur den letzten Wert; der Haken hat alle.
    let mut seen = phases.lock().unwrap().clone();
    seen.dedup();
    assert_eq!(Some(&*rx.borrow()), seen.last());
    let rank = |p: &JoinPhase| match p {
        JoinPhase::WaitingForCode => 0,
        JoinPhase::Snapshot { .. } => 1,
        JoinPhase::Replacing => 2,
        JoinPhase::Attachments { .. } => 3,
    };
    let mut order: Vec<i32> = seen.iter().map(rank).collect();
    assert!(order.is_sorted(), "{seen:?}");
    order.dedup();
    assert_eq!(order, [0, 1, 2, 3], "{seen:?}");
    let snapshot: Vec<(u64, u64)> = seen
        .iter()
        .filter_map(|p| match p {
            JoinPhase::Snapshot { done, total } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    assert_eq!(snapshot[0], (0, 0), "noch nichts da, Größe unbekannt");
    assert!(snapshot.len() > 3 && snapshot.is_sorted(), "{snapshot:?}");
    let (done, total) = snapshot[snapshot.len() - 1];
    assert!(done == total && total > 2 * MIB as u64, "{snapshot:?}");
    let left: Vec<usize> = seen
        .iter()
        .filter_map(|p| match p {
            JoinPhase::Attachments { left, .. } => Some(*left),
            _ => None,
        })
        .collect();
    let files: Vec<(u64, u64)> = seen
        .iter()
        .filter_map(|p| match p {
            JoinPhase::Attachments { done, total, .. } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    let all = files[0].1;
    assert!(files[0].0 == 0 && all > 0, "{files:?}");
    assert!(files.is_sorted() && files.iter().all(|f| f.1 == all));
    assert_eq!(files.last(), Some(&(all, all)), "{files:?}");
    assert_eq!((left[0], left[left.len() - 1]), (3, 0), "{left:?}");
    assert!(left.is_sorted_by(|a, b| a >= b), "{left:?}");
}

/// Ein neuer Versuch mit derselben `Config` meldet auch die erste Phase wieder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn retry_reports_the_first_phase_again() {
    let d = tmp("join-again");
    let store = Arc::new(Mutex::new(open_lib(&d.0, "dev-b")));
    let config = config(&d.0, store, "dev-b", TestHooks::default());
    // Niemand da: Beide Versuche enden in der ersten Phase.
    let nobody = {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap()
    };
    for _ in 0..2 {
        let (tx, rx) = tokio::sync::watch::channel(JoinPhase::Replacing);
        let cfg = d.0.join("cfg-b");
        join(&config, &cfg, nobody, &confirmer(true), Some(&tx))
            .await
            .unwrap_err();
        assert_eq!(*rx.borrow(), JoinPhase::WaitingForCode);
    }
}

/// A ohne automatische Antwort: Knoten, Bibliothek, Schlüssel und die ankommenden Anfragen.
async fn undecided(
    d: &Dir,
    hooks: TestHooks,
) -> (
    Running,
    Arc<Mutex<Store>>,
    String,
    mpsc::Receiver<PairingRequest>,
) {
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    note(&mut sa, "A", now_ms() - MIN);
    let store = Arc::new(Mutex::new(sa));
    let config = config(&d.0, store.clone(), "dev-a", hooks);
    let fingerprint = config.identity.fingerprint();
    let run = weile_sync::start(config).await.unwrap();
    run.allow_pairing(Some(Duration::from_secs(60)));
    let requests = run.pairing_requests();
    (run, store, fingerprint, requests)
}

/// B, schon früher unter anderem Schlüssel mit A gekoppelt. Die Prüfung sagt, ob alles ist wie vorher.
fn paired_before(d: &Dir, fingerprint: &str) -> (Arc<Mutex<Store>>, impl Fn(&Store)) {
    let mut s = open_lib(&d.0, "dev-b");
    let library = s.ensure_library_id().unwrap();
    let id = note(&mut s, "B", now_ms() - MIN);
    s.add_sync_peer(&weile_core::SyncPeer {
        device_id: "dev-a".into(),
        name: "alt".into(),
        fingerprint: fingerprint.into(),
        address: "192.0.2.1:1".into(),
        acked: Default::default(),
        last_seen: Some(7),
        last_sync: Some(6),
        last_error: String::new(),
        app_version: "0.2.0".into(),
        schema_version: 18,
        paired_at: 1,
        last_check: None,
    })
    .unwrap();
    let peers = s.sync_peers().unwrap();
    let unchanged = move |s: &Store| {
        assert_eq!(s.library_id().unwrap().as_ref(), Some(&library));
        assert_eq!(s.device_id(), "dev-b");
        assert!(s.get_document(&id).is_ok());
        assert_eq!(s.sync_peers().unwrap(), peers);
    };
    (Arc::new(Mutex::new(s)), unchanged)
}

/// Abbruch, während beide noch überlegen, nachdem B schon bestätigt hat und während des
/// Schnappschusses: A behält B nie, und Bs Bibliothek samt ihren Gegenstellen ist wie vorher.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancel_leaves_nothing_behind() {
    use std::sync::atomic::{AtomicBool, Ordering};
    for (confirmed, snapshot) in [(false, false), (true, false), (true, true)] {
        let d = tmp("join-cancel");
        let hold = Arc::new(AtomicBool::new(true));
        let _release = Release(hold.clone());
        let hooks = TestHooks {
            hold_snapshot: Some(hold.clone()),
            ..Default::default()
        };
        let (a, store_a, fp, mut at_a) = undecided(&d, hooks.clone()).await;
        let (store_b, unchanged) = paired_before(&d, &fp);
        let config_b = config(&d.0, store_b.clone(), "dev-b", TestHooks::default());
        let (tx, mut at_b) = mpsc::channel(1);
        let cancel = Cancel::default();
        let (c, cfg, addr) = (cancel.clone(), d.0.join("cfg-b"), a.addr);
        let joining = tokio::spawn(async move {
            let options = JoinOptions {
                cancel: Some(&c),
                ..Default::default()
            };
            join_with(&config_b, &cfg, addr, &tx, options).await
        });
        let asked_a: PairingRequest = at_a.recv().await.unwrap();
        let mut asked_b: PairingRequest = at_b.recv().await.unwrap();
        if confirmed {
            asked_b.confirm(true);
            // Meist ist die Bestätigung dann drüben; richtig ist das Ergebnis so oder so.
            tokio::time::sleep(Duration::from_millis(100)).await;
        } else {
            tokio::spawn(async move { asked_b.ended().await });
        }
        let asked_a = if snapshot {
            asked_a.confirm(true);
            wait_until(Duration::from_secs(10), "Schnappschuss verlangt", || {
                hooks.stats.held_snapshots.load(Ordering::SeqCst) >= 1
            })
            .await;
            assert_eq!(store_a.lock().unwrap().sync_peers().unwrap().len(), 1);
            None
        } else {
            Some(asked_a)
        };
        assert!(cancel.cancel());
        let e = tokio::time::timeout(Duration::from_secs(20), joining)
            .await
            .expect("kein Hängen")
            .unwrap()
            .unwrap_err();
        assert!(matches!(e.error, SyncError::Cancelled), "{e:?}");
        assert_eq!((e.key_given_up, e.replaced), (snapshot, false));
        assert_eq!(e.still_paired, None);
        if let Some(mut asked) = asked_a {
            // Die Frage auf A verschwindet; eine späte Antwort ändert nichts mehr.
            tokio::time::timeout(Duration::from_secs(20), asked.ended())
                .await
                .expect("Frage auf A bleibt stehen");
            asked.confirm(true);
        }
        assert!(store_a.lock().unwrap().sync_peers().unwrap().is_empty());
        unchanged(&store_b.lock().unwrap());
        assert!(!d.0.join("backups").exists());
        assert!(!d.0.join("dev-b/weile.db.sync-part").exists());
    }
}

/// Der Haken vor dem Ersetzen bekommt beide neuen Kennungen, solange noch nichts ersetzt ist. Lehnt
/// er ab, bleibt alles wie vorher; danach lässt sich der Beitritt nicht mehr abbrechen.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn before_replace_comes_first_and_can_refuse() {
    let d = tmp("join-prepare");
    let (a, store_b, _id_b, library_b) = two(&d).await;
    let cfg = d.0.join("cfg-b");
    let cancel = Cancel::default();
    let late = cancel.clone();
    let hooks = TestHooks {
        before_replace: Some(Arc::new(move || {
            assert!(!late.cancel(), "Abbruch beim Ersetzen");
            Ok(())
        })),
        ..Default::default()
    };
    let config_b = config(&d.0, store_b.clone(), "dev-b", hooks.clone());
    let refuse = JoinOptions {
        before_replace: Some(Box::new(|_, _| Err("Schlüsselbund voll".into()))),
        ..Default::default()
    };
    let e = join_with(&config_b, &cfg, a.run.addr, &confirmer(true), refuse)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("Schlüsselbund voll"), "{e}");
    assert!(e.key_given_up && !e.replaced && e.still_paired.is_none());
    assert_eq!(store_b.lock().unwrap().library_id().unwrap(), library_b);
    assert!(!d.0.join("backups").exists());

    a.allow();
    let config_b = config(&d.0, store_b.clone(), "dev-b", hooks);
    let seen = Arc::new(Mutex::new(None));
    let (s, store) = (seen.clone(), store_b.clone());
    let options = JoinOptions {
        cancel: Some(&cancel),
        before_replace: Some(Box::new(move |library, device| {
            let open = store.lock().unwrap().library_id().unwrap();
            *s.lock().unwrap() = Some((library, device, open));
            Ok(())
        })),
        ..Default::default()
    };
    let outcome = join_with(&config_b, &cfg, a.run.addr, &confirmer(true), options)
        .await
        .unwrap();
    let (library, device, open) = seen.lock().unwrap().take().unwrap();
    assert_eq!(open, library_b, "noch die bisherige");
    assert_eq!(device, outcome.device_id);
    let s = store_b.lock().unwrap();
    assert_eq!(s.library_id().unwrap(), Some(library));
    assert_eq!(s.device_id(), device);
}
