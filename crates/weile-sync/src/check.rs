//! Prüfung und Reparatur zwischen zwei gekoppelten Geräten (Spec 12), in der laufenden Sitzung.
//!
//! **Prüfung** (Seite P prüft, Seite G ist die Gegenstelle). Nur in einer abgeglichenen Sitzung
//! und wenn bei P kein Anhang unterwegs ist:
//! 1. P prüft die eigene Datenbank (`integrity_check`, nur bei einer gründlichen Prüfung) und
//!    schickt `DigestRoot { reply: false }` mit Wurzel und Fachwerten; G prüft dann ebenso ihre
//!    Datenbank und antwortet mit ihren Prüfwerten (`reply: true`), sobald bei ihr kein Anhang
//!    mehr unterwegs ist. Gleiche Wurzel: fertig, ein Wert je Richtung.
//! 2. Sonst fragt P die abweichenden Fächer einzeln ab (`DigestReq` → `DigestObjects`) und
//!    vergleicht die Objekt-Prüfwerte.
//! 3. **Stufe 1:** P schickt für die abweichenden Schlüssel alle eigenen Datensätze
//!    (`objects_for_keys`, als `Repair`-Rahmen unter der Rahmengrenze) und fragt mit `RepairReq`
//!    nach denen von G; G antwortet mit `Repair`-Rahmen und einem leeren `Repair` als Ende. Je
//!    Anfrage höchstens 1000 Schlüssel, die nächste erst nach dem Ende der vorigen. Beide spielen
//!    ein, aber nur Einträge, die der eigene Versionsvektor schon deckt (`import_repair`, wie bei
//!    `Want`): verlorene Versionen kommen zurück, Neueres bringt der Paketstrom, und der Vektor
//!    steigt nie. Danach prüfen beide fehlende Anhänge neu; geholt wird wie sonst.
//! 4. **Stufe 2:** Ist bei P kein Anhang mehr unterwegs, vergleicht P erneut (Schritt 1 und 2
//!    ohne `integrity_check`). Was dann noch abweicht, steht in [`CheckReport::differing`].
//!
//! Zurückgehaltene Dokumente (Regel 4.9) stehen nicht in den Prüfwerten der haltenden Seite und
//! werden nicht repariert (`objects_for_keys` liefert sie nicht); kennt die Gegenstelle ein solches
//! Dokument, bleibt es in `differing`.
//!
//! Beschädigte Datenbank (eine Seite): kein Abgleich, die Sitzung endet, `last_error` auf beiden
//! Seiten; an die Gegenstelle geht nur `Error { code: "integrity" }` ohne Einzelheiten. Der
//! Knoten mit der beschädigten Datenbank nimmt bis zum Neustart keine Sitzung mehr an.
//!
//! **Neuabgleich** (`resync_all`): P prüft die eigene Datenbank und schickt `Resync`; G prüft ihre.
//! Dann vergessen beide, was die andere Seite hat (`known`), und schicken über den normalen Weg
//! alles erneut, in Paketen mit höchstens 500 Einträgen unter der Rahmengrenze, jedes bestätigt.
//! G meldet `ResyncDone`, sobald die Gegenseite alles bestätigt hat; ist auch P so weit, folgt die
//! Prüfung (Stufe 1 und 2).
//!
//! **Automatisch** prüft nur die Seite mit der kleineren Gerätekennung: beim Verbinden (erster
//! Übergang der Sitzung in „abgeglichen“) und danach erst, wenn die Sitzung abgeglichen ist und
//! sich [`AUTO_CHECK_QUIET`] (30 s) lang keiner der beiden Vektoren geändert hat (U5); jede
//! Änderung startet die Ruhezeit neu. Ohne Änderung wird nicht erneut geprüft. Gründlich (mit
//! `integrity_check` und Reparatur) wird geprüft, wenn die letzte gründliche
//! Prüfung mit dieser Gegenstelle (`sync_peers.last_check`) 24 h oder länger her ist und keine
//! Anhangdatei fehlt; sonst nur die Wurzel (ein Wert je Richtung, ohne Reparatur). Das Ergebnis
//! steht für die Statusanzeige im Knoten.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;
use weile_core::{
    bucket_of, differing_buckets, digest_from_objects, tr, ChangeKind, ChangePackage, SyncDigest,
};

