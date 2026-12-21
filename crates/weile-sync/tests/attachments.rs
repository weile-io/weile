//! Anhänge zwischen gekoppelten Geräten: in Stücken, mit Wiederaufnahme, Hash-Prüfung und
//! Ausweichen auf ein drittes Gerät (Sync-Etappe 3a, Aufgabe 11).

mod common;

use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use common::*;
use weile_core::backup::Reason;
use weile_core::Store;
use weile_sync::TestHooks;

const DONE: Duration = Duration::from_secs(20);

/// Gerät `device` als Kopie der Bibliothek von `from` (gleiche Bibliothekskennung), ohne
/// Anhangdateien.
fn twin(from: &Store, dir: &Path, device: &str) -> Store {
    let info = from
        .backup_now(&dir.join("twin-backups"), Reason::Manual, now_ms())
        .unwrap();
    let db_dir = dir.join(device);
    std::fs::create_dir_all(&db_dir).unwrap();
    std::fs::rename(
        from.backup_dir(&dir.join("twin-backups"))
            .join(&info.file_name),
        db_dir.join("weile.db"),
    )
    .unwrap();
    open_lib(dir, device)
}

/// A mit einem Anhang `content` (in einem Dokument), B als Kopie ohne die Datei.
fn a_with_attachment(dir: &Path, content: &[u8]) -> (Store, Store, String) {
    let mut a = open_lib(dir, "dev-a");
    a.ensure_library_id().unwrap();
    let hash = attach(&mut a, "Film.bin", content, now_ms() - MIN);
    let b = twin(&a, dir, "dev-b");
    assert_eq!(b.missing_attachments().unwrap(), vec![hash.clone()]);
    (a, b, hash)
}

fn part_file(n: &Node, hash: &str) -> std::path::PathBuf {
    n.db_dir.join("attachments").join(".part").join(hash)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn large_attachment_chunked_and_resumed() {
    let d = tmp("att");
    let content = bytes(5 * MIB, 1);
    let (sa, sb, hash) = a_with_attachment(&d.0, &content);
    let hooks_a = TestHooks {
        drop_after_chunks: Some(2),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks_a, true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    pair(&a, &b).await;
    b.connect(&a);

    // Nach zwei Stücken reißt die Verbindung ab: zwei MiB liegen in der Teildatei.
    let part = part_file(&b, &hash);
    wait_until(DONE, "Abbruch nach zwei Stücken", || {
        a.hooks.stats.chunks_sent.load(Ordering::SeqCst) == 2 && b.run.sessions().is_empty()
    })
    .await;
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 2 * MIB as u64);
    assert!(att_bytes(&b.store.lock().unwrap(), &hash).is_none());

    // Wiederverbinden: es geht ab 2 MiB weiter, nicht von vorn.
    b.connect(&a);
    wait_until(DONE, "Anhang vollständig", || {
        att_bytes(&b.store.lock().unwrap(), &hash).is_some()
    })
    .await;
    let got = att_bytes(&b.store.lock().unwrap(), &hash).unwrap();
    assert_eq!(got.len(), content.len());
    assert_eq!(sha256_hex(&got), hash);
    assert_eq!(
        a.hooks.stats.chunks_sent.load(Ordering::SeqCst),
        5,
        "zwei Stücke vor dem Abbruch, drei danach"
    );
    assert!(!part.exists(), "Teildatei ist nach dem Ablegen weg");
    assert!(b
        .store
        .lock()
        .unwrap()
        .missing_attachments()
        .unwrap()
        .is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corrupted_chunk_is_rerequested() {
    let d = tmp("att");
    let content = bytes(3 * MIB + 17, 2);
    let (sa, sb, hash) = a_with_attachment(&d.0, &content);
    let hooks_a = TestHooks {
        corrupt_chunk: Some(2),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks_a, true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    pair(&a, &b).await;
    b.connect(&a);

    // Die Datei erscheint nie mit falschem Inhalt.
    wait_until(DONE, "Anhang vollständig", || {
        match att_bytes(&b.store.lock().unwrap(), &hash) {
            Some(got) => {
                assert_eq!(sha256_hex(&got), hash, "falscher Inhalt am Zielpfad");
                true
            }
            None => false,
        }
    })
    .await;
    assert_eq!(b.hooks.stats.att_rejected.load(Ordering::SeqCst), 1);
    // Vier Stücke verfälscht geliefert, vier erneut.
    assert_eq!(a.hooks.stats.chunks_sent.load(Ordering::SeqCst), 8);
    assert!(!part_file(&b, &hash).exists());
    assert_eq!(b.peer(&a.id()).unwrap().last_error, "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attachment_from_third_device() {
    let d = tmp("att");
    let content = bytes(MIB + 5, 3);
    let (sa, sb, hash) = a_with_attachment(&d.0, &content);
    // C hat die Datei, A hat sie verloren.
    let sc = twin(&sa, &d.0, "dev-c");
    copy_dir(
        &d.0.join("dev-a/attachments"),
        &d.0.join("dev-c/attachments"),
    );
    std::fs::remove_dir_all(d.0.join("dev-a/attachments")).unwrap();
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    let c = launch(&d.0, sc, "dev-c", TestHooks::default(), true).await;
    pair(&a, &b).await;
    pair(&c, &b).await;

    // A hat die Datei nicht: B bekommt `AttMissing`.
    b.connect(&a);
    wait_until(DONE, "A meldet fehlende Datei", || {
        b.hooks.stats.att_missing.load(Ordering::SeqCst) >= 1
    })
    .await;
    assert!(att_bytes(&b.store.lock().unwrap(), &hash).is_none());

    // Mit C verbunden: B holt die Datei dort.
    b.connect(&c);
    wait_until(DONE, "Anhang von C", || {
        att_bytes(&b.store.lock().unwrap(), &hash).is_some()
    })
    .await;
    let got = att_bytes(&b.store.lock().unwrap(), &hash).unwrap();
    assert_eq!(sha256_hex(&got), hash);
    assert_eq!(a.hooks.stats.chunks_sent.load(Ordering::SeqCst), 0);
    assert_eq!(c.hooks.stats.chunks_sent.load(Ordering::SeqCst), 2);
}
