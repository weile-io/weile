//! Änderungspakete: Einträge des Protokolls als Datei austauschen und beim Empfänger einspielen.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::clock::wall_ms;
use super::deletion::DropCheck;
use super::log::ChangeKind;
use super::materialize::{materialize_document, materialize_person};
use super::record::{affected_targets, read_entry, shown, store_foreign, PackageEntry, Stored};
use crate::{db, tr, Error, Result, Store};

/// Format der Paketdatei.
const FORMAT: u32 = 1;
/// Wie weit die Uhr eines Geräts voraus sein darf (1 Tag).
const FUTURE_LIMIT_MS: i64 = 86_400_000;

/// Ein Änderungspaket: Einträge verschiedener Ursprungsgeräte, dazu der Versionsvektor, den der
/// Absender damit abdeckt (`covers`, auch für zurückgehaltene Einträge).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangePackage {
    pub format: u32,
    pub schema_version: i64,
    pub library_id: String,
    pub from_device: String,
    pub covers: BTreeMap<String, i64>,
    pub entries: Vec<PackageEntry>,
}

/// Ziel einer Änderung, über das der Bericht Auskunft gibt.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", content = "id", rename_all = "lowercase")]
pub enum SyncObject {
    Document(String),
    Person(String),
}

/// Ergebnis von [`Store::import_changes`].
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ImportReport {
    /// Einträge, die neu gespeichert oder durch eine höhere Revision ersetzt wurden.
    pub applied: usize,
    /// Einträge, die schon bekannt waren.
    pub ignored: usize,
    /// Betroffene Dokumente (sortiert), unabhängig davon, ob sich ihr Stand geändert hat.
    pub documents: Vec<String>,
    /// Betroffene Personen (sortiert).
    pub people: Vec<String>,
    /// Aus dem Papierkorb zurückgeholt, weil drüben weiter bearbeitet wurde.
    pub restored_from_trash: Vec<SyncObject>,
    /// Durch eine Löschung entfernt.
    pub removed: Vec<SyncObject>,
    /// Ein Kalender-Abo oder eine Termin-Notiz wurde neu gespeichert oder ersetzt.
    pub calendars: bool,
    /// Eine geteilte Einstellung wurde neu gespeichert oder ersetzt.
    pub settings: bool,
    /// Nur [`Store::import_repair`]: Einträge jenseits des eigenen Versionsvektors, nicht
    /// eingespielt (sie kommen mit dem geordneten Paketstrom).
    pub ahead: usize,
    /// Gegenstellen (Kennungen, sortiert), deren Schlüssel laut eingespieltem Datensatz im
    /// Verbund entfernt ist; ihre Zeilen in `sync_peers` sind gelöscht.
    pub peers_removed: Vec<String>,
}

impl ChangePackage {
    pub(crate) fn new(
        from_device: String,
        library_id: String,
        covers: BTreeMap<String, i64>,
        entries: Vec<PackageEntry>,
    ) -> ChangePackage {
        ChangePackage {
            format: FORMAT,
            schema_version: db::SCHEMA_VERSION,
            library_id,
            from_device,
            covers,
            entries,
        }
    }

    /// Kopf des Pakets ohne Einträge und `covers`.
    fn clone_header(&self) -> ChangePackage {
        ChangePackage {
            format: self.format,
            schema_version: self.schema_version,
            library_id: self.library_id.clone(),
            from_device: self.from_device.clone(),
            covers: BTreeMap::new(),
            entries: Vec::new(),
        }
    }

    /// Schreibt das Paket als `<uuid v7>.json` in `dir` (wird angelegt), erst als `.json.tmp`,
    /// dann per `rename`, damit nie eine halbe Datei zu sehen ist.
    pub fn write_to(&self, dir: &Path) -> Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        let name = uuid::Uuid::now_v7().to_string();
        let tmp = dir.join(format!("{name}.json.tmp"));
        let path = dir.join(format!("{name}.json"));
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(&tmp, &path)?;
        Ok(path)
    }

    /// Liest ein Paket aus einer Datei.
    pub fn read_from(path: &Path) -> Result<ChangePackage> {
        Ok(serde_json::from_slice(&std::fs::read(path)?)?)
    }
}