use crate::frame::encode;
use crate::msg::Msg;
use crate::node::{lock_plain, now_ms, with_store};
use crate::session::{unexpected, Exchange, MAX_QUEUED};
use crate::{Result, SyncError};

/// Nach dem ersten Abgleich einer Verbindung prüft die Sitzung automatisch erst, wenn sich so
/// lange nichts geändert hat (U5): Der Prüfwert geht über die ganze Bibliothek; beim Tippen
/// liefe er sonst nach jedem Speichern.
pub(crate) const AUTO_CHECK_QUIET: Duration = Duration::from_secs(30);
/// Höchstens alle 24 h automatisch gründlich prüfen.
pub(crate) const DEEP_CHECK_INTERVAL_MS: i64 = 24 * 60 * 60 * 1000;
/// Höchstens so viele Schlüssel je `RepairReq`.
const MAX_REPAIR_KEYS: usize = 1000;

/// Ergebnis einer Prüfung.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckReport {
    /// Beide Seiten haben dieselbe Wurzel (nach der Reparatur).
    pub equal: bool,
    /// Geprüfte Objekte dieses Geräts: Dokumente (auch im Papierkorb), Personen, Anhänge.
    pub documents: usize,
    pub people: usize,
    pub attachments: usize,
    /// Objekte, die nach Stufe 1 nicht mehr abweichen.
    pub repaired: usize,
    /// Objektschlüssel, die nach der Reparatur noch abweichen.
    pub differing: Vec<String>,
    pub checked_at: i64,
    /// Prüfwerte der abweichenden Objekte (dieses Gerät, Gegenstelle) für die Diagnose.
    #[serde(skip)]
    digests: BTreeMap<String, (Option<String>, Option<String>)>,
}

impl CheckReport {
    /// Bericht und die Prüfwerte der abweichenden Objekte als JSON, ohne Inhalt: nur Kennungen
    /// und Prüfwerte. Schlüssel, die fremde Kennungen enthalten (Mail-Kennung, iCalendar-UID),
    /// erscheinen gehasht.
    pub fn diagnostic_json(&self) -> String {
        let objects: Vec<serde_json::Value> = self
            .digests
            .iter()
            .map(|(key, (local, remote))| {
                json!({"key": diagnostic_key(key), "local": local, "remote": remote})
            })
            .collect();
        json!({
            "equal": self.equal,
            "documents": self.documents,
            "people": self.people,
            "attachments": self.attachments,
            "repaired": self.repaired,
            "checked_at": self.checked_at,
            "differing": objects,
        })
        .to_string()
    }
}

