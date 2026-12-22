//! Prüfung mit Reparatur und vollständiger Neuabgleich zwischen gekoppelten Geräten
//! (Sync-Etappe 3a, Aufgabe 12).

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use weile_core::backup::Reason;
use weile_core::Store;
use weile_sync::{SyncError, TestHooks};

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
    let root = ("digest_root".to_string(), 1);
    // A sagt B danach noch das Ergebnis.
    let asked = vec![("check_done".to_string(), 1), root.clone()];
    assert_eq!(delta(&a.hooks.stats.sent_counts(), &sa0), asked, "A");
    assert_eq!(delta(&b.hooks.stats.sent_counts(), &sb0), [root], "B");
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
    // Die Datei geht bei B verloren. Steht bei B noch ein Nachsehen vom Ablegen aus, holt es sie
    // von selbst, und die Prüfung findet nichts: Dann geht sie noch einmal verloren.
    let path = b.store.lock().unwrap().attachment_path(&hash).unwrap().1;
    let lose_and_check = async || {
        std::fs::remove_file(&path).unwrap();
        let report = a.run.check_now(&b.id()).await.unwrap();
        assert!(report.equal, "{report:?}");
        report
    };
    let mut report = lose_and_check().await;
    for _ in 0..20 {
        if report.repaired >= 1 {
            break;
        }
        report = lose_and_check().await;
    }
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
    // Schon die kurze Prüfung beim Verbinden findet den Unterschied und will reparieren; davor prüfen
    // beide ihre Datenbank.
    pair(&a, &b).await;
    let (ia, ib) = (a.id(), b.id());
    b.connect(&a);
    // Beide Seiten vermerken den Fehler; über die Leitung gehen keine Einzelheiten.
    wait_until(DONE, "Fehler vermerkt", || {
        !a.peer(&ib).unwrap().last_error.is_empty() && !b.peer(&ia).unwrap().last_error.is_empty()
    })
    .await;
    let imports_b = b.hooks.stats.imports.load(Ordering::SeqCst);
    let err = a.run.check_now(&ib).await.unwrap_err();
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
    // Beide Seiten kennen das Ergebnis, auch die, die nur geantwortet hat.
    let ia = a.id();
    wait_until(DONE, "Ergebnis auf beiden Seiten", || {
        let known = [a.run.last_report(&ib), b.run.last_report(&ia)];
        known
            .iter()
            .flatten()
            .filter(|r| r.equal && r.documents == 3)
            .count()
            == 2
    })
    .await;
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
    let (hold, digest) = (flag(false), flag(false));
    let _release = Release(digest.clone());
    let hooks_a = TestHooks {
        hold_packages: Some(hold.clone()),
        hold_digest: Some(digest.clone()),
        check_timeout_ms: Some(500),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks_a, true).await;
    let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
    connect(&a, &b, true).await;
    let lost = lose_version(&d.0, "dev-b", &x);

    // A schickt vorerst keine Pakete, ist also nicht abgeglichen: Die Prüfung beginnt nicht,
    // `check_now` endet mit Zeitüberschreitung.
    hold.store(true, Ordering::SeqCst);
    a.run.notify_changed();
    assert!(a.run.check_now(&b.id()).await.is_err());

    // B prüft; während A antwortet (sein Stand steht schon fest), wird dort erst Y, dann X
    // bearbeitet. A's Datensätze zu X enthalten dann auch Neueres.
    digest.store(true, Ordering::SeqCst);
    let vector = b.store.lock().unwrap().version_vector().unwrap();
    let held = a.hooks.stats.held_digests.load(Ordering::SeqCst);
    let ia = a.id();
    let (a, b) = (Arc::new(a), Arc::new(b));
    let check = tokio::spawn({
        let b = b.clone();
        async move { b.run.check_now(&ia).await }
    });
    wait_until(DONE, "A rechnet", || {
        a.hooks.stats.held_digests.load(Ordering::SeqCst) > held
    })
    .await;
    let t = now_ms();
    {
        let mut s = a.store.lock().unwrap();
        s.save_document(&y, &[para("b0", "Y neu"), para("b1", "zwei")], t)
            .unwrap();
        s.save_document(&x, &[para("b0", "X neu"), para("b1", "zwei")], t + 1)
            .unwrap();
    }
    digest.store(false, Ordering::SeqCst);
    wait_until(DONE, "verlorene Version zurück", || {
        has_version(&d.0, "dev-b", &lost)
    })
    .await;
    // Die zweite Stufe vergleicht verschiedene Stände: Das zählt nicht, B wartet auf A's Pakete.
    wait_until(DONE, "nicht vergleichbar", || uneven(&b) >= 1).await;
    assert_eq!(
        b.store.lock().unwrap().version_vector().unwrap(),
        vector,
        "die Reparatur hebt den Vektor nicht an"
    );
    assert!(!check.is_finished());

    // Der Paketstrom liefert beide Bearbeitungen, auch die frühere an Y.
    hold.store(false, Ordering::SeqCst);
    a.run.notify_changed();
    let report = check.await.unwrap().unwrap();
    assert!(report.equal, "{report:?}");
    assert!(report.repaired >= 1, "{report:?}");
    assert_eq!(a.root(), b.root());
    let (da, db) = (
        a.store.lock().unwrap().get_document(&y).unwrap(),
        b.store.lock().unwrap().get_document(&y).unwrap(),
    );
    assert_eq!(da, db);
}