impl Store {
    /// Seit dem Öffnen beim Zusammenführen gelesene Strukturbäume und Blockinhalte (nur für Tests).
    #[doc(hidden)]
    pub fn materialize_stats(&self) -> super::materialize::MaterializeStats {
        self.parsed.stats()
    }

    /// Einträge, die `known` noch nicht deckt, höchstens `limit`: je Gerät aufsteigend nach `seq`, zwischen den
    /// Geräten nach `hlc`. So kommt eine Version auch in einem abgeschnittenen Paket nicht vor ihren Basen an
    /// (ein `hlc` ist größer als alle, die sein Gerät kannte), und der Empfänger zeigt keinen Zwischenstand, der
    /// nie eingegeben wurde. Ausnahme: eine Basis, die später fortgeschrieben wurde. Einträge zurückgehaltener
    /// Dokumente (Regel 4.9) fehlen, zählen aber für `covers`.
    pub fn export_changes(
        &self,
        known: &BTreeMap<String, i64>,
        limit: usize,
    ) -> Result<ChangePackage> {
        let (me, library_id) = self.package_header()?;
        let held = self
            .conn
            .prepare("SELECT document_id FROM sync_held")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<BTreeSet<_>, _>>()?;
        let mut waiting = Vec::new();
        for device in self.version_vector()?.keys().filter(|d| !d.is_empty()) {
            let after = known.get(device).copied().unwrap_or(0);
            waiting.push(VecDeque::from(self.changes_since(device, after, limit)?));
        }
        let mut covers = BTreeMap::new();
        let mut entries = Vec::new();
        for _ in 0..limit {
            let next = waiting
                .iter_mut()
                .filter(|w| !w.is_empty())
                .min_by_key(|w| w[0].hlc);
            let Some(change) = next.and_then(VecDeque::pop_front) else {
                break;
            };
            covers.insert(change.origin_device.clone(), change.seq);
            let entry = read_entry(&self.conn, &change)?;
            let is_doc = matches!(
                change.kind,
                ChangeKind::Block | ChangeKind::Structure | ChangeKind::Document
            );
            let doc = entry.record.get("document_id").and_then(|v| v.as_str());
            if is_doc && doc.is_some_and(|d| held.contains(d)) {
                continue;
            }
            entries.push(entry);
        }
        Ok(ChangePackage::new(me, library_id, covers, entries))
    }

    /// Absender und Bibliothek eines Pakets; ohne Gerätekennung oder Bibliothekskennung Fehler.
    pub(crate) fn package_header(&self) -> Result<(String, String)> {
        let me = self.stamper.device().to_string();
        if me.is_empty() {
            return Err(Error::Invalid(tr!(
                "Ohne Gerätekennung kann der Store keine Änderungen weitergeben",
                "Without a device ID the store cannot pass changes on"
            )));
        }
        let library_id = self.library_id()?.ok_or_else(|| {
            Error::Invalid(tr!(
                "Die Bibliothek hat noch keine Kennung",
                "The library has no ID yet"
            ))
        })?;
        Ok((me, library_id))
    }

