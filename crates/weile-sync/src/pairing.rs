//! Kopplung zweier Geräte mit Code-Vergleich und Festlegung (Commitment).
//!
//! B (Initiator) verbindet sich mit A (Responder), beide im TLS-Modus `Pairing`, der jeden
//! Schlüssel annimmt, der den Handshake gültig signiert. Wer wirklich am anderen Ende sitzt,
//! prüfen erst die Menschen: Beide Geräte zeigen einen sechsstelligen Code, der aus der
//! TLS-Sitzung (Exporter), beiden Fingerabdrücken und beiden Zufallswerten abgeleitet wird.
//!
//! Ablauf nach der Begrüßung (`Msg::Hello`, erst B, dann A):
//! 1. B: `Commit { c = hex(SHA-256("weile-pair-commit" ‖ nB)) }`
//! 2. A: `NonceA { nA }`
//! 3. B: `RevealB { nB }`; A prüft `c`, sonst Abbruch.
//! 4. Beide: `code = u32::from_be_bytes(SHA-256("weile-pair-code" ‖ X ‖ fpA ‖ fpB ‖ nA ‖ nB)[0..4])
//!    % 1_000_000`, sechsstellig mit Nullen.
//! 5. Beide Seiten zeigen den Code (`PairingRequest`), `Confirm { ok }` in beide Richtungen; nur
//!    wenn beide `true` sind, trägt jede Seite die andere in `sync_peers` ein. Wer bestätigt hat,
//!    hält die Verbindung bis zur Antwort offen; schließt er vorher, nimmt er die Bestätigung
//!    zurück, und die andere Seite bricht ab.
//!
//! Warum die Festlegung: Ohne sie könnte ein Angreifer in der Mitte so lange Schlüssel oder
//! Zufallswerte probieren, bis die Codes auf beiden Seiten übereinstimmen. B legt sich auf `nB`
//! fest, bevor es `nA` sieht, und A wählt `nA`, bevor es `nB` kennt; keine Seite (auch kein
//! Weiterleiter) kann den Code also gezielt steuern, ein Angriff gelingt höchstens mit
//! Wahrscheinlichkeit 1 : 10⁶. `X` bindet den Code an genau diese TLS-Sitzung: Wer zwei getrennte
//! Sitzungen zu A und B unterhält, hat auf beiden Seiten verschiedene `X` (und andere
//! Fingerabdrücke), also verschiedene Codes.
//!
//! **Begrüßung.** Statt der Bibliothekskennung trägt sie `hex(SHA-256("weile-library" ‖ X ‖
//! library_id))`: Wer dieselbe Bibliothek hat, erkennt das, ein Fremder erfährt die Kennung nicht
//! und kann den Wert nicht in einer anderen Verbindung wiederverwenden. Verschiedene Bibliotheken →
//! `OtherLibrary`, bevor ein Code erscheint. Beim Beitritt schickt B nichts.
//!
//! Der Fingerabdruck der Gegenstelle stammt immer aus der TLS-Verbindung, nie aus einer Nachricht.
//!
//! **Trennung der Modi:** Eine Verbindung im Modus `Pairing` darf nie für den normalen Abgleich
//! benutzt werden. Deshalb entsteht [`PairingStream`] nur über [`PairingStream::accept`] und
//! [`PairingStream::connect`], die selbst die `Pairing`-Konfiguration bauen, und die
//! Kopplungsfunktionen nehmen nur diesen Typ. Der Strom wird am Ende verbraucht und nicht
//! zurückgegeben; nach der Kopplung baut der Abgleich eine neue Verbindung im Modus `Pinned` auf.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, oneshot};
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};
use weile_core::sync::peers::removed_text;
use weile_core::{tr, Store, SyncPeer};

use crate::frame::{read_small, write_msg};
use crate::hello::{check_hello, clean_name, clean_version, valid_device_id, Hello, HelloOutcome};
use crate::msg::{peer_error, rejected_by_peer, Msg};
use crate::tls::{client_config, peer_fingerprint, server_config, PeerCheck};
use crate::{Cancel, Identity, RejectCode, Result, SyncError};

/// Domänentrennung für die Festlegung.
const COMMIT_LABEL: &[u8] = b"weile-pair-commit";
/// Domänentrennung für den Code.
const CODE_LABEL: &[u8] = b"weile-pair-code";
/// Domänentrennung für die verdeckte Bibliothekskennung.
const LIBRARY_LABEL: &[u8] = b"weile-library";
/// Label des TLS-Exporters (RFC 8446 7.5), ohne Kontext.
const EXPORTER_LABEL: &[u8] = b"EXPORTER-weile-pairing";
/// So lange wartet eine Abweisung höchstens auf das Ende der Gegenstelle.
const REFUSE_WAIT: Duration = Duration::from_secs(1);
/// Ohne Bestätigung bricht die Kopplung nach dieser Zeit ab.
pub const PAIRING_TIMEOUT: Duration = Duration::from_secs(120);

/// Kopplungsnachrichten, getaggt mit `p` innerhalb von `Msg::Pair`. Zufallswerte und Festlegung
/// als hex (klein, 64 Zeichen).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "p", rename_all = "snake_case")]
pub(crate) enum PairMsg {
    Commit { c: String },
    NonceA { n: String },
    RevealB { n: String },
    Confirm { ok: bool },
}

/// Eine Kopplung wartet auf die Bestätigung durch den Menschen: Stimmt `code` mit dem Code auf
/// dem anderen Gerät überein? Wird die Anfrage fallen gelassen, gilt das als Ablehnung.
#[derive(Debug)]
pub struct PairingRequest {
    pub code: String,
    pub peer_name: String,
    pub peer_fingerprint: String,
    /// Das andere Gerät hat sich mit diesem verbunden, nicht umgekehrt.
    pub incoming: bool,
    /// Das verbindende Gerät tritt bei: Seine Bibliothek wird ersetzt. Sonst wird zusammengeführt.
    pub joining: bool,
    confirm: Option<oneshot::Sender<bool>>,
    /// Bekommt etwas, wenn die Kopplung gelang; schließt mit ihrem Ende.
    over: Option<oneshot::Receiver<()>>,
    paired: bool,
}

impl PairingRequest {
    pub fn confirm(mut self, ok: bool) {
        self.answer(ok);
    }

    /// Wie [`PairingRequest::confirm`] für Aufrufer, die danach noch auf [`PairingRequest::ended`]
    /// warten. Es zählt die erste Antwort.
    pub fn answer(&mut self, ok: bool) {
        if let Some(confirm) = self.confirm.take() {
            // Ist die Kopplung schon abgebrochen (Zeitlimit, Verbindung weg), hört niemand mehr zu.
            let _ = confirm.send(ok);
        }
    }

    /// Kehrt zurück, sobald die Kopplung vorbei ist: gelungen (`true`), abgelehnt, abgebrochen oder
    /// Zeitlimit.
    pub async fn ended(&mut self) -> bool {
        if let Some(over) = &mut self.over {
            self.paired = over.await.is_ok();
        }
        self.over = None;
        self.paired
    }
}

