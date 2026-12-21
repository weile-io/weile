//! Prüfung mit Reparatur und vollständiger Neuabgleich zwischen gekoppelten Geräten
//! (Sync-Etappe 3a, Aufgabe 12).

mod common;

use std::collections::BTreeMap;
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

/// Bibliothek A mit `notes` Notizen (je zweimal gespeichert, also mit Historie).
fn library(dir: &Path, notes: usize) -> (Store, Vec<String>) {
    let mut a = open_lib(dir, "dev-a");
    a.ensure_library_id().unwrap();
    let t = now_ms() - 10 * MIN;
    let ids = (0..notes)
        .map(|i| {
            let id = note(&mut a, &format!("Geheimer Text {i}"), t);
            a.save_document(
                &id,
                &[
                    para("b0", &format!("Geheimer Text {i}!")),
                    para("b1", "zwei"),
                ],
                t + 2 * MIN,
            )
            .unwrap();
            id
        })
        .collect();
    (a, ids)
}

/// Verbindung zur Datenbankdatei eines Geräts (neben dem laufenden Store, WAL).
fn sql(dir: &Path, device: &str) -> rusqlite::Connection {
    rusqlite::Connection::open(dir.join(device).join("weile.db")).unwrap()
}

/// Löscht die jüngste Blockversion des Dokuments samt Protokolleintrag (`sync_seq` deckt sie
/// weiter); gibt ihre `uid` zurück. Keine Version nennt sie als Basis, der normale Abgleich
/// (`wanted_objects`) bemerkt das Fehlen also nicht, nur die Prüfung.
fn lose_version(dir: &Path, device: &str, doc: &str) -> String {
    let c = sql(dir, device);
    let uid: String = c
        .query_row(
            "SELECT uid FROM block_versions WHERE document_id = ?1 ORDER BY hlc DESC, uid LIMIT 1",
            [doc],
            |r| r.get(0),
        )
        .unwrap();
    c.execute("DELETE FROM block_versions WHERE uid = ?1", [&uid])
        .unwrap();
    c.execute("DELETE FROM sync_changes WHERE uid = ?1", [&uid])
        .unwrap();
    uid
}

fn has_version(dir: &Path, device: &str, uid: &str) -> bool {
    sql(dir, device)
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM block_versions WHERE uid = ?1)",
            [uid],
            |r| r.get(0),
        )
        .unwrap()
}

/// Beschädigt die Datenbank so, dass `integrity_check` es meldet, sie sich aber öffnen lässt:
/// Der Ausdrucksindex `idx_bv_span` wird auf einen anderen Ausdruck umdefiniert, seine Einträge
/// passen nicht mehr zur Tabelle (echte Beschädigung; Abfragen benutzen diesen Index nicht).
fn corrupt(dir: &Path, device: &str) {
    sql(dir, device)
        .execute_batch(
            "PRAGMA writable_schema = ON;
             UPDATE sqlite_schema
               SET sql = 'CREATE INDEX idx_bv_span ON block_versions((last_edit + valid_from))'
               WHERE name = 'idx_bv_span';
             PRAGMA writable_schema = OFF;",
        )
        .unwrap();
}

/// Koppeln; mit `checked` gilt die gründliche Prüfung als gerade gelaufen (sonst startet sie
/// nach dem ersten Abgleich von selbst). Verbinden und warten, bis beide abgeglichen sind und A
/// (kleinere Kennung) die Wurzel nach dem Abgleich verglichen hat.
async fn connect(a: &Node, b: &Node, checked: bool) {
    pair(a, b).await;
    let (ia, ib) = (a.id(), b.id());
    if checked {
        for (n, other) in [(a, &ib), (b, &ia)] {
            let mut p = n.peer(other).unwrap();
            p.last_check = Some(now_ms());
            n.store.lock().unwrap().update_sync_peer(&p).unwrap();
        }
    }
    b.connect(a);
    wait_until(DONE, "abgeglichen und Wurzel verglichen", || {
        a.peer(&ib).is_some_and(|p| p.last_sync.is_some())
            && b.peer(&ia).is_some_and(|p| p.last_sync.is_some())
            && a.hooks.stats.checks_done.load(Ordering::SeqCst) >= 1
    })
    .await;
}