    /// Spielt ein Paket ein (eine Transaktion). Bei jedem Fehler bleibt der Store unverändert.
    pub fn import_changes(&mut self, pkg: &ChangePackage, now: i64) -> Result<ImportReport> {
        self.check_package(pkg, now)?;
        let tx = self.conn.transaction()?;
        let mut report = ImportReport::default();
        let max_hlc = pkg.entries.iter().map(|e| e.hlc).max().unwrap_or(0);
        // Löschdatensätze zuerst: Erst mit ihnen steht fest, welche Versionen späte Kopien schon
        // gelöschter Versionen sind (Regel 4.6); diese werden nicht gespeichert.
        let (deletions, versions): (Vec<&PackageEntry>, Vec<&PackageEntry>) = pkg
            .entries
            .iter()
            .partition(|e| e.kind == ChangeKind::Deletion);
        let mut dropped = DropCheck::default();
        for e in deletions.into_iter().chain(versions) {
            if dropped.drops(&tx, e)? {
                report.ignored += 1;
                continue;
            }
            match store_foreign(&tx, e)? {
                Stored::New | Stored::Replaced => {
                    report.applied += 1;
                    report.calendars |=
                        matches!(e.kind, ChangeKind::Calendar | ChangeKind::EventNote);
                    report.settings |= e.kind == ChangeKind::Setting;
                }
                Stored::Ignored => report.ignored += 1,
            }
        }
        for (device, seq) in &pkg.covers {
            tx.execute(
                "INSERT INTO sync_seq (origin_device, last_seq) VALUES (?1, ?2) \
                 ON CONFLICT(origin_device) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq)",
                params![device, seq],
            )?;
        }
        if pkg.entries.iter().any(|e| e.kind == ChangeKind::Calendar) {
            crate::calendar::settle(&tx)?;
        }
        report.peers_removed = super::peers::apply_removals(
            &tx,
            pkg.entries
                .iter()
                .filter(|e| e.kind == ChangeKind::DeviceRemoval)
                .map(|e| e.uid.as_str()),
        )?;
        let (docs, people) = affected_targets(&pkg.entries);
        for doc in &docs {
            let m = materialize_document(&tx, doc, &self.parsed)?;
            if m.restored_from_trash {
                report
                    .restored_from_trash
                    .push(SyncObject::Document(doc.clone()));
            }
            if m.removed {
                report.removed.push(SyncObject::Document(doc.clone()));
            }
        }
        // Personen nach den Dokumenten: `reindex_mentions` findet so auch die Erwähnungen in
        // Dokumenten, die im selben Paket neu ankamen, und zieht deren Textanfang nach.
        for id in &people {
            let m = materialize_person(&tx, id)?;
            if m.restored_from_trash {
                report
                    .restored_from_trash
                    .push(SyncObject::Person(id.clone()));
            }
            if m.removed {
                report.removed.push(SyncObject::Person(id.clone()));
            }
        }
        tx.commit()?;
        self.stamper.observe(max_hlc);
        // Nach dem Commit ist das Paket eingespielt; scheitert hier das Umbenennen einer Datei,
        // darf das Einspielen nicht als gescheitert gelten. Die Datei liegt dann nicht an ihrem
        // Platz: `missing_attachments` nennt sie (der Abgleich holt sie neu), der Prüfwert zeigt
        // es über `present`.
        for e in pkg
            .entries
            .iter()
            .filter(|e| e.kind == ChangeKind::Attachment)
        {
            if let Some(hash) = e.record.get("hash").and_then(|h| h.as_str()) {
                let _ = self.align_attachment_file(hash);
            }
        }
        report.removed.sort();
        if !report.removed.is_empty() {
            // Im Verbund räumt erst der vollständige Abgleich Anhänge auf. Das Paket ist schon
            // eingespielt: Scheitert das Aufräumen, wird es nur protokolliert (sonst gingen auch
            // `peers_removed` verloren); das nächste Aufräumen holt es nach.
            if let Err(e) = self.gc_attachments_synced(false) {
                eprintln!("weile: Anhänge nach dem Einspielen nicht aufgeräumt: {e}");
            }
            if let Err(e) = self.erase_deleted() {
                eprintln!("weile: Gelöschtes nach dem Einspielen nicht überschrieben: {e}");
            }
        }
        report.documents = docs.into_iter().collect();
        report.people = people.into_iter().collect();
        Ok(report)
    }

