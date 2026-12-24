//! Sitzung zwischen zwei gekoppelten Geräten: Abgleich, Bestätigung, Wiederaufnahme und
//! laufendes Nachschieben.
//!
//! Ablauf auf beiden Seiten gleich:
//! 1. **Begrüßung.** Jede Seite schickt `Hello` mit ihrem Versionsvektor und liest das der
//!    Gegenstelle. Wer die Gegenstelle ist, steht schon vorher fest: Fingerabdruck aus dem
//!    TLS-Handshake → Zeile in `sync_peers`. Die Gerätekennung im `Hello` muss zu dieser Zeile
//!    passen, sonst Abweisung; das `Hello` bestimmt nie die Identität. Verschiedene Versionen →
//!    `last_error` vermerken, `Error`/`Bye`, nichts einspielen.
//! 2. **Pakete.** Jede Seite schickt, was der anderen laut deren Vektor fehlt
//!    (`export_changes`, höchstens 500 Einträge, kleiner, falls der Rahmen sonst über 16 MiB
//!    käme), immer nur ein Paket zugleich. Der Empfänger spielt es ein und antwortet mit
//!    `Ack { covers, vector }` (`vector` = eigener Stand danach, nur für das Aufräumen von
//!    Anhängen, siehe `Node::set_synced`); erst dann rückt der Sender seinen Stand vor und
//!    schreibt `acked` in die Zeile der Gegenstelle. Reißt die Verbindung vor dem `Ack` ab, wird das Paket beim nächsten
//!    Mal anhand des dann gemeldeten Vektors neu geschickt (Einspielen ist idempotent).
//!    Weiterleitung ergibt sich von selbst: Der Vektor enthält alle Ursprungsgeräte. Reicht der
//!    eigene Vektor weiter als die noch vorhandenen Einträge (endgültig gelöscht), geht ein
//!    Paket ohne Einträge, dessen `covers` diesen Rest nennt.
//! 3. **Wünsche.** Ist die Seite auf dem Stand der Gegenstelle, fragt sie `objects_to_request` einzeln
//!    per `Want` ab. Die Antwort ist eine Folge von `Objects`-Rahmen unter der Rahmengrenze,
//!    beendet von einem `Objects` ohne Einträge; passt eine einzelne Version nicht in einen
//!    Rahmen, antwortet die Gegenstelle mit `Error { code: "too_large" }` (vermerkt, nicht
//!    gemerkt, Sitzung läuft weiter). Liefert die Gegenstelle nichts, was den Wunsch erfüllt, und
//!    gilt das für alle verbundenen Gegenstellen, wird das Objekt mit `mark_unservable` gemerkt.
//!    Nach „Behalten“ könnte auch ein Objekt unvollständig sein, dem man es nicht ansieht; danach
//!    wird jede Gegenstelle einmal gefragt (`mark_asked`), auch eine, die erst später kommt.
//!    Eingespielt wird nur, was der eigene Versionsvektor schon deckt (`import_repair`): Der
//!    Vektor heißt „alles bis hier über den Paketstrom erhalten“ und darf durch eine Antwort nicht
//!    steigen, sonst überspränge ein späterer Abgleich Einträge, die noch unterwegs sind. Enthielt
//!    die Antwort Neueres, gilt der Wunsch nicht als gescheitert; nach dem nächsten Paket wird
//!    wieder gefragt.
//! 4. **Anhänge.** Fehlende Anhangdateien holt die Sitzung stückweise (`attachments`).
//! 5. **Laufend.** Die Verbindung bleibt offen; alle `poll_ms` und sofort nach
//!    `Running::notify_changed` wird der eigene Vektor neu geprüft und Neues nachgeschoben.
//! 6. **Prüfung.** Beim Verbinden und danach nach 30 s ohne Änderung (U5) vergleicht die Seite
//!    mit der kleineren Gerätekennung die Wurzel und repariert bei einem Unterschied, höchstens
//!    einmal je 24 h gründlich; dazu Aufträge von `Running::check_now` und `resync_all` (`check`).
//!
//! Geschrieben wird in einer eigenen Aufgabe, gelesen in einer anderen (Puffer: 4 Nachrichten);
//! die Sitzung wartet nie auf das Schreiben, deshalb blockieren sich zwei Seiten nicht, die
//! gleichzeitig viel senden. An die Gegenstelle geht bei Fehlern nur die Art; den Text bildet jede
//! Seite selbst (`msg::peer_error`).
//!
//! **Lebenszeichen.** Eine Gegenstelle, die verschwindet, ohne die Verbindung zu schließen
//! (Laptop zugeklappt, WLAN gewechselt), fällt nur dadurch auf, dass nichts mehr kommt. Die
//! Schreibaufgabe schickt deshalb `Ping`, sobald sie [`PING_EVERY`] lang nichts geschrieben hat,
//! unabhängig davon, womit die Sitzung beschäftigt ist; eine Antwort gibt es nicht. Beim
//! Empfänger zählt jedes gelesene Byte ([`Alive`]): Kommt [`DEAD_AFTER`] lang keines, endet die
//! Sitzung mit `Io(TimedOut)` ohne Abschied, der Platz wird frei. Solange die Leseaufgabe eine
//! Nachricht nicht übergeben kann (Puffer voll, langes Einspielen), liest sie nicht, und die
//! Frist läuft nicht; danach beginnt sie neu. Beim Schnappschuss für einen Beitretenden gibt es
//! keine Schreibaufgabe; dort begrenzt [`Moving`] das Schreiben auf dieselbe Frist.
//!
//! **Beitritt.** Meldet die Gegenstelle in der Begrüßung `joining`, gibt es keinen Abgleich: Sie
//! bekommt auf `SnapshotReq` den Schnappschuss (`join::serve_snapshot`) oder nimmt mit `Leave`
//! ihre Kopplung zurück (gescheiterter Beitritt), dann ist Schluss. Wie
//! bei der Anmeldung einer Sitzung wird vorher geprüft, ob sie inzwischen entfernt wurde
//! (Vergessens-Zähler und, unter derselben Sperre wie das Erzeugen, `sync_peers`); wird sie
//! während der Übertragung entfernt, bricht die Übertragung ab.
//!
//! **Verlassen.** `Leave` entfernt die Gegenstelle **dieser** TLS-Sitzung (nie eine genannte) im
//! ganzen Verbund. Ist das gespeichert, geht `Left` als Bestätigung zurück (`Node::peer_left`),
//! dann `Bye`.
//! `Bye` allein bestätigt nichts. Wer sich verabschiedet, liest noch kurz weiter und beantwortet
//! auch ein `Leave`, das sich mit seinem `Bye` gekreuzt hat.
//!
//! **`last_sync`** wird gesetzt (Übergang in den Zustand „abgeglichen“, nicht bei jeder Abfrage),
//! wenn auf dieser Seite gleichzeitig gilt:
//! - kein Paket unterwegs, und der Vektor, den die Gegenstelle nachweislich hat (Begrüßung, ihre
//!   `Ack`s, die `covers` ihrer Pakete), deckt den eigenen Vektor: Sie hat alles bestätigt, was
//!   dieses Gerät hat;
//! - der eigene Vektor deckt diesen Vektor der Gegenstelle: Dieses Gerät hat alles eingespielt und
//!   bestätigt, was die Gegenstelle gemeldet hat;
//! - kein Wunsch offen, kein Anhang unterwegs und keiner mehr bei dieser Gegenstelle anzufordern.
//!
//! Beide Seiten prüfen das jeweils für sich; zusammen heißt das: beide Vektoren sind gleich und
//! von der jeweils anderen Seite bestätigt. Eine Änderung, die die Gegenstelle in diesem Moment
//! erst anlegt, kann es immer geben; sie kommt mit dem nächsten Paket.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, ReadBuf, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_rustls::TlsStream;
use weile_core::{
    tr, ChangeKind, ChangePackage, ObjectRequest, PackageEntry, SyncObject, SyncPeer,
};

use crate::attachments::Fetch;
use crate::check::{CheckState, Job, AUTO_CHECK_QUIET};
use crate::frame::{encode, read_msg, read_small, write_frame, write_msg, MAX_FRAME};
use crate::hello::{check_hello, clean_name, clean_version, valid_device_id, Hello, HelloOutcome};
use crate::msg::{peer_error, rejected_by_peer, Msg};
use crate::node::{
    lock_plain, not_paired, now_ms, older_copy_here, older_copy_there, with_store, Node,
    PeerProblem, PeerState, Registration, HANDSHAKE_TIMEOUT, LEAVE_WAIT,
};
use crate::{RejectCode, Result, SyncError};