fn delta(
    after: &BTreeMap<String, usize>,
    before: &BTreeMap<String, usize>,
) -> Vec<(String, usize)> {
    after
        .iter()
        .map(|(k, n)| (k.clone(), n - before.get(k).copied().unwrap_or(0)))
        .filter(|(_, n)| *n > 0)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn equal_libraries_check_with_one_value() {
    let d = tmp("check");
    let (sa, _) = library(&d.0, 3);
    let sb = twin(&sa, &d.0, "dev-b");
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    connect(&a, &b, true).await;
    let before_check = a.peer(&b.id()).unwrap().last_check.unwrap();

    let (sa0, sb0) = (a.hooks.stats.sent_counts(), b.hooks.stats.sent_counts());
    let report = a.run.check_now(&b.id()).await.unwrap();
    assert!(report.equal, "{report:?}");
    assert_eq!(report.documents, 3);
    assert_eq!(report.repaired, 0);
    assert!(report.differing.is_empty());
    tokio::time::sleep(Duration::from_millis(300)).await;
    let one = vec![("digest_root".to_string(), 1)];
    assert_eq!(delta(&a.hooks.stats.sent_counts(), &sa0), one, "A");
    assert_eq!(delta(&b.hooks.stats.sent_counts(), &sb0), one, "B");
    assert!(a.peer(&b.id()).unwrap().last_check.unwrap() >= before_check);
    assert!(a.peer(&b.id()).unwrap().last_check.unwrap() >= report.checked_at);

    // Ohne Sitzung zu dieser Gegenstelle: Fehler, keine zweite Verbindung.
    assert!(a.run.check_now("dev-unbekannt").await.is_err());
    assert!(a.run.resync_all("dev-unbekannt").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lost_version_repaired() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 2);
    let sb = twin(&sa, &d.0, "dev-b");
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    connect(&a, &b, true).await;
    let uid = lose_version(&d.0, "dev-b", &ids[1]);
    assert_ne!(a.root(), b.root());

    let report = a.run.check_now(&b.id()).await.unwrap();
    assert!(report.equal, "{report:?}");
    assert!(report.repaired >= 1, "{report:?}");
    assert!(report.differing.is_empty());
    assert!(has_version(&d.0, "dev-b", &uid));
    assert_eq!(a.root(), b.root());
    assert!(b
        .store
        .lock()
        .unwrap()
        .sync_invariant_violations()
        .unwrap()
        .is_empty());
    let diag = report.diagnostic_json();
    let v: serde_json::Value = serde_json::from_str(&diag).unwrap();
    assert_eq!(v["equal"], true);
    assert!(!diag.contains("Geheim"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn missing_attachment_file_repaired() {
    let d = tmp("check");
    let (mut sa, _) = library(&d.0, 1);
    let content = bytes(MIB + 3, 7);
    let hash = attach(&mut sa, "Plan.bin", &content, now_ms() - MIN);
    let sb = twin(&sa, &d.0, "dev-b");
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    connect(&a, &b, true).await;
    wait_until(DONE, "Anhang bei B", || {
        att_bytes(&b.store.lock().unwrap(), &hash).is_some()
    })
    .await;
    // Die Datei geht bei B verloren.
    let path = b.store.lock().unwrap().attachment_path(&hash).unwrap().1;
    std::fs::remove_file(&path).unwrap();
    assert_ne!(a.root(), b.root());

    let report = a.run.check_now(&b.id()).await.unwrap();
    assert!(report.equal, "{report:?}");
    assert!(report.repaired >= 1, "{report:?}");
    assert_eq!(report.attachments, 1);
    let got = att_bytes(&b.store.lock().unwrap(), &hash).unwrap();
    assert_eq!(sha256_hex(&got), hash);
    assert_eq!(a.root(), b.root());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn corrupt_database_refuses_sync() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 2);
    let sb = twin(&sa, &d.0, "dev-b");
    drop(sb);
    // B fehlt eine Version (die Reparatur würde sie schicken), und B ist beschädigt.
    let uid = lose_version(&d.0, "dev-b", &ids[0]);
    corrupt(&d.0, "dev-b");
    let sb = open_lib(&d.0, "dev-b");
    assert!(!sb.integrity_problems().unwrap().is_empty());
    let a = launch(&d.0, sa, "dev-a", TestHooks::default(), true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    connect(&a, &b, true).await;
    assert!(
        !has_version(&d.0, "dev-b", &uid),
        "der normale Abgleich holt sie nicht"
    );
    let imports_b = b.hooks.stats.imports.load(Ordering::SeqCst);

    let err = a.run.check_now(&b.id()).await.unwrap_err();
    let (ia, ib) = (a.id(), b.id());
    // Beide Seiten vermerken den Fehler; über die Leitung gehen keine Einzelheiten.
    wait_until(DONE, "Fehler vermerkt", || {
        !a.peer(&ib).unwrap().last_error.is_empty() && !b.peer(&ia).unwrap().last_error.is_empty()
    })
    .await;
    let remote = a.peer(&ib).unwrap().last_error;
    assert!(!remote.contains("idx_bv_span"), "{remote}");
    assert!(!err.to_string().contains("idx_bv_span"), "{err}");
    assert!(b.peer(&ia).unwrap().last_error.contains("idx_bv_span"));
    assert!(!has_version(&d.0, "dev-b", &uid), "nichts repariert");

    // Auch danach wird nichts übertragen: B nimmt keine Sitzung mehr an.
    let t = now_ms();
    let fresh = note(&mut a.store.lock().unwrap(), "danach", t);
    a.run.notify_changed();
    a.connect(&b);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(b.run.sessions().is_empty());
    assert!(b.store.lock().unwrap().get_document(&fresh).is_err());
    assert_eq!(b.hooks.stats.imports.load(Ordering::SeqCst), imports_b);
    // Die beschädigte Seite selbst verweigert die Prüfung ebenso.
    assert!(b.run.check_now(&ia).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn resync_all_converges() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 30);
    let sb = twin(&sa, &d.0, "dev-b");
    // Kleine Rahmen: Der Neuabgleich muss in vielen Paketen laufen.
    let hooks = || TestHooks {
        max_frame: Some(8 * 1024),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks(), true).await;
    let b = launch(&d.0, sb, "dev-b", hooks(), true).await;
    connect(&a, &b, true).await;
    let lost_a = lose_version(&d.0, "dev-a", &ids[3]);
    let lost_b = lose_version(&d.0, "dev-b", &ids[7]);
    assert_ne!(a.root(), b.root());
    let (pa, pb) = (
        a.hooks.stats.packages_sent.load(Ordering::SeqCst),
        b.hooks.stats.packages_sent.load(Ordering::SeqCst),
    );

    let report = a.run.resync_all(&b.id()).await.unwrap();
    assert!(report.equal, "{report:?}");
    assert!(report.differing.is_empty());
    assert_eq!(report.documents, 30);
    assert!(has_version(&d.0, "dev-a", &lost_a));
    assert!(has_version(&d.0, "dev-b", &lost_b));
    assert_eq!(a.root(), b.root());
    assert!(a.hooks.stats.packages_sent.load(Ordering::SeqCst) - pa >= 2);
    assert!(b.hooks.stats.packages_sent.load(Ordering::SeqCst) - pb >= 2);
}

/// Ohne gründliche Prüfung bisher startet sie nach dem ersten Abgleich von selbst und repariert.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn automatic_check_after_first_sync() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 2);
    let sb = twin(&sa, &d.0, "dev-b");
    drop(sb);
    let uid = lose_version(&d.0, "dev-b", &ids[1]);
    let sb = open_lib(&d.0, "dev-b");
    let quiet = TestHooks {
        auto_check_quiet_ms: Some(300),
        ..TestHooks::default()
    };
    let a = launch(&d.0, sa, "dev-a", quiet, true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    connect(&a, &b, false).await;
    let ib = b.id();
    wait_until(DONE, "gründlich geprüft", || {
        a.peer(&ib).unwrap().last_check.is_some() && a.root() == b.root()
    })
    .await;
    assert!(has_version(&d.0, "dev-b", &uid));
    assert_eq!(
        a.hooks.stats.sent_counts().get("repair_req"),
        Some(&1),
        "die Prüfung hat repariert"
    );
    // Höchstens einmal je Tag: Ein weiterer Abgleich prüft nur die Wurzel.
    let checked = a.peer(&ib).unwrap().last_check;
    let done = a.hooks.stats.checks_done.load(Ordering::SeqCst);
    let t = now_ms();
    note(&mut a.store.lock().unwrap(), "neu", t);
    a.run.notify_changed();
    wait_until(DONE, "Wurzel nach dem Abgleich verglichen", || {
        a.hooks.stats.checks_done.load(Ordering::SeqCst) > done
    })
    .await;
    assert_eq!(a.peer(&ib).unwrap().last_check, checked);
    assert_eq!(a.root(), b.root());
}

/// Reparatur außerhalb des Paketstroms: Hat A eine Version, die noch in keinem Paket an B ging,
/// darf die Reparatur sie nicht einspielen und B's Versionsvektor nicht anheben. Sonst
/// überspränge der nächste Abgleich die frühere Bearbeitung an Y, die noch unterwegs ist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repair_does_not_raise_vector() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 2);
    let (x, y) = (ids[0].clone(), ids[1].clone());
    let sb = twin(&sa, &d.0, "dev-b");
    let hold = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let hooks_a = TestHooks {
        hold_packages: Some(hold.clone()),
        check_timeout_ms: Some(500),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks_a, true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    connect(&a, &b, true).await;
    let lost = lose_version(&d.0, "dev-b", &x);

    // A schickt vorerst keine Pakete; erst Y, dann X bearbeitet.
    hold.store(true, Ordering::SeqCst);
    let t = now_ms();
    {
        let mut s = a.store.lock().unwrap();
        s.save_document(&y, &[para("b0", "Y neu"), para("b1", "zwei")], t)
            .unwrap();
        s.save_document(&x, &[para("b0", "X neu"), para("b1", "zwei")], t + 1)
            .unwrap();
    }
    a.run.notify_changed();
    // A ist nicht abgeglichen: Die Prüfung beginnt nicht, `check_now` endet mit Zeitüberschreitung.
    assert!(a.run.check_now(&b.id()).await.is_err());

    let vector = b.store.lock().unwrap().version_vector().unwrap();
    let report = b.run.check_now(&a.id()).await.unwrap();
    assert!(
        has_version(&d.0, "dev-b", &lost),
        "verlorene Version zurück"
    );
    assert_eq!(
        b.store.lock().unwrap().version_vector().unwrap(),
        vector,
        "die Reparatur hebt den Vektor nicht an"
    );
    assert!(!report.equal, "die neuen Bearbeitungen fehlen B noch");

    // Der Paketstrom liefert beide Bearbeitungen, auch die frühere an Y.
    hold.store(false, Ordering::SeqCst);
    a.run.notify_changed();
    wait_until(DONE, "gleicher Stand", || a.root() == b.root()).await;
    let (da, db) = (
        a.store.lock().unwrap().get_document(&y).unwrap(),
        b.store.lock().unwrap().get_document(&y).unwrap(),
    );
    assert_eq!(da, db);
}

/// Die Zeitgrenze von `check_now` zählt nur Zeit ohne Fortschritt: Solange Anhang-Stücke dieser
/// Verbindung fließen, läuft die Prüfung weiter, auch über die Grenze hinaus. Steht die
/// Übertragung, endet sie mit Fehler.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn check_timeout_counts_only_time_without_progress() {
    let d = tmp("check");
    let (mut sa, _) = library(&d.0, 1);
    let content = bytes(6 * MIB, 9);
    let hash = attach(&mut sa, "Gross.bin", &content, now_ms() - MIN);
    let sb = twin(&sa, &d.0, "dev-b");
    let stall = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Jedes Stück kommt 400 ms verzögert: sechs Stücke dauern weit länger als die Grenze von
    // 1,5 s, zwischen zwei Stücken liegt aber deutlich weniger.
    let hooks_a = TestHooks {
        check_timeout_ms: Some(1500),
        chunk_delay_ms: Some(400),
        stall_chunks: Some(stall.clone()),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks_a, true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    connect(&a, &b, true).await;
    let present = || att_bytes(&b.store.lock().unwrap(), &hash).is_some();
    wait_until(DONE, "Anhang bei B", present).await;
    let path = b.store.lock().unwrap().attachment_path(&hash).unwrap().1;

    std::fs::remove_file(&path).unwrap();
    let start = std::time::Instant::now();
    let report = a.run.check_now(&b.id()).await.unwrap();
    assert!(
        start.elapsed() > Duration::from_millis(800),
        "länger als die Grenze"
    );
    assert!(report.equal, "{report:?}");
    assert!(present());

    // Übertragung steht: Fehler nach der Grenze ohne Fortschritt.
    stall.store(true, Ordering::SeqCst);
    std::fs::remove_file(&path).unwrap();
    let start = std::time::Instant::now();
    assert!(a.run.check_now(&b.id()).await.is_err());
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// Die automatische kurze Prüfung läuft beim Verbinden und danach erst, wenn sich eine Weile
/// nichts geändert hat (U5), nicht nach jedem Abgleich und nicht regelmäßig.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn automatic_check_waits_for_quiet() {
    let d = tmp("check");
    let (sa, _) = library(&d.0, 2);
    let sb = twin(&sa, &d.0, "dev-b");
    let quiet = TestHooks {
        auto_check_quiet_ms: Some(500),
        ..TestHooks::default()
    };
    let a = launch(&d.0, sa, "dev-a", quiet, true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    connect(&a, &b, true).await;
    let done = || a.hooks.stats.checks_done.load(Ordering::SeqCst);
    // Beim Verbinden genau eine.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(done(), 1);

    // Zehn Änderungen im Abstand von 100 ms: keine Prüfung dazwischen.
    let t = now_ms();
    for i in 0..10 {
        note(&mut b.store.lock().unwrap(), &format!("Tippen {i}"), t + i);
        b.run.notify_changed();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(done(), 1, "Prüfung während des Tippens");
    }
    let last = std::time::Instant::now();
    wait_until(DONE, "Prüfung nach der Ruhezeit", || done() == 2).await;
    assert!(
        last.elapsed() >= Duration::from_millis(400),
        "{:?}",
        last.elapsed()
    );
    assert_eq!(a.root(), b.root());

    // Ohne Änderung keine weitere (nicht regelmäßig).
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(done(), 2);

    // `check_now` ist davon unberührt.
    let report = a.run.check_now(&b.id()).await.unwrap();
    assert!(report.equal);
    assert_eq!(done(), 3);
}
