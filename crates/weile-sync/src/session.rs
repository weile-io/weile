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
//!    `Ack { covers }`; erst dann rückt der Sender seinen Stand vor und schreibt `acked` in die
//!    Zeile der Gegenstelle. Reißt die Verbindung vor dem `Ack` ab, wird das Paket beim nächsten
//!    Mal anhand des dann gemeldeten Vektors neu geschickt (Einspielen ist idempotent).
//!    Weiterleitung ergibt sich von selbst: Der Vektor enthält alle Ursprungsgeräte.
//! 3. **Wünsche.** Ist die Seite auf dem Stand der Gegenstelle, fragt sie `wanted_objects` einzeln
//!    per `Want` ab. Liefert die Gegenstelle nichts, was den Wunsch erfüllt, und gilt das für
//!    alle verbundenen Gegenstellen, wird das Objekt mit `mark_unservable` gemerkt.
//! 4. **Laufend.** Die Verbindung bleibt offen; alle `poll_ms` und sofort nach
//!    `Running::notify_changed` wird der eigene Vektor neu geprüft und Neues nachgeschoben.
//!
//! **`last_sync`** wird gesetzt (Übergang in den Zustand „abgeglichen“, nicht bei jeder Abfrage),
//! wenn auf dieser Seite gleichzeitig gilt:
//! - kein Paket unterwegs, und der Vektor, den die Gegenstelle nachweislich hat (Begrüßung, ihre
//!   `Ack`s, die `covers` ihrer Pakete), deckt den eigenen Vektor: Sie hat alles bestätigt, was
//!   dieses Gerät hat;
//! - der eigene Vektor deckt diesen Vektor der Gegenstelle: Dieses Gerät hat alles eingespielt und
//!   bestätigt, was die Gegenstelle gemeldet hat;
//! - kein Wunsch offen.
//!
//! Beide Seiten prüfen das jeweils für sich; zusammen heißt das: beide Vektoren sind gleich und
//! von der jeweils anderen Seite bestätigt. Eine Änderung, die die Gegenstelle in diesem Moment
//! erst anlegt, kann es immer geben; sie kommt mit dem nächsten Paket.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsStream;
use weile_core::{tr, ChangePackage, SyncObject, SyncPeer};

use crate::frame::{encode, read_msg, write_frame, write_msg};
use crate::hello::{check_hello, Hello, HelloOutcome, CLOCK_SKEW_WARN_MS};
use crate::msg::Msg;
use crate::node::{now_ms, with_store, Node, Registration, HANDSHAKE_TIMEOUT};
use crate::pairing::{clean, peer_error, MAX_NAME, MAX_VERSION};
use crate::{Result, SyncError};

/// Höchstens so viele Einträge je Paket.
pub(crate) const MAX_ENTRIES: usize = 500;
/// Höchstlänge einer Gerätekennung (ASCII).
const MAX_DEVICE_ID: usize = 128;
/// Höchstens so viele Objekte je `Want`.
const MAX_WANT: usize = 64;
/// Eingegangene, noch nicht bearbeitete Nachrichten. Eine Gegenstelle hat nach dem Protokoll
/// nur wenige zugleich unterwegs (ein Paket, Bestätigungen, eine Antwort); darüber staut der
/// Lesevorgang und damit die Gegenstelle.
const INCOMING_QUEUE: usize = 64;
/// So lange wird nach `Bye` noch auf das Ende der Gegenstelle gewartet.
const FAREWELL: Duration = Duration::from_secs(1);

type Io = TlsStream<TcpStream>;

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
    let fp = peer_fp.clone();
    let peer = with_store(&node.store, move |s| Ok(s.peer_by_fingerprint(&fp)?))
        .await?
        .ok_or_else(|| {
            SyncError::Rejected(tr!(
                "Die Gegenstelle ist nicht (mehr) gekoppelt",
                "The peer is not paired (any more)"
            ))
        })?;
    let result = session(&node, io, &peer, initiated, address).await;
    if let Err(e) = &result {
        node.record_error(&peer.device_id, e).await;
    }
    result
}

