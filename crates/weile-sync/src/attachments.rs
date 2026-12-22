//! Anhänge zwischen gekoppelten Geräten übertragen.
//!
//! **Holen.** Beim Verbinden, nach jedem Einspielen und wenn eine andere Sitzung einen Anhang
//! freigibt, prüft die Sitzung [`weile_core::Store::missing_attachments`]. Hashes ohne Metadaten
//! werden übersprungen (die Datei ließe sich nicht ablegen); sie kommen nach dem nächsten
//! Einspielen wieder in Frage, ohne dass vorher etwas angefordert oder verworfen wird. Je Sitzung
//! läuft höchstens ein Anhang, je Knoten holt höchstens eine Sitzung denselben Anhang (eine
//! Teildatei je Hash). Angefordert wird stückweise: `AttReq { hash, offset }`, die Gegenstelle
//! antwortet mit genau einem `AttChunk` (höchstens 1 MiB) oder `AttMissing`; die nächste
//! Anforderung folgt erst nach dem Stück (Flusskontrolle ohne Puffer). Die Stücke landen in
//! `attachments/.part/<hash>`; `offset` ist deren vorhandene Länge, eine abgerissene Übertragung
//! geht also dort weiter. Nach dem letzten Stück wird der SHA-256 geprüft, ohne Sperre der
//! Bibliothek (`CheckedFile`), dann die Datei abgelegt; erst dann erscheint sie am Zielpfad.
//! Stimmt der Hash nicht, wird die Teildatei
//! gelöscht und neu angefordert, höchstens [`MAX_RETRIES`]-mal je Hash und Verbindung, danach
//! `last_error`. `AttMissing` merkt sich die Sitzung und gibt
//! den Anhang frei, damit eine Sitzung zu einem anderen Gerät ihn holt. Kommt die Datei später bei
//! der Gegenstelle an (von einem dritten Gerät), nennt sie ihn in `FilesArrived`, und die Sitzung
//! fordert ihn wieder an; andere Meldungen lösen keine Anforderung aus.
//!
//! **Liefern.** Der Hash wird geprüft (64 Zeichen hex, klein), bevor ein Pfad entsteht; geliefert
//! wird nur, wozu Metadaten bestehen (`attachment_path`), sonst `AttMissing`.

use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use base64::Engine as _;
use weile_core::attachments::{is_hash, CheckedFile, MAX_SIZE, PART_DIR};
use weile_core::in_use::InUse;
use weile_core::tr;

use crate::frame::encode;
use crate::msg::Msg;
use crate::node::{with_store, Node, NodeEvent, PeerProblem};
use crate::session::Exchange;
use crate::{Result, SyncError};

/// Größe eines Stücks (Anhänge und Schnappschuss).
pub(crate) const CHUNK: usize = 1024 * 1024;
/// So oft wird ein Anhang mit falschem Hash je Verbindung neu angefordert.
pub(crate) const MAX_RETRIES: u32 = 3;

/// Höchstens so viele fehlende Anhänge merkt sich eine Verbindung für `FilesArrived`.
pub(crate) const MAX_TOLD: usize = 10_000;

pub(crate) fn b64() -> &'static base64::engine::GeneralPurpose {
    &base64::engine::general_purpose::STANDARD
}

/// Belegung eines Anhangs im Knoten; gibt ihn beim Fallenlassen frei.
struct Claim {
    node: Arc<Node>,
    hash: String,
    _part: InUse,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.node.att_release(&self.hash);
    }
}

/// Laufende Anforderung.
struct Current {
    claim: Claim,
    /// Ordner der Anhänge.
    dir: PathBuf,
    part: PathBuf,
    /// Erwarteter Beginn des nächsten Stücks (= Länge der Teildatei).
    offset: u64,
}

/// Anhang-Zustand einer Sitzung (holende Seite).
pub(crate) struct Fetch {
    current: Option<Current>,
    /// `missing_attachments` neu prüfen.
    check: bool,
    /// Falscher Hash je Anhang in dieser Verbindung.
    rejected: HashMap<String, u32>,
    /// In dieser Verbindung nicht mehr anfordern: Die Datei kam zu oft falsch an.
    skip: BTreeSet<String>,
    /// Die Gegenstelle hat die Datei nicht (`AttMissing`): erst wieder anfordern, wenn sie meldet,
    /// dass sie angekommen ist.
    missing: BTreeSet<String>,
    /// So oft wurde ein Anhang nach einer solchen Meldung wieder angefordert.
    again: HashMap<String, u32>,
    /// Liefernde Seite: Zu diesen Hashes ging `AttMissing` an die Gegenstelle.
    told: BTreeSet<String>,
    /// So viele Ankünfte ([`Node::files_arrived`]) sind für `told` schon angesehen.
    seen: usize,
    /// Was die Gegenstelle zuletzt mit `Fetching` erfuhr.
    announced: bool,
}

