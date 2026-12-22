//! Anhänge zwischen gekoppelten Geräten: in Stücken, mit Wiederaufnahme, Hash-Prüfung und
//! Ausweichen auf ein drittes Gerät (Sync-Etappe 3a, Aufgabe 11).

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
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

/// Kette A–B–C: A fragt B nach einer Datei, die B noch nicht hat. Kommt sie später von C bei B an,
/// holt A sie über die bestehende Verbindung. Nach dem, was B weiter fehlt, fragt A nicht erneut.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn file_arrives_late_through_the_middle() {
    let d = tmp("att");
    let content = bytes(MIB + 5, 12);
    let (sc, sb, hash) = {
        let mut c = open_lib(&d.0, "dev-c");
        c.ensure_library_id().unwrap();
        // Diese Datei hat niemand mehr.
        let lost = attach(&mut c, "Weg.bin", b"weg", now_ms() - 2 * MIN);
        let hash = attach(&mut c, "Film.bin", &content, now_ms() - MIN);
        std::fs::remove_file(c.attachment_path(&lost).unwrap().1).unwrap();
        let b = twin(&c, &d.0, "dev-b");
        (c, b, hash)
    };
    let sa = twin(&sc, &d.0, "dev-a");
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    let c = launch(&d.0, sc, "dev-c", TestHooks::default(), true).await;
    pair(&a, &b).await;
    a.connect(&b);
    let ib = b.id();
    let missing = || a.hooks.stats.att_missing.load(Ordering::SeqCst);
    wait_until(DONE, "B hat beide Dateien nicht", || missing() == 2).await;
    wait_until(DONE, "A abgeglichen", || {
        a.peer(&ib).is_some_and(|p| p.last_sync.is_some())
    })
    .await;

    // Erst jetzt kommt C dazu.
    pair(&b, &c).await;
    b.connect(&c);
    wait_until(DONE, "Datei bei A", || {
        att_bytes(&a.store.lock().unwrap(), &hash).is_some()
    })
    .await;
    let got = att_bytes(&a.store.lock().unwrap(), &hash).unwrap();
    assert_eq!(sha256_hex(&got), hash);
    assert_eq!(a.run.session_epoch(&ib), 1, "ohne neue Verbindung");
    // Kein Hin und Her: zwei Fragen am Anfang, zwei Stücke, sonst nichts.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(missing(), 2);
    assert_eq!(a.hooks.stats.att_requests.load(Ordering::SeqCst), 4);
    let sent = b.hooks.stats.sent_counts();
    assert_eq!(sent.get("files_arrived"), Some(&1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hash_without_metadata_waits() {
    let d = tmp("att");
    let content = bytes(70_000, 4);
    let hash = sha256_hex(&content);
    // Ein Dokument verweist auf den Anhang, dessen Metadaten es noch nirgends gibt.
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    let t = now_ms() - MIN;
    let id = sa.create_document(t, TZ, None).unwrap().id;
    let file = weile_core::Block {
        id: "f".into(),
        kind: "file".into(),
        props: serde_json::json!({"url": format!("attachment:{hash}"), "name": "x.bin", "caption": ""}),
        content: None,
        children: vec![],
    };
    sa.save_document(&id, &[file], t).unwrap();
    let sb = twin(&sa, &d.0, "dev-b");
    assert_eq!(sb.missing_attachments().unwrap(), vec![hash.clone()]);
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    pair(&a, &b).await;
    b.connect(&a);
    let (ia, ib) = (a.id(), b.id());
    wait_until(DONE, "abgeglichen", || {
        b.peer(&ia).is_some_and(|p| p.last_sync.is_some())
            && a.peer(&ib).is_some_and(|p| p.last_sync.is_some())
    })
    .await;

    // Nichts angefordert, keine Schleife: Die Zahl der Prüfungen bleibt stehen.
    let checks = b.hooks.stats.att_checks.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(b.hooks.stats.att_checks.load(Ordering::SeqCst), checks);
    assert!(checks <= 2, "{checks} Prüfungen");
    for n in [&a, &b] {
        assert_eq!(n.hooks.stats.att_requests.load(Ordering::SeqCst), 0);
    }
    assert!(!part_file(&b, &hash).exists());

    // Kommen die Metadaten (mit dem nächsten Einspielen), wird die Datei geholt.
    a.store
        .lock()
        .unwrap()
        .add_attachment("x.bin", "", &content, now_ms())
        .unwrap();
    a.run.notify_changed();
    wait_until(DONE, "Anhang nach den Metadaten", || {
        att_bytes(&b.store.lock().unwrap(), &hash).is_some()
    })
    .await;
    assert_eq!(b.hooks.stats.att_requests.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn always_corrupted_gives_up_after_retries() {
    let d = tmp("att");
    let content = bytes(100_000, 5);
    let (sa, sb, hash) = a_with_attachment(&d.0, &content);
    let hooks_a = TestHooks {
        corrupt_every_chunk: true,
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks_a, true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    pair(&a, &b).await;
    b.connect(&a);
    let ia = a.id();
    wait_until(DONE, "aufgegeben mit last_error", || {
        assert!(att_bytes(&b.store.lock().unwrap(), &hash).is_none());
        b.peer(&ia).is_some_and(|p| p.last_error.contains(&hash))
    })
    .await;
    // Einmal plus drei Wiederholungen, danach nichts mehr in dieser Verbindung.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(b.hooks.stats.att_rejected.load(Ordering::SeqCst), 4);
    assert_eq!(b.hooks.stats.att_requests.load(Ordering::SeqCst), 4);
    assert_eq!(a.hooks.stats.chunks_sent.load(Ordering::SeqCst), 4);
    assert!(att_bytes(&b.store.lock().unwrap(), &hash).is_none());
    assert!(!part_file(&b, &hash).exists());
    assert_eq!(b.run.sessions(), vec![ia.clone()]);
    // Bei stehender Verbindung sichtbar, bis beide gleich sind.
    let state = || {
        let p = b.run.status().remove(0);
        (p.connected, p.problem)
    };
    assert_eq!(state(), (true, Some(weile_sync::PeerProblem::Other)));
    let good = a.store.lock().unwrap().attachment_path(&hash).unwrap().1;
    let folder = good.parent().unwrap().file_name().unwrap();
    let place = b
        .store
        .lock()
        .unwrap()
        .attachments_dir()
        .unwrap()
        .join(folder);
    std::fs::create_dir_all(&place).unwrap();
    std::fs::copy(&good, place.join(good.file_name().unwrap())).unwrap();
    assert!(b.run.check_now(&ia).await.unwrap().equal);
    assert_eq!(state(), (true, None));
    assert_eq!(b.peer(&ia).unwrap().last_error, "");
}

/// Beim Prüfen eines vollständigen Anhangs bleibt die Bibliothek frei. Was währenddessen mit der
/// Teildatei geschieht, ändert den geprüften Inhalt nicht mehr.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn store_is_free_while_a_big_attachment_is_hashed() {
    let d = tmp("att");
    let content = bytes(2 * MIB, 6);
    let (sa, sb, hash) = a_with_attachment(&d.0, &content);
    let hold = Arc::new(AtomicBool::new(true));
    let _release = Release(hold.clone());
    let hooks = TestHooks {
        hold_hash: Some(hold.clone()),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", hooks, true).await;
    pair(&a, &b).await;
    b.connect(&a);
    wait_until(DONE, "beim Prüfen", || {
        b.hooks.stats.held_hashes.load(Ordering::SeqCst) == 1
    })
    .await;
    wait_until(DONE, "Bibliothek frei", || {
        b.store.try_lock().is_ok_and(|mut s| {
            // Aufräumen stört nicht: Metadaten und Teildatei bleiben.
            s.gc_attachments().unwrap();
            assert!(att_bytes(&s, &hash).is_none());
            true
        })
    })
    .await;
    std::fs::write(part_file(&b, &hash), b"vertauscht").unwrap();
    hold.store(false, Ordering::SeqCst);
    wait_until(DONE, "abgelegt", || {
        att_bytes(&b.store.lock().unwrap(), &hash).is_some()
    })
    .await;
    let got = att_bytes(&b.store.lock().unwrap(), &hash).unwrap();
    assert_eq!(sha256_hex(&got), hash);
    a.run.stop().await;
    b.run.stop().await;
}

/// `stop` wartet auf eine laufende Prüfung: Danach fasst niemand mehr die Dateien der Bibliothek
/// an. Der vollständige Teil ist nicht verloren.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_waits_for_a_running_check() {
    let d = tmp("att");
    let (sa, sb, hash) = a_with_attachment(&d.0, &bytes(MIB, 7));
    let hold = Arc::new(AtomicBool::new(true));
    let _release = Release(hold.clone());
    let hooks = TestHooks {
        hold_hash: Some(hold.clone()),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", hooks, true).await;
    pair(&a, &b).await;
    b.connect(&a);
    wait_until(DONE, "beim Prüfen", || {
        b.hooks.stats.held_hashes.load(Ordering::SeqCst) == 1
    })
    .await;
    let part = part_file(&b, &hash);
    let release = tokio::spawn({
        let hold = hold.clone();
        async move {
            // Länger als `stop` auf seine Aufgaben wartet.
            tokio::time::sleep(Duration::from_secs(4)).await;
            hold.store(false, Ordering::SeqCst);
        }
    });
    b.run.stop().await;
    assert!(!hold.load(Ordering::SeqCst), "stop kam zu früh zurück");
    assert_eq!(std::fs::metadata(&part).unwrap().len(), MIB as u64);
    let left = std::fs::read_dir(part.parent().unwrap()).unwrap().count();
    assert_eq!(left, 1);
    release.await.unwrap();
    a.run.stop().await;
}

/// Nach einem Absturz: Was niemand mehr braucht, geht beim Start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn leftovers_are_swept_on_start() {
    let d = tmp("att");
    let s = open_lib(&d.0, "dev-a");
    let dir = d.0.join("dev-a");
    let parts = dir.join("attachments/.part");
    std::fs::create_dir_all(&parts).unwrap();
    let unneeded = "a".repeat(64);
    let gone = [
        parts.join(&unneeded),
        parts.join(format!("{unneeded}.0198.tmp")),
        dir.join("weile.db.snapshot-0011223344556677.tmp"),
        dir.join("weile.db.sync-part"),
        dir.join("weile.db.join.tmp"),
        dir.join("weile.db.join.tmp-journal"),
    ];
    for f in &gone {
        std::fs::write(f, b"halb").unwrap();
    }
    let a = launch(&d.0, s, "dev-a", TestHooks::default(), true).await;
    for f in &gone {
        assert!(!f.exists(), "{}", f.display());
    }
    assert!(dir.join("weile.db").is_file());
    a.run.stop().await;
}

/// Ein angefangener Anhang, der noch fehlt, übersteht den Neustart: Es geht dort weiter, wo die
/// Übertragung stand.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn needed_part_file_survives_a_restart_and_resumes() {
    let d = tmp("att");
    let content = bytes(5 * MIB, 8);
    let (sa, sb, hash) = a_with_attachment(&d.0, &content);
    let part = d.0.join("dev-b/attachments/.part").join(&hash);
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, &content[..3 * MIB]).unwrap();
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    assert_eq!(std::fs::metadata(&part).unwrap().len(), 3 * MIB as u64);
    pair(&a, &b).await;
    b.connect(&a);
    wait_until(DONE, "Anhang vollständig", || {
        att_bytes(&b.store.lock().unwrap(), &hash).is_some()
    })
    .await;
    let got = att_bytes(&b.store.lock().unwrap(), &hash).unwrap();
    assert_eq!(sha256_hex(&got), hash);
    assert_eq!(a.hooks.stats.chunks_sent.load(Ordering::SeqCst), 2);
}

/// Absturz während der Prüfung: Die vollständige Datei liegt unter ihrem Zwischennamen und muss
/// nicht noch einmal geladen werden.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn file_stranded_while_hashing_is_recovered() {
    let d = tmp("att");
    let content = bytes(2 * MIB, 9);
    let (sa, sb, hash) = a_with_attachment(&d.0, &content);
    let parts = d.0.join("dev-b/attachments/.part");
    std::fs::create_dir_all(&parts).unwrap();
    let stranded = parts.join(format!("{hash}.0198aaaa-0000-7000-8000-000000000001.tmp"));
    std::fs::write(&stranded, &content).unwrap();
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    assert!(!stranded.exists());
    pair(&a, &b).await;
    b.connect(&a);
    wait_until(DONE, "Anhang abgelegt", || {
        att_bytes(&b.store.lock().unwrap(), &hash).is_some()
    })
    .await;
    let got = att_bytes(&b.store.lock().unwrap(), &hash).unwrap();
    assert_eq!(sha256_hex(&got), hash);
    assert_eq!(a.hooks.stats.chunks_sent.load(Ordering::SeqCst), 0);
}

/// Weiß der Knoten beim Start nicht, was noch fehlt, räumt er nichts weg.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unreadable_library_keeps_all_leftovers() {
    let d = tmp("att");
    let s = open_lib(&d.0, "dev-a");
    let dir = d.0.join("dev-a");
    let parts = dir.join("attachments/.part");
    std::fs::create_dir_all(&parts).unwrap();
    let stays = [
        parts.join("a".repeat(64)),
        dir.join("weile.db.snapshot-0011223344556677.tmp"),
        dir.join("weile.db.sync-part"),
    ];
    for f in &stays {
        std::fs::write(f, b"halb").unwrap();
    }
    rusqlite::Connection::open(dir.join("weile.db"))
        .unwrap()
        .execute_batch("ALTER TABLE block_versions RENAME TO weg")
        .unwrap();
    assert!(s.missing_attachments().is_err());
    let a = launch(&d.0, s, "dev-a", TestHooks::default(), true).await;
    for f in &stays {
        assert!(f.exists(), "{}", f.display());
    }
    a.run.stop().await;
}