/// Höchstens so viele Einträge je Paket.
pub(crate) const MAX_ENTRIES: usize = 500;
/// Höchstens so viele Objekte je `Want`.
const MAX_WANT: usize = 64;
/// Eingegangene, noch nicht bearbeitete Nachrichten (je höchstens 16 MiB). Die Sitzung liest
/// laufend (geschrieben wird in einer eigenen Aufgabe); ist der Puffer voll, staut der
/// Lesevorgang und damit die Gegenstelle.
const INCOMING_QUEUE: usize = 4;
/// Fragt die Gegenstelle weiter, obwohl so viele Bytes noch ungeschrieben sind, wird abgebrochen.
pub(crate) const MAX_QUEUED: usize = 64 * 1024 * 1024;
/// Fehlerart: Eine gewünschte Version passt nicht in einen Rahmen.
const TOO_LARGE: &str = "too_large";
/// So lange wird nach `Bye` oder einer Abweisung noch auf das Ende der Gegenstelle gewartet.
pub(crate) const FAREWELL: Duration = Duration::from_secs(1);
/// Hat die Schreibaufgabe so lange nichts geschrieben, schickt sie ein Lebenszeichen.
pub(crate) const PING_EVERY: Duration = Duration::from_secs(10);
/// So lange ohne ein empfangenes Byte, dann gilt die Verbindung als tot.
pub(crate) const DEAD_AFTER: Duration = Duration::from_secs(30);

pub(crate) type Io = TlsStream<TcpStream>;

/// Führt eine Sitzung über eine festgenagelte TLS-Verbindung. `peer_fp` stammt aus dem
/// Handshake; `initiated` = dieses Gerät hat die Verbindung aufgebaut (unter `address`).
/// Fehler werden in `last_error` der Gegenstelle vermerkt.
pub(crate) async fn run(
    node: Arc<Node>,
    io: Io,
    peer_fp: String,
    initiated: bool,
    address: Option<SocketAddr>,
) -> Result<()> {
    // Vor dem Nachschlagen: Wird die Gegenstelle danach entfernt, weist `register` ab.
    let since = node.forget_mark();
    let fp = peer_fp.clone();
    let peer = with_store(&node.store, move |s| Ok(s.peer_by_fingerprint(&fp)?))
        .await?
        .ok_or_else(not_paired)?;
    let result = session(&node, io, &peer, initiated, address, since).await;
    match &result {
        Err(e) if node.stopped_by(e) => return Ok(()),
        Err(e) => node.record_error(&peer.device_id, e).await,
        Ok(()) => {}
    }
    result
}

async fn session(
    node: &Arc<Node>,
    io: Io,
    peer: &SyncPeer,
    initiated: bool,
    address: Option<SocketAddr>,
    since: u64,
) -> Result<()> {
    let (mut r, mut w) = tokio::io::split(io);
    let own = node.hello(true).await?;
    let theirs = exchange_hello(&mut r, &mut w, &own).await?;
    let theirs = match checked_hello(theirs, peer) {
        Ok(h) => h,
        Err(e) => {
            if !initiated {
                node.count_rejected(Some(&peer.device_id));
            }
            farewell_early(&mut w, &mut r, Some(&e)).await;
            return Err(e);
        }
    };
    // Beschädigte eigene Datenbank: nichts abgleichen und keinen Schnappschuss liefern, sonst
    // verteilt sich der Schaden.
    if let Err(e) = node.check_damaged() {
        farewell_early(&mut w, &mut r, Some(&e)).await;
        return Err(e);
    }
    let now = now_ms();
    let (name, app, schema) = (
        theirs.name.clone(),
        theirs.app_version.clone(),
        theirs.schema_version,
    );
    match check_hello(&own, &theirs) {
        Err(e) => {
            if !initiated {
                node.count_rejected(Some(&peer.device_id));
            }
            farewell_early(&mut w, &mut r, Some(&e)).await;
            return Err(e);
        }
        Ok(HelloOutcome::Paused(text)) => {
            node.note_hello(&peer.device_id, Some(text.clone()), None);
            // Versionen der Gegenstelle für die Statusanzeige; der Text landet über den Fehler in
            // `last_error`.
            node.update_peer(&peer.device_id, move |p| {
                p.name = name;
                p.app_version = app;
                p.schema_version = schema;
                p.last_seen = Some(now);
            })
            .await?;
            let e = SyncError::Paused(text);
            farewell_early(&mut w, &mut r, Some(&e)).await;
            return Err(e);
        }
        Ok(HelloOutcome::Ok { clock_skew_ms }) => {
            // Für die Statusanzeige (Hinweis ab 5 min); „pausiert“ ist vorbei.
            node.note_hello(&peer.device_id, None, Some(clock_skew_ms));
        }
    }
    // Sicherheitsnetz (R23): Eine Seite ist hinter ihrem eigenen Protokoll. Beide Seiten sehen
    // dieselben Vektoren und pausieren gleich; die Gegenstelle bildet ihren Text selbst.
    if !theirs.joining {
        if let Some((device, text)) = behind_own_history(&own, &theirs, &name) {
            node.note_hello(&peer.device_id, Some(text.clone()), None);
            farewell_early(&mut w, &mut r, None).await;
            return Err(SyncError::BehindOwnHistory { device, text });
        }
    }
    if theirs.joining {
        // Beitritt: nur der Schnappschuss, kein Abgleich und keine Anmeldung als Sitzung. Wie
        // `register`: Wurde die Gegenstelle seit dem Nachschlagen entfernt, gibt es nichts.
        if let Some(hold) = node.hooks.hold_before_snapshot.as_ref() {
            node.hooks
                .stats
                .held_before_snapshot
                .fetch_add(1, Ordering::SeqCst);
            while hold.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        if node.forgotten_since(&peer.device_id, since) {
            let e = not_paired();
            farewell_early(&mut w, &mut r, Some(&e)).await;
            return Err(e);
        }
        return crate::join::serve_snapshot(node, w, r, peer, since).await;
    }

    let initiator = if initiated {
        node.device_id.clone()
    } else {
        peer.device_id.clone()
    };
    if let Some(hold) = node.hooks.hold_before_register.as_ref() {
        node.hooks
            .stats
            .held_before_register
            .fetch_add(1, Ordering::SeqCst);
        while hold.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    let (out_tx, out_rx) = mpsc::unbounded_channel();
    let reg = match node.register(&peer.device_id, &initiator, since, out_tx.clone()) {
        Ok(Some(reg)) => reg,
        // Die Verbindung in die Gegenrichtung bleibt. Die Gegenstelle kann diese hier schon für
        // ihre Sitzung gehalten und sich darüber abgemeldet haben.
        Ok(None) => {
            return farewell_duplicate(node, &mut w, &mut r, &peer.fingerprint).await;
        }
        Err(e) => {
            farewell_early(&mut w, &mut r, Some(&e)).await;
            return Err(e);
        }
    };
    // Abwehr in der Tiefe: Die Gegenstelle ist auch jetzt noch gekoppelt.
    let fp = peer.fingerprint.clone();
    if with_store(&node.store, move |s| Ok(s.peer_by_fingerprint(&fp)?))
        .await?
        .is_none()
    {
        drop(reg);
        let e = not_paired();
        farewell_early(&mut w, &mut r, Some(&e)).await;
        return Err(e);
    }
    let mut reg = reg;
    let problems = node.problems.clone();
    node.update_peer(&peer.device_id, move |p| {
        lock_plain(&problems).remove(&p.device_id);
        p.name = name;
        p.app_version = app;
        p.schema_version = schema;
        p.last_seen = Some(now);
        p.last_error.clear();
        if let Some(a) = address {
            p.address = a.to_string();
        }
    })
    .await?;

    let (tx, rx) = mpsc::channel(INCOMING_QUEUE);
    let ping_every = node.ping_every();
    let reader = Abort(tokio::spawn(read_loop(
        Alive::new(r, node.dead_after()),
        tx,
    )));
    let queued = Arc::new(AtomicUsize::new(0));
    let writer = tokio::spawn(write_loop(w, out_rx, queued.clone(), ping_every));
    let jobs = reg.jobs.take().expect("Auftragskanal der Anmeldung");
    let att_progress = reg.att_progress.clone();
    let reported = theirs.vector.clone();
    let mut ex = Exchange {
        node: node.clone(),
        peer: peer.device_id.clone(),
        peer_fp: peer.fingerprint.clone(),
        conn: reg.conn,
        out: out_tx,
        queued,
        writer,
        writer_done: false,
        rx,
        known: theirs
            .vector
            .into_iter()
            .filter(|(d, _)| !d.is_empty())
            .collect(),
        reported,
        own: BTreeMap::new(),
        in_flight: None,
        in_flight_wakes: false,
        nothing_to_send: false,
        want: None,
        asked: Vec::new(),
        deferred: BTreeSet::new(),
        want_ahead: 0,
        check_wants: true,
        in_sync: false,
        first_check_done: false,
        quiet_deadline: None,
        quiet_vectors: Default::default(),
        fetch: Fetch::new(),
        jobs,
        jobs_closed: false,
        att_progress,
        check: CheckState::default(),
    };
    let result = match ex.run(reg).await {
        Err(SyncError::Core(weile_core::Error::LogTaken { origin, seq })) => {
            Err(ex.older_copy(origin, Some(seq)).await)
        }
        r => r,
    };
    if let Err(e) = node.settle_wants().await {
        eprintln!("weile-sync: Wünsche nicht gemerkt: {e}");
    }
    ex.note_unrepaired(&result).await;
    ex.fail_jobs(&result);
    if let Err(e) = &result {
        if !matches!(e, SyncError::Io(_)) {
            // Nur die Art geht an die Gegenstelle; Einzelheiten bleiben in `last_error` auf
            // diesem Gerät.
            let _ = ex.send(&error_msg(e));
        }
        // Eine tote Verbindung bekommt keinen Abschied: Es liest niemand mehr.
        if !timed_out(e) {
            ex.close().await;
            // Weiterlesen, bis auch die Gegenstelle fertig ist: Bliebe Ungelesenes liegen, risse die
            // Verbindung ab, und die Meldung von eben ginge verloren.
            ex.drain(false, FAREWELL).await;
        }
    }
    drop(reader);
    result
}

/// Prüft nach der Begrüßung, ob eine Seite hinter ihrem eigenen Protokoll ist: Die Gegenstelle
/// kennt von diesem Gerät mehr als es selbst, oder dieses Gerät kennt von der Gegenstelle mehr
/// als sie selbst. Im Betrieb kommt das nie vor (was andere von einem Gerät wissen, stammt von
/// ihm); es heißt, dass eine Bibliothek unter derselben Gerätekennung einen älteren Stand hat
/// (Kopie, von Hand zurückkopierte Sicherung). Neue Einträge dieser Seite bekämen `seq`, die die
/// andere schon kennt, und kämen nie an. Dann pausiert der Abgleich mit Text, sonst `None`.
/// Zurückspielen über die App und Beitreten geben dem Gerät eine neue Kennung; dort greift das
/// nie (R23).
fn behind_own_history(own: &Hello, theirs: &Hello, name: &str) -> Option<(String, String)> {
    let seq = |h: &Hello, d: &str| h.vector.get(d).copied().unwrap_or(0);
    if seq(theirs, &own.device_id) > seq(own, &own.device_id) {
        return Some((own.device_id.clone(), older_copy_here(name)));
    }
    if seq(own, &theirs.device_id) > seq(theirs, &theirs.device_id) {
        return Some((theirs.device_id.clone(), older_copy_there(name)));
    }
    None
}

/// Fehlermeldung für die Gegenstelle: nur die Art (siehe `msg::peer_error`).
pub(crate) fn error_msg(e: &SyncError) -> Msg {
    let code = match e {
        SyncError::BehindOwnHistory { device, .. } => {
            return Msg::Behind {
                device: device.clone(),
            }
        }
        SyncError::Paused(_) => "paused",
        SyncError::Rejected { code: Some(c), .. } => c.wire(),
        SyncError::Rejected { code: None, .. } => "rejected",
        SyncError::Protocol(_) => "protocol",
        SyncError::Damaged(_) => "integrity",
        SyncError::Core(_) => "import",
        _ => "error",
    };
    Msg::Error { code: code.into() }
}

/// Begrüßung der Gegenstelle prüfen und bereinigen: Kennung muss die gekoppelte sein.
pub(crate) fn checked_hello(mut h: Hello, peer: &SyncPeer) -> Result<Hello> {
    if !valid_device_id(&h.device_id) || h.device_id != peer.device_id {
        return Err(SyncError::rejected_as(
            RejectCode::DeviceIdChanged,
            tr!(
                "Das andere Gerät meldet sich unter einer neuen Gerätekennung. Bitte neu koppeln.",
                "The other device reports a new device ID. Please pair again."
            ),
        ));
    }
    h.name = clean_name(&h.name);
    h.app_version = clean_version(&h.app_version);
    Ok(h)
}

/// Begrüßung der Gegenstelle (kleine Rahmengrenze, siehe `frame`).
async fn read_hello<R: AsyncRead + Unpin>(r: &mut R) -> Result<Hello> {
    match read_small(r).await? {
        Msg::Hello(h) => Ok(h),
        Msg::Error { code } => Err(peer_error(&code)),
        _ => Err(SyncError::Protocol(tr!(
            "Begrüßung erwartet",
            "Expected a hello message"
        ))),
    }
}

/// Schickt die eigene Begrüßung und liest die der Gegenstelle.
///
/// Bei TLS 1.3 ist der Handshake für die verbindende Seite fertig, bevor die andere ihren
/// Schlüssel geprüft hat. Kennt die ihn nicht, zeigt sich das erst hier, und oft scheitert dann
/// schon das Schreiben, weil sie die Verbindung geschlossen hat. Der Grund steht in dem, was sie
/// vorher geschickt hat: Deshalb wird trotzdem gelesen, und der Fehler von dort geht vor.
pub(crate) async fn exchange_hello<R, W>(r: &mut R, w: &mut W, own: &Hello) -> Result<Hello>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let written = write_msg(w, &Msg::Hello(own.clone())).await;
    match tokio::time::timeout(HANDSHAKE_TIMEOUT, read_hello(r)).await {
        Ok(Ok(theirs)) => written.map(|()| theirs),
        Ok(Err(SyncError::Io(e))) if key_refused(&e) => {
            Err(rejected_by_peer(RejectCode::UnknownThere))
        }
        Ok(Err(e)) => Err(e),
        Err(_) => Err(written.err().unwrap_or_else(|| {
            SyncError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                tr!("Keine Begrüßung erhalten", "No hello received"),
            ))
        })),
    }
}