    /// Spielt Datensätze außerhalb des geordneten Paketstroms ein (Antwort auf einen Wunsch,
    /// Reparatur nach einer Prüfung): nur Einträge, deren `seq` der eigene Versionsvektor schon
    /// deckt (verlorene oder zurückgehaltene Versionen). Alle übrigen fallen weg und zählen in
    /// `ahead`; `covers` wird nicht beachtet. So hebt ein solches Paket den Versionsvektor nie an:
    /// Er bedeutet weiterhin, dass alle Einträge bis dahin über den Paketstrom angekommen sind,
    /// und kein späterer Abgleich überspringt einen Eintrag, der noch unterwegs ist.
    pub fn import_repair(&mut self, pkg: &ChangePackage, now: i64) -> Result<ImportReport> {
        let vector = self.version_vector()?;
        let (keep, ahead): (Vec<PackageEntry>, Vec<PackageEntry>) =
            pkg.entries.iter().cloned().partition(|e| {
                vector
                    .get(&e.origin_device)
                    .is_some_and(|&seq| e.seq <= seq)
            });
        let filtered = ChangePackage {
            covers: BTreeMap::new(),
            entries: keep,
            ..pkg.clone_header()
        };
        let mut report = self.import_changes(&filtered, now)?;
        report.ahead = ahead.len();
        Ok(report)
    }

    /// Prüft alles, was ohne Schreiben prüfbar ist.
    fn check_package(&self, pkg: &ChangePackage, now: i64) -> Result<()> {
        if pkg.format != FORMAT {
            return Err(Error::Invalid(tr!(
                "Unbekanntes Paketformat {}",
                "Unknown package format {}",
                pkg.format
            )));
        }
        if pkg.schema_version != db::SCHEMA_VERSION {
            return Err(Error::Invalid(tr!(
                "Das Paket stammt aus Schema {0}, dieser Store hat Schema {1}",
                "The package comes from schema {0}, this store has schema {1}",
                pkg.schema_version,
                db::SCHEMA_VERSION
            )));
        }
        if self.library_id()?.as_deref() != Some(pkg.library_id.as_str()) {
            return Err(Error::Invalid(tr!(
                "Das Paket gehört zu einer anderen Bibliothek",
                "The package belongs to a different library"
            )));
        }
        if pkg.from_device.is_empty() || pkg.from_device == self.stamper.device() {
            return Err(Error::Invalid(tr!(
                "Das Paket hat keinen fremden Absender",
                "The package has no foreign sender"
            )));
        }
        if pkg.covers.contains_key("") {
            return Err(Error::Invalid(tr!(
                "Das Paket nennt ein Gerät ohne Kennung",
                "The package names a device without an ID"
            )));
        }
        // Höchste gelieferte `seq` je Gerät; `covers` darf sie nicht unterschreiten (ein fehlendes
        // Gerät erhebt keinen Anspruch). Sonst bliebe nach dem Einspielen eine Lücke im Vektor.
        let mut max_seq: BTreeMap<&str, i64> = BTreeMap::new();
        for e in &pkg.entries {
            let m = max_seq.entry(e.origin_device.as_str()).or_insert(e.seq);
            *m = (*m).max(e.seq);
        }
        for (device, seq) in max_seq {
            if pkg.covers.get(device).is_some_and(|c| *c < seq) {
                return Err(Error::Invalid(tr!(
                    "Das Paket deckt Gerät {0} nur bis {1} ab, liefert aber Einträge bis {2}",
                    "The package covers device {0} only up to {1} but delivers entries up to {2}",
                    device,
                    pkg.covers[device],
                    seq
                )));
            }
        }
        for e in &pkg.entries {
            if e.origin_device.is_empty() {
                return Err(Error::Invalid(tr!(
                    "Paketeintrag {} ohne Gerätekennung",
                    "Package entry {} without device ID",
                    shown(e.kind, &e.uid)
                )));
            }
            if e.hlc < 0 {
                return Err(Error::Invalid(tr!(
                    "Paketeintrag {} hat einen ungültigen Zeitstempel",
                    "Package entry {} has an invalid timestamp",
                    shown(e.kind, &e.uid)
                )));
            }
            if wall_ms(e.hlc) > now.saturating_add(FUTURE_LIMIT_MS) {
                return Err(Error::Invalid(tr!(
                    "Die Uhr von Gerät {0} geht mehr als einen Tag vor (Eintrag {1}); Paket abgewiesen",
                    "The clock of device {0} is more than a day ahead (entry {1}); package rejected",
                    e.origin_device,
                    shown(e.kind, &e.uid)
                )));
            }
        }
        Ok(())
    }
}
