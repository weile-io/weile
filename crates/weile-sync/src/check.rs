//! Prüfung und Reparatur zwischen zwei gekoppelten Geräten (Spec 12), in der laufenden Sitzung.
//!
//! **Prüfung** (Seite P prüft, Seite G ist die Gegenstelle). Nur in einer abgeglichenen Sitzung
//! und wenn bei P kein Anhang unterwegs ist:
//! 1. P prüft die eigene Datenbank (`integrity_check`, nur bei einer gründlichen Prüfung) und
//!    schickt `DigestRoot { reply: false }` mit Wurzel und Fachwerten; G prüft dann ebenso ihre
//!    Datenbank und antwortet mit ihren Prüfwerten (`reply: true`), sobald bei ihr kein Anhang
//!    mehr unterwegs ist. Gleiche Wurzel: fertig, ein Wert je Richtung.
//!    Mit den Prüfwerten kommt der Versionsvektor, für den sie stehen. Verglichen wird nur, wenn
//!    beide gleich sind (siehe „Nebenbei“).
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
//! 5. P schickt G das Ergebnis (`CheckDone`, nur Zahlen): Beide Seiten zeigen denselben Stand.
//!
//! Zurückgehaltene Dokumente (Regel 4.9) stehen nicht in den Prüfwerten der haltenden Seite und
//! werden nicht repariert (`objects_for_keys` liefert sie nicht); kennt die Gegenstelle ein solches
//! Dokument, bleibt es in `differing`.
//!
//! Beschädigte Datenbank (eine Seite): kein Abgleich, die Sitzung endet, `last_error` auf beiden
//! Seiten; an die Gegenstelle geht nur `Error { code: "integrity" }` ohne Einzelheiten. Der
//! Knoten mit der beschädigten Datenbank nimmt bis zum Neustart keine Sitzung mehr an.
//!
//! **Nebenbei.** Prüfwerte und `integrity_check` laufen über eine eigene Leseverbindung
//! (`Node::read_library`): Die Bibliothek bleibt frei, und was der Nutzer währenddessen ändert,
//! steckt nicht in den Prüfwerten. Prüfwerte und Vektor einer Seite stammen aus einer
//! Lesetransaktion; die Prüfwerte der Fächer sind dieselben, aus denen die Wurzel entstand. Hat
//! sich auf einer Seite etwas geändert, unterscheiden sich die Vektoren, und der Vergleich zählt
//! nicht: kein Bericht, keine Reparatur, kein `last_check`. Ein Auftrag (`check_now`, `resync_all`)
//! vergleicht erneut, sobald die Sitzung den Stand der Gegenstelle erreicht hat und wieder
//! abgeglichen ist; eine automatische Prüfung entfällt und kommt nach der nächsten Ruhezeit wieder.
//!
//! Ob eine Anhangdatei da ist, zeigt kein Vektor. Kommt eine an, nachdem ein Vergleich deshalb
//! einen Unterschied fand, beginnt die Ruhezeit neu, und die nächste Prüfung stellt es richtig. Der
//! prüfenden Seite sagt die Gegenstelle das mit `FilesArrived` (das auch sagt, welche fehlenden
//! Dateien jetzt zu holen sind, siehe `attachments`).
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
//! Anhangdatei fehlt; sonst nur die Wurzel (ein Wert je Richtung). Findet dieser kurze Vergleich
//! einen Unterschied, folgt in derselben Sitzung von selbst eine Prüfung mit Reparatur, je
//! Gegenstelle höchstens eine in [`AUTO_REPAIR_INTERVAL`]; bis dahin gilt der Unterschied als
//! vorläufig und wird nicht gemeldet, sofern die letzte Reparatur gelang. Was sie nicht behebt, wird
//! gemeldet und erst nach der nächsten Änderung wieder geprüft. Das Ergebnis steht für die
//! Statusanzeige im Knoten.
//!
//! **Gescheiterte Reparatur.** P nennt G vor dem ersten Datensatz die Zahl der Abweichungen
//! (`Repairing`). Endet die Sitzung, bevor ein Ergebnis feststeht (`CheckDone`), melden beide Seiten
//! diese Abweichungen (`note_unrepaired`). Der Bericht übersteht neue Sitzungen, bis ein Vergleich
//! gleiche Wurzeln ergibt. Findet die kurze Prüfung den Unterschied wieder und darf noch nicht
//! repariert werden, vergleicht sie die Fächer und Objekte, ohne zu reparieren: Beide Seiten kennen
//! dann die aktuelle Zahl. Scheitert die Reparatur, weil ein Gerät Protokollnummern zweimal vergeben
//! hat (seine Bibliothek war auf einem älteren Stand), nennt der Bericht das Gerät; da hilft nur
//! neu beitreten.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;
use weile_core::library::redacted_setting;
use weile_core::{
    bucket_of, differing_buckets, digest_from_objects, tr, ChangeKind, ChangePackage, SyncDigest,
};