fn flag(on: bool) -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(on))
}

fn uneven(n: &Node) -> usize {
    n.hooks.stats.uneven_checks.load(Ordering::SeqCst)
}

fn held_digests(n: &Node) -> usize {
    n.hooks.stats.held_digests.load(Ordering::SeqCst)
}

fn integrity_checks(n: &Node) -> usize {
    n.hooks.stats.held_integrity.load(Ordering::SeqCst)
}

fn edit(n: &Node, id: &str, text: &str) {
    let blocks = [para("b0", text), para("b1", "zwei")];
    let mut s = n.store.lock().unwrap();
    s.save_document(id, &blocks, now_ms()).unwrap();
    drop(s);
    n.run.notify_changed();
}

/// Während auf beiden Seiten erst `integrity_check` und dann die Prüfwerte laufen, ist die
/// Bibliothek frei.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn store_is_free_during_a_check() {
    let d = tmp("check");
    let (sa, _) = library(&d.0, 2);
    let sb = twin(&sa, &d.0, "dev-b");
    let holds = [(flag(false), flag(false)), (flag(false), flag(false))];
    let _release: Vec<_> = holds
        .iter()
        .flat_map(|(i, d)| [Release(i.clone()), Release(d.clone())])
        .collect();
    let hooks = |n: usize| TestHooks {
        hold_integrity: Some(holds[n].0.clone()),
        hold_digest: Some(holds[n].1.clone()),
        ..Default::default()
    };
    let a = Arc::new(launch(&d.0, sa, "dev-a", hooks(0), true).await);
    let b = Arc::new(launch(&d.0, sb, "dev-b", hooks(1), true).await);
    connect(&a, &b, true).await;
    for (integrity, digest) in &holds {
        integrity.store(true, Ordering::SeqCst);
        digest.store(true, Ordering::SeqCst);
    }
    let before = [&a, &b].map(|n| (integrity_checks(n), held_digests(n)));
    let (first, ib) = (a.clone(), b.id());
    let check = tokio::spawn(async move { first.run.check_now(&ib).await });
    // Erst A, dann B.
    for (i, n) in [&a, &b].into_iter().enumerate() {
        wait_until(DONE, "integrity_check", || {
            integrity_checks(n) > before[i].0
        })
        .await;
        wait_until(DONE, "Bibliothek frei", || n.store.try_lock().is_ok()).await;
        holds[i].0.store(false, Ordering::SeqCst);
        wait_until(DONE, "Prüfwerte", || held_digests(n) > before[i].1).await;
        wait_until(DONE, "Bibliothek frei", || n.store.try_lock().is_ok()).await;
        holds[i].1.store(false, Ordering::SeqCst);
    }
    let report = check.await.unwrap().unwrap();
    assert!(report.equal, "{report:?}");
}