/// Eine TLS-Verbindung im Modus `Pairing`. Nur hier konstruierbar, damit eine solche Verbindung
/// (die jeden Schlüssel annimmt) nie im normalen Abgleich landet.
pub(crate) struct PairingStream {
    io: TlsStream<TcpStream>,
    own_fp: String,
    peer_fp: String,
    /// 32 Byte TLS-Exporter dieser Sitzung.
    exporter: [u8; 32],
}

impl PairingStream {
    /// Fingerabdruck der Gegenstelle. Der Handshake hat bewiesen, dass sie den Schlüssel hat.
    pub(crate) fn peer_fingerprint(&self) -> &str {
        &self.peer_fp
    }

    /// Annehmende Seite (A).
    pub(crate) async fn accept(id: &Identity, tcp: TcpStream) -> Result<PairingStream> {
        let tls = TlsAcceptor::from(server_config(id, PeerCheck::Pairing))
            .accept(tcp)
            .await?;
        let conn = tls.get_ref().1;
        let peer_fp = peer_fingerprint(conn)?;
        let exporter = conn.export_keying_material([0u8; 32], EXPORTER_LABEL, None)?;
        Ok(PairingStream {
            io: tls.into(),
            own_fp: id.fingerprint(),
            peer_fp,
            exporter,
        })
    }