use crate::attachments::MAX_TOLD;
use crate::frame::encode;
use crate::hello::valid_device_id;
use crate::msg::Msg;
use crate::node::{lock_plain, not_paired, now_ms, with_store};
use crate::session::{covers, same_state, unexpected, Exchange, MAX_QUEUED};
use crate::{Result, SyncError};

/// Nach dem ersten Abgleich einer Verbindung prüft die Sitzung automatisch erst, wenn sich so
/// lange nichts geändert hat (U5): Der Prüfwert geht über die ganze Bibliothek; beim Tippen
/// liefe er sonst nach jedem Speichern.
pub(crate) const AUTO_CHECK_QUIET: Duration = Duration::from_secs(30);
/// Höchstens alle 24 h automatisch gründlich prüfen.
pub(crate) const DEEP_CHECK_INTERVAL_MS: i64 = 24 * 60 * 60 * 1000;
/// Eine automatische Reparatur je Gegenstelle höchstens so oft.
pub(crate) const AUTO_REPAIR_INTERVAL: Duration = Duration::from_secs(10 * 60);
/// Höchstens so viele Schlüssel je `RepairReq`.
const MAX_REPAIR_KEYS: usize = 1000;

/// Nummer des nächsten Berichts seit dem Start der App.
static NEXT_REPORT: AtomicU64 = AtomicU64::new(1);

/// Ergebnis einer Prüfung.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CheckReport {
    /// Laufende Nummer seit dem Start der App: Der größere Bericht ist der neuere, auch wenn die Uhr
    /// inzwischen zurückgestellt wurde.
    pub number: u64,
    /// Beide Seiten haben dieselbe Wurzel (nach der Reparatur).
    pub equal: bool,
    /// Geprüfte Objekte dieses Geräts: Dokumente (auch im Papierkorb), Personen, Anhänge.
    pub documents: usize,
    pub people: usize,
    pub attachments: usize,
    /// Objekte, die nach Stufe 1 nicht mehr abweichen.
    pub repaired: usize,
    /// So viele Objekte weichen nach der Reparatur noch ab.
    pub open: usize,
    /// Ihre Schlüssel; leer, wenn die Gegenstelle geprüft hat: Sie nennt nur die Zahl.
    pub differing: Vec<String>,
    pub checked_at: i64,
    /// Warum Reparieren nicht hilft und was stattdessen zu tun ist, falls bekannt.
    pub advice: Option<String>,
    /// Gerät mit der älteren Kopie der Bibliothek, zu `advice`.
    #[serde(skip)]
    behind: Option<String>,
    /// Prüfwerte der abweichenden Objekte (dieses Gerät, Gegenstelle) für die Diagnose.
    #[serde(skip)]
    digests: BTreeMap<String, (Option<String>, Option<String>)>,
}

impl CheckReport {
    fn new(equal: bool, counts: (usize, usize, usize), repaired: usize, diff: Diff) -> Self {
        let (documents, people, attachments) = counts;
        CheckReport {
            number: NEXT_REPORT.fetch_add(1, Ordering::SeqCst),
            equal,
            documents,
            people,
            attachments,
            repaired,
            open: diff.len(),
            differing: diff.keys().cloned().collect(),
            checked_at: now_ms(),
            advice: None,
            behind: None,
            digests: diff,
        }
    }