/// Änderungen auf beiden Seiten, während die Prüfwerte entstehen, sind kein Unterschied: Der
/// Vergleich zählt nicht und wird mit gleichem Stand wiederholt. Ein echter Unterschied wird
/// trotzdem gefunden.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn edits_during_a_check_are_no_difference() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 2);
    let sb = twin(&sa, &d.0, "dev-b");
    let (hold_a, hold_b) = (flag(false), flag(false));
    let _release = (Release(hold_a.clone()), Release(hold_b.clone()));
    let hooks = |hold: &Arc<AtomicBool>| TestHooks {
        hold_digest: Some(hold.clone()),
        // Hält nie an, zählt nur.
        hold_integrity: Some(flag(false)),
        ..Default::default()
    };
    let a = Arc::new(launch(&d.0, sa, "dev-a", hooks(&hold_a), true).await);
    let b = launch(&d.0, sb, "dev-b", hooks(&hold_b), true).await;
    connect(&a, &b, true).await;
    let repairs = |n: &Node| {
        let sent = n.hooks.stats.sent_counts();
        sent.get("repair_req").copied().unwrap_or(0) + sent.get("repair").copied().unwrap_or(0)
    };
    for lost in [false, true] {
        let lost = lost.then(|| lose_version(&d.0, "dev-b", &ids[1]));
        let (na, nb, bad) = (held_digests(&a), held_digests(&b), uneven(&a));
        let integrity = [&*a, &b].map(integrity_checks);
        hold_a.store(true, Ordering::SeqCst);
        hold_b.store(true, Ordering::SeqCst);
        let started = now_ms();
        let (first, ib) = (a.clone(), b.id());
        let check = tokio::spawn(async move { first.run.check_now(&ib).await });
        wait_until(DONE, "A rechnet", || held_digests(&a) > na).await;
        edit(&a, &ids[0], "von A, während A rechnet");
        edit(&b, &ids[0], "von B, während A rechnet");
        hold_a.store(false, Ordering::SeqCst);
        wait_until(DONE, "B rechnet", || held_digests(&b) > nb).await;
        edit(&b, &ids[0], "von B, während B rechnet");
        hold_b.store(false, Ordering::SeqCst);

        let report = check.await.unwrap().unwrap();
        assert!(uneven(&a) > bad, "verschiedene Stände verglichen");
        assert!(report.equal, "{report:?}");
        assert!(report.differing.is_empty());
        // Die Wiederholung prüft die Datenbanken nicht noch einmal.
        assert_eq!(
            [&*a, &b].map(integrity_checks),
            integrity.map(|n| n + 1),
            "integrity_check je Auftrag und Seite"
        );
        let checked = [(&*a, b.id()), (&b, a.id())]
            .map(|(n, other)| n.peer(&other).unwrap().last_check.unwrap());
        assert!(checked.iter().all(|t| *t >= started), "{checked:?}");
        assert_eq!(report.repaired >= 1, lost.is_some(), "{report:?}");
        if let Some(uid) = lost {
            assert!(has_version(&d.0, "dev-b", &uid));
        } else {
            assert_eq!((repairs(&a), repairs(&b)), (0, 0));
        }
        wait_until(DONE, "gleicher Stand", || a.root() == b.root()).await;
    }
}

/// Kam bis zur Zeitgrenze kein Vergleich zustande, der zählt, weil immer etwas geändert wurde, sagt
/// das ein eigener Fehler. Eine hängende Übertragung meldet weiter `Io(TimedOut)`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn check_discarded_by_edits_has_its_own_error() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 1);
    let sb = twin(&sa, &d.0, "dev-b");
    let (digest, packages) = (flag(false), flag(false));
    let _release = Release(digest.clone());
    let hooks_a = TestHooks {
        hold_digest: Some(digest.clone()),
        check_timeout_ms: Some(2000),
        ..Default::default()
    };
    let hooks_b = TestHooks {
        hold_packages: Some(packages.clone()),
        ..Default::default()
    };
    let a = Arc::new(launch(&d.0, sa, "dev-a", hooks_a, true).await);
    let b = launch(&d.0, sb, "dev-b", hooks_b, true).await;
    connect(&a, &b, true).await;
    let held = held_digests(&a);
    digest.store(true, Ordering::SeqCst);
    let (first, ib) = (a.clone(), b.id());
    let check = tokio::spawn(async move { first.run.check_now(&ib).await });
    wait_until(DONE, "A rechnet", || held_digests(&a) > held).await;
    // B hat Neues, das vorerst nicht bei A ankommt.
    packages.store(true, Ordering::SeqCst);
    edit(&b, &ids[0], "wird gerade geschrieben");
    digest.store(false, Ordering::SeqCst);
    let e = check.await.unwrap().unwrap_err();
    assert!(uneven(&a) >= 1);
    assert!(matches!(e, SyncError::StillEditing), "{e:?}");

    // Danach geht es wieder.
    packages.store(false, Ordering::SeqCst);
    b.run.notify_changed();
    let report = a.run.check_now(&b.id()).await.unwrap();
    assert!(report.equal, "{report:?}");
}