    /// Verbindende Seite (B).
    pub(crate) async fn connect(id: &Identity, tcp: TcpStream) -> Result<PairingStream> {
        let name = ServerName::try_from("weile-sync").expect("gültiger Name");
        let tls = TlsConnector::from(client_config(id, PeerCheck::Pairing))
            .connect(name, tcp)
            .await?;
        let conn = tls.get_ref().1;
        let peer_fp = peer_fingerprint(conn)?;
        let exporter = conn.export_keying_material([0u8; 32], EXPORTER_LABEL, None)?;
        Ok(PairingStream {
            io: tls.into(),
            own_fp: id.fingerprint(),
            peer_fp,
            exporter,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// A, nimmt die Verbindung an.
    Responder,
    /// B, verbindet sich.
    Initiator,
}

/// Koppeln als verbindende Seite (B). Beim Beitritt (`own.joining`) wird die Gegenstelle nur
/// geliefert, nicht eingetragen: Die Bibliothek, zu der sie gehört, gibt es hier noch nicht.
///
/// Nach `cancel` endet die Kopplung geordnet: Vor der eigenen Bestätigung gilt der Abbruch als
/// Ablehnung. Danach schließt B seine Seite und wartet noch auf die Antwort; hat A im selben
/// Augenblick bestätigt, kommt `Ok`, und der Aufrufer weiß, dass er sich dort abmelden muss.
pub(crate) async fn pair_as_initiator(
    stream: PairingStream,
    own: &Hello,
    store: &Arc<Mutex<Store>>,
    requests: &mpsc::Sender<PairingRequest>,
    now: i64,
    cancel: &Cancel,
) -> Result<SyncPeer> {
    let nonce = random_nonce()?;
    let exchange = exchange(
        stream,
        Role::Initiator,
        own,
        store,
        requests,
        now,
        nonce,
        cancel,
    );
    limited(PAIRING_TIMEOUT, exchange).await
}

/// Koppeln als annehmende Seite (A).
pub(crate) async fn pair_as_responder(
    stream: PairingStream,
    own: &Hello,
    store: &Arc<Mutex<Store>>,
    requests: &mpsc::Sender<PairingRequest>,
    now: i64,
) -> Result<SyncPeer> {
    let nonce = random_nonce()?;
    run(
        stream,
        Role::Responder,
        own,
        store,
        requests,
        now,
        PAIRING_TIMEOUT,
        nonce,
    )
    .await
}

/// Weist eine Kopplung noch vor der eigenen Begrüßung ab. Die Gegenstelle schickt zuerst ihre
/// Begrüßung und liest dann; sie bekommt so die Art der Abweisung, sonst nichts über dieses Gerät.
pub(crate) async fn refuse_stream(stream: PairingStream, code: RejectCode) {
    let (mut r, mut w) = tokio::io::split(stream.io);
    refuse(&mut w, &mut r, code).await;
}

fn random_nonce() -> Result<[u8; 32]> {
    let mut n = [0u8; 32];
    getrandom::fill(&mut n).map_err(|e| {
        SyncError::Io(std::io::Error::other(tr!(
            "Zufallsquelle nicht verfügbar: {e}",
            "Random source unavailable: {e}"
        )))
    })?;
    Ok(n)
}

/// Gemeinsamer Ablauf; Zeitlimit und Zufallswert sind für Tests einstellbar. Das Zeitlimit gilt
/// für die ganze Kopplung einschließlich des Wartens auf die Bestätigung.
#[allow(clippy::too_many_arguments)]
async fn run(
    stream: PairingStream,
    role: Role,
    own: &Hello,
    store: &Arc<Mutex<Store>>,
    requests: &mpsc::Sender<PairingRequest>,
    now: i64,
    timeout: Duration,
    nonce: [u8; 32],
) -> Result<SyncPeer> {
    let never = Cancel::default();
    let exchange = exchange(stream, role, own, store, requests, now, nonce, &never);
    limited(timeout, exchange).await
}

async fn limited(
    timeout: Duration,
    exchange: impl std::future::Future<Output = Result<SyncPeer>>,
) -> Result<SyncPeer> {
    match tokio::time::timeout(timeout, exchange).await {
        Ok(r) => r,
        Err(_) => {
            let secs = timeout.as_secs();
            Err(SyncError::rejected_as(
                RejectCode::TimedOut,
                tr!(
                    "Kopplung abgebrochen: keine Bestätigung innerhalb von {secs} s",
                    "Pairing cancelled: not confirmed within {secs} s"
                ),
            ))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn exchange(
    stream: PairingStream,
    role: Role,
    own: &Hello,
    store: &Arc<Mutex<Store>>,
    requests: &mpsc::Sender<PairingRequest>,
    now: i64,
    nonce: [u8; 32],
    cancel: &Cancel,
) -> Result<SyncPeer> {
    let PairingStream {
        io,
        own_fp,
        peer_fp,
        exporter,
    } = stream;
    if peer_fp == own_fp {
        return Err(SyncError::rejected(tr!(
            "Ein Gerät kann sich nicht mit sich selbst koppeln",
            "A device cannot pair with itself"
        )));
    }
    let (mut r, mut w) = tokio::io::split(io);
    let own = &Hello {
        library_id: own.library_id.as_ref().map(|id| blinded(&exporter, id)),
        ..own.clone()
    };

    // Begrüßung: erst B, dann A. Beide prüfen erst nach dem Austausch, damit auch die andere
    // Seite den Grund (z. B. verschiedene Versionen) erfährt.
    let mut peer = match role {
        Role::Initiator => {
            write_msg(&mut w, &Msg::Hello(own.clone())).await?;
            read_hello(&mut r).await?
        }
        Role::Responder => {
            let peer = read_hello(&mut r).await?;
            write_msg(&mut w, &Msg::Hello(own.clone())).await?;
            peer
        }
    };
    // Name und Version stammen ungeprüft von der Gegenstelle: kürzen, Steuerzeichen weg, bevor
    // sie angezeigt oder gespeichert werden.
    peer.name = clean_name(&peer.name);
    peer.app_version = clean_version(&peer.app_version);
    if let HelloOutcome::Paused(text) = check_hello(own, &peer)? {
        return Err(SyncError::Paused(text));
    }
    // Gleiche Regel wie in der Sitzung (`checked_hello`): Eine Kennung, die dort abgewiesen
    // würde, wird gar nicht erst gekoppelt.
    if !valid_device_id(&peer.device_id) || peer.device_id == own.device_id {
        return Err(SyncError::rejected(tr!(
            "Ungültige Gerätekennung der Gegenstelle",
            "Invalid device id from peer"
        )));
    }
    // Die Kennung in der Begrüßung ist nicht authentisiert. Ist sie schon mit einem anderen
    // Schlüssel gekoppelt, wird abgewiesen, bevor ein Code erscheint: Sonst könnte ein neues
    // Gerät per Code-Bestätigung ein gekoppeltes Gerät (samt Herkunft im Änderungsprotokoll)
    // übernehmen.
    if let Some(text) = foreign_key_conflict(store, &peer.device_id, &peer_fp)? {
        refuse(&mut w, &mut r, RejectCode::KeyConflict).await;
        return Err(SyncError::rejected_as(RejectCode::KeyConflict, text));
    }
    // Entfernen ist endgültig (U4): Ein entfernter Schlüssel wird in keiner Rolle wieder
    // gekoppelt. Die Gegenstelle bekommt nur die Art und bildet den Text selbst.
    if lock(store)?.peer_removed(&peer_fp)? {
        refuse(&mut w, &mut r, RejectCode::Removed).await;
        return Err(SyncError::rejected_as(
            RejectCode::PeerRemoved,
            removed_text(),
        ));
    }

    // Festlegung und Zufallswerte.
    let (n_a, n_b) = match role {
        Role::Initiator => {
            let c = hex(&commitment(&nonce));
            write_msg(&mut w, &Msg::Pair(PairMsg::Commit { c })).await?;
            let n_a = match read_pair(&mut r).await? {
                PairMsg::NonceA { n } => parse_nonce(&n)?,
                _ => return Err(unexpected()),
            };
            let n = hex(&nonce);
            write_msg(&mut w, &Msg::Pair(PairMsg::RevealB { n })).await?;
            (n_a, nonce)
        }
        Role::Responder => {
            let c = match read_pair(&mut r).await? {
                PairMsg::Commit { c } => c,
                _ => return Err(unexpected()),
            };
            // Form prüfen, bevor A seinen Zufallswert preisgibt.
            parse_nonce(&c)?;
            let n = hex(&nonce);
            write_msg(&mut w, &Msg::Pair(PairMsg::NonceA { n })).await?;
            let n_b = match read_pair(&mut r).await? {
                PairMsg::RevealB { n } => parse_nonce(&n)?,
                _ => return Err(unexpected()),
            };
            if hex(&commitment(&n_b)) != c {
                return Err(SyncError::rejected(tr!(
                    "Kopplung abgebrochen: Zufallswert passt nicht zur Festlegung",
                    "Pairing aborted: nonce does not match the commitment"
                )));
            }
            (nonce, n_b)
        }
    };
    // fpA ist immer der Fingerabdruck des Responders, fpB der des Initiators.
    let (fp_a, fp_b) = match role {
        Role::Responder => (&own_fp, &peer_fp),
        Role::Initiator => (&peer_fp, &own_fp),
    };
    let code = derive_code(&exporter, fp_a, fp_b, &n_a, &n_b);

    // Bestätigung durch den Menschen. Die Antwort der Gegenstelle wird parallel gelesen: Lehnt
    // sie zuerst ab, bricht die Kopplung sofort ab.
    let (tx, mut rx) = oneshot::channel();
    // Fällt mit dieser Funktion.
    let (paired, over) = oneshot::channel();
    let request = PairingRequest {
        code,
        peer_name: peer.name.clone(),
        peer_fingerprint: peer_fp.clone(),
        incoming: role == Role::Responder,
        joining: own.joining || peer.joining,
        confirm: Some(tx),
        over: Some(over),
        paired: false,
    };
    // Nach einer Bestätigung schickt und schließt die Gegenstelle nichts, bis sie die Antwort hat.
    // Kommt trotzdem etwas, ist sie weg: abgebrochen oder abgestürzt.
    let (first_tx, mut first) = oneshot::channel();
    let listen = async {
        let answer = read_confirm(&mut r).await;
        let confirmed = matches!(answer, Ok(true));
        let _ = first_tx.send(answer);
        if confirmed {
            let _ = read_small(&mut r).await;
        }
    };
    tokio::pin!(listen);
    let (mut peer_early, mut listened) = (false, false);
    let own_ok = if requests.send(request).await.is_err() {
        // Niemand nimmt Anfragen an: Ablehnung.
        false
    } else {
        loop {
            if peer_early && listened {
                return Err(SyncError::rejected_as(
                    RejectCode::Declined,
                    tr!(
                        "Das andere Gerät hat die Kopplung abgebrochen",
                        "The other device cancelled the pairing"
                    ),
                ));
            }
            tokio::select! {
                biased;
                ok = &mut rx => break ok.unwrap_or(false),
                _ = cancel.cancelled() => break false,
                ok = &mut first, if !peer_early => {
                    if !ok.unwrap_or_else(|_| Err(unexpected()))? {
                        return Err(rejected_by_peer(RejectCode::Declined));
                    }
                    peer_early = true;
                }
                _ = &mut listen, if !listened => listened = true,
            }
        }
    };
    write_msg(&mut w, &Msg::Pair(PairMsg::Confirm { ok: own_ok })).await?;
    // Auch nach eigener Ablehnung die Antwort der Gegenstelle abwarten (oder ihr Ende): Wer
    // schließt, während ihre Nachricht ungelesen im Puffer liegt, setzt die Verbindung zurück,
    // und die Gegenstelle sähe nur einen Netzwerkfehler statt der Ablehnung.
    let mut withdrawn = false;
    let peer_ok = if peer_early {
        Ok(true)
    } else {
        loop {
            tokio::select! {
                biased;
                ok = &mut first => break ok.unwrap_or_else(|_| Err(unexpected())),
                _ = &mut listen, if !listened => listened = true,
                _ = cancel.cancelled(), if !withdrawn => {
                    withdrawn = true;
                    let _ = w.shutdown().await;
                }
            }
        }
    };
    let _ = w.shutdown().await;
    if !own_ok {
        return Err(SyncError::rejected_as(
            RejectCode::Declined,
            tr!("Kopplung abgelehnt", "Pairing declined"),
        ));
    }
    if !peer_ok? {
        return Err(rejected_by_peer(RejectCode::Declined));
    }
    // Restrisiko: Reißt die Verbindung ab, nachdem diese Seite `Confirm { true }` der
    // Gegenstelle gelesen hat, aber bevor die Gegenstelle unseres gelesen hat, ist nur diese
    // Seite gekoppelt. Erneutes Koppeln behebt das (vorhandener Eintrag wird aktualisiert).
    let saved = if own.joining {
        new_peer(&peer, &peer_fp, now)
    } else {
        save_peer(store, &peer, &peer_fp, now)?
    };
    let _ = paired.send(());
    Ok(saved)
}

/// Weist die Kopplung vor dem Code ab: `Error` mit der Art, Schreibseite schließen, Nachrichten
/// der Gegenstelle bis zu ihrem Ende lesen, damit die Meldung nicht durch ein Zurücksetzen der
/// Verbindung verloren geht (begrenzt: Wer hängt, belegt so nicht die einzige Kopplung).
async fn refuse(
    w: &mut WriteHalf<TlsStream<TcpStream>>,
    r: &mut ReadHalf<TlsStream<TcpStream>>,
    code: RejectCode,
) {
    let _ = tokio::time::timeout(REFUSE_WAIT, async {
        let code = code.wire().into();
        let _ = write_msg(w, &Msg::Error { code }).await;
        let _ = w.shutdown().await;
        for _ in 0..4 {
            if read_small(r).await.is_err() {
                break;
            }
        }
    })
    .await;
}

/// Trägt die Gegenstelle ein (atomar über `Store::save_paired_peer`). Ist sie schon gekoppelt
/// (gleiche Kennung **und** gleicher Fingerabdruck), wird der Eintrag ersetzt: neuer Name, neue
/// Versionen, `paired_at = now`, bekannte Adresse bleibt; der bestätigte Stand (`acked`) beginnt
/// leer (doppeltes Senden ist harmlos). Gleiche Kennung mit anderem Schlüssel → `Rejected`,
/// nichts geändert. Gehört der Fingerabdruck bisher zu einer anderen Kennung, wird jener Eintrag
/// entfernt: Der Schlüssel ist per Code bestätigt, die alte Kennung veraltet.
fn save_peer(
    store: &Arc<Mutex<Store>>,
    peer: &Hello,
    fingerprint: &str,
    now: i64,
) -> Result<SyncPeer> {
    let fresh = new_peer(peer, fingerprint, now);
    // Prüft Entfernung und Übernahme einer fremden Kennung erneut, in derselben Transaktion wie
    // das Schreiben.
    let mut s = lock(store)?;
    match s.save_paired_peer(&fresh) {
        Err(weile_core::Error::Invalid(text)) => {
            let code = if s.peer_removed(fingerprint)? {
                RejectCode::PeerRemoved
            } else {
                RejectCode::KeyConflict
            };
            Err(SyncError::rejected_as(code, text))
        }
        r => Ok(r?),
    }
}

/// Eintrag für eine gerade gekoppelte Gegenstelle.
fn new_peer(peer: &Hello, fingerprint: &str, now: i64) -> SyncPeer {
    SyncPeer {
        device_id: peer.device_id.clone(),
        name: peer.name.clone(),
        fingerprint: fingerprint.to_string(),
        // Leer: Eine schon bekannte Adresse bleibt erhalten (`save_paired_peer`).
        address: String::new(),
        acked: Default::default(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        app_version: peer.app_version.clone(),
        schema_version: peer.schema_version,
        paired_at: now,
        last_check: None,
    }
}

/// Text für die Ablehnung, wenn `device_id` schon mit einem anderen Schlüssel gekoppelt ist.
fn foreign_key_conflict(
    store: &Arc<Mutex<Store>>,
    device_id: &str,
    fingerprint: &str,
) -> Result<Option<String>> {
    let peers = lock(store)?.sync_peers()?;
    Ok(peers
        .into_iter()
        .find(|p| p.device_id == device_id && p.fingerprint != fingerprint)
        .map(|p| {
            let name = p.name;
            tr!(
                "{name} ist schon gekoppelt (anderer Schlüssel). Bitte das Gerät zuerst entfernen.",
                "{name} is already paired (different key). Please remove the device first."
            )
        }))
}

fn lock(store: &Arc<Mutex<Store>>) -> Result<std::sync::MutexGuard<'_, Store>> {
    store.lock().map_err(|_| {
        SyncError::Io(std::io::Error::other(tr!(
            "Bibliothek nicht verfügbar",
            "Library unavailable"
        )))
    })
}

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

async fn read_pair<R: AsyncRead + Unpin>(r: &mut R) -> Result<PairMsg> {
    match read_small(r).await? {
        Msg::Pair(p) => Ok(p),
        Msg::Error { code } => Err(peer_error(&code)),
        _ => Err(SyncError::Protocol(tr!(
            "Kopplungsnachricht erwartet",
            "Expected a pairing message"
        ))),
    }
}

async fn read_confirm(r: &mut ReadHalf<TlsStream<TcpStream>>) -> Result<bool> {
    match read_pair(r).await? {
        PairMsg::Confirm { ok } => Ok(ok),
        _ => Err(unexpected()),
    }
}

fn unexpected() -> SyncError {
    SyncError::Protocol(tr!(
        "Unerwartete Kopplungsnachricht",
        "Unexpected pairing message"
    ))
}

/// SHA-256("weile-pair-commit" ‖ n).
fn commitment(n: &[u8; 32]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(COMMIT_LABEL);
    h.update(n);
    h.finalize().into()
}

/// Bibliothekskennung für die Begrüßung, an diese TLS-Sitzung gebunden.
fn blinded(x: &[u8; 32], library_id: &str) -> String {
    let mut h = Sha256::new();
    h.update(LIBRARY_LABEL);
    h.update(x);
    h.update(library_id.as_bytes());
    hex(&h.finalize())
}

/// Sechsstelliger Code aus Exporter, Fingerabdrücken (ASCII-hex) und Zufallswerten (roh).
/// `fp_a`/`n_a` gehören immer dem Responder, `fp_b`/`n_b` dem Initiator.
fn derive_code(x: &[u8; 32], fp_a: &str, fp_b: &str, n_a: &[u8; 32], n_b: &[u8; 32]) -> String {
    let mut h = Sha256::new();
    h.update(CODE_LABEL);
    h.update(x);
    h.update(fp_a.as_bytes());
    h.update(fp_b.as_bytes());
    h.update(n_a);
    h.update(n_b);
    let d = h.finalize();
    let v = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) % 1_000_000;
    format!("{v:06}")
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(DIGITS[(b >> 4) as usize] as char);
        s.push(DIGITS[(b & 0xf) as usize] as char);
    }
    s
}

/// 32 Byte aus genau 64 kleinen Hex-Zeichen.
fn parse_nonce(s: &str) -> Result<[u8; 32]> {
    fn digit(c: u8) -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        }
    }
    let bad = || {
        SyncError::Protocol(tr!(
            "Ungültiger Wert in der Kopplung (64 Hex-Zeichen erwartet)",
            "Invalid pairing value (expected 64 hex characters)"
        ))
    };
    let b = s.as_bytes();
    if b.len() != 64 {
        return Err(bad());
    }
    let mut out = [0u8; 32];
    for (byte, [high, low]) in out.iter_mut().zip(b.as_chunks::<2>().0) {
        *byte = (digit(*high).ok_or_else(bad)? << 4) | digit(*low).ok_or_else(bad)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::read_msg;
    use std::collections::BTreeMap;
    use tokio::net::TcpListener;

    use crate::hello::PROTOCOL_VERSION;

    struct Side {
        id: Identity,
        hello: Hello,
        store: Arc<Mutex<Store>>,
        tx: mpsc::Sender<PairingRequest>,
        rx: mpsc::Receiver<PairingRequest>,
    }

    fn side(device: &str, name: &str) -> Side {
        let (tx, rx) = mpsc::channel(4);
        Side {
            id: Identity::generate().unwrap(),
            hello: Hello {
                protocol: PROTOCOL_VERSION,
                schema_version: 18,
                app_version: "0.2.0".into(),
                library_id: None,
                device_id: device.into(),
                name: name.into(),
                wall_ms: 0,
                vector: BTreeMap::new(),
                joining: false,
            },
            store: Arc::new(Mutex::new(Store::open_in_memory().unwrap())),
            tx,
            rx,
        }
    }

    /// TLS-Verbindung über 127.0.0.1 im Modus `Pairing`: (Seite von A, Seite von B).
    async fn tls_pair(a: &Identity, b: &Identity) -> (PairingStream, PairingStream) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let (sa, sb) = tokio::join!(
            async {
                let (tcp, _) = l.accept().await.unwrap();
                PairingStream::accept(a, tcp).await.unwrap()
            },
            async {
                let tcp = TcpStream::connect(addr).await.unwrap();
                PairingStream::connect(b, tcp).await.unwrap()
            }
        );
        (sa, sb)
    }

    fn peers(s: &Side) -> Vec<SyncPeer> {
        s.store.lock().unwrap().sync_peers().unwrap()
    }

    const T: Duration = Duration::from_secs(10);

    #[tokio::test]
    async fn both_sides_show_same_code_and_pair() {
        let mut a = side("dev-a", "Laptop");
        let mut b = side("dev-b", "Desktop");
        let (sa, sb) = tls_pair(&a.id, &b.id).await;
        let ra = run(
            sa,
            Role::Responder,
            &a.hello,
            &a.store,
            &a.tx,
            100,
            T,
            random_nonce().unwrap(),
        );
        let rb = run(
            sb,
            Role::Initiator,
            &b.hello,
            &b.store,
            &b.tx,
            200,
            T,
            random_nonce().unwrap(),
        );
        let ui = async {
            let qa = a.rx.recv().await.unwrap();
            let qb = b.rx.recv().await.unwrap();
            assert_eq!(qa.code, qb.code);
            assert_eq!(qa.code.len(), 6);
            assert!(qa.code.chars().all(|c| c.is_ascii_digit()));
            assert_eq!(qa.peer_fingerprint, b.id.fingerprint());
            assert_eq!(qb.peer_fingerprint, a.id.fingerprint());
            assert_eq!(qa.peer_name, "Desktop");
            assert_eq!(qb.peer_name, "Laptop");
            qa.confirm(true);
            qb.confirm(true);
        };
        let (ra, rb, ()) = tokio::join!(ra, rb, ui);
        let pa = ra.unwrap();
        let pb = rb.unwrap();
        assert_eq!(pa.device_id, "dev-b");
        assert_eq!(pa.fingerprint, b.id.fingerprint());
        assert_eq!(pa.paired_at, 100);
        assert_eq!(pb.device_id, "dev-a");
        assert_eq!(pb.fingerprint, a.id.fingerprint());
        assert_eq!(pb.name, "Laptop");
        assert_eq!(pb.app_version, "0.2.0");
        assert_eq!(pb.schema_version, 18);
        assert_eq!(peers(&a), vec![pa]);
        assert_eq!(peers(&b), vec![pb]);
    }

    #[tokio::test]
    async fn repairing_updates_existing_peer() {
        let mut a = side("dev-a", "Laptop");
        let mut b = side("dev-b", "Desktop");
        for (round, now) in [(0, 100), (1, 500)] {
            if round == 1 {
                b.hello.name = "Neuer Name".into();
                let mut s = a.store.lock().unwrap();
                let mut p = s.sync_peers().unwrap().remove(0);
                p.address = "192.0.2.1:4711".into();
                s.update_sync_peer(&p).unwrap();
            }
            let (sa, sb) = tls_pair(&a.id, &b.id).await;
            let ra = run(
                sa,
                Role::Responder,
                &a.hello,
                &a.store,
                &a.tx,
                now,
                T,
                [1; 32],
            );
            let rb = run(
                sb,
                Role::Initiator,
                &b.hello,
                &b.store,
                &b.tx,
                now,
                T,
                [2; 32],
            );
            let ui = async {
                a.rx.recv().await.unwrap().confirm(true);
                b.rx.recv().await.unwrap().confirm(true);
            };
            let (ra, rb, ()) = tokio::join!(ra, rb, ui);
            ra.unwrap();
            rb.unwrap();
        }
        let pa = peers(&a);
        assert_eq!(pa.len(), 1);
        assert_eq!(pa[0].name, "Neuer Name");
        assert_eq!(pa[0].address, "192.0.2.1:4711", "bekannte Adresse bleibt");
        assert_eq!(pa[0].paired_at, 500);
        assert_eq!(peers(&b).len(), 1);
    }

    #[tokio::test]
    async fn one_side_declines_nobody_pairs() {
        for decliner in [Role::Responder, Role::Initiator] {
            let mut a = side("dev-a", "Laptop");
            let mut b = side("dev-b", "Desktop");
            let (sa, sb) = tls_pair(&a.id, &b.id).await;
            let ra = run(
                sa,
                Role::Responder,
                &a.hello,
                &a.store,
                &a.tx,
                1,
                T,
                [1; 32],
            );
            let rb = run(
                sb,
                Role::Initiator,
                &b.hello,
                &b.store,
                &b.tx,
                1,
                T,
                [2; 32],
            );
            let ui = async {
                let qa = a.rx.recv().await.unwrap();
                let qb = b.rx.recv().await.unwrap();
                qa.confirm(decliner != Role::Responder);
                qb.confirm(decliner != Role::Initiator);
            };
            let (ra, rb, ()) = tokio::join!(ra, rb, ui);
            assert!(matches!(ra, Err(SyncError::Rejected { .. })), "{ra:?}");
            assert!(matches!(rb, Err(SyncError::Rejected { .. })), "{rb:?}");
            assert!(peers(&a).is_empty());
            assert!(peers(&b).is_empty());
        }
    }

    #[tokio::test]
    async fn dropped_request_counts_as_decline() {
        let mut a = side("dev-a", "Laptop");
        let mut b = side("dev-b", "Desktop");
        let (sa, sb) = tls_pair(&a.id, &b.id).await;
        let ra = run(
            sa,
            Role::Responder,
            &a.hello,
            &a.store,
            &a.tx,
            1,
            T,
            [1; 32],
        );
        let rb = run(
            sb,
            Role::Initiator,
            &b.hello,
            &b.store,
            &b.tx,
            1,
            T,
            [2; 32],
        );
        let ui = async {
            drop(a.rx.recv().await.unwrap());
            b.rx.recv().await.unwrap().confirm(true);
        };
        let (ra, rb, ()) = tokio::join!(ra, rb, ui);
        assert!(matches!(ra, Err(SyncError::Rejected { .. })), "{ra:?}");
        assert!(matches!(rb, Err(SyncError::Rejected { .. })), "{rb:?}");
        assert!(peers(&a).is_empty() && peers(&b).is_empty());
    }

    /// Lehnt eine Seite ab, bricht die andere sofort ab, ohne auf ihren Menschen zu warten.
    #[tokio::test]
    async fn early_decline_aborts_waiting_side() {
        let mut a = side("dev-a", "Laptop");
        let mut b = side("dev-b", "Desktop");
        let (sa, sb) = tls_pair(&a.id, &b.id).await;
        let ra = run(
            sa,
            Role::Responder,
            &a.hello,
            &a.store,
            &a.tx,
            1,
            T,
            [1; 32],
        );
        let rb = run(
            sb,
            Role::Initiator,
            &b.hello,
            &b.store,
            &b.tx,
            1,
            T,
            [2; 32],
        );
        let started = std::time::Instant::now();
        let ui = async {
            let qb = b.rx.recv().await.unwrap();
            a.rx.recv().await.unwrap().confirm(false);
            qb // nie bestätigt, bis zum Ende gehalten
        };
        let (ra, rb, _qb) = tokio::join!(ra, rb, ui);
        assert!(matches!(ra, Err(SyncError::Rejected { .. })), "{ra:?}");
        assert!(matches!(rb, Err(SyncError::Rejected { .. })), "{rb:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
        assert!(peers(&a).is_empty() && peers(&b).is_empty());
    }

    /// Ein neuer Schlüssel gibt sich als schon gekoppeltes Gerät X aus (gleiche Kennung und
    /// gleicher Name). A weist ab, bevor ein Code gezeigt wird; X bleibt unverändert.
    #[tokio::test]
    async fn foreign_key_cannot_take_over_paired_device_id() {
        let mut a = side("dev-a", "Laptop");
        let x = side("dev-x", "Handy");
        let x_row = SyncPeer {
            device_id: "dev-x".into(),
            name: "Handy".into(),
            fingerprint: x.id.fingerprint(),
            address: "192.0.2.7:4711".into(),
            acked: BTreeMap::from([("dev-a".to_string(), 3)]),
            last_seen: Some(1),
            last_sync: Some(2),
            last_error: String::new(),
            app_version: "0.2.0".into(),
            schema_version: 18,
            paired_at: 5,
            last_check: None,
        };
        a.store.lock().unwrap().add_sync_peer(&x_row).unwrap();
        let mut n = side("dev-x", "Handy");
        let (sa, sn) = tls_pair(&a.id, &n.id).await;
        let ra = run(
            sa,
            Role::Responder,
            &a.hello,
            &a.store,
            &a.tx,
            9,
            T,
            [1; 32],
        );
        let rn = run(
            sn,
            Role::Initiator,
            &n.hello,
            &n.store,
            &n.tx,
            9,
            T,
            [2; 32],
        );
        let (ra, rn) = tokio::join!(ra, rn);
        let Err(SyncError::Rejected { message: text, .. }) = ra else {
            panic!("{ra:?}")
        };
        assert!(text.contains("Handy"), "{text}");
        assert!(matches!(rn, Err(SyncError::Rejected { .. })), "{rn:?}");
        assert!(a.rx.try_recv().is_err(), "A darf keinen Code zeigen");
        assert!(n.rx.try_recv().is_err(), "N bekommt keinen Code");
        assert_eq!(peers(&a), vec![x_row]);
        assert!(peers(&n).is_empty());
    }

    /// Vor der Bestätigung liest die Kopplung nur kleine Rahmen: Eine angekündigte große
    /// Begrüßung endet sofort, ohne auf den Rumpf zu warten.
    #[tokio::test]
    async fn oversized_pairing_frame_ends_at_once() {
        let a = side("dev-a", "Laptop");
        let b = side("dev-b", "Desktop");
        let (sa, mut sb) = tls_pair(&a.id, &b.id).await;
        let len = (crate::frame::MAX_PRE_AUTH_FRAME as u32 + 1).to_be_bytes();
        sb.io.write_all(&len).await.unwrap();
        sb.io.flush().await.unwrap();
        let ra = tokio::time::timeout(
            Duration::from_secs(2),
            run(
                sa,
                Role::Responder,
                &a.hello,
                &a.store,
                &a.tx,
                9,
                T,
                [1; 32],
            ),
        )
        .await
        .expect("kein Warten auf den Rumpf");
        assert!(matches!(ra, Err(SyncError::Protocol(_))), "{ra:?}");
        drop(sb);
    }

    /// Eine Gerätekennung, die später jede Sitzung abweisen würde (Leerzeichen, Nicht-ASCII, über
    /// 128 Zeichen), wird schon beim Koppeln abgewiesen, bevor ein Code erscheint.
    #[tokio::test]
    async fn invalid_device_id_is_refused_before_code() {
        for bad in ["dev b".to_string(), "dév".to_string(), "x".repeat(129)] {
            let mut a = side("dev-a", "Laptop");
            let mut b = side(&bad, "Desktop");
            let (sa, sb) = tls_pair(&a.id, &b.id).await;
            let ra = run(
                sa,
                Role::Responder,
                &a.hello,
                &a.store,
                &a.tx,
                9,
                T,
                [1; 32],
            );
            let rb = run(
                sb,
                Role::Initiator,
                &b.hello,
                &b.store,
                &b.tx,
                9,
                T,
                [2; 32],
            );
            let (ra, _rb) = tokio::join!(ra, rb);
            assert!(
                matches!(ra, Err(SyncError::Rejected { .. })),
                "{bad}: {ra:?}"
            );
            assert!(a.rx.try_recv().is_err(), "{bad}: A darf keinen Code zeigen");
            assert!(b.rx.try_recv().is_err(), "{bad}: B bekommt keinen Code");
            assert!(peers(&a).is_empty());
        }
    }

    /// Ein im Verbund entfernter Schlüssel lässt sich nicht wieder koppeln, egal wer verbindet:
    /// Abweisung vor dem Code, die Gegenstelle bekommt `removed` und bildet den Text selbst.
    #[tokio::test]
    async fn removed_key_is_refused_in_both_roles() {
        for a_initiates in [false, true] {
            let mut a = side("dev-a", "Laptop");
            a.store = Arc::new(Mutex::new(
                Store::open_in_memory()
                    .unwrap()
                    .with_device("dev-a")
                    .unwrap(),
            ));
            let mut x = side("dev-x", "Handy");
            let row = SyncPeer {
                device_id: "dev-x".into(),
                name: "Handy".into(),
                fingerprint: x.id.fingerprint(),
                address: String::new(),
                acked: BTreeMap::new(),
                last_seen: None,
                last_sync: None,
                last_error: String::new(),
                app_version: "0.2.0".into(),
                schema_version: 18,
                paired_at: 5,
                last_check: None,
            };
            {
                let mut s = a.store.lock().unwrap();
                s.add_sync_peer(&row).unwrap();
                s.remove_paired_peer("dev-x", 10).unwrap();
            }
            let (role_a, role_x) = if a_initiates {
                (Role::Initiator, Role::Responder)
            } else {
                (Role::Responder, Role::Initiator)
            };
            let (sa, sx) = if a_initiates {
                let (sx, sa) = tls_pair(&x.id, &a.id).await;
                (sa, sx)
            } else {
                tls_pair(&a.id, &x.id).await
            };
            let ra = run(sa, role_a, &a.hello, &a.store, &a.tx, 20, T, [1; 32]);
            let rx = run(sx, role_x, &x.hello, &x.store, &x.tx, 20, T, [2; 32]);
            let (ra, rx) = tokio::join!(ra, rx);
            // Wer von beiden den neuen Schlüssel braucht, sagt die Art.
            let Err(SyncError::Rejected { message, code }) = ra else {
                panic!("{ra:?}")
            };
            assert_eq!(code, Some(RejectCode::PeerRemoved));
            assert!(message.contains("auf dem anderen Gerät"), "{message}");
            let Err(SyncError::Rejected {
                message: text,
                code,
            }) = rx
            else {
                panic!("{rx:?}")
            };
            assert_eq!(code, Some(RejectCode::Removed));
            assert!(
                text.contains("entfernt") && text.contains("Neuen Schlüssel erzeugen"),
                "{text}"
            );
            assert!(!text.contains("Gegenstelle meldet"), "{text}");
            assert!(a.rx.try_recv().is_err(), "A darf keinen Code zeigen");
            assert!(x.rx.try_recv().is_err(), "X bekommt keinen Code");
            assert!(peers(&a).is_empty());
            assert!(peers(&x).is_empty());
        }
    }

    /// Name und Version der Gegenstelle werden gekürzt und von Steuerzeichen befreit; was
    /// sie als Fehler meldet, erscheint nie selbst, nur ein eigener Text.
    #[tokio::test]
    async fn untrusted_peer_strings_are_capped() {
        let mut a = side("dev-a", "Laptop");
        let mut b = side("dev-b", "Desktop");
        b.hello.name = format!("Bö\u{1b}[31m{}\n", "x".repeat(100));
        b.hello.app_version = format!("0.2.0\r{}", "9".repeat(50));
        a.hello.app_version = b.hello.app_version.clone();
        let (sa, sb) = tls_pair(&a.id, &b.id).await;
        let ra = run(
            sa,
            Role::Responder,
            &a.hello,
            &a.store,
            &a.tx,
            1,
            T,
            [1; 32],
        );
        let rb = run(
            sb,
            Role::Initiator,
            &b.hello,
            &b.store,
            &b.tx,
            1,
            T,
            [2; 32],
        );
        let ui = async {
            let qa = a.rx.recv().await.unwrap();
            assert!(qa.peer_name.chars().count() <= 64, "{}", qa.peer_name);
            assert!(!qa.peer_name.chars().any(char::is_control));
            assert!(qa.peer_name.starts_with("Bö[31m"));
            qa.confirm(true);
            b.rx.recv().await.unwrap().confirm(true);
        };
        let (ra, rb, ()) = tokio::join!(ra, rb, ui);
        let p = ra.unwrap();
        rb.unwrap();
        assert!(p.name.chars().count() <= 64 && !p.name.chars().any(char::is_control));
        assert!(p.app_version.chars().count() <= 32);
        assert!(!p.app_version.chars().any(char::is_control));
        assert_eq!(peers(&a), vec![p]);

        // Fehlermeldung der Gegenstelle.
        let a = side("dev-a", "Laptop");
        let b = side("dev-b", "Desktop");
        let (mut sa, sb) = tls_pair(&a.id, &b.id).await;
        let rb = run(
            sb,
            Role::Initiator,
            &b.hello,
            &b.store,
            &b.tx,
            1,
            T,
            [2; 32],
        );
        let evil = async {
            let io = &mut sa.io;
            let _ = read_msg(io).await.unwrap();
            let code = format!("böse\u{7}{}", "y".repeat(500));
            write_msg(io, &Msg::Error { code }).await.unwrap();
        };
        let (rb, ()) = tokio::join!(rb, evil);
        let Err(SyncError::Rejected { message: text, .. }) = rb else {
            panic!("{rb:?}")
        };
        assert!(!text.contains("böse"), "fremder Text angezeigt: {text}");
        assert!(text.contains("andere Gerät"), "{text}");
    }

    /// Manipulierter Initiator: legt sich auf ein `nB` fest und enthüllt ein anderes.
    #[tokio::test]
    async fn wrong_reveal_aborts() {
        let mut a = side("dev-a", "Laptop");
        let b = side("dev-b", "Desktop");
        let (sa, mut sb) = tls_pair(&a.id, &b.id).await;
        let ra = run(
            sa,
            Role::Responder,
            &a.hello,
            &a.store,
            &a.tx,
            1,
            T,
            [1; 32],
        );
        let evil = async {
            let io = &mut sb.io;
            write_msg(io, &Msg::Hello(b.hello.clone())).await.unwrap();
            let Msg::Hello(_) = read_msg(io).await.unwrap() else {
                panic!("Begrüßung erwartet")
            };
            let c = hex(&commitment(&[2; 32]));
            write_msg(io, &Msg::Pair(PairMsg::Commit { c }))
                .await
                .unwrap();
            let Msg::Pair(PairMsg::NonceA { .. }) = read_msg(io).await.unwrap() else {
                panic!("NonceA erwartet")
            };
            let n = hex(&[3; 32]);
            write_msg(io, &Msg::Pair(PairMsg::RevealB { n }))
                .await
                .unwrap();
            // A bricht ab; danach kommt keine Kopplungsnachricht mehr.
            let next = read_msg(io).await;
            assert!(
                !matches!(next, Ok(Msg::Pair(PairMsg::Confirm { ok: true }))),
                "{next:?}"
            );
        };
        let (ra, ()) = tokio::join!(ra, evil);
        assert!(matches!(ra, Err(SyncError::Rejected { .. })), "{ra:?}");
        assert!(a.rx.try_recv().is_err(), "A darf keinen Code zeigen");
        assert!(peers(&a).is_empty());
    }

    #[tokio::test]
    async fn malformed_nonce_is_rejected() {
        let a = side("dev-a", "Laptop");
        let b = side("dev-b", "Desktop");
        let (mut sa, sb) = tls_pair(&a.id, &b.id).await;
        let rb = run(
            sb,
            Role::Initiator,
            &b.hello,
            &b.store,
            &b.tx,
            1,
            T,
            [2; 32],
        );
        let evil = async {
            let io = &mut sa.io;
            let Msg::Hello(_) = read_msg(io).await.unwrap() else {
                panic!()
            };
            write_msg(io, &Msg::Hello(a.hello.clone())).await.unwrap();
            let Msg::Pair(PairMsg::Commit { .. }) = read_msg(io).await.unwrap() else {
                panic!()
            };
            let n = "zz".repeat(32);
            write_msg(io, &Msg::Pair(PairMsg::NonceA { n }))
                .await
                .unwrap();
        };
        let (rb, ()) = tokio::join!(rb, evil);
        assert!(
            matches!(rb, Err(SyncError::Rejected { .. } | SyncError::Protocol(_))),
            "{rb:?}"
        );
        assert!(peers(&b).is_empty());
    }

    #[tokio::test]
    async fn version_mismatch_pauses_pairing() {
        let a = side("dev-a", "Laptop");
        let mut b = side("dev-b", "Desktop");
        b.hello.schema_version = 19;
        let (sa, sb) = tls_pair(&a.id, &b.id).await;
        let ra = run(
            sa,
            Role::Responder,
            &a.hello,
            &a.store,
            &a.tx,
            1,
            T,
            [1; 32],
        );
        let rb = run(
            sb,
            Role::Initiator,
            &b.hello,
            &b.store,
            &b.tx,
            1,
            T,
            [2; 32],
        );
        let (ra, rb) = tokio::join!(ra, rb);
        assert!(matches!(ra, Err(SyncError::Paused(_))), "{ra:?}");
        assert!(matches!(rb, Err(SyncError::Paused(_))), "{rb:?}");
        assert!(peers(&a).is_empty() && peers(&b).is_empty());
    }

    /// M beendet TLS zu A und zu B (mit seinem eigenen Schlüssel) und reicht alle Nachrichten
    /// unverändert weiter. Selbst mit festen, gleichen Zufallswerten sehen A und B verschiedene
    /// Codes, weil Exporter und Fingerabdrücke der beiden Sitzungen verschieden sind.
    #[tokio::test]
    async fn relay_in_the_middle_shows_different_codes() {
        let mut a = side("dev-a", "Laptop");
        let mut b = side("dev-b", "Desktop");
        let m = Identity::generate().unwrap();
        // A ↔ M (M als Initiator), M ↔ B (M als Responder).
        let (sa, m_to_a) = tls_pair(&a.id, &m).await;
        let (m_to_b, sb) = tls_pair(&m, &b.id).await;

        let relay = async move {
            let (mut ar, mut aw) = tokio::io::split(m_to_a.io);
            let (mut br, mut bw) = tokio::io::split(m_to_b.io);
            let a_to_b = async {
                while let Ok(msg) = read_msg(&mut ar).await {
                    if write_msg(&mut bw, &msg).await.is_err() {
                        break;
                    }
                }
            };
            let b_to_a = async {
                while let Ok(msg) = read_msg(&mut br).await {
                    if write_msg(&mut aw, &msg).await.is_err() {
                        break;
                    }
                }
            };
            tokio::join!(a_to_b, b_to_a);
        };
        let relay = tokio::spawn(relay);

        let ra = run(
            sa,
            Role::Responder,
            &a.hello,
            &a.store,
            &a.tx,
            1,
            T,
            [7; 32],
        );
        let rb = run(
            sb,
            Role::Initiator,
            &b.hello,
            &b.store,
            &b.tx,
            1,
            T,
            [9; 32],
        );
        let ui = async {
            let qa = a.rx.recv().await.unwrap();
            let qb = b.rx.recv().await.unwrap();
            assert_ne!(qa.code, qb.code, "Weiterleitung muss auffallen");
            // Beide sehen den Schlüssel von M, nicht den des anderen.
            assert_eq!(qa.peer_fingerprint, m.fingerprint());
            assert_eq!(qb.peer_fingerprint, m.fingerprint());
            // Die Menschen sehen verschiedene Codes und lehnen ab.
            qa.confirm(false);
            qb.confirm(false);
        };
        let (ra, rb, ()) = tokio::join!(ra, rb, ui);
        assert!(ra.is_err() && rb.is_err());
        assert!(peers(&a).is_empty() && peers(&b).is_empty());
        relay.abort();
    }

    #[tokio::test]
    async fn pairing_times_out() {
        let mut a = side("dev-a", "Laptop");
        let mut b = side("dev-b", "Desktop");
        let (sa, sb) = tls_pair(&a.id, &b.id).await;
        // Verschiedene Fristen, damit der Ablauf feststeht: A bricht nach 300 ms selbst ab
        // (Zeitüberschreitung), B sieht danach nur noch das Ende der Verbindung. Mit derselben
        // Frist hinge es vom Zufall ab, welche Seite zuerst abbricht.
        let short = Duration::from_millis(300);
        let long = Duration::from_secs(120);
        let ra = run(
            sa,
            Role::Responder,
            &a.hello,
            &a.store,
            &a.tx,
            1,
            short,
            [1; 32],
        );
        let rb = run(
            sb,
            Role::Initiator,
            &b.hello,
            &b.store,
            &b.tx,
            1,
            long,
            [2; 32],
        );
        let ui = async {
            // Anfragen festhalten, aber nie bestätigen. Bricht A früh genug ab, kommt auf einer
            // oder beiden Seiten keine: nicht darauf warten.
            let _held = tokio::join!(a.rx.recv(), b.rx.recv());
            std::future::pending::<()>().await
        };
        let started = std::time::Instant::now();
        let (ra, rb) = tokio::select! {
            r = async { tokio::join!(ra, rb) } => r,
            () = ui => unreachable!(),
        };
        assert!(matches!(ra, Err(SyncError::Rejected { .. })), "{ra:?}");
        // B endet mit A, nicht erst mit seiner eigenen Frist: abgewiesen oder Netzwerkfehler.
        assert!(
            matches!(rb, Err(SyncError::Rejected { .. }) | Err(SyncError::Io(_))),
            "{rb:?}"
        );
        assert!(started.elapsed() < long);
        assert!(peers(&a).is_empty() && peers(&b).is_empty());
    }

    #[test]
    fn code_derivation_is_fixed() {
        // Feste Eingaben → fester Code; schützt vor unbemerkter Änderung der Ableitung.
        let fp_a = "a".repeat(64);
        let fp_b = "b".repeat(64);
        let code = derive_code(&[0; 32], &fp_a, &fp_b, &[1; 32], &[2; 32]);
        let mut h = Sha256::new();
        h.update(b"weile-pair-code");
        h.update([0u8; 32]);
        h.update(fp_a.as_bytes());
        h.update(fp_b.as_bytes());
        h.update([1u8; 32]);
        h.update([2u8; 32]);
        let d = h.finalize();
        let want = u32::from_be_bytes([d[0], d[1], d[2], d[3]]) % 1_000_000;
        assert_eq!(code, format!("{want:06}"));
        // Vertauschte Rollen ergeben einen anderen Code.
        assert_ne!(
            code,
            derive_code(&[0; 32], &fp_b, &fp_a, &[1; 32], &[2; 32])
        );
        assert_eq!(hex(&commitment(&[2; 32])).len(), 64);
        assert_eq!(parse_nonce(&hex(&[5; 32])).unwrap(), [5; 32]);
        assert!(parse_nonce("ab").is_err());
        assert!(parse_nonce(&"AB".repeat(32)).is_err());
    }
}