async fn session(
    node: &Arc<Node>,
    io: Io,
    peer: &SyncPeer,
    initiated: bool,
    address: Option<SocketAddr>,
) -> Result<()> {
    let (mut r, mut w) = tokio::io::split(io);
    let own = node.hello(true).await?;
    write_msg(&mut w, &Msg::Hello(own.clone())).await?;
    let theirs = tokio::time::timeout(HANDSHAKE_TIMEOUT, read_hello(&mut r))
        .await
        .map_err(|_| {
            SyncError::Io(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                tr!("Keine Begrüßung erhalten", "No hello received"),
            ))
        })??;
    let theirs = match checked_hello(theirs, peer) {
        Ok(h) => h,
        Err(e) => {
            farewell_early(&mut w, &mut r, "rejected", &e.to_string()).await;
            return Err(e);
        }
    };
    let now = now_ms();
    let (name, app, schema) = (
        theirs.name.clone(),
        theirs.app_version.clone(),
        theirs.schema_version,
    );
    match check_hello(&own, &theirs) {
        Err(e) => {
            farewell_early(&mut w, &mut r, "rejected", &e.to_string()).await;
            return Err(e);
        }
        Ok(HelloOutcome::Paused(text)) => {
            // Versionen der Gegenstelle für die Statusanzeige; der Text landet über den Fehler in
            // `last_error`.
            node.update_peer(&peer.device_id, move |p| {
                p.name = name;
                p.app_version = app;
                p.schema_version = schema;
                p.last_seen = Some(now);
            })
            .await?;
            farewell_early(&mut w, &mut r, "paused", &text).await;
            return Err(SyncError::Paused(text));
        }
        Ok(HelloOutcome::Ok { clock_skew_ms }) => {
            // Die Statusanzeige (Aufgabe 13) zeigt den Hinweis; bis dahin nur im Protokoll.
            if clock_skew_ms >= CLOCK_SKEW_WARN_MS {
                let (name, min) = (&peer.name, clock_skew_ms / 60_000);
                eprintln!("weile: Uhr von {name} weicht um {min} min ab");
            }
        }
    }

    let initiator = if initiated {
        node.device_id.clone()
    } else {
        peer.device_id.clone()
    };
    let Some(reg) = node.register(&peer.device_id, &initiator) else {
        // Die Verbindung in die Gegenrichtung bleibt.
        farewell_early(&mut w, &mut r, "", "").await;
        return Ok(());
    };
    node.update_peer(&peer.device_id, move |p| {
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
    let reader = Abort(tokio::spawn(read_loop(r, tx)));
    let mut ex = Exchange {
        node: node.clone(),
        peer: peer.device_id.clone(),
        w,
        rx,
        known: theirs
            .vector
            .into_iter()
            .filter(|(d, _)| !d.is_empty())
            .collect(),
        own: BTreeMap::new(),
        in_flight: None,
        nothing_to_send: false,
        want: None,
        asked: BTreeSet::new(),
        check_wants: true,
        in_sync: false,
    };
    let result = ex.run(reg).await;
    if let Err(e) = &result {
        if !matches!(e, SyncError::Io(_)) {
            let _ = write_msg(
                &mut ex.w,
                &Msg::Error {
                    code: "error".into(),
                    message: e.to_string(),
                },
            )
            .await;
        }
    }
    drop(reader);
    result
}

/// Begrüßung der Gegenstelle prüfen und bereinigen: Kennung muss die gekoppelte sein.
fn checked_hello(mut h: Hello, peer: &SyncPeer) -> Result<Hello> {
    let id_ok = !h.device_id.is_empty()
        && h.device_id.len() <= MAX_DEVICE_ID
        && h.device_id.chars().all(|c| c.is_ascii_graphic());
    if !id_ok || h.device_id != peer.device_id {
        return Err(SyncError::Rejected(tr!(
            "Die Gegenstelle meldet eine andere Gerätekennung als beim Koppeln",
            "The peer reports a different device ID than when pairing"
        )));
    }
    h.name = clean(&h.name, MAX_NAME);
    h.app_version = clean(&h.app_version, MAX_VERSION);
    Ok(h)
}

async fn read_hello<R: AsyncRead + Unpin>(r: &mut R) -> Result<Hello> {
    match read_msg(r).await? {
        Msg::Hello(h) => Ok(h),
        Msg::Error { message, .. } => Err(peer_error(&message)),
        _ => Err(SyncError::Protocol(tr!(
            "Begrüßung erwartet",
            "Expected a hello message"
        ))),
    }
}

/// Vor dem Austausch beenden: `Error` (wenn `code` gesetzt), `Bye`, Schreibseite schließen und
/// kurz auf das Ende der Gegenstelle warten, damit die Nachrichten nicht durch ein Zurücksetzen
/// der Verbindung verloren gehen.
async fn farewell_early(w: &mut WriteHalf<Io>, r: &mut ReadHalf<Io>, code: &str, message: &str) {
    if !code.is_empty() {
        let m = Msg::Error {
            code: code.into(),
            message: message.into(),
        };
        let _ = write_msg(w, &m).await;
    }
    let _ = write_msg(w, &Msg::Bye).await;
    let _ = w.shutdown().await;
    let _ = tokio::time::timeout(FAREWELL, async {
        for _ in 0..8 {
            if read_msg(r).await.is_err() {
                break;
            }
        }
    })
    .await;
}

async fn read_loop(mut r: ReadHalf<Io>, tx: mpsc::Sender<Result<Msg>>) {
    loop {
        let m = read_msg(&mut r).await;
        let end = m.is_err();
        if tx.send(m).await.is_err() || end {
            break;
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
struct Exchange {
    node: Arc<Node>,
    peer: String,
    w: WriteHalf<Io>,
    rx: mpsc::Receiver<Result<Msg>>,
    /// Was die Gegenstelle nachweislich hat: Vektor aus der Begrüßung, erhöht um ihre `Ack`s und
    /// die `covers` ihrer Pakete.
    known: BTreeMap<String, i64>,
    /// Eigener Versionsvektor bei der letzten Prüfung.
    own: BTreeMap<String, i64>,
    /// `covers` des gesendeten, noch nicht bestätigten Pakets.
    in_flight: Option<BTreeMap<String, i64>>,
    /// Letzte Prüfung: Der Gegenstelle fehlt nichts.
    nothing_to_send: bool,
    /// Offener Wunsch.
    want: Option<SyncObject>,
    /// In dieser Sitzung schon gewünscht.
    asked: BTreeSet<SyncObject>,
    /// `wanted_objects` muss (wieder) geprüft werden.
    check_wants: bool,
    /// Zustand „abgeglichen“ (siehe Moduldoku).
    in_sync: bool,
}

impl Exchange {
    async fn run(&mut self, reg: Registration) -> Result<()> {
        let mut cancel = reg.cancel.clone();
        let mut stop = self.node.stop_signal();
        let mut changed = self.node.changed_signal();
        let mut poll = tokio::time::interval(Duration::from_millis(self.node.poll_ms));
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            if *stop.borrow() || *cancel.borrow() {
                self.farewell().await;
                return Ok(());
            }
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
                _ = poll.tick() => {}
                _ = changed.changed() => {}
                _ = stop.changed() => {}
                _ = cancel.changed() => {}
            }
        }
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
        let synced = caught_up && self.want.is_none() && !self.check_wants;
        if synced && !self.in_sync {
            let now = now_ms();
            self.node
                .update_peer(&self.peer, move |p| {
                    p.last_sync = Some(now);
                    p.last_seen = Some(now);
                })
                .await?;
        }
        self.in_sync = synced;
        Ok(())
    }

    /// Schickt das nächste Paket, falls der Gegenstelle etwas fehlt.
    async fn send_next(&mut self) -> Result<()> {
        let mut limit = MAX_ENTRIES;
        loop {
            let known = self.known.clone();
            let (own, pkg) = with_store(&self.node.store, move |s| {
                let own = s.version_vector()?;
                if covers(&known, &own) {
                    return Ok((own, None));
                }
                Ok((own, Some(s.export_changes(&known, limit)?)))
            })
            .await?;
            self.own = own;
            let pkg = match pkg {
                Some(p) if !p.covers.is_empty() => p,
                // Nichts (mehr) zu liefern; auch wenn Einträge endgültig gelöscht wurden und der
                // Vektor deshalb weiter reicht als das Protokoll.
                _ => {
                    self.nothing_to_send = true;
                    return Ok(());
                }
            };
            let covers = pkg.covers.clone();
            let entries = pkg.entries.len();
            match encode(&Msg::Package(pkg)) {
                Ok(body) => {
                    self.write_package(&body).await?;
                    self.in_flight = Some(covers);
                    self.nothing_to_send = false;
                    return Ok(());
                }
                // Zu groß für einen Rahmen: weniger Einträge.
                Err(_) if limit > 1 && entries > 1 => limit = (limit.min(entries) / 2).max(1),
                Err(e) => return Err(e),
            }
        }
    }

    async fn write_package(&mut self, body: &[u8]) -> Result<()> {
        let hooks = &self.node.hooks;
        let n = hooks.stats.packages_sent.fetch_add(1, Ordering::SeqCst) + 1;
        if hooks.drop_in_package == Some(n) && !self.node.dropped_once.swap(true, Ordering::SeqCst)
        {
            // Testhaken: halber Rahmen, dann ist die Verbindung weg.
            self.w.write_all(&(body.len() as u32).to_be_bytes()).await?;
            self.w.write_all(&body[..body.len() / 2]).await?;
            self.w.flush().await?;
            return Err(SyncError::Io(std::io::Error::new(
                std::io::ErrorKind::ConnectionAborted,
                "Testhaken: Verbindung im Paket abgebrochen",
            )));
        }
        write_frame(&mut self.w, body).await
    }

    async fn next_want(&mut self) -> Result<()> {
        let wanted = with_store(&self.node.store, |s| Ok(s.wanted_objects()?)).await?;
        let next = wanted
            .into_iter()
            .find(|o| !self.asked.contains(o) && !self.node.want_failed_by(o, &self.peer));
        match next {
            Some(o) => {
                write_msg(
                    &mut self.w,
                    &Msg::Want {
                        objects: vec![o.clone()],
                    },
                )
                .await?;
                self.node
                    .hooks
                    .stats
                    .wants_sent
                    .fetch_add(1, Ordering::SeqCst);
                self.asked.insert(o.clone());
                self.want = Some(o);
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
                self.import(pkg).await?;
                merge(&mut self.known, &covers);
                write_msg(&mut self.w, &Msg::Ack { covers }).await?;
                self.check_wants = true;
            }
            Msg::Ack { covers } => {
                let Some(sent) = self.in_flight.take() else {
                    return Err(unexpected());
                };
                // Nur, was wirklich geschickt wurde, gilt als bestätigt.
                let confirmed: BTreeMap<String, i64> = covers
                    .into_iter()
                    .filter_map(|(d, s)| sent.get(&d).map(|&max| (d, s.min(max))))
                    .collect();
                merge(&mut self.known, &confirmed);
                self.node
                    .update_peer(&self.peer, move |p| merge(&mut p.acked, &confirmed))
                    .await?;
            }
            Msg::Want { objects } => {
                if objects.len() > MAX_WANT {
                    return Err(unexpected());
                }
                let (pkg, empty) = with_store(&self.node.store, move |s| {
                    Ok((s.export_objects(&objects)?, s.export_objects(&[])?))
                })
                .await?;
                // Passt die Antwort nicht in einen Rahmen, bleibt sie leer (der Wunsch gilt dann
                // als unerfüllbar, bis sich die Versionen ändern).
                let body = match encode(&Msg::Objects(pkg)) {
                    Ok(b) => b,
                    Err(_) => encode(&Msg::Objects(empty))?,
                };
                write_frame(&mut self.w, &body).await?;
            }
            Msg::Objects(pkg) => {
                let Some(obj) = self.want.take() else {
                    return Err(unexpected());
                };
                self.check_sender(&pkg)?;
                if !pkg.entries.is_empty() {
                    self.import(pkg).await?;
                }
                let o = obj.clone();
                let still = with_store(&self.node.store, move |s| {
                    Ok(s.wanted_objects()?.contains(&o))
                })
                .await?;
                if still {
                    self.node.want_failed(obj, &self.peer).await?;
                } else {
                    self.node.want_served(&obj);
                }
                self.check_wants = true;
            }
            Msg::Bye => return Ok(false),
            Msg::Error { message, .. } => return Err(peer_error(&message)),
            // Prüfung (Digest*), Anhänge (Att*) und Beitritt (Snapshot*) kommen mit den
            // Aufgaben 11 bis 13 hier dazu.
            Msg::DigestReq { .. }
            | Msg::DigestRoot(_)
            | Msg::DigestObjects { .. }
            | Msg::AttReq { .. }
            | Msg::AttChunk { .. }
            | Msg::AttMissing { .. }
            | Msg::SnapshotReq
            | Msg::SnapshotChunk { .. }
            | Msg::Hello(_)
            | Msg::Pair(_) => return Err(unexpected()),
        }
        Ok(true)
    }

    fn check_sender(&self, pkg: &ChangePackage) -> Result<()> {
        if pkg.from_device != self.peer {
            return Err(SyncError::Protocol(tr!(
                "Paket mit fremdem Absender",
                "Package from a foreign sender"
            )));
        }
        Ok(())
    }

    async fn import(&self, pkg: ChangePackage) -> Result<()> {
        self.node.hooks.stats.imports.fetch_add(1, Ordering::SeqCst);
        with_store(&self.node.store, move |s| {
            s.import_changes(&pkg, now_ms())?;
            Ok(())
        })
        .await
    }

    /// `Bye`, Schreibseite schließen, kurz auf das Ende der Gegenstelle warten.
    async fn farewell(&mut self) {
        let _ = write_msg(&mut self.w, &Msg::Bye).await;
        let _ = self.w.shutdown().await;
        let rx = &mut self.rx;
        let _ = tokio::time::timeout(FAREWELL, async {
            while let Some(Ok(_)) = rx.recv().await {}
        })
        .await;
    }
}

fn unexpected() -> SyncError {
    SyncError::Protocol(tr!(
        "Unerwartete Nachricht in der Sitzung",
        "Unexpected message in the session"
    ))
}

/// `a` deckt `b`: für jedes Gerät (außer `""`) mindestens dieselbe `seq`.
fn covers(a: &BTreeMap<String, i64>, b: &BTreeMap<String, i64>) -> bool {
    b.iter()
        .all(|(d, s)| d.is_empty() || a.get(d).copied().unwrap_or(0) >= *s)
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
        };
        let ok = checked_hello(hello("dev-b", &"Ä\n".repeat(100)), &peer).unwrap();
        assert_eq!(ok.name, "Ä".repeat(64));
        assert_eq!(ok.app_version.chars().count(), 32);
        assert!(!ok.app_version.contains('\u{7}'));
        for bad in ["dev-c", "", "dev b", "dév-b"] {
            assert!(matches!(
                checked_hello(hello(bad, "x"), &peer),
                Err(SyncError::Rejected(_))
            ));
        }
        let mut long = peer.clone();
        long.device_id = "x".repeat(129);
        assert!(checked_hello(hello(&long.device_id, "x"), &long).is_err());
    }
}