/// Hat die Gegenstelle den Schlüssel dieses Geräts abgewiesen? Das meldet ihr Prüfer
/// (`tls::PeerVerifier`) als `access_denied`.
fn key_refused(e: &std::io::Error) -> bool {
    matches!(
        e.get_ref().and_then(|e| e.downcast_ref()),
        Some(rustls::Error::AlertReceived(
            rustls::AlertDescription::AccessDenied
        ))
    )
}

/// Vor dem Austausch beenden: `Error` (nur die Art, wenn `e` gesetzt), `Bye`, Schreibseite
/// schließen und kurz auf das Ende der Gegenstelle warten, damit die Nachrichten nicht durch ein
/// Zurücksetzen der Verbindung verloren gehen. Kommt schon das Schreiben nicht durch, gibt es
/// nichts abzuwarten.
pub(crate) async fn farewell_early<W: AsyncWrite + Unpin>(
    w: &mut W,
    r: &mut ReadHalf<Io>,
    e: Option<&SyncError>,
) {
    if let Some(e) = e {
        if write_msg(w, &error_msg(e)).await.is_err() {
            return;
        }
    }
    if write_msg(w, &Msg::Bye).await.is_err() {
        return;
    }
    let _ = w.shutdown().await;
    let _ = tokio::time::timeout(FAREWELL, async {
        for _ in 0..8 {
            if read_small(r).await.is_err() {
                break;
            }
        }
    })
    .await;
}

/// Beendet eine überzählige Verbindung. Kommt darüber noch ein `Leave`, gilt es und wird bestätigt;
/// die Schreibseite bleibt deshalb so lange offen.
async fn farewell_duplicate(
    node: &Node,
    w: &mut WriteHalf<Io>,
    r: &mut ReadHalf<Io>,
    peer_fp: &str,
) -> Result<()> {
    // Ist die Verbindung schon weg, ist das kein Fehler der Gegenstelle: Es gibt ja eine andere.
    let _ = write_msg(w, &Msg::Bye).await;
    let until = tokio::time::Instant::now() + FAREWELL;
    while let Ok(Ok(m)) = tokio::time::timeout_at(until, read_small(r)).await {
        if m == Msg::Leave {
            node.peer_left(peer_fp).await?;
            let _ = write_msg(w, &Msg::Left).await;
        }
    }
    let _ = w.shutdown().await;
    Ok(())
}

fn timed_out(e: &SyncError) -> bool {
    matches!(e, SyncError::Io(io) if io.kind() == std::io::ErrorKind::TimedOut)
}

/// Leseseite mit Frist: Jedes empfangene Byte zählt als Lebenszeichen, auch mitten im Rahmen.
/// Kommt `limit` lang keines, scheitert das Lesen mit `TimedOut`.
pub(crate) struct Alive<R> {
    inner: R,
    limit: Duration,
    deadline: Pin<Box<tokio::time::Sleep>>,
}

impl<R> Alive<R> {
    pub(crate) fn new(inner: R, limit: Duration) -> Alive<R> {
        Alive {
            inner,
            limit,
            deadline: Box::pin(tokio::time::sleep(limit)),
        }
    }

    /// Die Frist beginnt neu.
    pub(crate) fn restart(&mut self) {
        let at = tokio::time::Instant::now() + self.limit;
        self.deadline.as_mut().reset(at);
    }
}

/// Die Gegenstelle ist verstummt.
fn silent() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::TimedOut,
        tr!(
            "Die Gegenstelle meldet sich nicht mehr",
            "The peer stopped responding"
        ),
    )
}