impl Fetch {
    /// Beim Verbinden wird sofort geprüft.
    pub(crate) fn new() -> Fetch {
        Fetch {
            current: None,
            check: true,
            rejected: HashMap::new(),
            skip: BTreeSet::new(),
            missing: BTreeSet::new(),
            again: HashMap::new(),
            told: BTreeSet::new(),
            seen: 0,
            announced: false,
        }
    }

    pub(crate) fn recheck(&mut self) {
        self.check = true;
    }

    /// Die Gegenstelle meldet, dass `hashes` bei ihr angekommen sind: Was sie bisher nicht hatte,
    /// wird wieder angefordert, je Anhang höchstens [`MAX_RETRIES`]-mal.
    pub(crate) fn retry_missing(&mut self, hashes: &[String]) {
        for hash in hashes {
            if !self.missing.contains(hash) {
                continue;
            }
            let n = self.again.entry(hash.clone()).or_default();
            if *n < MAX_RETRIES {
                *n += 1;
                self.missing.remove(hash);
                self.check = true;
            }
        }
    }

    /// Dateien, die inzwischen angekommen sind und die der Gegenstelle fehlten; jede einmal.
    pub(crate) fn arrived_for_peer(&mut self, node: &Node) -> Vec<String> {
        let arrived = node.files_arrived();
        if arrived == self.seen {
            return Vec::new();
        }
        let hashes = node.arrived_among(self.seen, &self.told);
        self.seen = arrived;
        for hash in &hashes {
            self.told.remove(hash);
        }
        hashes
    }

    /// Nichts unterwegs, nichts zu prüfen.
    pub(crate) fn idle(&self) -> bool {
        self.current.is_none() && !self.check
    }
}

impl Exchange {
    /// Sagt der Gegenstelle, ob hier gerade Dateien von ihr ankommen. Aufzurufen, wenn feststeht, ob
    /// eine weitere folgt: Zwischen zweien ändert sich nichts.
    pub(crate) fn announce_fetching(&mut self) -> Result<()> {
        let on = self.fetch.current.is_some();
        if on == self.fetch.announced {
            return Ok(());
        }
        self.fetch.announced = on;
        self.node
            .note_files(&self.peer, self.conn, |f| f.fetching = on);
        self.send(&Msg::Fetching { on })
    }

    /// Fordert den nächsten fehlenden Anhang an, falls keiner läuft und neu zu prüfen ist.
    pub(crate) async fn next_attachment(&mut self) -> Result<()> {
        if self.fetch.current.is_some() || !self.fetch.check {
            return Ok(());
        }
        self.fetch.check = false;
        self.node
            .hooks
            .stats
            .att_checks
            .fetch_add(1, Ordering::SeqCst);
        let found = with_store(&self.node.store, |s| {
            let Ok(dir) = s.attachments_dir().map(Path::to_path_buf) else {
                return Ok(None);
            };
            let mut out = Vec::new();
            for hash in s.missing_attachments()? {
                // Ohne Metadaten ließe sich die Datei nicht ablegen: warten.
                if let Ok(a) = s.attachment(&hash) {
                    out.push((hash, u64::try_from(a.size).unwrap_or(0)));
                }
            }
            Ok(Some((dir, out)))
        })
        .await?;
        let Some((dir, candidates)) = found else {
            return Ok(());
        };
        for (hash, size) in candidates {
            let skip = self.fetch.skip.contains(&hash) || self.fetch.missing.contains(&hash);
            if skip || !self.node.att_claim(&hash) {
                continue;
            }
            let part = dir.join(PART_DIR).join(&hash);
            let claim = Claim {
                node: self.node.clone(),
                hash: hash.clone(),
                _part: InUse::new(part.clone()),
            };
            let p = part.clone();
            let have = blocking(move || part_len(&p, size)).await?;
            self.fetch.current = Some(Current {
                claim,
                dir,
                part,
                offset: have.unwrap_or(0),
            });
            if have == Some(size) {
                // Schon vollständig (etwa, weil die Metadaten beim letzten Mal fehlten).
                return self.finish_attachment().await;
            }
            return self.request(hash, have.unwrap_or(0));
        }
        Ok(())
    }