/// `stop` bricht das Hashen eines großen Anhangs ab, statt darauf zu warten. Die Teildatei bleibt,
/// und als Fehler zählt das nicht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_interrupts_hashing() {
    let d = tmp("att");
    let (sa, sb, hash) = a_with_attachment(&d.0, &bytes(MIB, 10));
    // Bleibt gesetzt: Nur `stop` beendet das Hashen.
    let stall = Arc::new(AtomicBool::new(true));
    let _release = Release(stall.clone());
    let hooks = TestHooks {
        stall_hash: Some(stall.clone()),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", hooks, true).await;
    pair(&a, &b).await;
    b.connect(&a);
    let ia = a.id();
    wait_until(DONE, "beim Hashen", || {
        b.hooks.stats.held_hashes.load(Ordering::SeqCst) == 1
    })
    .await;
    let part = part_file(&b, &hash);
    let store = b.store.clone();
    let start = std::time::Instant::now();
    b.run.stop().await;
    // `stop` wartet sonst bis zu 30 s auf solche Arbeit.
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(std::fs::metadata(&part).unwrap().len(), MIB as u64);
    let peers = store.lock().unwrap().sync_peers().unwrap();
    let peer = peers.iter().find(|p| p.device_id == ia).unwrap();
    assert_eq!(peer.last_error, "");
    a.run.stop().await;
}

