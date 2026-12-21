//! Beitreten per Schnappschuss über 127.0.0.1 (Sync-Etappe 3a, Aufgabe 11).

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use tokio::sync::mpsc;
use weile_core::Store;
use weile_sync::{join, PairingRequest, SyncError, TestHooks};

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

    let mut sb = open_lib(&d.0, "dev-b");
    sb.ensure_library_id().unwrap();
    let b_notes: Vec<String> = (0..3)
        .map(|i| note(&mut sb, &format!("B {i}"), t + i * 10))
        .collect();
    sb.set_setting("language", &serde_json::json!("en"))
        .unwrap();
    let store_b = Arc::new(Mutex::new(sb));
    let config_b = config(&d.0, store_b.clone(), "dev-b", TestHooks::default());

    let outcome = join(&config_b, a.run.addr, &confirmer(true)).await.unwrap();
    // Die alte Bibliothek ist ersetzt; die App öffnet sie neu, hier der Test.
    drop(config_b);
    drop(store_b);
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
    assert_eq!(b.device_id(), "dev-b");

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
    assert!(a.peer("dev-b").is_some());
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

        let mut sb = open_lib(&d.0, "dev-b");
        let library_b = sb.ensure_library_id().unwrap();
        let id_b = note(&mut sb, "B", t);
        let store_b = Arc::new(Mutex::new(sb));
        let config_b = config(&d.0, store_b.clone(), "dev-b", TestHooks::default());

        let r = tokio::time::timeout(
            Duration::from_secs(20),
            join(&config_b, a.run.addr, &confirmer(b_ok)),
        )
        .await
        .expect("kein Hängen");
        assert!(matches!(r, Err(SyncError::Rejected(_))), "{:?}", r.err());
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