    /// Ein Stück der laufenden Anforderung.
    pub(crate) async fn on_chunk(
        &mut self,
        hash: String,
        offset: u64,
        total: u64,
        data: String,
    ) -> Result<()> {
        let Some(cur) = self.fetch.current.as_ref() else {
            return Err(bad_chunk());
        };
        if cur.claim.hash != hash || cur.offset != offset {
            return Err(bad_chunk());
        }
        let bytes = b64().decode(data.as_bytes()).map_err(|_| bad_chunk())?;
        let end = offset + bytes.len() as u64;
        if bytes.len() > CHUNK
            || total > MAX_SIZE as u64
            || end > total
            || (bytes.is_empty() && end < total)
        {
            return Err(bad_chunk());
        }
        let part = cur.part.clone();
        blocking(move || append(&part, offset, &bytes)).await?;
        self.node.progress.fetch_add(1, Ordering::SeqCst);
        self.att_progress.fetch_add(1, Ordering::SeqCst);
        if let Some(cur) = self.fetch.current.as_mut() {
            cur.offset = end;
        }
        if end == total {
            self.finish_attachment().await
        } else {
            self.request(hash, end)
        }
    }

    fn request(&self, hash: String, offset: u64) -> Result<()> {
        self.node
            .hooks
            .stats
            .att_requests
            .fetch_add(1, Ordering::SeqCst);
        self.send(&Msg::AttReq { hash, offset })
    }

    /// Die Gegenstelle hat die Datei nicht: in dieser Verbindung nicht erneut, freigeben (eine
    /// Sitzung zu einem anderen Gerät versucht es).
    pub(crate) fn on_att_missing(&mut self, hash: String) -> Result<()> {
        match &self.fetch.current {
            Some(cur) if cur.claim.hash == hash => {}
            _ => return Err(bad_chunk()),
        }
        self.node
            .hooks
            .stats
            .att_missing
            .fetch_add(1, Ordering::SeqCst);
        self.fetch.missing.insert(hash);
        self.fetch.current = None;
        self.fetch.check = true;
        Ok(())
    }