/// Schreibseite mit Frist, Gegenstück zu [`Alive`]: Nimmt die Verbindung `limit` lang nichts mehr
/// ab, scheitert das Schreiben mit `TimedOut`. Jeder Fortschritt zählt, auch mitten im Rahmen;
/// Pausen zwischen zwei Schreibvorgängen zählen nicht.
pub(crate) struct Moving<W> {
    inner: W,
    limit: Duration,
    /// Frist des laufenden Wartens; `None`, solange es vorangeht.
    deadline: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl<W> Moving<W> {
    pub(crate) fn new(inner: W, limit: Duration) -> Moving<W> {
        Moving {
            inner,
            limit,
            deadline: None,
        }
    }

    fn watch<T>(
        &mut self,
        cx: &mut Context<'_>,
        poll: Poll<std::io::Result<T>>,
    ) -> Poll<std::io::Result<T>> {
        if poll.is_ready() {
            self.deadline = None;
            return poll;
        }
        let limit = self.limit;
        self.deadline
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(limit)))
            .as_mut()
            .poll(cx)
            .map(|()| Err(silent()))
    }
}

impl<W: AsyncWrite + Unpin> AsyncWrite for Moving<W> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let p = Pin::new(&mut self.inner).poll_write(cx, buf);
        self.watch(cx, p)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let p = Pin::new(&mut self.inner).poll_flush(cx);
        self.watch(cx, p)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let p = Pin::new(&mut self.inner).poll_shutdown(cx);
        self.watch(cx, p)
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for Alive<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        // Zuerst lesen: Was schon da ist, zählt auch nach Ablauf der Frist.
        if let Poll::Ready(r) = Pin::new(&mut self.inner).poll_read(cx, buf) {
            self.restart();
            return Poll::Ready(r);
        }
        self.deadline.as_mut().poll(cx).map(|()| Err(silent()))
    }
}

async fn read_loop<R: AsyncRead + Unpin>(mut r: Alive<R>, tx: mpsc::Sender<Result<Msg>>) {
    loop {
        // Während die Übergabe der vorigen Nachricht wartete, wurde nicht gelesen.
        r.restart();
        let m = read_msg(&mut r).await;
        if matches!(m, Ok(Msg::Ping)) {
            continue;
        }
        let end = m.is_err();
        if tx.send(m).await.is_err() || end {
            break;
        }
    }
}

/// Auftrag an die Schreibaufgabe.
pub(crate) enum Out {
    Frame(Vec<u8>),
    /// Testhaken: halber Rahmen, dann Ende der Verbindung.
    Truncated(Vec<u8>),
    /// `Leave` (von `Node::send_leave`).
    Leave,
    /// Meldet, wenn alles davor geschrieben ist.
    Flushed(oneshot::Sender<()>),
    /// `Bye` ist gesendet: Schreibseite schließen.
    Close,
}

/// Schreibt die Rahmen der Reihe nach. Die Sitzung selbst wartet so nie auf das Schreiben und
/// liest immer weiter; zwei Seiten, die gleichzeitig viel senden, blockieren sich nicht. Gibt es
/// `ping_every` lang nichts zu schreiben, geht ein `Ping` raus.
async fn write_loop<W: AsyncWrite + Unpin>(
    mut w: W,
    mut rx: mpsc::UnboundedReceiver<Out>,
    queued: Arc<AtomicUsize>,
    ping_every: Duration,
) -> Result<()> {
    loop {
        let o = match tokio::time::timeout(ping_every, rx.recv()).await {
            Ok(Some(o)) => o,
            Ok(None) => return Ok(()),
            Err(_) => {
                write_msg(&mut w, &Msg::Ping).await?;
                continue;
            }
        };
        match o {
            Out::Frame(body) => {
                let r = write_frame(&mut w, &body).await;
                queued.fetch_sub(body.len(), Ordering::SeqCst);
                r?;
            }
            Out::Truncated(body) => {
                w.write_all(&(body.len() as u32).to_be_bytes()).await?;
                w.write_all(&body[..body.len() / 2]).await?;
                w.flush().await?;
                return Err(SyncError::Io(std::io::Error::new(
                    std::io::ErrorKind::ConnectionAborted,
                    "Testhaken: Verbindung im Paket abgebrochen",
                )));
            }
            Out::Leave => write_msg(&mut w, &Msg::Leave).await?,
            Out::Flushed(tx) => {
                let _ = tx.send(());
            }
            Out::Close => {
                let _ = w.shutdown().await;
                return Ok(());
            }
        }
    }
}

/// Bricht die Aufgabe beim Fallenlassen ab.
struct Abort(tokio::task::JoinHandle<()>);
impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Zustand nach der Begrüßung.
pub(crate) struct Exchange {
    pub(crate) node: Arc<Node>,
    pub(crate) peer: String,
    /// Fingerabdruck der Gegenstelle aus dem TLS-Handshake.
    peer_fp: String,
    /// Kennung der Anmeldung (für den knotenweiten Zustand „abgeglichen“).
    pub(crate) conn: u64,
    /// Zur Schreibaufgabe.
    out: mpsc::UnboundedSender<Out>,
    /// Noch nicht geschriebene Bytes.
    queued: Arc<AtomicUsize>,
    writer: tokio::task::JoinHandle<Result<()>>,
    writer_done: bool,
    rx: mpsc::Receiver<Result<Msg>>,
    /// Was die Gegenstelle nachweislich hat: Vektor aus der Begrüßung, erhöht um ihre `Ack`s und
    /// die `covers` ihrer Pakete.
    pub(crate) known: BTreeMap<String, i64>,
    /// Versionsvektor, den die Gegenstelle zuletzt selbst gemeldet hat (Begrüßung, `Ack`); darf
    /// dem eigenen voraus sein, solange sie etwas noch nicht geschickt hat.
    reported: BTreeMap<String, i64>,
    /// Eigener Versionsvektor, als zuletzt nach Neuem für die Gegenstelle gesehen wurde.
    pub(crate) own: BTreeMap<String, i64>,
    /// `covers` des gesendeten, noch nicht bestätigten Pakets.
    pub(crate) in_flight: Option<BTreeMap<String, i64>>,
    /// Nach diesem Paket Wünsche suchen: Es trägt einen Löschdatensatz oder reicht den Stand eines
    /// anderen Geräts weiter. Eine andere Sitzung brachte ihn, und dabei kann etwas fehlen.
    in_flight_wakes: bool,
    /// Letzte Prüfung: Der Gegenstelle fehlt nichts.
    pub(crate) nothing_to_send: bool,
    /// Offener Wunsch.
    want: Option<ObjectRequest>,
    /// In dieser Sitzung schon gewünscht (eine andere Lücke ist eine neue Anfrage).
    asked: Vec<ObjectRequest>,
    /// Gewünscht, aber die Antwort enthielt Einträge jenseits des eigenen Vektors: nach dem
    /// nächsten eingespielten Paket wieder fragen.
    deferred: BTreeSet<SyncObject>,
    /// Einträge der laufenden Antwort auf `Want` jenseits des eigenen Vektors.
    want_ahead: usize,
    /// `objects_to_request` muss (wieder) geprüft werden.
    check_wants: bool,
    /// Zustand „abgeglichen“ (siehe Moduldoku).
    in_sync: bool,
    /// Die automatische Prüfung beim Verbinden ist eingeplant.
    first_check_done: bool,
    /// Automatische Prüfung nach der Ruhezeit fällig um; `None` = keine geplant.
    quiet_deadline: Option<tokio::time::Instant>,
    /// `(own, known)`, als die Ruhezeit begann; ändert sich einer, beginnt sie neu.
    quiet_vectors: (BTreeMap<String, i64>, BTreeMap<String, i64>),
    /// Anhänge holen.
    pub(crate) fetch: Fetch,
    /// Aufträge von `Running::check_now`/`resync_all`.
    jobs: mpsc::UnboundedReceiver<Job>,
    /// Der Auftragskanal ist zu (die Anmeldung wurde ersetzt).
    jobs_closed: bool,
    /// Anhang-Stücke dieser Verbindung (Fortschritt für die Zeitgrenze von `check_now`).
    pub(crate) att_progress: Arc<std::sync::atomic::AtomicU64>,
    /// Prüfung und Neuabgleich (`check`).
    pub(crate) check: CheckState,
}

impl Drop for Exchange {
    fn drop(&mut self) {
        self.writer.abort();
    }
}

impl Exchange {
    /// Bricht `stop` die Arbeit ab, auf die die Sitzung gerade wartet, verabschiedet sie sich wie
    /// sonst beim Anhalten.
    async fn run(&mut self, reg: Registration) -> Result<()> {
        match self.exchange(&reg).await {
            Err(e) if self.node.stopped_by(&e) => {
                self.farewell().await;
                Ok(())
            }
            r => r,
        }
    }