    /// Bericht und die Prüfwerte der abweichenden Objekte als JSON, ohne Inhalt: nur Kennungen
    /// und Prüfwerte. Schlüssel, die fremde Kennungen enthalten (Mail-Kennung, iCalendar-UID),
    /// erscheinen gehasht, bei Einstellungen alles nach dem Namen (etwa eine eigene E-Mail-Adresse).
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
            "open": self.open,
            "checked_at": self.checked_at,
            "behind": self.behind,
            "differing": objects,
        })
        .to_string()
    }
}

/// Objektschlüssel für die Diagnose: `mail:` und `evn:` mit SHA-256 über den Rest, `set:` über alles nach dem Namen
/// der Einstellung ([`redacted_setting`]).
fn diagnostic_key(key: &str) -> String {
    if let Some(setting) = key.strip_prefix("set:") {
        return format!("set:{}", redacted_setting(setting));
    }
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
    /// Der letzte Vergleich dieses Auftrags zählte nicht, weil sich etwas geändert hatte.
    pub(crate) discarded: Arc<AtomicBool>,
}

type Diff = BTreeMap<String, (Option<String>, Option<String>)>;

/// Prüfzustand einer Sitzung.
#[derive(Default)]
pub(crate) struct CheckState {
    /// Wartende Aufträge.
    pub(crate) queue: VecDeque<Job>,
    active: Option<Active>,
    /// Die Gegenstelle hat Prüfwerte angefragt; die Antwort geht, sobald kein Anhang mehr
    /// unterwegs ist.
    answer: Option<Question>,
    /// Neuabgleich für die Gegenstelle: `ResyncDone`, sobald sie alles bestätigt hat.
    resync_for_peer: bool,
    /// Eigene Objekt-Prüfwerte für `DigestReq`: die der letzten Antwort auf `DigestRoot`.
    cache: Option<BTreeMap<String, String>>,
    /// Bei der letzten Antwort auf `DigestRoot` fehlte hier eine Anhangdatei; Zahl der
    /// angekommenen (`Node::files_arrived`) von davor.
    answered_incomplete: Option<usize>,
    /// Die letzte eigene Prüfung fand Unterschiede; dieselbe Zahl von davor.
    unequal: Option<usize>,
    /// Die Gegenstelle hat seit der letzten Anfrage `FilesArrived` gemeldet.
    peer_files_arrived: bool,
    /// Die Gegenstelle repariert so viele Abweichungen; ihr Ergebnis steht noch aus.
    peer_repairs: Option<usize>,
}

/// Anfrage der Gegenstelle nach Prüfwerten.
struct Question {
    /// Vorher die Datenbank prüfen.
    integrity: bool,
    /// Zählt der Vergleich, gilt dieses Gerät als gründlich geprüft.
    thorough: bool,
    /// Vektor, für den die Prüfwerte der Gegenstelle stehen.
    vector: BTreeMap<String, i64>,
}

/// Laufender Auftrag dieser Seite.
struct Active {
    reply: Option<oneshot::Sender<Result<CheckReport>>>,
    discarded: Arc<AtomicBool>,
    /// Prüfung mit `integrity_check` auf beiden Seiten.
    thorough: bool,
    /// Die Gegenstelle soll ihre Datenbank noch prüfen (einmal je Auftrag, auch wenn ein Vergleich
    /// wiederholt wird).
    integrity: bool,
    repair: bool,
    /// Repariert werden darf noch nicht, aber die letzte Reparatur ließ etwas übrig: Fächer und Objekte
    /// nur vergleichen.
    only_look: bool,
    /// Gründlich: setzt `last_check`.
    deep: bool,
    phase: Phase,
    /// Abweichungen nach Stufe 1.
    first: Option<Diff>,
    /// Dokumente, Personen, Anhänge beim letzten eigenen Prüfwert.
    counts: (usize, usize, usize),
    /// `Node::files_arrived` vor dem letzten eigenen Prüfwert.
    arrived: usize,
}