/// Ändert sich etwas während der automatischen gründlichen Prüfung, fällt sie aus: kein Ergebnis,
/// keine Reparatur, und keine Seite hält sich für geprüft. Nach der Ruhezeit kommt sie wieder.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn automatic_check_with_an_edit_does_not_count() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 2);
    let sb = twin(&sa, &d.0, "dev-b");
    let (hold_a, hold_b) = (flag(true), flag(true));
    let _release = (Release(hold_a.clone()), Release(hold_b.clone()));
    let hooks = |hold: &Arc<AtomicBool>| TestHooks {
        hold_digest: Some(hold.clone()),
        auto_check_quiet_ms: Some(300),
        ..Default::default()
    };
    let a = launch(&d.0, sa, "dev-a", hooks(&hold_a), true).await;
    let b = launch(&d.0, sb, "dev-b", hooks(&hold_b), true).await;
    pair(&a, &b).await;
    let (ia, ib) = (a.id(), b.id());
    let checked =
        || [(&a, &ib), (&b, &ia)].map(|(n, other)| n.peer(other).unwrap().last_check.is_some());
    let done = || a.hooks.stats.checks_done.load(Ordering::SeqCst);
    b.connect(&a);
    wait_until(DONE, "A rechnet", || held_digests(&a) == 1).await;
    edit(&b, &ids[0], "von B, während A rechnet");
    hold_a.store(false, Ordering::SeqCst);
    wait_until(DONE, "B rechnet", || held_digests(&b) == 1).await;
    hold_a.store(true, Ordering::SeqCst);
    hold_b.store(false, Ordering::SeqCst);

    wait_until(DONE, "A rechnet wieder", || held_digests(&a) == 2).await;
    assert_eq!((uneven(&a), done()), (1, 0));
    assert_eq!(checked(), [false, false]);
    hold_a.store(false, Ordering::SeqCst);
    wait_until(DONE, "geprüft", || done() == 1).await;
    assert_eq!(checked(), [true, true]);
    for n in [&a, &b] {
        assert_eq!(n.hooks.stats.sent_counts().get("repair_req"), None);
    }
    assert_eq!(a.root(), b.root());
}