    async fn exchange(&mut self, reg: &Registration) -> Result<()> {
        let mut cancel = reg.cancel.clone();
        let mut stop = self.node.stop_signal();
        let mut changed = self.node.changed_signal();
        let mut att_wake = self.node.att_wake_signal();
        let mut poll = tokio::time::interval(Duration::from_millis(self.node.poll_ms));
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            if *stop.borrow() || *cancel.borrow() {
                self.farewell().await;
                return Ok(());
            }
            self.hold_for_test(&stop, &cancel).await;
            self.step().await?;
            tokio::select! {
                m = self.rx.recv() => match m {
                    Some(Ok(msg)) => {
                        if !self.handle(msg).await? {
                            return Ok(());
                        }
                    }
                    Some(Err(e)) => return Err(e),
                    None => return Err(SyncError::Io(std::io::ErrorKind::UnexpectedEof.into())),
                },
                w = &mut self.writer, if !self.writer_done => {
                    self.writer_done = true;
                    return match w {
                        Ok(Err(e)) => Err(e),
                        _ => Err(SyncError::Io(std::io::ErrorKind::BrokenPipe.into())),
                    };
                }
                j = self.jobs.recv(), if !self.jobs_closed => match j {
                    Some(job) => self.check.queue.push_back(job),
                    None => self.jobs_closed = true,
                },
                _ = poll.tick() => {}
                _ = changed.changed() => {}
                _ = att_wake.changed() => self.fetch.recheck(),
                _ = stop.changed() => {}
                _ = cancel.changed() => {}
            }
        }
    }

    /// Testhaken `hold_session`: stehen bleiben, bis er gelöst ist oder die Sitzung enden soll.
    async fn hold_for_test(
        &self,
        stop: &tokio::sync::watch::Receiver<bool>,
        cancel: &tokio::sync::watch::Receiver<bool>,
    ) {
        let Some(hold) = self.node.hooks.hold_session.as_ref() else {
            return;
        };
        let held = || {
            hold.lock()
                .is_ok_and(|id| id.as_deref() == Some(self.peer.as_str()))
                && !*stop.borrow()
                && !*cancel.borrow()
        };
        if held() {
            let stats = &self.node.hooks.stats;
            stats.held_sessions.fetch_add(1, Ordering::SeqCst);
            while held() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }

    /// Testhaken `hold_import`: Das Einspielen dauert, bis er gelöst ist.
    async fn hold_import_for_test(&self) {
        if let Some(hold) = self.node.hooks.hold_import.as_ref() {
            while hold.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }

    /// Größter Rahmen, den diese Seite schickt (Testhaken kann ihn senken).
    pub(crate) fn cap(&self) -> usize {
        self.node
            .hooks
            .max_frame
            .unwrap_or(MAX_FRAME)
            .min(MAX_FRAME)
    }

    /// Reiht eine Nachricht zum Schreiben ein.
    pub(crate) fn send(&self, m: &Msg) -> Result<()> {
        self.send_body(m.kind(), encode(m)?)
    }

    /// Noch nicht geschriebene Bytes.
    pub(crate) fn backlog(&self) -> usize {
        self.queued.load(Ordering::SeqCst)
    }

    /// Keine neuen Aufträge mehr annehmen.
    pub(crate) fn close_jobs(&mut self) {
        self.jobs.close();
    }

    /// Nächster noch eingereihter Auftrag (nach `close_jobs`).
    pub(crate) fn try_next_job(&mut self) -> Option<Job> {
        self.jobs.try_recv().ok()
    }

    /// Reiht einen fertigen Rumpf der Art `kind` ein.
    pub(crate) fn send_body(&self, kind: &str, body: Vec<u8>) -> Result<()> {
        self.node.hooks.stats.count_sent(kind);
        self.queued.fetch_add(body.len(), Ordering::SeqCst);
        self.out
            .send(Out::Frame(body))
            .map_err(|_| SyncError::Io(std::io::ErrorKind::BrokenPipe.into()))
    }

    /// Schreibseite schließen und kurz warten, bis alles Eingereihte draußen ist; `false`, wenn
    /// das nicht gelang.
    async fn close(&mut self) -> bool {
        let _ = self.out.send(Out::Close);
        if self.writer_done {
            return false;
        }
        self.writer_done = true;
        let done = tokio::time::timeout(FAREWELL, &mut self.writer).await;
        matches!(done, Ok(Ok(Ok(()))))
    }

    /// Nachschieben, Wünsche, Zustand „abgeglichen“.
    async fn step(&mut self) -> Result<()> {
        if self.in_flight.is_none() {
            self.send_next().await?;
        }
        let caught_up =
            self.in_flight.is_none() && self.nothing_to_send && covers(&self.own, &self.known);
        if caught_up && self.want.is_none() && self.check_wants {
            self.next_want().await?;
        }
        self.next_attachment().await?;
        self.announce_fetching()?;
        let synced = caught_up && self.want.is_none() && !self.check_wants && self.fetch.idle();
        if synced && !self.in_sync {
            let now = now_ms();
            self.node
                .update_peer(&self.peer, move |p| {
                    p.last_sync = Some(now);
                    p.last_seen = Some(now);
                })
                .await?;
            if !self.first_check_done {
                // Beim Verbinden sofort.
                self.first_check_done = true;
                self.quiet_vectors = (self.own.clone(), self.known.clone());
                self.schedule_auto_check().await?;
            } else {
                self.arm_quiet();
            }
        }
        if synced != self.in_sync {
            self.report_synced(synced).await;
        }
        self.in_sync = synced;
        if !synced {
            // Der nächste Übergang in „abgeglichen“ beginnt die Ruhezeit neu.
            self.quiet_deadline = None;
        } else if (&self.own, &self.known) != (&self.quiet_vectors.0, &self.quiet_vectors.1) {
            // Geändert, ohne dass die Sitzung den Zustand verlassen hat (etwa ein eingespieltes
            // Paket): Ruhezeit neu. Ein eingespieltes Paket kann eine endgültige Löschung
            // bringen; der Knoten prüft dann das Aufräumen der Anhänge erneut (U7).
            self.arm_quiet();
            self.report_synced(true).await;
        } else if self.difference_may_be_gone() {
            self.arm_quiet();
        } else if self
            .quiet_deadline
            .is_some_and(|at| tokio::time::Instant::now() >= at)
        {
            self.quiet_deadline = None;
            self.schedule_auto_check().await?;
        }
        self.check_step(synced).await
    }

    /// Meldet dem Knoten, ob die Sitzung abgeglichen ist, und mit welchem Stand.
    async fn report_synced(&self, synced: bool) {
        let state = synced.then(|| PeerState {
            confirmed: self.known.clone(),
            reported: self.reported.clone(),
        });
        self.node.set_synced(&self.peer, self.conn, state).await;
    }

    /// Ruhezeit vor der nächsten automatischen Prüfung (neu) beginnen.
    pub(crate) fn arm_quiet(&mut self) {
        let quiet = self
            .node
            .hooks
            .auto_check_quiet_ms
            .map_or(AUTO_CHECK_QUIET, Duration::from_millis);
        self.arm_check(quiet);
    }

    /// Nächste automatische Prüfung in `wait`, sofern sich bis dahin nichts ändert.
    pub(crate) fn arm_check(&mut self, wait: Duration) {
        self.quiet_deadline = Some(tokio::time::Instant::now() + wait);
        self.quiet_vectors = (self.own.clone(), self.known.clone());
    }

    /// Schickt das nächste Paket, falls der Gegenstelle etwas fehlt.
    ///
    /// Reicht der eigene Vektor für ein Gerät weiter als die noch vorhandenen Einträge (sie
    /// wurden endgültig gelöscht; `version_vector` behält den Stand), liefert `export_changes`
    /// dafür nichts. Dann geht ein Paket ohne Einträge, dessen `covers` genau diesen Rest des
    /// eigenen Vektors nennt; `import_changes` hebt damit den Stand der Gegenstelle an. Sonst
    /// käme sie nie auf den eigenen Stand, und keine Seite erreichte „abgeglichen“.
    async fn send_next(&mut self) -> Result<()> {
        let held = self.node.hooks.hold_packages.as_ref();
        if held.is_some_and(|h| h.load(Ordering::SeqCst)) {
            // Testhaken: Es gilt als „noch etwas zu schicken“.
            self.nothing_to_send = false;
            return Ok(());
        }
        let mut limit = MAX_ENTRIES;
        let cap = self.cap();
        loop {
            let known = self.known.clone();
            let (own, pkg) = with_store(&self.node.store, move |s| {
                let own = s.version_vector()?;
                if covers(&known, &own) {
                    return Ok((own, None));
                }
                let mut pkg = s.export_changes(&known, limit)?;
                if pkg.covers.is_empty() {
                    pkg.covers = uncovered(&known, &own);
                }
                Ok((own, Some(pkg)))
            })
            .await?;
            self.own = own;
            let Some(pkg) = pkg else {
                self.nothing_to_send = true;
                return Ok(());
            };
            let covers = pkg.covers.clone();
            let entries = pkg.entries.len();
            let wakes = pkg.covers.keys().any(|d| *d != pkg.from_device)
                || pkg.entries.iter().any(|e| e.kind == ChangeKind::Deletion);
            match encode(&Msg::Package(pkg)) {
                Ok(body) if body.len() <= cap => {
                    self.write_package(body).await?;
                    self.in_flight = Some(covers);
                    self.in_flight_wakes = wakes;
                    self.nothing_to_send = false;
                    return Ok(());
                }
                // Zu groß für einen Rahmen: weniger Einträge.
                _ if limit > 1 && entries > 1 => limit = (limit.min(entries) / 2).max(1),
                _ => {
                    return Err(SyncError::Protocol(tr!(
                        "Ein Eintrag ist zu groß für einen Rahmen",
                        "An entry is too large for one frame"
                    )))
                }
            }
        }
    }

    async fn write_package(&mut self, body: Vec<u8>) -> Result<()> {
        let hooks = &self.node.hooks;
        let n = hooks.stats.packages_sent.fetch_add(1, Ordering::SeqCst) + 1;
        if hooks.drop_in_package == Some(n) && !self.node.dropped_once.swap(true, Ordering::SeqCst)
        {
            return self.drop_mid_frame(body).await;
        }
        self.send_body("package", body)
    }

    /// Testhaken: halber Rahmen, dann ist die Verbindung weg (immer `Err`).
    pub(crate) async fn drop_mid_frame(&mut self, body: Vec<u8>) -> Result<()> {
        let _ = self.out.send(Out::Truncated(body));
        let _ = tokio::time::timeout(FAREWELL, &mut self.writer).await;
        self.writer_done = true;
        Err(SyncError::Io(std::io::Error::new(
            std::io::ErrorKind::ConnectionAborted,
            "Testhaken: Verbindung im Rahmen abgebrochen",
        )))
    }

    async fn next_want(&mut self) -> Result<()> {
        let stats = &self.node.hooks.stats;
        stats.want_scans.fetch_add(1, Ordering::SeqCst);
        let peer = self.peer.clone();
        let wanted =
            with_store(&self.node.store, move |s| Ok(s.objects_to_request(&peer)?)).await?;
        let next = wanted.into_iter().find(|r| {
            !self.asked.contains(r)
                && (r.gap.is_some() || !self.node.want_failed_by(&r.object, &self.peer))
        });
        match next {
            Some(request) => {
                self.send(&Msg::Want {
                    objects: vec![request.object.clone()],
                })?;
                self.node
                    .hooks
                    .stats
                    .wants_sent
                    .fetch_add(1, Ordering::SeqCst);
                self.asked.push(request.clone());
                self.want = Some(request);
            }
            None => self.check_wants = false,
        }
        Ok(())
    }

    /// Bearbeitet eine Nachricht; `false` = Gegenstelle hat sich verabschiedet.
    async fn handle(&mut self, msg: Msg) -> Result<bool> {
        match msg {
            Msg::Package(pkg) => {
                self.check_sender(&pkg)?;
                let covers = pkg.covers.clone();
                let vector = self.import(pkg).await?;
                for o in std::mem::take(&mut self.deferred) {
                    self.asked.retain(|r| r.object != o);
                }
                merge(&mut self.known, &covers);
                self.send(&Msg::Ack { covers, vector })?;
                self.check_wants = true;
                self.fetch.recheck();
            }
            Msg::Ack { covers, vector } => {
                let Some(sent) = self.in_flight.take() else {
                    return Err(unexpected());
                };
                self.reported = vector;
                // Nur, was wirklich geschickt wurde, gilt als bestätigt.
                let confirmed: BTreeMap<String, i64> = covers
                    .into_iter()
                    .filter_map(|(d, s)| sent.get(&d).map(|&max| (d, s.min(max))))
                    .collect();
                merge(&mut self.known, &confirmed);
                // Die eigene Antwort „behalten“ und die Lieferung einer anderen Sitzung wecken Wünsche,
                // ohne dass hier ein Paket ankommt.
                self.check_wants |= self.in_flight_wakes;
                self.node
                    .update_peer(&self.peer, move |p| merge(&mut p.acked, &confirmed))
                    .await?;
            }
            Msg::Want { objects } => {
                // Eine ehrliche Gegenstelle wartet auf das Ende jeder Antwort, bevor sie wieder
                // fragt; liest sie nicht und fragt weiter, wächst der Puffer nicht beliebig.
                if objects.len() > MAX_WANT || self.queued.load(Ordering::SeqCst) > MAX_QUEUED {
                    return Err(unexpected());
                }
                self.answer_want(objects).await?;
            }
            Msg::Objects(pkg) => {
                let Some(request) = self.want.clone() else {
                    return Err(unexpected());
                };
                self.check_sender(&pkg)?;
                if !pkg.entries.is_empty() {
                    // Ein Teil der Antwort; das Ende ist ein Rahmen ohne Einträge. Nur, was der
                    // eigene Vektor schon deckt; Neueres kommt mit dem Paketstrom.
                    self.want_ahead += self.import_repair(pkg).await?;
                    self.fetch.recheck();
                    return Ok(true);
                }
                self.want = None;
                let ahead = std::mem::take(&mut self.want_ahead);
                let ObjectRequest { object: obj, gap } = request;
                let (o, peer) = (obj.clone(), self.peer.clone());
                let (wanted, open) = with_store(&self.node.store, move |s| {
                    let wanted = s.wanted_objects()?.contains(&o);
                    let mut open = wanted;
                    if let Some(gap) = gap {
                        if ahead > 0 {
                            let requests = s.objects_to_request(&peer)?;
                            open |= requests.iter().any(|r| r.object == o);
                        } else {
                            s.mark_asked(&o, &gap, &peer)?;
                        }
                    }
                    Ok((wanted, open))
                })
                .await?;
                if open && ahead > 0 {
                    // Die Antwort enthielt Neueres, das erst der Paketstrom bringt: kein Versagen
                    // der Gegenstelle. Nach dem nächsten eingespielten Paket wieder fragen.
                    self.deferred.insert(obj);
                } else if wanted {
                    self.node.want_failed(obj, &self.peer).await?;
                } else {
                    self.node.want_served(&obj);
                }
                self.check_wants = true;
            }
            Msg::Error { code } if code == TOO_LARGE && self.want.is_some() => {
                // Die Gegenstelle hat das Objekt, kann es aber nicht senden: nicht als
                // unerfüllbar merken, nur vermerken. In dieser Sitzung wird es nicht erneut
                // gewünscht.
                self.want = None;
                self.want_ahead = 0;
                self.check_wants = true;
                let text = tr!(
                    "Ein gewünschter Eintrag ist zu groß zum Übertragen",
                    "A wanted entry is too large to transfer"
                );
                self.node
                    .set_error(&self.peer, text, PeerProblem::Other)
                    .await?;
            }
            Msg::AttReq { hash, offset } => {
                // Wie bei `Want`: Wer nicht liest und weiter fragt, lässt den Puffer nicht wachsen.
                if self.queued.load(Ordering::SeqCst) > MAX_QUEUED {
                    return Err(unexpected());
                }
                self.serve_attachment(hash, offset).await?;
            }
            Msg::AttChunk {
                hash,
                offset,
                total,
                data,
            } => self.on_chunk(hash, offset, total, data).await?,
            Msg::AttMissing { hash } => self.on_att_missing(hash)?,
            Msg::Fetching { on } => self
                .node
                .note_files(&self.peer, self.conn, |f| f.sending = on),
            // Verwirft schon die Leseaufgabe.
            Msg::Ping => {}
            Msg::Leave => {
                self.accept_leave().await?;
                self.farewell().await;
                return Ok(false);
            }
            Msg::Bye => {
                // Ist ein eigenes `Leave` offen, liest die Gegenstelle noch: auf die Bestätigung
                // warten.
                self.drain(true, LEAVE_WAIT).await;
                return Ok(false);
            }
            Msg::Left => self.node.left_received(&self.peer, self.conn),
            Msg::Error { code } => return Err(peer_error(&code)),
            Msg::Behind { device } => {
                if !valid_device_id(&device) {
                    return Err(unexpected());
                }
                return Err(self.older_copy(device, None).await);
            }
            Msg::DigestRoot {
                digest,
                vector,
                reply,
                integrity,
                thorough,
            } => {
                self.on_digest_root(digest, vector, reply, integrity, thorough)
                    .await?
            }
            Msg::FilesArrived { hashes } => self.on_files_arrived(hashes)?,
            Msg::DigestReq { bucket } => self.on_digest_req(bucket)?,
            Msg::DigestObjects { bucket, objects } => {
                self.on_digest_objects(bucket, objects).await?
            }
            Msg::RepairReq { keys } => self.on_repair_req(keys).await?,
            Msg::Repair(pkg) => self.on_repair(pkg).await?,
            Msg::Repairing { open } => self.on_repairing(open)?,
            Msg::CheckDone {
                equal,
                repaired,
                open,
                checked_at,
                behind,
            } => {
                self.on_check_done(equal, repaired, open, checked_at, behind)
                    .await?
            }
            Msg::Resync => self.on_resync().await?,
            Msg::ResyncDone => self.on_resync_done()?,
            // Ein Schnappschuss wird nur auf eine Begrüßung mit `joining` geliefert, nie mitten in
            // einer Sitzung.
            Msg::SnapshotReq | Msg::SnapshotChunk { .. } | Msg::Hello(_) | Msg::Pair(_) => {
                return Err(unexpected())
            }
        }
        Ok(true)
    }

    /// Antwort auf `Want`: eine Folge von `Objects`-Rahmen unter der Rahmengrenze, beendet von
    /// einem `Objects` ohne Einträge. Passt schon eine einzelne Version nicht in einen Rahmen,
    /// geht stattdessen nur `Error { code: "too_large" }`.
    async fn answer_want(&mut self, objects: Vec<SyncObject>) -> Result<()> {
        let pkg = with_store(&self.node.store, move |s| Ok(s.export_objects(&objects)?)).await?;
        let mut end = pkg.clone();
        end.entries.clear();
        match split_objects(pkg, self.cap()) {
            Some(parts) => {
                for body in parts {
                    self.node
                        .hooks
                        .stats
                        .objects_sent
                        .fetch_add(1, Ordering::SeqCst);
                    self.send_body("objects", body)?;
                }
                self.send(&Msg::Objects(end))
            }
            None => self.send(&Msg::Error {
                code: TOO_LARGE.into(),
            }),
        }
    }

    pub(crate) fn check_sender(&self, pkg: &ChangePackage) -> Result<()> {
        if pkg.from_device != self.peer {
            return Err(SyncError::Protocol(tr!(
                "Paket mit fremdem Absender",
                "Package from a foreign sender"
            )));
        }
        Ok(())
    }

    /// Spielt ein Paket ein; liefert den eigenen Versionsvektor danach (unter derselben Sperre).
    async fn import(&self, pkg: ChangePackage) -> Result<BTreeMap<String, i64>> {
        self.node.hooks.stats.imports.fetch_add(1, Ordering::SeqCst);
        self.node.progress.fetch_add(1, Ordering::SeqCst);
        self.hold_import_for_test().await;
        let events = self.node.events.clone();
        let (report, vector) = with_store(&self.node.store, move |s| {
            let report = s.import_changes(&pkg, now_ms())?;
            events.imported(&report);
            Ok((report, s.version_vector()?))
        })
        .await?;
        self.forget_removed(&report.peers_removed);
        Ok(vector)
    }

    /// Eingespielte Entfernen-Datensätze haben Gegenstellen gelöscht: deren Sitzungen beenden.
    fn forget_removed(&self, ids: &[String]) {
        for id in ids {
            self.node.forget_peer(id);
        }
    }

    /// Spielt Datensätze außerhalb des Paketstroms ein (Antwort auf `Want`, Reparatur): nur, was
    /// der eigene Versionsvektor schon deckt, geprüft unter derselben Sperre wie das Einspielen
    /// (`import_repair`). Der Vektor steigt dadurch nie. Liefert die Zahl der übergangenen
    /// Einträge.
    pub(crate) async fn import_repair(&self, pkg: ChangePackage) -> Result<usize> {
        self.node.hooks.stats.imports.fetch_add(1, Ordering::SeqCst);
        self.node.progress.fetch_add(1, Ordering::SeqCst);
        self.hold_import_for_test().await;
        let fail = self.node.hooks.fail_repair.as_ref();
        if fail.is_some_and(|f| f.load(Ordering::SeqCst)) {
            return Err(SyncError::Core(weile_core::Error::Invalid(
                "Testhaken".into(),
            )));
        }
        let events = self.node.events.clone();
        let report = with_store(&self.node.store, move |s| {
            let report = s.import_repair(&pkg, now_ms())?;
            events.imported(&report);
            Ok(report)
        })
        .await?;
        self.forget_removed(&report.peers_removed);
        Ok(report.ahead)
    }

    /// `Bye`, kurz auf das Ende der Gegenstelle warten, Schreibseite schließen.
    async fn farewell(&mut self) {
        if self.writer_done {
            return;
        }
        let _ = self.send(&Msg::Bye);
        let (tx, flushed) = oneshot::channel();
        let _ = self.out.send(Out::Flushed(tx));
        if !matches!(tokio::time::timeout(FAREWELL, flushed).await, Ok(Ok(()))) {
            // Das `Bye` kam nicht hinaus (halb offene Verbindung): Es kommt auch keine Antwort.
            return;
        }
        self.drain(false, FAREWELL).await;
        self.close().await;
    }

    /// Entfernt die Gegenstelle auf ihren Wunsch; die Bestätigung geht erst danach raus.
    async fn accept_leave(&self) -> Result<()> {
        self.node.peer_left(&self.peer_fp).await?;
        self.send(&Msg::Left)
    }

    /// Liest beim Verabschieden weiter, höchstens `limit` lang: bis beide Seiten nichts mehr
    /// brauchen (`Bye` der Gegenstelle da, kein eigenes `Leave` offen) oder die Verbindung endet.
    /// Ein `Leave`, das sich mit unserem `Bye` gekreuzt hat, gilt noch. `bye`: Das der
    /// Gegenstelle ist schon da.
    async fn drain(&mut self, mut bye: bool, limit: Duration) {
        let until = tokio::time::Instant::now() + limit;
        while !bye || self.node.leave_pending(&self.peer, self.conn) {
            let Ok(Some(Ok(m))) = tokio::time::timeout_at(until, self.rx.recv()).await else {
                return;
            };
            match m {
                Msg::Leave => {
                    if let Err(e) = self.accept_leave().await {
                        eprintln!("weile-sync: Abmeldung nicht übernommen: {e}");
                        return;
                    }
                }
                Msg::Left => self.node.left_received(&self.peer, self.conn),
                Msg::Bye => bye = true,
                _ => {}
            }
        }
    }
}

/// Teilt die Antwort auf `Want` in Rahmen von höchstens `cap` Byte (Löschdatensätze zuerst, wie
/// beim Einspielen). Leere Antwort → keine Teile; `None`, wenn ein einzelner Eintrag zu groß ist.
fn split_objects(mut pkg: ChangePackage, cap: usize) -> Option<Vec<Vec<u8>>> {
    let mut entries = std::mem::take(&mut pkg.entries);
    entries.sort_by_key(|e| e.kind != ChangeKind::Deletion);
    let mut out = Vec::new();
    if !entries.is_empty() {
        split_into(&pkg, entries, cap, &mut out)?;
    }
    Some(out)
}

fn split_into(
    base: &ChangePackage,
    mut entries: Vec<PackageEntry>,
    cap: usize,
    out: &mut Vec<Vec<u8>>,
) -> Option<()> {
    let n = entries.len();
    let mut part = base.clone();
    part.entries = entries;
    if let Ok(body) = encode(&Msg::Objects(part.clone())) {
        if body.len() <= cap {
            out.push(body);
            return Some(());
        }
    }
    if n <= 1 {
        return None;
    }
    entries = part.entries;
    let right = entries.split_off(n / 2);
    split_into(base, entries, cap, out)?;
    split_into(base, right, cap, out)
}

/// Teil von `own`, den `known` nicht deckt (ohne Gerät `""`).
fn uncovered(known: &BTreeMap<String, i64>, own: &BTreeMap<String, i64>) -> BTreeMap<String, i64> {
    own.iter()
        .filter(|(d, s)| !d.is_empty() && known.get(*d).copied().unwrap_or(0) < **s)
        .map(|(d, s)| (d.clone(), *s))
        .collect()
}

pub(crate) fn unexpected() -> SyncError {
    SyncError::Protocol(tr!(
        "Unerwartete Nachricht in der Sitzung",
        "Unexpected message in the session"
    ))
}

/// `a` deckt `b`: für jedes Gerät (außer `""`) mindestens dieselbe `seq`.
pub(crate) fn covers(a: &BTreeMap<String, i64>, b: &BTreeMap<String, i64>) -> bool {
    b.iter()
        .all(|(d, s)| d.is_empty() || a.get(d).copied().unwrap_or(0) >= *s)
}

/// Gleicher Stand: Jeder deckt den anderen.
pub(crate) fn same_state(a: &BTreeMap<String, i64>, b: &BTreeMap<String, i64>) -> bool {
    covers(a, b) && covers(b, a)
}

/// Erhöht `into` je Gerät auf das Maximum.
fn merge(into: &mut BTreeMap<String, i64>, from: &BTreeMap<String, i64>) {
    for (d, s) in from {
        let e = into.entry(d.clone()).or_insert(*s);
        *e = (*e).max(*s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Schreiben scheitert immer.
    struct Broken;

    impl AsyncWrite for Broken {
        fn poll_write(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            _: &[u8],
        ) -> Poll<std::io::Result<usize>> {
            Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()))
        }
        fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }

    /// Lesen liefert die Abweisung, wie `tokio-rustls` sie meldet.
    struct Refused;

    impl AsyncRead for Refused {
        fn poll_read(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            _: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                rustls::Error::AlertReceived(rustls::AlertDescription::AccessDenied),
            )))
        }
    }

    /// Ist die Verbindung schon zu, bevor die eigene Begrüßung raus ist, zählt der Grund, den die
    /// Gegenstelle vorher geschickt hat. Nur wenn sie keinen nennt, bleibt der Schreibfehler.
    #[tokio::test]
    async fn answer_counts_even_if_the_hello_cannot_be_sent() {
        let own = Hello {
            protocol: 1,
            schema_version: 18,
            app_version: "0.2.0".into(),
            library_id: None,
            device_id: "dev-a".into(),
            name: "A".into(),
            wall_ms: 0,
            vector: BTreeMap::new(),
            joining: false,
        };
        let code = |r: Result<Hello>| match r {
            Err(SyncError::Rejected { code, .. }) => code,
            r => panic!("{r:?}"),
        };
        let r = exchange_hello(&mut Refused, &mut Broken, &own).await;
        assert_eq!(code(r), Some(RejectCode::UnknownThere));

        let mut sent = Vec::new();
        let busy = Msg::Error {
            code: "busy".into(),
        };
        write_msg(&mut sent, &busy).await.unwrap();
        let r = exchange_hello(&mut &sent[..], &mut Broken, &own).await;
        assert_eq!(code(r), Some(RejectCode::Busy));

        let mut sent = Vec::new();
        write_msg(&mut sent, &Msg::Hello(own.clone()))
            .await
            .unwrap();
        let r = exchange_hello(&mut &sent[..], &mut Broken, &own).await;
        assert!(
            matches!(&r, Err(SyncError::Io(e)) if e.kind() == std::io::ErrorKind::BrokenPipe),
            "{r:?}"
        );
    }

    fn v(pairs: &[(&str, i64)]) -> BTreeMap<String, i64> {
        pairs.iter().map(|(d, s)| (d.to_string(), *s)).collect()
    }

    #[test]
    fn covers_and_merge() {
        assert!(covers(&v(&[("a", 3)]), &v(&[("a", 2), ("", 9)])));
        assert!(!covers(&v(&[("a", 3)]), &v(&[("b", 1)])));
        assert!(covers(&v(&[]), &v(&[("b", 0)])));
        let mut m = v(&[("a", 3), ("b", 1)]);
        merge(&mut m, &v(&[("a", 2), ("b", 5), ("c", 1)]));
        assert_eq!(m, v(&[("a", 3), ("b", 5), ("c", 1)]));
    }

    /// Jedes Byte zählt: Ein Rahmen, der länger braucht als die Frist, kommt an; danach endet
    /// die Stille mit `TimedOut`. Lebenszeichen erreichen die Sitzung nicht.
    #[tokio::test]
    async fn every_byte_counts_as_life() {
        let limit = Duration::from_millis(200);
        let (mut a, b) = tokio::io::duplex(1024);
        let (tx, mut rx) = mpsc::channel(4);
        let reader = tokio::spawn(read_loop(Alive::new(b, limit), tx));
        write_msg(&mut a, &Msg::Ping).await.unwrap();
        let body = encode(&Msg::DigestReq { bucket: 7 }).unwrap();
        let mut frame = (body.len() as u32).to_be_bytes().to_vec();
        frame.extend(body);
        let start = std::time::Instant::now();
        for byte in frame.chunks(2) {
            a.write_all(byte).await.unwrap();
            tokio::time::sleep(limit / 8).await;
        }
        assert!(start.elapsed() > limit);
        let m = rx.recv().await.unwrap().unwrap();
        assert_eq!(m, Msg::DigestReq { bucket: 7 });
        let e = rx.recv().await.unwrap().unwrap_err();
        assert!(timed_out(&e), "{e}");
        reader.await.unwrap();
    }

    /// Solange die Übergabe wartet, läuft die Frist nicht; danach beginnt sie neu.
    #[tokio::test]
    async fn blocked_handover_stops_the_clock() {
        let limit = Duration::from_millis(200);
        let (mut a, b) = tokio::io::duplex(1024);
        let (tx, mut rx) = mpsc::channel(1);
        tokio::spawn(read_loop(Alive::new(b, limit), tx));
        for bucket in 0..2 {
            write_msg(&mut a, &Msg::DigestReq { bucket }).await.unwrap();
        }
        tokio::time::sleep(limit * 3).await;
        let start = std::time::Instant::now();
        for bucket in 0..2 {
            let m = rx.recv().await.unwrap().unwrap();
            assert_eq!(m, Msg::DigestReq { bucket });
        }
        let e = rx.recv().await.unwrap().unwrap_err();
        assert!(timed_out(&e), "{e}");
        assert!(start.elapsed() >= limit * 9 / 10, "{:?}", start.elapsed());
    }

    /// Solange Bytes abfließen, darf ein Rahmen länger dauern als die Frist; erst wenn nichts mehr
    /// abfließt, scheitert das Schreiben.
    #[tokio::test]
    async fn moving_write_fails_only_when_stuck() {
        use tokio::io::AsyncReadExt as _;
        let limit = Duration::from_millis(400);
        let (a, mut b) = tokio::io::duplex(16);
        let mut w = Moving::new(a, limit);
        let start = std::time::Instant::now();
        let read = async {
            let mut buf = [0u8; 16];
            for _ in 0..12 {
                tokio::time::sleep(limit / 8).await;
                b.read_exact(&mut buf).await.unwrap();
            }
        };
        let (done, ()) = tokio::join!(w.write_all(&[7; 12 * 16]), read);
        done.unwrap();
        assert!(start.elapsed() > limit);
        // Eine Pause zählt nicht.
        tokio::time::sleep(limit * 2).await;
        w.write_all(&[7; 16]).await.unwrap();
        let e = w.write_all(&[7; 1]).await.unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::TimedOut);
    }

    /// Ein `Ping` geht nur raus, wenn sonst nichts geschrieben wurde.
    #[tokio::test]
    async fn writer_pings_when_quiet() {
        let every = Duration::from_millis(100);
        let (a, mut b) = tokio::io::duplex(1024);
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(write_loop(a, rx, Arc::new(AtomicUsize::new(0)), every));
        let start = std::time::Instant::now();
        assert_eq!(read_msg(&mut b).await.unwrap(), Msg::Ping);
        assert!(start.elapsed() >= every);
        let body = encode(&Msg::Resync).unwrap();
        assert!(tx.send(Out::Frame(body)).is_ok());
        assert_eq!(read_msg(&mut b).await.unwrap(), Msg::Resync);
        assert_eq!(read_msg(&mut b).await.unwrap(), Msg::Ping);
    }

    #[test]
    fn behind_own_history_is_detected_on_both_sides() {
        let hello = |id: &str, vector: &[(&str, i64)]| Hello {
            protocol: 1,
            schema_version: 18,
            app_version: "0.2.0".into(),
            library_id: None,
            device_id: id.into(),
            name: id.into(),
            wall_ms: 0,
            vector: v(vector),
            joining: false,
        };
        let a = hello("a", &[("a", 5), ("b", 9)]);
        let b_clone = hello("b", &[("a", 5), ("b", 7)]);
        // Der Klon sieht sich selbst hinten, A sieht den Klon hinten.
        let (who, t) = behind_own_history(&b_clone, &a, "A").unwrap();
        assert_eq!(who, "b");
        assert!(t.contains("Dieses Gerät benutzt eine ältere Kopie"), "{t}");
        let (who, t) = behind_own_history(&a, &b_clone, "B").unwrap();
        assert_eq!(who, "b");
        assert!(t.contains("B benutzt eine ältere Kopie"), "{t}");
        // Im Betrieb: Was A von B kennt, hat B selbst auch.
        let b = hello("b", &[("a", 3), ("b", 9), ("c", 4)]);
        assert_eq!(behind_own_history(&a, &b, "B"), None);
        assert_eq!(behind_own_history(&b, &a, "A"), None);
        assert_eq!(
            behind_own_history(&hello("x", &[]), &hello("y", &[]), "Y"),
            None
        );
    }

    #[test]
    fn hello_identity_must_match_peer() {
        let peer = SyncPeer {
            device_id: "dev-b".into(),
            name: "B".into(),
            fingerprint: "f".repeat(64),
            address: String::new(),
            acked: BTreeMap::new(),
            last_seen: None,
            last_sync: None,
            last_error: String::new(),
            app_version: "1".into(),
            schema_version: 18,
            paired_at: 1,
            last_check: None,
        };
        let hello = |id: &str, name: &str| Hello {
            protocol: 1,
            schema_version: 18,
            app_version: "0.2.0\u{7}".repeat(20),
            library_id: None,
            device_id: id.into(),
            name: name.into(),
            wall_ms: 0,
            vector: BTreeMap::new(),
            joining: false,
        };
        let ok = checked_hello(hello("dev-b", &"Ä\n".repeat(100)), &peer).unwrap();
        assert_eq!(ok.name, "Ä".repeat(64));
        assert_eq!(ok.app_version.chars().count(), 32);
        assert!(!ok.app_version.contains('\u{7}'));
        for bad in ["dev-c", "", "dev b", "dév-b"] {
            assert!(matches!(
                checked_hello(hello(bad, "x"), &peer),
                Err(SyncError::Rejected { .. })
            ));
        }
        let mut long = peer.clone();
        long.device_id = "x".repeat(129);
        assert!(checked_hello(hello(&long.device_id, "x"), &long).is_err());
    }
}