/// Objektschlüssel für die Diagnose: `mail:` und `evn:` mit SHA-256 über den Rest.
fn diagnostic_key(key: &str) -> String {
    for prefix in ["mail:", "evn:"] {
        if let Some(rest) = key.strip_prefix(prefix) {
            let h: String = Sha256::digest(rest.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            return format!("{prefix}{h}");
        }
    }
    key.to_string()
}

/// Art eines Auftrags an eine Sitzung.
pub(crate) enum JobKind {
    /// Prüfung; `integrity`: vorher `integrity_check` auf beiden Seiten (gründlich, setzt
    /// `last_check`); `repair`: Fächer vergleichen und reparieren (sonst nur die Wurzel).
    Check {
        integrity: bool,
        repair: bool,
    },
    Resync,
}

/// Auftrag an eine Sitzung; `reply` fehlt bei automatischen Prüfungen.
pub(crate) struct Job {
    pub(crate) kind: JobKind,
    pub(crate) reply: Option<oneshot::Sender<Result<CheckReport>>>,
}

type Diff = BTreeMap<String, (Option<String>, Option<String>)>;

/// Prüfzustand einer Sitzung.
#[derive(Default)]
pub(crate) struct CheckState {
    /// Wartende Aufträge.
    pub(crate) queue: VecDeque<Job>,
    active: Option<Active>,
    /// Die Gegenstelle hat Prüfwerte angefragt (`Some(integrity)`); die Antwort geht, sobald kein
    /// Anhang mehr unterwegs ist.
    answer: Option<bool>,
    /// Neuabgleich für die Gegenstelle: `ResyncDone`, sobald sie alles bestätigt hat.
    resync_for_peer: bool,
    /// Eigene Objekt-Prüfwerte für `DigestReq`, berechnet für die letzte Antwort auf
    /// `DigestRoot`.
    cache: Option<BTreeMap<String, String>>,
}

/// Laufender Auftrag dieser Seite.
struct Active {
    reply: Option<oneshot::Sender<Result<CheckReport>>>,
    /// Die Gegenstelle soll ihre Datenbank prüfen (nur bei der ersten Anfrage).
    integrity: bool,
    repair: bool,
    /// Gründlich: setzt `last_check`.
    deep: bool,
    phase: Phase,
    /// Abweichungen nach Stufe 1.
    first: Option<Diff>,
    /// Dokumente, Personen, Anhänge beim letzten eigenen Prüfwert.
    counts: (usize, usize, usize),
}

enum Phase {
    /// Neuabgleich läuft; `peer_done` = Gegenstelle hat `ResyncDone` gemeldet.
    Resync { peer_done: bool },
    /// Warten, bis kein Anhang mehr unterwegs ist, dann Prüfwerte anfragen (Stufe 1 oder 2).
    Wait { stage: u8 },
    Root {
        stage: u8,
        local: SyncDigest,
        objects: BTreeMap<String, String>,
    },
    Buckets {
        stage: u8,
        objects: BTreeMap<String, String>,
        buckets: BTreeSet<u8>,
        pending: BTreeSet<u8>,
        remote: BTreeMap<String, String>,
    },
    /// Stufe 1 läuft: Eine Antwort auf `RepairReq` steht aus, danach kommen die übrigen
    /// Schlüssel an die Reihe (je höchstens [`MAX_REPAIR_KEYS`], nacheinander, damit keine Seite
    /// beliebig viel einreiht).
    Repair { rest: Vec<String> },
}

impl Exchange {
    /// Beim Übergang in „abgeglichen“: automatische Prüfung einplanen (nur die Seite mit der
    /// kleineren Gerätekennung, nur ohne laufenden oder wartenden Auftrag).
    pub(crate) async fn schedule_auto_check(&mut self) -> Result<()> {
        if self.node.device_id.as_str() >= self.peer.as_str()
            || self.check.active.is_some()
            || !self.check.queue.is_empty()
        {
            return Ok(());
        }
        let peer = self.peer.clone();
        let now = now_ms();
        let deep = with_store(&self.node.store, move |s| {
            let due = s
                .sync_peers()?
                .into_iter()
                .find(|p| p.device_id == peer)
                .is_some_and(|p| {
                    p.last_check
                        .is_none_or(|t| now.saturating_sub(t) >= DEEP_CHECK_INTERVAL_MS)
                });
            Ok(due && s.missing_attachments()?.is_empty())
        })
        .await?;
        self.check.queue.push_back(Job {
            kind: JobKind::Check {
                integrity: deep,
                repair: deep,
            },
            reply: None,
        });
        Ok(())
    }

    /// Nach jedem Schritt der Sitzung: Antworten an die Gegenstelle und eigene Aufträge
    /// voranbringen. `synced` = Sitzung ist abgeglichen.
    pub(crate) async fn check_step(&mut self, synced: bool) -> Result<()> {
        if let Some(integrity) = self.check.answer {
            if self.fetch.idle() {
                self.check.answer = None;
                self.answer_root(integrity).await?;
            }
        }
        if self.check.resync_for_peer && self.in_flight.is_none() && self.nothing_to_send {
            self.check.resync_for_peer = false;
            self.send(&Msg::ResyncDone)?;
        }
        if self.check.active.is_none() && synced {
            // Aufträge, auf deren Ergebnis niemand mehr wartet (Zeitüberschreitung), entfallen.
            while let Some(job) = self.check.queue.pop_front() {
                if job.reply.as_ref().is_some_and(|tx| tx.is_closed()) {
                    continue;
                }
                self.begin(job).await?;
                break;
            }
        }
        let idle = self.fetch.idle();
        let start = match self.check.active.as_ref().map(|a| &a.phase) {
            Some(Phase::Resync { peer_done: true })
                if idle && self.in_flight.is_none() && self.nothing_to_send =>
            {
                Some(1)
            }
            Some(Phase::Wait { stage }) if idle => Some(*stage),
            _ => None,
        };
        if let Some(stage) = start {
            self.ask_root(stage).await?;
        }
        Ok(())
    }

    async fn begin(&mut self, job: Job) -> Result<()> {
        let resync = matches!(job.kind, JobKind::Resync);
        let (integrity, repair) = match job.kind {
            JobKind::Check { integrity, repair } => (integrity, repair),
            // Beide Seiten haben ihre Datenbank vor dem Neuabgleich geprüft.
            JobKind::Resync => (false, true),
        };
        self.check.active = Some(Active {
            reply: job.reply,
            integrity,
            repair,
            deep: integrity || resync,
            phase: if resync {
                Phase::Resync { peer_done: false }
            } else {
                Phase::Wait { stage: 1 }
            },
            first: None,
            counts: (0, 0, 0),
        });
        if integrity || resync {
            // Fehler beendet die Sitzung; der Auftrag bekommt ihn über `fail_jobs`.
            self.node.check_integrity().await?;
        }
        if resync {
            self.send(&Msg::Resync)?;
            self.restart_sending();
        }
        Ok(())
    }

    /// Alles erneut schicken: vergessen, was die Gegenstelle nachweislich hat.
    fn restart_sending(&mut self) {
        self.known.clear();
        self.nothing_to_send = false;
        self.fetch.recheck();
    }

    /// Eigene Prüfwerte an die Gegenstelle (Anfrage für Stufe `stage`).
    async fn ask_root(&mut self, stage: u8) -> Result<()> {
        let (objects, digest) = with_store(&self.node.store, |s| {
            let objects = s.object_digests(None)?;
            let digest = digest_from_objects(&objects);
            Ok((objects, digest))
        })
        .await?;
        let counts = counts(&objects);
        let Some(active) = self.check.active.as_mut() else {
            return Ok(());
        };
        active.counts = counts;
        let integrity = std::mem::take(&mut active.integrity);
        active.phase = Phase::Root {
            stage,
            local: digest.clone(),
            objects,
        };
        self.send(&Msg::DigestRoot {
            digest,
            reply: false,
            integrity,
        })
    }

    /// Antwort auf eine Anfrage `DigestRoot` der Gegenstelle.
    async fn answer_root(&mut self, integrity: bool) -> Result<()> {
        if integrity {
            self.node.check_integrity().await?;
            let now = now_ms();
            self.node
                .update_peer(&self.peer, move |p| p.last_check = Some(now))
                .await?;
        }
        let (objects, digest) = with_store(&self.node.store, |s| {
            let objects = s.object_digests(None)?;
            let digest = digest_from_objects(&objects);
            Ok((objects, digest))
        })
        .await?;
        self.check.cache = Some(objects);
        self.send(&Msg::DigestRoot {
            digest,
            reply: true,
            integrity,
        })
    }

    pub(crate) async fn on_digest_root(
        &mut self,
        digest: SyncDigest,
        reply: bool,
        integrity: bool,
    ) -> Result<()> {
        if !reply {
            self.check.answer = Some(self.check.answer.unwrap_or(false) || integrity);
            return Ok(());
        }
        let Some(active) = self.check.active.as_mut() else {
            return Err(unexpected());
        };
        if !matches!(active.phase, Phase::Root { .. }) {
            return Err(unexpected());
        }
        let Phase::Root {
            stage,
            local,
            objects,
        } = std::mem::replace(&mut active.phase, Phase::Wait { stage: 0 })
        else {
            unreachable!("oben geprüft");
        };
        if digest.buckets.len() != 256 {
            return Err(SyncError::Protocol(tr!(
                "Prüfwerte der Gegenstelle unvollständig",
                "Incomplete digest from the peer"
            )));
        }
        if digest.root == local.root {
            return self.finish(true, Diff::new()).await;
        }
        let buckets: BTreeSet<u8> = differing_buckets(&local, &digest).into_iter().collect();
        if !active.repair || buckets.is_empty() {
            return self.finish(false, Diff::new()).await;
        }
        active.phase = Phase::Buckets {
            stage,
            objects,
            buckets: buckets.clone(),
            pending: buckets.clone(),
            remote: BTreeMap::new(),
        };
        for bucket in buckets {
            self.send(&Msg::DigestReq { bucket })?;
        }
        Ok(())
    }

    pub(crate) async fn on_digest_req(&mut self, bucket: u8) -> Result<()> {
        if self.backlog() > MAX_QUEUED {
            return Err(unexpected());
        }
        if self.check.cache.is_none() {
            let objects = with_store(&self.node.store, |s| Ok(s.object_digests(None)?)).await?;
            self.check.cache = Some(objects);
        }
        let objects: BTreeMap<String, String> = self
            .check
            .cache
            .iter()
            .flatten()
            .filter(|(k, _)| bucket_of(k) == bucket)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        self.send(&Msg::DigestObjects { bucket, objects })
    }

    pub(crate) async fn on_digest_objects(
        &mut self,
        bucket: u8,
        objects: BTreeMap<String, String>,
    ) -> Result<()> {
        let Some(Active {
            phase: Phase::Buckets {
                pending, remote, ..
            },
            ..
        }) = self.check.active.as_mut()
        else {
            return Err(unexpected());
        };
        if !pending.remove(&bucket) {
            return Err(unexpected());
        }
        remote.extend(objects.into_iter().filter(|(k, _)| bucket_of(k) == bucket));
        if !pending.is_empty() {
            return Ok(());
        }
        let active = self.check.active.as_mut().expect("oben geprüft");
        let Phase::Buckets {
            stage,
            objects,
            buckets,
            remote,
            ..
        } = std::mem::replace(&mut active.phase, Phase::Wait { stage: 0 })
        else {
            unreachable!("oben geprüft");
        };
        let repair = stage == 1 && active.repair;
        let local: BTreeMap<String, String> = objects
            .into_iter()
            .filter(|(k, _)| buckets.contains(&bucket_of(k)))
            .collect();
        let keys: BTreeSet<&String> = local.keys().chain(remote.keys()).collect();
        let diff: Diff = keys
            .into_iter()
            .filter(|k| local.get(*k) != remote.get(*k))
            .map(|k| (k.clone(), (local.get(k).cloned(), remote.get(k).cloned())))
            .collect();
        if repair && !diff.is_empty() {
            return self.repair(diff).await;
        }
        self.finish(false, diff).await
    }

    /// Stufe 1: eigene Datensätze schicken und die der Gegenstelle anfragen.
    async fn repair(&mut self, diff: Diff) -> Result<()> {
        let keys: Vec<String> = diff.keys().cloned().collect();
        if let Some(active) = self.check.active.as_mut() {
            active.first = Some(diff);
        }
        self.repair_next(keys).await
    }

    /// Nächster Teil von Stufe 1 (höchstens [`MAX_REPAIR_KEYS`] Schlüssel).
    async fn repair_next(&mut self, mut keys: Vec<String>) -> Result<()> {
        let rest = keys.split_off(keys.len().min(MAX_REPAIR_KEYS));
        let k = keys.clone();
        let pkg = with_store(&self.node.store, move |s| Ok(s.objects_for_keys(&k)?)).await?;
        for body in split_repair(pkg, self.cap()) {
            self.send_body("repair", body)?;
        }
        self.send(&Msg::RepairReq { keys })?;
        if let Some(active) = self.check.active.as_mut() {
            active.phase = Phase::Repair { rest };
        }
        Ok(())
    }

    pub(crate) async fn on_repair_req(&mut self, keys: Vec<String>) -> Result<()> {
        // Wie bei `Want`: Wer nicht liest und weiter fragt, lässt den Puffer nicht wachsen.
        if keys.len() > MAX_REPAIR_KEYS || self.backlog() > MAX_QUEUED {
            return Err(unexpected());
        }
        let mut pkg = with_store(&self.node.store, move |s| Ok(s.objects_for_keys(&keys)?)).await?;
        let entries = std::mem::take(&mut pkg.entries);
        let end = pkg.clone();
        pkg.entries = entries;
        for body in split_repair(pkg, self.cap()) {
            self.send_body("repair", body)?;
        }
        self.fetch.recheck();
        self.send(&Msg::Repair(end))
    }

    pub(crate) async fn on_repair(&mut self, pkg: ChangePackage) -> Result<()> {
        self.check_sender(&pkg)?;
        if !pkg.entries.is_empty() {
            // Nur verlorene Versionen; Neueres kommt mit dem Paketstrom.
            self.import_repair(pkg).await?;
            self.check.cache = None;
            self.fetch.recheck();
            return Ok(());
        }
        let Some(Active {
            phase: Phase::Repair { rest },
            ..
        }) = self.check.active.as_mut()
        else {
            return Err(unexpected());
        };
        let rest = std::mem::take(rest);
        if !rest.is_empty() {
            return self.repair_next(rest).await;
        }
        // Stufe 2, sobald die neu angeforderten Anhänge da sind.
        if let Some(active) = self.check.active.as_mut() {
            active.phase = Phase::Wait { stage: 2 };
        }
        self.fetch.recheck();
        Ok(())
    }

    pub(crate) async fn on_resync(&mut self) -> Result<()> {
        self.node.check_integrity().await?;
        self.restart_sending();
        self.check.resync_for_peer = true;
        Ok(())
    }

    pub(crate) fn on_resync_done(&mut self) -> Result<()> {
        match self.check.active.as_mut().map(|a| &mut a.phase) {
            Some(Phase::Resync { peer_done }) => {
                *peer_done = true;
                Ok(())
            }
            _ => Err(unexpected()),
        }
    }

    /// Auftrag abschließen: `last_check` (gründlich), Ergebnis an den Auftraggeber oder in den
    /// Knoten (automatisch).
    async fn finish(&mut self, equal: bool, diff: Diff) -> Result<()> {
        let Some(active) = self.check.active.take() else {
            return Ok(());
        };
        let repaired = active
            .first
            .as_ref()
            .map_or(0, |f| f.keys().filter(|k| !diff.contains_key(*k)).count());
        let now = now_ms();
        let (documents, people, attachments) = active.counts;
        let report = CheckReport {
            equal,
            documents,
            people,
            attachments,
            repaired,
            differing: diff.keys().cloned().collect(),
            checked_at: now,
            digests: diff,
        };
        if active.deep {
            self.node
                .update_peer(&self.peer, move |p| p.last_check = Some(now))
                .await?;
        }
        self.node
            .hooks
            .stats
            .checks_done
            .fetch_add(1, Ordering::SeqCst);
        match active.reply {
            Some(tx) => {
                let _ = tx.send(Ok(report));
            }
            None => {
                lock_plain(&self.node.reports).insert(self.peer.clone(), report);
            }
        }
        Ok(())
    }

    /// Sitzung beendet: offene Aufträge bekommen den Fehler (bei geordnetem Ende „beendet“).
    pub(crate) fn fail_jobs(&mut self, result: &Result<()>) {
        let error = || match result {
            Err(e) => copy_error(e),
            Ok(()) => SyncError::Io(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                tr!(
                    "Verbindung vor dem Ende der Prüfung beendet",
                    "Connection ended before the check finished"
                ),
            )),
        };
        let mut replies: Vec<oneshot::Sender<Result<CheckReport>>> = Vec::new();
        replies.extend(self.check.active.take().and_then(|a| a.reply));
        replies.extend(self.check.queue.drain(..).filter_map(|j| j.reply));
        self.close_jobs();
        while let Some(job) = self.try_next_job() {
            replies.extend(job.reply);
        }
        for tx in replies {
            let _ = tx.send(Err(error()));
        }
    }
}