enum Phase {
    /// Neuabgleich läuft; `peer_done` = Gegenstelle hat `ResyncDone` gemeldet.
    Resync { peer_done: bool },
    /// Warten, bis die Sitzung abgeglichen (also auch kein Anhang mehr unterwegs) ist und der
    /// eigene Vektor `until` deckt, dann Prüfwerte anfragen (Stufe 1 oder 2).
    Wait {
        stage: u8,
        until: BTreeMap<String, i64>,
    },
    Root {
        stage: u8,
        vector: BTreeMap<String, i64>,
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

impl Phase {
    fn wait(stage: u8) -> Phase {
        Phase::Wait {
            stage,
            until: BTreeMap::new(),
        }
    }
}

/// Ergebnis von [`Exchange::own_digest`].
struct OwnDigest {
    digest: SyncDigest,
    vector: BTreeMap<String, i64>,
    objects: BTreeMap<String, String>,
    files_missing: bool,
    /// `Node::files_arrived` von davor.
    arrived: usize,
}

impl Exchange {
    /// Eigene Prüfwerte mit dem Vektor, für den sie stehen.
    async fn own_digest(&self) -> Result<OwnDigest> {
        let arrived = self.node.files_arrived();
        let hooks = self.node.hooks.clone();
        let hold = move || {
            if let Some(hold) = hooks.hold_digest.as_ref() {
                hooks.stats.held_digests.fetch_add(1, Ordering::SeqCst);
                while hold.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        };
        self.node
            .read_library(move |library| {
                let state = library.digest_state(hold)?;
                Ok(OwnDigest {
                    digest: digest_from_objects(&state.objects),
                    vector: state.vector,
                    objects: state.objects,
                    files_missing: state.files_missing,
                    arrived,
                })
            })
            .await
    }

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
        let due = with_store(&self.node.store, move |s| {
            let peer = s.sync_peers()?.into_iter().find(|p| p.device_id == peer);
            Ok(peer.is_some_and(|p| {
                p.last_check
                    .is_none_or(|t| now.saturating_sub(t) >= DEEP_CHECK_INTERVAL_MS)
            }))
        })
        .await?;
        // Eine gründliche Prüfung repariert auch. Scheitert das, endet die Sitzung, ohne dass sie als
        // gemacht gilt; ohne die Frist begänne die nächste Sitzung gleich wieder damit.
        let deep = due
            && self.node.auto_repair_in(&self.peer).is_none()
            && self
                .node
                .read_library(|library| Ok(library.missing_attachments()?.is_empty()))
                .await?;
        self.check.queue.push_back(Job {
            kind: JobKind::Check {
                integrity: deep,
                repair: deep,
            },
            reply: None,
            discarded: Arc::default(),
        });
        Ok(())
    }

    /// Nach jedem Schritt der Sitzung: Antworten an die Gegenstelle und eigene Aufträge
    /// voranbringen. `synced` = Sitzung ist abgeglichen.
    pub(crate) async fn check_step(&mut self, synced: bool) -> Result<()> {
        if self.fetch.idle() {
            if let Some(question) = self.check.answer.take() {
                self.answer_root(question).await?;
            }
        }
        let arrived = self.node.files_arrived();
        let incomplete = self.check.answered_incomplete.is_some_and(|n| n != arrived);
        let hashes = self.fetch.arrived_for_peer(&self.node);
        if incomplete || !hashes.is_empty() {
            self.check.answered_incomplete = None;
            self.send(&Msg::FilesArrived { hashes })?;
        }
        if self.check.resync_for_peer && self.in_flight.is_none() && self.nothing_to_send {
            self.check.resync_for_peer = false;
            self.send(&Msg::ResyncDone)?;
        }
        // Ein Auftrag, der gerade nur wartet, entfällt, wenn niemand mehr das Ergebnis will.
        if self.check.active.as_ref().is_some_and(|a| {
            matches!(a.phase, Phase::Wait { .. })
                && a.reply.as_ref().is_some_and(|tx| tx.is_closed())
        }) {
            self.check.active = None;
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
            Some(Phase::Wait { stage, until }) if synced && covers(&self.own, until) => {
                Some(*stage)
            }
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
            discarded: job.discarded,
            thorough: integrity,
            integrity,
            repair,
            only_look: false,
            deep: integrity || resync,
            phase: if resync {
                Phase::Resync { peer_done: false }
            } else {
                Phase::wait(1)
            },
            first: None,
            counts: (0, 0, 0),
            arrived: 0,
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
        self.check.peer_files_arrived = false;
        let own = self.own_digest().await?;
        let Some(active) = self.check.active.as_mut() else {
            return Ok(());
        };
        active.counts = counts(&own.objects);
        active.arrived = own.arrived;
        let (integrity, thorough) = (active.integrity, active.thorough && stage == 1);
        active.phase = Phase::Root {
            stage,
            vector: own.vector.clone(),
            local: own.digest.clone(),
            objects: own.objects,
        };
        self.send(&Msg::DigestRoot {
            digest: own.digest,
            vector: own.vector,
            reply: false,
            integrity,
            thorough,
        })
    }

    /// Antwort auf eine Anfrage `DigestRoot` der Gegenstelle.
    async fn answer_root(&mut self, question: Question) -> Result<()> {
        if question.integrity {
            self.node.check_integrity().await?;
        }
        let own = self.own_digest().await?;
        let counts = same_state(&own.vector, &question.vector);
        if !counts {
            // Die Reparatur ging durch; ob sie half, zeigt erst der nächste Vergleich.
            self.check.peer_repairs = None;
        }
        // Als gründlich geprüft gilt nur ein Vergleich, der auch bei der Gegenstelle zählt.
        if question.thorough && counts {
            let now = now_ms();
            self.node
                .update_peer(&self.peer, move |p| p.last_check = Some(now))
                .await?;
        }
        self.check.answered_incomplete = own.files_missing.then_some(own.arrived);
        self.check.cache = Some(own.objects);
        self.send(&Msg::DigestRoot {
            digest: own.digest,
            vector: own.vector,
            reply: true,
            integrity: question.integrity,
            thorough: question.thorough,
        })
    }

    /// Die Prüfwerte stehen für verschiedene Vektoren (`theirs` ist der der Gegenstelle): Der
    /// Vergleich zählt nicht. Ein Auftrag wiederholt ihn, sobald alles angekommen ist, die
    /// automatische Prüfung wartet auf die nächste Ruhezeit.
    fn not_comparable(&mut self, stage: u8, theirs: BTreeMap<String, i64>) {
        self.node
            .hooks
            .stats
            .uneven_checks
            .fetch_add(1, Ordering::SeqCst);
        match self.check.active.as_mut() {
            Some(active) if active.reply.is_some() => {
                active.discarded.store(true, Ordering::SeqCst);
                active.phase = Phase::Wait {
                    stage,
                    until: theirs,
                };
            }
            _ => {
                self.check.active = None;
                self.arm_quiet();
            }
        }
    }

    /// Bei der Gegenstelle sind Anhangdateien angekommen.
    pub(crate) fn on_files_arrived(&mut self, hashes: Vec<String>) -> Result<()> {
        if hashes.len() > MAX_TOLD {
            return Err(unexpected());
        }
        self.check.peer_files_arrived = true;
        self.fetch.retry_missing(&hashes);
        Ok(())
    }

    /// Fand die letzte Prüfung einen Unterschied, und ist seither auf einer Seite eine Anhangdatei
    /// angekommen? Sagt das nur einmal je Prüfung.
    pub(crate) fn difference_may_be_gone(&mut self) -> bool {
        let arrived = self.node.files_arrived();
        let gone = self
            .check
            .unequal
            .is_some_and(|n| n != arrived || self.check.peer_files_arrived);
        if gone {
            self.check.unequal = None;
        }
        gone
    }

    pub(crate) async fn on_digest_root(
        &mut self,
        digest: SyncDigest,
        vector: BTreeMap<String, i64>,
        reply: bool,
        integrity: bool,
        thorough: bool,
    ) -> Result<()> {
        if !reply {
            let before = self.check.answer.take().is_some_and(|q| q.integrity);
            self.check.answer = Some(Question {
                integrity: integrity || before,
                thorough,
                vector,
            });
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
            vector: own,
            local,
            objects,
        } = std::mem::replace(&mut active.phase, Phase::wait(0))
        else {
            unreachable!("oben geprüft");
        };
        if digest.buckets.len() != 256 {
            return Err(SyncError::Protocol(tr!(
                "Prüfwerte der Gegenstelle unvollständig",
                "Incomplete digest from the peer"
            )));
        }
        // Wer geantwortet hat, hat seine Datenbank geprüft.
        active.integrity = false;
        if !same_state(&own, &vector) {
            self.not_comparable(stage, vector);
            return Ok(());
        }
        active.discarded.store(false, Ordering::SeqCst);
        if digest.root == local.root {
            return self.finish(true, Diff::new()).await;
        }
        let buckets: BTreeSet<u8> = differing_buckets(&local, &digest).into_iter().collect();
        active.only_look = !active.repair
            && self.node.unrepaired(&self.peer)
            && self.node.auto_repair_in(&self.peer).is_some();
        if !(active.repair || active.only_look) || buckets.is_empty() {
            return self.finish(false, Diff::new()).await;
        }
        if stage == 1 && active.repair {
            self.node.repair_started(&self.peer);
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

    pub(crate) fn on_digest_req(&mut self, bucket: u8) -> Result<()> {
        if self.backlog() > MAX_QUEUED {
            return Err(unexpected());
        }
        // Nur die Prüfwerte, für deren Wurzel und Vektor die Gegenstelle fragt; ohne eine Antwort
        // auf `DigestRoot` gibt es keine.
        let Some(cache) = self.check.cache.as_ref() else {
            return Err(unexpected());
        };
        let objects: BTreeMap<String, String> = cache
            .iter()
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
        } = std::mem::replace(&mut active.phase, Phase::wait(0))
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
        self.send(&Msg::Repairing { open: diff.len() })?;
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
            active.phase = Phase::wait(2);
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
        self.check.unequal = (!equal).then_some(active.arrived);
        if !equal && !active.repair {
            let postponed = self.repair_later();
            if !active.only_look {
                if postponed {
                    let stats = &self.node.hooks.stats;
                    stats.checks_done.fetch_add(1, Ordering::SeqCst);
                }
                return Ok(());
            }
        }
        let mut report = CheckReport::new(equal, active.counts, repaired, diff);
        if equal || active.repair {
            self.node.repair_settled(&self.peer);
        } else if let Some(before) = self.last_unequal() {
            // Warum die letzte Reparatur scheiterte, gilt weiter.
            (report.behind, report.advice) = (before.behind, before.advice);
        }
        if active.deep {
            let now = report.checked_at;
            self.node
                .update_peer(&self.peer, move |p| p.last_check = Some(now))
                .await?;
        }
        self.node
            .hooks
            .stats
            .checks_done
            .fetch_add(1, Ordering::SeqCst);
        self.note_report(report.clone()).await?;
        self.send(&Msg::CheckDone {
            equal,
            repaired: report.repaired,
            open: report.open,
            checked_at: report.checked_at,
            behind: report.behind.clone(),
        })?;
        if let Some(tx) = active.reply {
            let _ = tx.send(Ok(report));
        }
        Ok(())
    }

    /// Der kurze Vergleich fand einen Unterschied: Die Prüfung mit Reparatur folgt gleich, oder, wenn
    /// die letzte noch nicht lange her ist, sobald sie wieder darf.
    /// `true`: Sie muss noch warten.
    fn repair_later(&mut self) -> bool {
        if let Some(wait) = self.node.auto_repair_in(&self.peer) {
            self.arm_check(wait);
            return true;
        }
        // Ein wartender Auftrag repariert ohnehin.
        if self.check.queue.is_empty() {
            self.check.queue.push_back(Job {
                kind: JobKind::Check {
                    integrity: true,
                    repair: true,
                },
                reply: None,
                discarded: Arc::default(),
            });
        }
        false
    }

    /// Die Gegenstelle beginnt eine Reparatur. Davor hat sie die Prüfwerte dieses Geräts gelesen.
    pub(crate) fn on_repairing(&mut self, open: usize) -> Result<()> {
        if self.check.cache.is_none() {
            return Err(unexpected());
        }
        self.check.peer_repairs = Some(open);
        Ok(())
    }

    /// Letzter Bericht zu dieser Gegenstelle, falls er einen Unterschied nennt.
    fn last_unequal(&self) -> Option<CheckReport> {
        lock_plain(&self.node.reports)
            .get(&self.peer)
            .filter(|r| !r.equal)
            .cloned()
    }

    /// Fehler dazu, dass die Bibliothek von `device` auf einem älteren Stand war.
    pub(crate) async fn older_copy(&self, device: String, seq: Option<i64>) -> SyncError {
        match self.node.older_copy_text(&device, &self.peer).await {
            Ok(Some(text)) => SyncError::BehindOwnHistory { device, text },
            Ok(None) => not_paired(),
            Err(_) => SyncError::Core(weile_core::Error::LogTaken {
                origin: device,
                seq: seq.unwrap_or(0),
            }),
        }
    }

    /// Die Sitzung ist zu Ende. Stand das Ergebnis einer Reparatur noch aus, gleich welche Seite sie
    /// begann, weicht weiter ab, was sie beheben sollte. Lässt sich etwas grundsätzlich nicht einspielen,
    /// ist auch das ein Unterschied, selbst wenn noch nie verglichen wurde (etwa bei der Antwort auf
    /// `Want`); wie viel abweicht, ist dann nicht bekannt.
    pub(crate) async fn note_unrepaired(&mut self, result: &Result<()>) {
        let found = self
            .check
            .active
            .as_mut()
            .and_then(|a| Some((a.counts, a.first.take()?)));
        let mut report = match (found, self.check.peer_repairs.take()) {
            (Some((counts, diff)), _) => CheckReport::new(false, counts, 0, diff),
            (None, Some(open)) => {
                let counts = self.check.cache.as_ref().map_or((0, 0, 0), counts);
                let mut report = CheckReport::new(false, counts, 0, Diff::new());
                report.open = open;
                report
            }
            (None, None) => match (result, self.last_unequal()) {
                (Err(SyncError::BehindOwnHistory { .. }), Some(known)) => CheckReport {
                    number: NEXT_REPORT.fetch_add(1, Ordering::SeqCst),
                    ..known
                },
                (Err(SyncError::BehindOwnHistory { .. }), None) => {
                    // Nur für die Anzeige, was es hier gibt.
                    let own = self.own_digest().await;
                    let counts = own.map_or((0, 0, 0), |own| counts(&own.objects));
                    CheckReport::new(false, counts, 0, Diff::new())
                }
                _ => return,
            },
        };
        if let Err(SyncError::BehindOwnHistory { device, text }) = result {
            (report.behind, report.advice) = (Some(device.clone()), Some(text.clone()));
        }
        // Eine inzwischen entfernte Gegenstelle hat keinen Bericht mehr.
        let peer = self.peer.clone();
        let paired = with_store(&self.node.store, move |s| {
            Ok(s.sync_peers()?.iter().any(|p| p.device_id == peer))
        });
        if paired.await.unwrap_or(false) {
            let _ = self.note_report(report).await;
        }
    }

    /// Die Gegenstelle hat geprüft und nennt das Ergebnis. Die Zahlen der Objekte sind die eigenen, aus
    /// denen die letzte Antwort auf `DigestRoot` entstand.
    pub(crate) async fn on_check_done(
        &mut self,
        equal: bool,
        repaired: usize,
        open: usize,
        checked_at: i64,
        behind: Option<String>,
    ) -> Result<()> {
        let repaired_now = self.check.peer_repairs.take().is_some();
        let Some(cache) = self.check.cache.as_ref() else {
            return Err(unexpected());
        };
        let mut report = CheckReport::new(equal, counts(cache), repaired, Diff::new());
        report.open = open;
        // Eine vorgehende Uhr dort soll hier keine Zeit in der Zukunft zeigen.
        report.checked_at = checked_at.clamp(0, report.checked_at);
        if let Some(device) = behind.filter(|d| !equal && valid_device_id(d)) {
            report.advice = self.node.older_copy_text(&device, &self.peer).await?;
            report.behind = Some(device);
        } else if let Some(before) = self.last_unequal().filter(|_| !equal && !repaired_now) {
            // Die Gegenstelle hat nur nachgesehen; was hier vom letzten Versuch bekannt ist, gilt weiter.
            (report.behind, report.advice) = (before.behind, before.advice);
        }
        self.note_report(report).await
    }

    /// Merkt sich das Ergebnis für die Statusanzeige. Ist alles gleich, ist auch erledigt, was sich
    /// in dieser Sitzung zunächst nicht übertragen ließ.
    async fn note_report(&mut self, report: CheckReport) -> Result<()> {
        let equal = report.equal;
        lock_plain(&self.node.reports).insert(self.peer.clone(), report);
        if equal {
            let problems = self.node.problems.clone();
            self.node
                .update_peer(&self.peer, move |p| {
                    lock_plain(&problems).remove(&p.device_id);
                    p.last_error.clear();
                })
                .await?;
        }
        self.node.status_changed();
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
        SyncError::BehindOwnHistory { device, text } => SyncError::BehindOwnHistory {
            device: device.clone(),
            text: text.clone(),
        },
        SyncError::Damaged(t) => SyncError::Damaged(t.clone()),
        SyncError::Unavailable(t) => SyncError::Unavailable(t.clone()),
        SyncError::StillEditing => SyncError::StillEditing,
        SyncError::Cancelled => SyncError::Cancelled,
        SyncError::Core(c) => SyncError::Protocol(c.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha(text: &str) -> String {
        let h = Sha256::digest(text.as_bytes());
        h.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Der Name einer Einstellung bleibt lesbar, was danach steht (Adresse, Notiz und Person, Gerät) nicht. Einen
    /// Namen, den diese Version nicht kennt, kann ein anderes Gerät frei wählen: Dann bleibt nichts lesbar.
    #[test]
    fn diagnostic_shows_no_entry_of_a_setting() {
        for (key, want) in [
            ("contextWindowHours", "contextWindowHours".to_string()),
            ("reminderTime", "reminderTime".to_string()),
            (
                "calendar.myEmails:anna@example.org",
                format!("calendar.myEmails:{}", sha("anna@example.org")),
            ),
            (
                "unlinkedHidden:doc-1:pers-1",
                format!("unlinkedHidden:{}", sha("doc-1:pers-1")),
            ),
            ("mailInbox:dev-a", format!("mailInbox:{}", sha("dev-a"))),
            // Kein bekannter Name, auch nicht fast.
            ("neu:anna@example.org", sha("neu:anna@example.org")),
            ("anna@example.org", sha("anna@example.org")),
            (
                "calendar.myEmailsanna@example.org",
                sha("calendar.myEmailsanna@example.org"),
            ),
            (
                "Calendar.myEmails:anna@example.org",
                sha("Calendar.myEmails:anna@example.org"),
            ),
        ] {
            let digests = (Some("aa".to_string()), None);
            let diff = Diff::from([(format!("set:{key}"), digests)]);
            let text = CheckReport::new(false, (0, 0, 0), 0, diff).diagnostic_json();
            let json: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(json["differing"][0]["key"], format!("set:{want}"), "{key}");
            for secret in ["anna", "example.org", "doc-1", "pers-1", "dev-a"] {
                assert!(!text.contains(secret), "{key}: {text}");
            }
        }
    }
}