    /// Teildatei vollständig: prüfen (die Bibliothek bleibt dabei frei), dann ablegen.
    async fn finish_attachment(&mut self) -> Result<()> {
        let Some(cur) = self.fetch.current.take() else {
            return Ok(());
        };
        let Current {
            claim, dir, part, ..
        } = cur;
        let hash = claim.hash.clone();
        let work = self.node.begin_work();
        let (h, d, p) = (hash.clone(), dir.clone(), part.clone());
        let hooks = self.node.hooks.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        work.interruptible(move || stop.store(true, Ordering::SeqCst));
        // Die Belegung wandert mit: Endet die Sitzung hier, bleibt der Anhang belegt, bis die
        // Teildatei wieder an ihrem Platz ist (`checked` geht zuerst).
        let (checked, claim, _work) = blocking(move || {
            if let Some(stall) = hooks.stall_hash.as_ref() {
                hooks.stats.held_hashes.fetch_add(1, Ordering::SeqCst);
                while stall.load(Ordering::SeqCst) && !stopped.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            let checked = CheckedFile::check(&d, &h, &p, &stopped);
            if let Some(hold) = hooks.hold_hash.as_ref() {
                hooks.stats.held_hashes.fetch_add(1, Ordering::SeqCst);
                while hold.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
            Ok((checked, claim, work))
        })
        .await?;
        let r = match checked {
            Ok(checked) => {
                let events = self.node.events.clone();
                let h = hash.clone();
                with_store(&self.node.store, move |s| {
                    let r = s.place_attachment_file(checked);
                    if r.is_ok() {
                        events.send(NodeEvent::AttachmentArrived { hash: h });
                    }
                    Ok(r)
                })
                .await?
            }
            Err(e) => Err(e),
        };
        match r {
            Ok(()) => {
                self.node.file_arrived(hash);
                self.fetch.check = true;
            }
            Err(weile_core::Error::Invalid(_)) => {
                self.node
                    .hooks
                    .stats
                    .att_rejected
                    .fetch_add(1, Ordering::SeqCst);
                let p = part.clone();
                blocking(move || remove_if_exists(&p)).await?;
                let n = self.fetch.rejected.entry(hash.clone()).or_default();
                *n += 1;
                if *n > MAX_RETRIES {
                    self.fetch.skip.insert(hash.clone());
                    self.fetch.check = true;
                    let text = tr!(
                        "Anhang {hash} kam {MAX_RETRIES}-mal beschädigt an",
                        "Attachment {hash} arrived damaged {MAX_RETRIES} times"
                    );
                    self.node
                        .set_error(&self.peer, text, PeerProblem::Other)
                        .await?;
                } else {
                    self.fetch.current = Some(Current {
                        claim,
                        dir,
                        part,
                        offset: 0,
                    });
                    self.request(hash, 0)?;
                }
            }
            // Metadaten fehlen (noch): Die Teildatei bleibt; geprüft wird wieder nach dem
            // nächsten Einspielen.
            Err(weile_core::Error::NotFound(_)) => {}
            Err(e) => return Err(e.into()),
        }
        Ok(())
    }

    /// `AttMissing`; kommt die Datei später an, erfährt es die Gegenstelle (`FilesArrived`).
    fn send_missing(&mut self, hash: String) -> Result<()> {
        if self.fetch.told.len() < MAX_TOLD {
            self.fetch.told.insert(hash.clone());
        }
        self.send(&Msg::AttMissing { hash })
    }

    /// Antwort auf `AttReq`: ein Stück ab `offset` oder `AttMissing`.
    pub(crate) async fn serve_attachment(&mut self, hash: String, offset: u64) -> Result<()> {
        // Vor jedem Pfad: Nur ein echter Hash wird zum Dateinamen.
        if !is_hash(&hash) {
            return Err(bad_chunk());
        }
        let hooks = &self.node.hooks;
        if hooks
            .stall_chunks
            .as_ref()
            .is_some_and(|s| s.load(Ordering::SeqCst))
        {
            // Testhaken: Die Übertragung steht.
            return Ok(());
        }
        if let Some(ms) = hooks.chunk_delay_ms {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
        let h = hash.clone();
        let path = with_store(&self.node.store, move |s| {
            Ok(s.attachment_path(&h).ok().map(|(_, p)| p))
        })
        .await?;
        let read = match path {
            Some(path) => blocking(move || Ok(read_chunk(&path, offset))).await?,
            None => return self.send_missing(hash),
        };
        let (total, mut data) = match read {
            Ok(Some(r)) => r,
            Ok(None) => return Err(bad_chunk()),
            Err(_) => return self.send_missing(hash),
        };
        let node = self.node.clone();
        let stats = &node.hooks.stats;
        let n = stats.chunks_sent.load(Ordering::SeqCst);
        if node.hooks.drop_after_chunks == Some(n)
            && !node.chunk_dropped.swap(true, Ordering::SeqCst)
        {
            let body = encode(&Msg::AttChunk {
                hash,
                offset,
                total,
                data: b64().encode(&data),
            })?;
            return self.drop_mid_frame(body).await;
        }
        let corrupt = node.hooks.corrupt_every_chunk
            || (node.hooks.corrupt_chunk == Some(n + 1)
                && !node.chunk_corrupted.swap(true, Ordering::SeqCst));
        if corrupt && !data.is_empty() {
            data[0] ^= 0xff;
        }
        self.send(&Msg::AttChunk {
            hash,
            offset,
            total,
            data: b64().encode(&data),
        })?;
        stats.chunks_sent.fetch_add(1, Ordering::SeqCst);
        self.att_progress.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn bad_chunk() -> SyncError {
    SyncError::Protocol(tr!(
        "Ungültige Anhang-Nachricht",
        "Invalid attachment message"
    ))
}

/// Blockierende Dateiarbeit außerhalb der Laufzeit.
pub(crate) async fn blocking<T, F>(f: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> std::io::Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| SyncError::Io(std::io::Error::other(e.to_string())))?
        .map_err(SyncError::Io)
}

/// Wie `blocking`, für Arbeit mit eigenem Fehlertyp.
pub(crate) async fn blocking_result<T, F>(f: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| SyncError::Io(std::io::Error::other(e.to_string())))?
}

/// Länge der Teildatei (`None`, wenn es keine gibt). Länger als `size` → gelöscht (`None`).
fn part_len(part: &Path, size: u64) -> std::io::Result<Option<u64>> {
    if let Some(dir) = part.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::metadata(part) {
        Ok(m) if m.len() <= size => Ok(Some(m.len())),
        Ok(_) => {
            std::fs::remove_file(part)?;
            Ok(None)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Hängt `bytes` an die Teildatei, die genau `offset` Byte lang sein muss.
fn append(part: &Path, offset: u64, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(part)?;
    let len = f.metadata()?.len();
    if len != offset {
        return Err(std::io::Error::other(tr!(
            "Teildatei hat eine unerwartete Länge",
            "Partial file has an unexpected length"
        )));
    }
    f.seek(SeekFrom::Start(offset))?;
    f.write_all(bytes)?;
    Ok(())
}

pub(crate) fn remove_if_exists(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Höchstens [`CHUNK`] Byte ab `offset` und die Gesamtlänge; `None`, wenn `offset` hinter dem
/// Ende liegt.
pub(crate) fn read_chunk(path: &Path, offset: u64) -> std::io::Result<Option<(u64, Vec<u8>)>> {
    let mut f = std::fs::File::open(path)?;
    let total = f.metadata()?.len();
    if offset > total {
        return Ok(None);
    }
    let len = (total - offset).min(CHUNK as u64) as usize;
    let mut buf = vec![0u8; len];
    f.seek(SeekFrom::Start(offset))?;
    f.read_exact(&mut buf)?;
    Ok(Some((total, buf)))
}