/// Dokumente, Personen und Anhänge unter den Objekt-Prüfwerten.
fn counts(objects: &BTreeMap<String, String>) -> (usize, usize, usize) {
    let n = |p: &str| objects.keys().filter(|k| k.starts_with(p)).count();
    (n("doc:"), n("person:"), n("att:"))
}

/// Teilt Reparatur-Datensätze in `Repair`-Rahmen von höchstens `cap` Byte (Löschdatensätze zuerst,
/// wie beim Einspielen). Ein einzelner Datensatz über der Grenze fehlt; sein Objekt bleibt dann
/// abweichend.
fn split_repair(mut pkg: ChangePackage, cap: usize) -> Vec<Vec<u8>> {
    let mut entries = std::mem::take(&mut pkg.entries);
    entries.sort_by_key(|e| e.kind != ChangeKind::Deletion);
    let mut out = Vec::new();
    split_into(&pkg, entries, cap, &mut out);
    out
}

fn split_into(
    base: &ChangePackage,
    entries: Vec<weile_core::PackageEntry>,
    cap: usize,
    out: &mut Vec<Vec<u8>>,
) {
    if entries.is_empty() {
        return;
    }
    let mut part = base.clone();
    part.entries = entries;
    let msg = Msg::Repair(part);
    if let Ok(body) = encode(&msg) {
        if body.len() <= cap {
            out.push(body);
            return;
        }
    }
    let Msg::Repair(part) = msg else {
        unreachable!("oben gebaut");
    };
    let mut left = part.entries;
    let n = left.len();
    if n <= 1 {
        return;
    }
    let right = left.split_off(n / 2);
    split_into(base, left, cap, out);
    split_into(base, right, cap, out);
}

/// Gleicher Fehler noch einmal (für jeden wartenden Auftrag).
fn copy_error(e: &SyncError) -> SyncError {
    match e {
        SyncError::Io(io) => SyncError::Io(std::io::Error::new(io.kind(), io.to_string())),
        SyncError::Tls(t) => SyncError::Tls(t.clone()),
        SyncError::Protocol(t) => SyncError::Protocol(t.clone()),
        SyncError::Rejected { code, message } => SyncError::Rejected {
            code: *code,
            message: message.clone(),
        },
        SyncError::Paused(t) => SyncError::Paused(t.clone()),
        SyncError::BehindOwnHistory(t) => SyncError::BehindOwnHistory(t.clone()),
        SyncError::Damaged(t) => SyncError::Damaged(t.clone()),
        SyncError::Unavailable(t) => SyncError::Unavailable(t.clone()),
        SyncError::Core(c) => SyncError::Protocol(c.to_string()),
    }
}