/// Fehlte einer Seite bei der Prüfung eine Anhangdatei und kommt sie danach von einem dritten Gerät
/// an, ist der Unterschied erledigt, ohne dass sich ein Vektor ändert: Es wird nach der Ruhezeit
/// noch einmal geprüft, aber nur dann. A prüft; die Datei fehlt B oder A selbst.
async fn checked_again_when_the_file_arrives(missing_at_a: bool) {
    let d = tmp("check");
    let content = bytes(70_000, 11);
    let (owner, other) = match missing_at_a {
        true => ("dev-b", "dev-a"),
        false => ("dev-a", "dev-b"),
    };
    let mut full = open_lib(&d.0, owner);
    full.ensure_library_id().unwrap();
    let hash = attach(&mut full, "Plan.bin", &content, now_ms() - MIN);
    let empty = twin(&full, &d.0, other);
    let sc = twin(&full, &d.0, "dev-c");
    copy_dir(
        &d.0.join(owner).join("attachments"),
        &d.0.join("dev-c/attachments"),
    );
    // Vom Gegenüber kommt die Datei immer falsch an: Wem sie fehlt, der gibt auf.
    let hooks = || TestHooks {
        corrupt_every_chunk: true,
        auto_check_quiet_ms: Some(300),
        ..Default::default()
    };
    let full = launch(&d.0, full, owner, hooks(), true).await;
    let empty = launch(&d.0, empty, other, hooks(), true).await;
    let c = launch(&d.0, sc, "dev-c", TestHooks::default(), true).await;
    let (a, b) = match missing_at_a {
        true => (&empty, &full),
        false => (&full, &empty),
    };
    connect(a, b, true).await;
    assert_ne!(a.root(), b.root());
    let done = || a.hooks.stats.checks_done.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(done(), 1, "ohne Änderung keine weitere Prüfung");

    // `full` hat nur diese eine Sitzung; `empty` prüft womöglich auch mit C.
    pair(&c, &empty).await;
    let sent = |n: &Node| n.hooks.stats.sent_counts().get("files_arrived").copied();
    let roots = || full.hooks.stats.sent_counts()["digest_root"];
    let before = roots();
    empty.connect(&c);
    wait_until(DONE, "Anhang von C", || {
        att_bytes(&empty.store.lock().unwrap(), &hash).is_some()
    })
    .await;
    wait_until(DONE, "erneut geprüft", || roots() > before).await;
    assert_eq!(a.root(), b.root());
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(roots(), before + 1);
    assert_eq!(sent(a), None);
    assert_eq!(sent(b), (!missing_at_a).then_some(1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn difference_is_checked_again_when_the_file_arrives_there() {
    checked_again_when_the_file_arrives(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn difference_is_checked_again_when_the_file_arrives_here() {
    checked_again_when_the_file_arrives(true).await;
}

/// `stop` beendet eine laufende Berechnung oder wartet auf sie; danach ist die Leseverbindung zu.
/// Ein Fehler der Gegenstelle ist das nicht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stop_ends_a_running_check() {
    // Einmal endet sie, während `stop` noch auf die Sitzung wartet, einmal erst danach.
    for delay in [300, 4000] {
        let d = tmp("check");
        let (sa, _) = library(&d.0, 20);
        let sb = twin(&sa, &d.0, "dev-b");
        let hold = flag(true);
        let _release = Release(hold.clone());
        let hooks = TestHooks {
            hold_digest: Some(hold.clone()),
            ..Default::default()
        };
        let a = launch(&d.0, sa, "dev-a", hooks, true).await;
        let b = launch(&d.0, sb, "dev-b", TestHooks::default(), true).await;
        pair(&a, &b).await;
        b.connect(&a);
        let ib = b.id();
        wait_until(DONE, "A rechnet", || held_digests(&a) == 1).await;
        let release = tokio::spawn({
            let hold = hold.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                hold.store(false, Ordering::SeqCst);
            }
        });
        let store = a.store.clone();
        a.run.stop().await;
        assert!(!hold.load(Ordering::SeqCst), "stop kam zu früh zurück");
        let peers = store.lock().unwrap().sync_peers().unwrap();
        let peer = peers.iter().find(|p| p.device_id == ib).unwrap();
        assert_eq!(peer.last_error, "");
        // SQLite löscht das WAL, wenn die letzte Verbindung schließt.
        *store.lock().unwrap() = Store::placeholder().unwrap();
        assert!(!d.0.join("dev-a/weile.db-wal").exists());
        release.await.unwrap();
        b.run.stop().await;
    }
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
    let e = a.run.check_now(&b.id()).await.unwrap_err();
    assert!(matches!(&e, SyncError::Io(e) if e.kind() == std::io::ErrorKind::TimedOut));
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

/// Schnell prüfen; Reparaturen im Abstand `repair` (sonst wie im Betrieb).
fn quick(repair: Option<u64>) -> TestHooks {
    TestHooks {
        auto_check_quiet_ms: Some(300),
        auto_repair_ms: repair,
        ..TestHooks::default()
    }
}

fn sent(n: &Node, kind: &str) -> usize {
    let sent = n.hooks.stats.sent_counts();
    sent.get(kind).copied().unwrap_or(0)
}

/// Letztes Ergebnis beider Seiten: gleich, repariert, offen.
fn outcomes(a: &Node, b: &Node) -> [Option<(bool, usize, usize)>; 2] {
    [(a, b.id()), (b, a.id())].map(|(n, other)| {
        let r = n.run.last_report(&other)?;
        Some((r.equal, r.repaired, r.open))
    })
}

/// Ein Schaden heilt ohne Zutun, gleich auf welcher Seite; bis dahin meldet keine Seite einen
/// Unterschied, und danach kennen beide das Ergebnis.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn automatic_check_repairs_by_itself() {
    for damaged in ["dev-a", "dev-b"] {
        let d = tmp("check");
        let (sa, ids) = library(&d.0, 2);
        let sb = twin(&sa, &d.0, "dev-b");
        let a = launch(&d.0, sa, "dev-a", quick(None), true).await;
        let b = launch(&d.0, sb, "dev-b", quick(None), true).await;
        connect(&a, &b, true).await;
        let uid = lose_version(&d.0, damaged, &ids[0]);
        // Eine Änderung stößt die kurze Prüfung an.
        note(&mut b.store.lock().unwrap(), "neu", now_ms());
        b.run.notify_changed();
        wait_until(DONE, "von selbst repariert", || {
            let now = outcomes(&a, &b);
            for (equal, _, open) in now.into_iter().flatten() {
                assert!(equal && open == 0, "vorläufiger Unterschied gemeldet");
            }
            now.iter().all(|o| o.is_some_and(|(_, n, _)| n >= 1))
        })
        .await;
        assert!(has_version(&d.0, damaged, &uid));
        assert_eq!(a.root(), b.root());
        assert_eq!((sent(&a, "repair_req"), sent(&b, "repair_req")), (1, 0));
        let [ra, rb] = [(&a, b.id()), (&b, a.id())].map(|(n, o)| n.run.last_report(&o).unwrap());
        assert_eq!((ra.documents, ra.checked_at), (3, rb.checked_at));
        assert_eq!(rb.documents, 3);
    }
}

/// Der nächste Schaden innerhalb der Frist wartet; gemeldet wird er so lange nicht.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn automatic_repair_has_a_limit() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 2);
    let sb = twin(&sa, &d.0, "dev-b");
    let a = launch(&d.0, sa, "dev-a", quick(None), true).await;
    let b = launch(&d.0, sb, "dev-b", quick(None), true).await;
    connect(&a, &b, true).await;
    lose_version(&d.0, "dev-b", &ids[0]);
    assert_eq!(a.run.check_now(&b.id()).await.unwrap().repaired, 1);
    let uid = lose_version(&d.0, "dev-b", &ids[1]);
    let done = || a.hooks.stats.checks_done.load(Ordering::SeqCst);
    let before = done();
    note(&mut b.store.lock().unwrap(), "neu", now_ms());
    b.run.notify_changed();
    wait_until(DONE, "kurz geprüft", || done() > before).await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!((done(), sent(&a, "repair_req")), (before + 1, 1));
    assert!(!has_version(&d.0, "dev-b", &uid));
    assert_eq!(outcomes(&a, &b), [Some((true, 1, 0)); 2]);
}

/// Ist die Frist um, folgt die Reparatur ohne eine weitere Änderung.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn postponed_repair_follows_by_itself() {
    let d = tmp("check");
    let (sa, ids) = library(&d.0, 2);
    let sb = twin(&sa, &d.0, "dev-b");
    let a = launch(&d.0, sa, "dev-a", quick(Some(2500)), true).await;
    let b = launch(&d.0, sb, "dev-b", quick(None), true).await;
    connect(&a, &b, true).await;
    a.run.check_now(&b.id()).await.unwrap();
    lose_version(&d.0, "dev-b", &ids[0]);
    assert_eq!(a.run.check_now(&b.id()).await.unwrap().repaired, 1);
    let uid = lose_version(&d.0, "dev-b", &ids[1]);
    note(&mut b.store.lock().unwrap(), "neu", now_ms());
    b.run.notify_changed();
    wait_until(DONE, "nachgeholt", || has_version(&d.0, "dev-b", &uid)).await;
    wait_until(DONE, "beide wissen es", || {
        a.root() == b.root() && outcomes(&a, &b).iter().all(|o| o.is_some_and(|o| o.0))
    })
    .await;
}

/// Was sich nicht beheben lässt, melden beide Seiten einmal; danach ist Ruhe, und die Seiten schaukeln
/// sich nicht auf.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unrepairable_difference_is_reported_once() {
    let d = tmp("check");
    let (mut sa, _) = library(&d.0, 1);
    attach(&mut sa, "Plan.bin", &bytes(70_000, 11), now_ms() - MIN);
    let sb = twin(&sa, &d.0, "dev-b");
    // Der Anhang kommt immer falsch an.
    let hooks = || TestHooks {
        corrupt_every_chunk: true,
        ..quick(Some(300))
    };
    let a = launch(&d.0, sa, "dev-a", hooks(), true).await;
    let b = launch(&d.0, sb, "dev-b", hooks(), true).await;
    connect(&a, &b, true).await;
    wait_until(DONE, "beide kennen den Unterschied", || {
        outcomes(&a, &b) == [Some((false, 0, 1)); 2]
    })
    .await;
    let [ra, rb] = [(&a, b.id()), (&b, a.id())].map(|(n, o)| n.run.last_report(&o).unwrap());
    assert_eq!((ra.differing.len(), rb.differing.len()), (1, 0));
    // Reichlich Zeit für weitere Prüfungen.
    tokio::time::sleep(Duration::from_millis(2000)).await;
    assert_eq!((sent(&a, "repair_req"), sent(&b, "repair_req")), (1, 0));
    assert_eq!((sent(&a, "check_done"), sent(&b, "check_done")), (1, 0));
    let [na, nb] = [(&a, b.id()), (&b, a.id())].map(|(n, o)| n.run.last_report(&o).unwrap());
    assert_eq!((na.number, nb.number), (ra.number, rb.number));
}