/// Beide wissen, dass noch Anhänge unterwegs sind, auch wer nur liefert: über Pausen und mehrere Dateien
/// hinweg, bis die letzte da ist. Reißt die Verbindung ab, gilt es nicht mehr.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sender_knows_that_files_are_on_their_way() {
    let d = tmp("att");
    let mut sa = open_lib(&d.0, "dev-a");
    sa.ensure_library_id().unwrap();
    let hashes = [1, 2].map(|i| {
        let name = format!("{i}.bin");
        attach(&mut sa, &name, &bytes(2 * MIB, i), now_ms() - MIN)
    });
    let sb = twin(&sa, &d.0, "dev-b");
    let hold = Arc::new(AtomicBool::new(true));
    let _release = Release(hold.clone());
    let hooks_b = TestHooks {
        hold_hash: Some(hold.clone()),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", hooks_b, true).await;
    pair(&a, &b).await;
    let sending = |n: &Node| {
        let status = n.run.status();
        status.iter().any(|p| p.sending_files)
    };
    let fetching = |n: &Node| {
        let status = n.run.status();
        status.iter().any(|p| p.fetching_files)
    };
    let has = |i: usize| att_bytes(&b.store.lock().unwrap(), &hashes[i]).is_some();
    b.connect(&a);
    // Alle Stücke der ersten Datei sind draußen, B prüft sie noch.
    wait_until(DONE, "B prüft die erste", || {
        b.hooks.stats.held_hashes.load(Ordering::SeqCst) == 1
    })
    .await;
    wait_until(DONE, "A liefert", || sending(&a)).await;
    assert!(!sending(&b) && fetching(&b) && !fetching(&a));
    hold.store(false, Ordering::SeqCst);
    wait_until(DONE, "alles da", || has(0) && has(1)).await;
    wait_until(DONE, "A ist fertig", || !sending(&a) && !fetching(&b)).await;

    // Beim nächsten Mal reißt die Verbindung mittendrin ab.
    hold.store(true, Ordering::SeqCst);
    let held = b.hooks.stats.held_hashes.load(Ordering::SeqCst);
    let more = attach(
        &mut a.store.lock().unwrap(),
        "3.bin",
        &bytes(9000, 3),
        now_ms(),
    );
    a.run.notify_changed();
    wait_until(DONE, "B prüft die nächste", || {
        b.hooks.stats.held_hashes.load(Ordering::SeqCst) > held
    })
    .await;
    wait_until(DONE, "A liefert wieder", || sending(&a)).await;
    b.run.remove_peer(&a.id()).unwrap();
    hold.store(false, Ordering::SeqCst);
    wait_until(DONE, "getrennt", || a.run.sessions().is_empty()).await;
    assert!(!sending(&a), "{more}");
}
