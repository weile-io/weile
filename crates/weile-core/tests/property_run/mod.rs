//! Generator der Eigenschaftstests (Sync-Etappe 2, Task 11; genutzt von `sync_property.rs` und
//! `sync_sets.rs`): Zwei bzw. drei Geräte bearbeiten zufällig, tauschen (auch abgeschnittene)
//! Pakete aus und gleichen danach bis zur Ruhe ab. Am Ende müssen alle Geräte denselben Stand
//! zeigen, und keine Version darf verloren gehen, außer eine Löschung deckt sie.
//!
//! Zufall über einen eigenen SplitMix64 mit festem Seed (keine neuen Crates). Anzahl der Seeds per
//! `WEILE_SYNC_SEEDS`, ab einem anderen Anfang per `WEILE_SYNC_OFFSET`, ein einzelner Seed per
//! `WEILE_SYNC_SEED` (zum Nachstellen).
//!
//! Mit `sets` kommen zufällige Erinnerungen und Mail-Importe hinzu (Mengen, Regel 4.10), dazu geteilte Einstellungen.

#![allow(dead_code)]

#[path = "editor.rs"]
pub mod editor;
#[path = "origin.rs"]
mod origin;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::time::Instant;

use editor::Editor;
use serde_json::{json, Value};
use weile_core::backup::Reason;
use weile_core::blocks::TASK_TYPE;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const SEC: i64 = 1_000;
const MIN: i64 = 60_000;
const T0: i64 = 1_796_000_000_000;
const STEPS: usize = 60;
const MAX_ROUNDS: usize = 20;
const SEED_SPACE: u64 = 1_000_000;
/// Nummer der Aktion `edit_conflicted` (nicht gewürfelt).
const EDIT_CONFLICTED: usize = 100;
/// Nummer der Aktion `toggle_again`.
const TOGGLE: usize = 101;
/// Nummer der Aktion `save_stale`.
const STALE: usize = 102;
/// So viele frühere Stände je Gerät stehen zum Speichern bereit.
const SNAPSHOTS: usize = 5;

// ------------------------------------------------------------------ Zufall

/// SplitMix64 (Steele, Lea, Flood 2014): klein, schnell, mit festem Seed reproduzierbar.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Gleichverteilt in `0..n` (`n > 0`).
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// Gleichverteilt in `lo..=hi`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }

    fn coin(&mut self) -> bool {
        self.next() & 1 == 1
    }

    fn pick<'a, T>(&mut self, v: &'a [T]) -> Option<&'a T> {
        if v.is_empty() {
            None
        } else {
            Some(&v[self.below(v.len())])
        }
    }
}

// ------------------------------------------------------------------ Geräte

/// Räumt das Temp-Verzeichnis am Testende weg.
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp() -> TempDir {
    let d = std::env::temp_dir().join(format!("weile-property-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&d).unwrap();
    TempDir(d)
}

struct Device {
    name: String,
    path: PathBuf,
    store: Store,
    /// Uhrversatz dieses Geräts gegenüber der gemeinsamen Zeit.
    offset: i64,
    /// Hier angelegte leere Dokumente, die später verworfen werden sollen.
    empties: Vec<String>,
    /// Höchstes schon gemerktes eigenes `seq`.
    seen: i64,
}

/// Gemerkter Protokolleintrag: Ursprungsgerät, höchstes `seq`, Ziel.
#[derive(Clone)]
struct Remembered {
    origin: String,
    seq: i64,
    target: SyncObject,
}

#[derive(Default)]
pub struct Stats {
    pub seeds: usize,
    rounds: usize,
    pub packages: usize,
    pub conflicts_resolved: usize,
    /// Bearbeitungen an einem Objekt mit offenem Konflikt (also neben anderen Köpfen).
    pub edits_beside_conflict: usize,
    /// Anfragen nach Objekten (`objects_to_request`).
    pub requests: usize,
    /// Grabsteine, deren `known` hinter dem Vektor des löschenden Geräts bleibt.
    pub cautious_purges: usize,
    /// Speicherungen aus einem älteren Stand; mit etwas Unbekanntem; mit einer Version ohne Basen.
    pub stale_saves: usize,
    pub stale_merged: usize,
    pub stale_anew: usize,
    questions_answered: usize,
    purges: usize,
    remembered: usize,
    /// Hingenommen: derselbe Wert unabhängig auf zwei Geräten eingegeben, siehe `origin`.
    pub coincidences: usize,
    r9_cases: usize,
    keep_lifted: usize,
    pub reminders: usize,
    pub mail_imports: usize,
    /// Geschriebene geteilte Einstellungen (ohne solche, die nichts änderten).
    pub settings: usize,
    /// Mengenschlüssel mit mehreren Datensätzen (offline doppelt erzeugt).
    pub set_duplicates: usize,
}

/// Was ein Lauf außer den üblichen Schritten enthält (eigener Seed-Raum je Art).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Plain,
    Sets,
    Conflicts,
    Absences,
    /// Wie `Conflicts`, aber Schlag auf Schlag (Zusammenfassen), mit wiederkehrenden Werten und
    /// zurückgenommenem Löschen.
    Rapid,
    /// Wie `Rapid`, und oft wird in einem offenen Konflikt gewählt.
    Choices,
    /// Wie `Choices`, dazu wechseln Blöcke die Art (Tabelle, Bild, Trenner, Code …) und bekommen Tags.
    Types,
}

/// Ein offenes Fenster, wie es zu einem früheren Zeitpunkt lud (oder zuletzt speicherte).
struct Open {
    /// Nummer, an der das Orakel seine Eingaben erkennt.
    window: u64,
    /// Hat schon gespeichert und blieb danach offen.
    saved: bool,
    what: What,
}

enum What {
    Note(Box<Editor>, String),
    Person(Box<Person>, Heads),
}

/// Fassungen, die beim Laden zu sehen waren.
fn seen(heads: &str) -> BTreeMap<String, i64> {
    let all: Vec<(String, i64)> = serde_json::from_str(heads).unwrap();
    all.into_iter().collect()
}

fn peer(name: &str, n: usize) -> SyncPeer {
    SyncPeer {
        device_id: name.into(),
        name: name.into(),
        fingerprint: format!("{n:064}"),
        address: String::new(),
        acked: BTreeMap::new(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        app_version: String::new(),
        schema_version: 0,
        paired_at: 1,
        last_check: None,
    }
}

struct Run {
    seed: u64,
    rng: Rng,
    /// Zuerst die Geräte, dann das Verzeichnis: so werden die Stores vor dem Löschen geschlossen.
    devs: Vec<Device>,
    /// Je Gerät eine lesende Verbindung, für `history`.
    conns: Vec<rusqlite::Connection>,
    dir: TempDir,
    now: i64,
    counter: u64,
    memory: BTreeMap<String, Remembered>,
    /// Alle Eingaben (`origin`).
    history: origin::History,
    /// Pakete über Dateien (`write_to`/`read_from`) transportieren.
    via_files: bool,
    /// Auch Erinnerungen, Mail-Importe und geteilte Einstellungen erzeugen.
    sets: bool,
    /// Je Schlüssel, was am Ende überall gelten muss: `(hlc, Gerät, Wert)` der größten Fassung.
    settings: BTreeMap<String, (i64, String, String)>,
    /// Jede zweite Aktion trifft ein Objekt mit offenem Konflikt (sonst selten).
    focus: bool,
    /// Kurze Abstände und wiederkehrende Werte, siehe `Mode::Rapid`.
    rapid: bool,
    /// Siehe `Mode::Choices`.
    choices: bool,
    /// Siehe `Mode::Types`.
    types: bool,
    /// Offene Editoren je Gerät mit dem Stand der letzten Schritte, ältester zuerst (nur `rapid`).
    editors: BTreeMap<usize, VecDeque<Open>>,
    /// Was die letzte Aktion mit älterem Stand speicherte.
    stale: Vec<origin::Stale>,
    /// Je Gerät, was zuletzt aus einem älteren Stand eingegeben wurde.
    typed: BTreeMap<usize, String>,
    /// Zuletzt vergebene Nummer eines Editors.
    windows: u64,
    /// Zuletzt gelöschter Block je Gerät (Dokument, Block), fürs Rückgängigmachen.
    removed: BTreeMap<usize, (String, Block)>,
    /// Wie oft ein Gerät am Dokument gleich noch löscht bzw. zurücknimmt (rückgängig, wiederholt, …).
    toggling: BTreeMap<usize, (String, usize)>,
    /// Sitzungen mitten im Lauf (mit Wünschen, je zwei Geräte), und jede zweite Aktion löscht,
    /// bearbeitet oder beantwortet Löschabfragen: Nach „Behalten“ fehlt oft ein Gerät.
    absences: bool,
    /// Eigener Zufall für Verbindungen, damit die Aktionen der übrigen Läufe gleich bleiben.
    links: Rng,
    /// Versionen eines Ziels, die ein Gerät hatte, als es das Ziel ausdrücklich endgültig löschte;
    /// `true`: Kein anderes Gerät hatte sie da noch.
    erased: BTreeMap<String, bool>,
    stats: Stats,
    /// Letzte Aktion (Nummer in `try_act`), für die Spur.
    action: usize,
    /// Konflikt, in dem die letzte Aktion eine Fassung wählte.
    chosen: Option<SyncConflict>,
    /// Spur auf stderr (`WEILE_SYNC_TRACE`).
    trace: bool,
}

/// Die Farbe eines Blocks. Fehlt sie, hat er keine.
const COLOR: &str = "backgroundColor";

/// Kennt der Editor bei dieser Art eine Farbe?
fn colored(kind: &str) -> bool {
    !matches!(kind, "table" | "codeBlock" | "divider")
}

fn para(id: &str, s: &str) -> Block {
    Block {
        id: id.into(),
        kind: "paragraph".into(),
        props: json!({}),
        content: Some(text_content(s)),
        children: vec![],
    }
}

fn task(id: &str, s: &str) -> Block {
    Block {
        id: id.into(),
        kind: TASK_TYPE.into(),
        props: json!({"checked": false}),
        content: Some(text_content(s)),
        children: vec![],
    }
}

fn text_content(s: &str) -> Value {
    json!([{"type": "text", "text": s, "styles": {}}])
}

fn tagged_content(s: &str) -> Value {
    json!([
        {"type": "text", "text": s, "styles": {}},
        {"type": "tag", "props": {"name": "moos"}}
    ])
}

fn table_content(s: &str) -> Value {
    json!({"type": "tableContent", "rows": [{"cells": [text_content(s)]}]})
}

fn target_of(e: &PackageEntry) -> SyncObject {
    let r = &e.record;
    let s = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_string);
    match e.kind {
        ChangeKind::Person => SyncObject::Person(s("person_id").unwrap()),
        ChangeKind::Deletion => match s("target_kind").as_deref() {
            Some("person") => SyncObject::Person(s("target_id").unwrap()),
            _ => SyncObject::Document(s("target_id").unwrap()),
        },
        _ => SyncObject::Document(s("document_id").unwrap()),
    }
}

/// Alle Pfade (Indexfolgen) der Blöcke eines Baums, in Dokument-Reihenfolge.
fn paths(blocks: &[Block]) -> Vec<Vec<usize>> {
    fn walk(blocks: &[Block], prefix: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        for (i, b) in blocks.iter().enumerate() {
            prefix.push(i);
            out.push(prefix.clone());
            walk(&b.children, prefix, out);
            prefix.pop();
        }
    }
    let mut out = Vec::new();
    walk(blocks, &mut Vec::new(), &mut out);
    out
}

fn list_at<'a>(blocks: &'a mut Vec<Block>, parent: &[usize]) -> &'a mut Vec<Block> {
    let mut list = blocks;
    for &i in parent {
        list = &mut list[i].children;
    }
    list
}

fn block_at<'a>(blocks: &'a mut Vec<Block>, path: &[usize]) -> &'a mut Block {
    let (last, parent) = path.split_last().unwrap();
    &mut list_at(blocks, parent)[*last]
}

fn remove_at(blocks: &mut Vec<Block>, path: &[usize]) -> Block {
    let (last, parent) = path.split_last().unwrap();
    list_at(blocks, parent).remove(*last)
}

/// Pakete zwischen Geräten: `known` des Empfängers, `limit` wie angegeben.
fn package_between(from: &Store, to: &Store, limit: usize) -> ChangePackage {
    from.export_changes(&to.version_vector().unwrap(), limit)
        .unwrap()
}

impl Run {
    fn new(seed: u64, devices: usize, via_files: bool, mode: Mode) -> Run {
        let dir = tmp();
        let mut rng = Rng::new(seed);
        let path0 = dir.0.join("dev-0.db");
        let mut first = Store::open(&path0).unwrap().with_device("dev-0").unwrap();
        first.ensure_library_id().unwrap();
        let mut devs = Vec::new();
        for n in 1..devices {
            let name = format!("dev-{n}");
            let info = first.backup_now(&dir.0, Reason::Manual, T0).unwrap();
            let path = dir.0.join(format!("{name}.db"));
            std::fs::rename(first.backup_dir(&dir.0).join(&info.file_name), &path).unwrap();
            let store = Store::open(&path).unwrap().with_device(&name).unwrap();
            devs.push(Device {
                name,
                path,
                store,
                offset: rng.range(-5 * MIN, 5 * MIN),
                empties: vec![],
                seen: 0,
            });
        }
        devs.insert(
            0,
            Device {
                name: "dev-0".into(),
                path: path0,
                store: first,
                offset: rng.range(-5 * MIN, 5 * MIN),
                empties: vec![],
                seen: 0,
            },
        );
        let names: Vec<String> = devs.iter().map(|d| d.name.clone()).collect();
        for d in &mut devs {
            for (i, name) in names.iter().enumerate().filter(|(_, n)| **n != d.name) {
                d.store.add_sync_peer(&peer(name, i)).unwrap();
            }
        }
        let conns = devs
            .iter()
            .map(|d| rusqlite::Connection::open(&d.path).unwrap())
            .collect();
        Run {
            seed,
            rng,
            devs,
            dir,
            now: T0,
            counter: 0,
            memory: BTreeMap::new(),
            history: origin::History::default(),
            conns,
            via_files,
            sets: mode == Mode::Sets,
            settings: BTreeMap::new(),
            focus: matches!(
                mode,
                Mode::Conflicts | Mode::Rapid | Mode::Choices | Mode::Types
            ),
            rapid: matches!(mode, Mode::Rapid | Mode::Choices | Mode::Types),
            choices: matches!(mode, Mode::Choices | Mode::Types),
            types: mode == Mode::Types,
            editors: BTreeMap::new(),
            stale: Vec::new(),
            typed: BTreeMap::new(),
            windows: 0,
            removed: BTreeMap::new(),
            toggling: BTreeMap::new(),
            absences: mode == Mode::Absences,
            links: Rng::new(!seed),
            erased: BTreeMap::new(),
            stats: Stats::default(),
            action: 0,
            chosen: None,
            trace: std::env::var_os("WEILE_SYNC_TRACE").is_some(),
        }
    }

    fn fail(&self, msg: impl std::fmt::Display) -> ! {
        panic!("Seed {}: {msg}", self.seed)
    }

    fn tick(&mut self) {
        let most = if self.rapid { 15 * SEC } else { 2 * MIN };
        self.now += self.rng.range(SEC, most);
    }

    fn at(&self, d: usize) -> i64 {
        self.now + self.devs[d].offset
    }

    fn word(&mut self) -> String {
        const WORDS: &[&str] = &["Apfel", "Birke", "Kran", "Moos", "Wolke", "Ziegel", "Fluss"];
        self.counter += 1;
        let w = WORDS[self.rng.below(WORDS.len())];
        format!("{w} {}", self.counter)
    }

    fn block_id(&mut self) -> String {
        self.counter += 1;
        format!("s{}-b{}", self.seed, self.counter)
    }

    fn new_block(&mut self) -> Block {
        let id = self.block_id();
        let text = self.word();
        if self.rng.coin() {
            task(&id, &text)
        } else {
            para(&id, &text)
        }
    }

    /// Schreibt `text` in den Block, so wie es seine Art zulässt; mit `types` manchmal mit einem Tag oder umgefärbt.
    fn write(&mut self, b: &mut Block, text: &str) {
        if self.types && self.rng.coin() {
            self.recolor(b);
        }
        let tagged = self.types && self.rng.below(3) == 0;
        if b.kind == "divider" {
            b.kind = "paragraph".into();
        }
        match b.kind.as_str() {
            "table" => b.content = Some(table_content(text)),
            kind if editor::is_file(kind) => b.props["url"] = json!(text),
            kind if tagged && kind != "codeBlock" => b.content = Some(tagged_content(text)),
            _ => b.content = Some(text_content(text)),
        }
    }

    /// Färbt den Block um oder nimmt die Farbe weg, falls seine Art eine hat. Farben sind Wörter wie jede Eingabe: Bei
    /// wenigen festen fiele ein Verlust kaum auf.
    fn recolor(&mut self, b: &mut Block) {
        if !colored(&b.kind) {
            return;
        }
        let color = (self.rng.below(3) > 0).then(|| self.word());
        let props = b.props.as_object_mut().unwrap();
        match color {
            Some(color) => props.insert(COLOR.into(), json!(color)),
            None => props.remove(COLOR),
        };
    }

    /// Hakt einen Block ab oder macht ihn zur Aufgabe; mit `types` auch zu etwas anderem, wie der Editor es täte.
    fn retype(&mut self, b: &mut Block) {
        const KINDS: &[&str] = &[
            "paragraph",
            "heading",
            "quote",
            "codeBlock",
            "table",
            "image",
            "video",
            "file",
            "divider",
            TASK_TYPE,
        ];
        let color = b.props.get(COLOR).cloned();
        let kind = if self.types {
            *self.rng.pick(KINDS).unwrap()
        } else {
            TASK_TYPE
        };
        if kind == TASK_TYPE {
            let done = b.kind == TASK_TYPE && blocks::is_checked(&b.props);
            b.props = json!({ "checked": !done });
        } else {
            b.props = json!({});
        }
        let inline = editor::loadable("paragraph", &json!(b.content));
        b.kind = kind.into();
        match kind {
            "table" => b.content = Some(table_content(&self.word())),
            kind if editor::is_file(kind) => {
                (b.content, b.props) = (None, json!({ "url": self.word() }));
            }
            "divider" => b.content = None,
            "codeBlock" if !editor::loadable(kind, &json!(b.content)) => {
                b.content = Some(text_content(&self.word()));
            }
            _ if !inline => b.content = Some(text_content("")),
            _ => {}
        }
        // Die Farbe bleibt beim Wechsel, wenn es sie dort gibt.
        if let Some(color) = color.filter(|_| colored(kind)) {
            b.props[COLOR] = color;
        }
        if self.types && self.rng.below(3) == 0 {
            self.recolor(b);
        }
    }

    /// Erinnerung an eine zufällige offene Aufgabe als verschickt merken, wie es ältere Fassungen tun. Die Fälligkeit kommt aus
    /// einem kleinen Vorrat, damit Geräte offline dieselbe Erinnerung verschicken.
    fn remind(&mut self, d: usize, now: i64) -> bool {
        let tasks = self.devs[d].store.list_tasks(false, 0).unwrap();
        let Some(t) = self.rng.pick(&tasks).cloned() else {
            return false;
        };
        let due_at = T0 + self.rng.below(3) as i64 * MIN;
        if let Err(e) = self.devs[d].store.share_reminder(&t, due_at, now) {
            self.fail(format!("share_reminder auf {}: {e}", self.devs[d].name));
        }
        self.stats.reminders += 1;
        true
    }

    /// Mail-Import zu einer zufälligen Notiz; wenige Schlüssel, damit Dubletten entstehen.
    fn import_mail(&mut self, d: usize, now: i64) -> bool {
        let docs = self.live_docs(d);
        let Some(doc) = self.rng.pick(&docs).cloned() else {
            return false;
        };
        let key = format!("mail-{}", self.rng.below(4));
        if let Err(e) = self.devs[d].store.record_mail_import(&key, &doc, now) {
            self.fail(format!("record_mail_import auf {}: {e}", self.devs[d].name));
        }
        self.stats.mail_imports += 1;
        true
    }

    /// Ändert eine geteilte Einstellung: einen Wert, oder eine Adresse kommt dazu bzw. geht. Wenige
    /// Schlüssel, damit Geräte offline dasselbe ändern.
    fn change_setting(&mut self, d: usize, action: usize, now: i64) -> bool {
        let address = format!("ich{}@example.org", self.rng.below(3));
        let hours = self.rng.range(1, 5);
        let store = &mut self.devs[d].store;
        let (key, result) = match action {
            21 => (
                "contextWindowHours".to_string(),
                store.set_shared_setting("contextWindowHours", &json!(hours), now),
            ),
            _ => (
                format!("calendar.myEmails:{address}"),
                store.set_my_email(&address, action == 22, now),
            ),
        };
        if let Err(e) = result {
            self.fail(format!("{key} auf {}: {e}", self.devs[d].name));
        }
        // Was das Gerät geschrieben hat, trägt seine Kennung; ohne Änderung steht es schon da.
        let written = self.conns[d].query_row(
            "SELECT hlc, origin_device, value FROM sync_settings WHERE key = ?1",
            [&key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        );
        let Ok(written) = written else {
            return false; // Entfernt, was es nie gab.
        };
        let best = self.settings.entry(key).or_insert_with(|| {
            self.stats.settings += 1;
            written.clone()
        });
        if written > *best {
            self.stats.settings += 1;
            *best = written;
        }
        true
    }

    fn live_docs(&self, d: usize) -> Vec<String> {
        self.devs[d]
            .store
            .list_all_documents()
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect()
    }

    fn trashed_docs(&self, d: usize) -> Vec<String> {
        self.devs[d]
            .store
            .list_trash()
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect()
    }

    fn live_people(&self, d: usize) -> Vec<String> {
        self.devs[d]
            .store
            .list_people(None, None)
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect()
    }

    fn trashed_people(&self, d: usize) -> Vec<String> {
        self.devs[d]
            .store
            .list_trashed_people()
            .unwrap()
            .into_iter()
            .map(|p| p.id)
            .collect()
    }

    /// Ändert die Blöcke eines zufälligen sichtbaren Dokuments mit `edit`; `false`, wenn es keines
    /// gibt oder `edit` nichts tun konnte.
    fn edit_blocks(&mut self, d: usize, edit: fn(&mut Run, &mut Vec<Block>) -> bool) -> bool {
        let docs = self.live_docs(d);
        let Some(id) = self.rng.pick(&docs).cloned() else {
            return false;
        };
        let mut blocks = self.devs[d].store.get_document(&id).unwrap().blocks;
        if !edit(self, &mut blocks) {
            return false;
        }
        let now = self.at(d);
        if let Err(e) = self.devs[d].store.save_document(&id, &blocks, now) {
            self.fail(format!("save_document {id} auf {}: {e}", self.devs[d].name));
        }
        // Auch neben anderen Köpfen gilt genau, was eingegeben wurde.
        let shown = self.devs[d].store.get_document(&id).unwrap().blocks;
        if shown != blocks {
            self.fail(format!(
                "save_document {id} auf {}: gesendet {blocks:?}, danach {shown:?}",
                self.devs[d].name
            ));
        }
        true
    }

    /// Bearbeitet ein Objekt mit offenem Konflikt, ohne ihn zu entscheiden; gibt es keinen, das älteste
    /// Dokument bzw. die älteste Person, damit auf allen Geräten dasselbe Objekt getroffen wird.
    fn edit_conflicted(&mut self, d: usize, now: i64) -> bool {
        let open: Vec<(String, String)> = self
            .winners(d)
            .into_iter()
            .map(|(kind, id, _, _)| (kind, id))
            .collect();
        let person = match self.rng.pick(&open) {
            Some((kind, _)) => kind == "person",
            None => self.rng.below(4) == 0,
        };
        let mut live = if person {
            self.live_people(d)
        } else {
            self.live_docs(d)
        };
        live.sort();
        let hot: Vec<String> = live
            .iter()
            .filter(|id| open.iter().any(|(_, o)| o == *id))
            .cloned()
            .collect();
        let Some(id) = self.rng.pick(&hot).or(live.first()).cloned() else {
            return false;
        };
        let w = if self.rapid && self.rng.coin() {
            self.rng.pick(&["", "Apfel", "Birke"]).unwrap().to_string()
        } else {
            self.word()
        };
        if self.rapid && !person && self.rng.below(5) == 0 {
            return self.remove_or_undo(d, &id, now);
        }
        let store = &mut self.devs[d].store;
        if person {
            let mut data = store.get_person(&id).unwrap().data;
            match self.rng.below(3) {
                0 => data.company = w,
                1 => data.note = w,
                // Leeren: oft zurück auf den gemeinsamen Stand.
                _ => data.note = String::new(),
            }
            let saved = store.update_person(&id, &data, now).unwrap();
            if saved.data != data {
                self.fail(format!("update_person {id}: {data:?}, danach {saved:?}"));
            }
            return true;
        }
        match self.rng.below(6) {
            0 => {
                let m = store.set_title(&id, &w, now).unwrap();
                assert_eq!(m.title, w, "Seed {}", self.seed);
            }
            1 => {
                let anchor = T0 + self.rng.range(-3, 3) * 86_400_000;
                let m = store.set_anchor(&id, anchor, TZ, now).unwrap();
                assert_eq!(m.anchor_at, anchor, "Seed {}", self.seed);
            }
            n => {
                let mut blocks = store.get_document(&id).unwrap().blocks;
                if blocks.is_empty() {
                    return false;
                }
                if n == 2 {
                    self.retype(&mut blocks[0]);
                } else {
                    self.write(&mut blocks[0], &w);
                }
                self.save_shown(d, &id, &blocks, now);
            }
        }
        true
    }

    /// Löscht den ersten Block oder macht das letzte Löschen auf diesem Gerät rückgängig, manchmal danach
    /// noch einmal beides (`toggling`). Oder schreibt einen Block neu, den ein anderes Gerät löschte: Hier
    /// stand er noch im Editor.
    fn remove_or_undo(&mut self, d: usize, id: &str, now: i64) -> bool {
        let mut blocks = self.devs[d].store.get_document(id).unwrap().blocks;
        let here: BTreeSet<String> = paths(&blocks)
            .iter()
            .map(|p| block_at(&mut blocks, p).id.clone())
            .collect();
        let missing = |(doc, b): &(String, Block)| doc == id && !here.contains(&b.id);
        let foreign: Vec<Block> = self
            .removed
            .iter()
            .filter(|(o, r)| **o != d && missing(r))
            .map(|(_, (_, b))| b.clone())
            .collect();
        let own = self.removed.get(&d).is_some_and(missing);
        if !own && self.rng.coin() {
            if let Some(mut b) = self.rng.pick(&foreign).cloned() {
                let text = self.word();
                self.write(&mut b, &text);
                blocks.insert(0, b);
                self.save_shown(d, id, &blocks, now);
                return true;
            }
        }
        if own {
            blocks.insert(0, self.removed.remove(&d).unwrap().1);
            if !self.toggling.contains_key(&d) && self.rng.coin() {
                self.toggling.insert(d, (id.to_string(), 2));
            }
        } else if blocks.is_empty() {
            return false;
        } else {
            let b = Block {
                children: vec![],
                ..blocks.remove(0)
            };
            self.removed.insert(d, (id.to_string(), b));
        }
        self.save_shown(d, id, &blocks, now);
        true
    }

    /// Speichert und prüft, dass danach genau das dasteht.
    fn save_shown(&mut self, d: usize, id: &str, blocks: &[Block], now: i64) {
        let store = &mut self.devs[d].store;
        store.save_document(id, blocks, now).unwrap();
        let shown = store.get_document(id).unwrap().blocks;
        assert_eq!(shown, blocks, "Seed {}", self.seed);
    }

    /// Merkt den jetzigen Stand eines Dokuments oder einer Person auf Gerät `d`, bevorzugt eines strittigen.
    fn open_editor(&mut self, d: usize) {
        let open: BTreeSet<String> = self.winners(d).into_iter().map(|w| w.1).collect();
        let (mut docs, mut people) = (self.live_docs(d), self.live_people(d));
        docs.sort();
        people.sort();
        let person = self.rng.below(4) == 0;
        let all = if person { &people } else { &docs };
        let hot = all.iter().find(|id| open.contains(*id));
        let Some(id) = hot.or(all.first()) else {
            return;
        };
        let s = &self.devs[d].store;
        let what = if person {
            What::Person(
                Box::new(s.get_person(id).unwrap()),
                s.person_heads(id).unwrap(),
            )
        } else {
            What::Note(Box::new(Editor::open(s, id)), s.get_meta(id).unwrap().title)
        };
        let list = self.editors.entry(d).or_default();
        self.windows += 1;
        let window = self.windows;
        list.push_back(Open {
            window,
            saved: false,
            what,
        });
        if list.len() > SNAPSHOTS {
            list.pop_front();
        }
    }

    /// Speichert aus einem der gemerkten Stände. Der Editor bleibt danach manchmal bei seinem Inhalt und
    /// speichert später mit den Marken aus `saved` weiter.
    fn save_stale(&mut self, d: usize, now: i64) -> bool {
        let n = self.editors.get(&d).map_or(0, VecDeque::len);
        if n == 0 {
            return false;
        }
        // Oft schreibt dasselbe Fenster weiter: Dann zählt, was die Marken aus `saved` nennen.
        let again = self.editors[&d].iter().rposition(|o| o.saved);
        let i = match again.filter(|_| self.rng.coin()) {
            Some(i) => i,
            None => self.rng.below(n),
        };
        let Open { window, what, .. } = self.editors.get_mut(&d).unwrap().remove(i).unwrap();
        // Oft dasselbe wie ein anderes Fenster zuvor: Dann lautet eine Fassung, die dieses kennt, schon wie die Eingabe.
        let w = match self.typed.get(&d) {
            Some(w) if self.rng.coin() => w.clone(),
            _ if self.rng.coin() => self.rng.pick(&["", "Apfel", "Birke"]).unwrap().to_string(),
            _ => self.word(),
        };
        self.typed.insert(d, w.clone());
        let anew = self.without_bases(d);
        let result = match what {
            What::Person(p, heads) => self.save_stale_person(d, window, *p, &heads, w, now),
            What::Note(e, title) if self.rng.below(4) == 0 => {
                self.save_stale_title(d, window, *e, &title, &w, now)
            }
            What::Note(e, title) => self.save_stale_note(d, window, *e, title, w, now),
        };
        self.stats.stale_anew += self.without_bases(d) - anew;
        self.stats.stale_saves += 1;
        match result {
            Ok(again) => {
                let again = again.map(|what| Open {
                    window,
                    saved: true,
                    what,
                });
                self.editors.get_mut(&d).unwrap().extend(again);
            }
            Err(Error::NotFound(_)) => return false,
            Err(e) => self.fail(format!("Speichern aus altem Stand: {e}")),
        }
        true
    }

    /// Bearbeitungen ohne Basen auf Gerät `d` (`Basis::plan` mit `anew`).
    fn without_bases(&self, d: usize) -> usize {
        let sql = "SELECT (SELECT count(*) FROM block_versions WHERE bases = '[]' AND op = 'update') \
             + (SELECT count(*) - count(DISTINCT person_id) FROM person_versions WHERE bases = '[]')";
        let n: i64 = self.conns[d].query_row(sql, [], |r| r.get(0)).unwrap();
        n as usize
    }

    fn save_stale_person(
        &mut self,
        d: usize,
        window: u64,
        p: Person,
        heads: &str,
        w: String,
        now: i64,
    ) -> Result<Option<What>> {
        let mut data = p.data.clone();
        match self.rng.below(3) {
            0 => data.company = w,
            1 => data.note = w,
            _ => (data.company, data.job_title) = (w.clone(), w),
        }
        let fields = |p: &PersonData| -> BTreeMap<String, Value> {
            let v = serde_json::to_value(p).unwrap();
            v.as_object().unwrap().clone().into_iter().collect()
        };
        self.stale = vec![origin::Stale {
            object: ("person".into(), p.id.clone(), String::new()),
            window,
            known: seen(heads),
            typed_over: vec![],
            was: fields(&p.data),
            sent: Some(fields(&data)),
        }];
        let store = &mut self.devs[d].store;
        let (saved, heads) = store.update_person_from(&p.id, &data, &p.data, heads, now)?;
        assert_eq!(heads, store.person_heads(&p.id).unwrap());
        // Ohne Änderung bleibt sie im Papierkorb; dann ist das Formular zu.
        let open = saved.deleted_at.is_none();
        Ok(open.then(|| What::Person(Box::new(saved), heads)))
    }

    fn save_stale_title(
        &mut self,
        d: usize,
        window: u64,
        mut e: Editor,
        before: &str,
        title: &str,
        now: i64,
    ) -> Result<Option<What>> {
        // Manchmal unverändert: Dann liefert das Speichern einen inzwischen angekommenen fremden Titel.
        let same = self.rng.below(4) == 0;
        let title = if same { before } else { title };
        let fields = |t: &str| BTreeMap::from([("title".to_string(), json!(t))]);
        self.stale = vec![origin::Stale {
            object: ("document".into(), e.id.clone(), String::new()),
            window,
            known: seen(&e.meta),
            typed_over: vec![],
            was: fields(before),
            sent: Some(fields(title)),
        }];
        let store = &mut self.devs[d].store;
        let (saved, heads) = store.set_title_from(&e.id, title, before, &e.meta, now)?;
        assert_eq!(heads, store.document_heads(&e.id).unwrap().meta);
        // Titel und Marke gelten nur zusammen.
        e.meta = heads;
        let open = saved.deleted_at.is_none();
        Ok(open.then(|| What::Note(Box::new(e), saved.title)))
    }

    fn save_stale_note(
        &mut self,
        d: usize,
        window: u64,
        mut e: Editor,
        title: String,
        w: String,
        now: i64,
    ) -> Result<Option<What>> {
        // Weiter an einem Block, den dieses Fenster schon bearbeitet hat?
        let same = self.rng.coin();
        if self.rng.below(5) == 0 {
            // Ein entfernter Block kommt wieder, sonst geht einer.
            if let Some(b) = e.removed().first().cloned().filter(|_| self.rng.coin()) {
                e.blocks.insert(0, b);
            } else if !e.blocks.is_empty() {
                let mut touched = e.blocks.iter();
                let i = match touched.position(|b| same && e.typed_over(&b.id).count() > 0) {
                    Some(i) => i,
                    None => self.rng.below(e.blocks.len()),
                };
                e.blocks.remove(i);
            }
        }
        for _ in 0..self.rng.range(1, 2) {
            let what = self.rng.below(6);
            let mut all = paths(&e.blocks);
            let mut touched = all.clone();
            touched.retain(|p| {
                let id = block_at(&mut e.blocks, p).id.clone();
                e.typed_over(&id).count() > 0
            });
            if same && !touched.is_empty() {
                all = touched;
            }
            let Some(p) = self.rng.pick(&all).cloned() else {
                e.blocks.push(self.new_block());
                continue;
            };
            match what {
                0 => {
                    let b = remove_at(&mut e.blocks, &p);
                    let at = self.rng.below(e.blocks.len() + 1);
                    e.blocks.insert(at, b);
                }
                1 => {
                    let b = self.new_block();
                    e.blocks.insert(self.rng.below(e.blocks.len() + 1), b);
                }
                2 | 3 => {
                    self.retype(block_at(&mut e.blocks, &p));
                }
                _ => self.write(block_at(&mut e.blocks, &p), &w),
            }
        }
        let base = e.base();
        let sent = editor::flat(&e.blocks);
        let all = base.edited.iter().chain(&base.removed);
        self.stale = all
            .map(|b| origin::Stale {
                object: ("block".into(), e.id.clone(), b.id.clone()),
                window,
                known: e.seen.get(&b.id).map(|h| seen(h)).unwrap_or_default(),
                typed_over: e.typed_over(&b.id).map(origin::block_fields).collect(),
                was: b
                    .before
                    .as_ref()
                    .map(origin::block_fields)
                    .unwrap_or_default(),
                sent: sent.iter().find(|s| s.id == b.id).map(origin::block_fields),
            })
            .collect();
        let store = &mut self.devs[d].store;
        let nothing = base.edited.is_empty() && base.removed.is_empty() && base.structure.is_none();
        if nothing && store.get_meta(&e.id)?.deleted_at.is_some() {
            // Ohne Bearbeitung kommt eine Notiz nicht aus dem Papierkorb zurück.
            assert!(e.save(store, now).is_err(), "Seed {}", self.seed);
            return Ok(None);
        }
        let r = e.save(store, now)?;
        // `merged` und Anzeige: Weicht nichts ab, steht genau das Gesendete da.
        let shown = store.get_document(&e.id).unwrap().blocks;
        let heads = store.document_heads(&e.id).unwrap();
        let expected = r.merged.as_ref().map_or(&e.blocks, |m| &m.blocks);
        assert_eq!(&shown, expected, "Seed {}", self.seed);
        if let Some(m) = r.merged {
            assert_eq!(m.heads, heads, "Seed {}", self.seed);
            self.stats.stale_merged += 1;
            if self.rng.coin() {
                e.adopt(m);
            }
        }
        Ok(Some(What::Note(Box::new(e), title)))
    }

    /// Setzt „rückgängig, wiederholt, rückgängig“ auf Gerät `d` fort, falls es dabei ist.
    fn toggle_again(&mut self, d: usize, now: i64) -> bool {
        let Some((id, left)) = self.toggling.remove(&d) else {
            return false;
        };
        if !self.live_docs(d).contains(&id) {
            return false;
        }
        if left > 1 {
            self.toggling.insert(d, (id.clone(), left - 1));
        }
        self.remove_or_undo(d, &id, now)
    }

    /// Gewinner je Konflikt auf Gerät `d`. Schreibt `d` neben anderen Köpfen, wechselt er oder der
    /// Konflikt endet.
    fn winners(&self, d: usize) -> BTreeSet<(String, String, String, String)> {
        self.devs[d]
            .store
            .sync_conflicts()
            .unwrap()
            .into_iter()
            .map(|c| (c.object_kind, c.object_id, c.target, c.winner_uid))
            .collect()
    }

    /// Ein zufälliger Bearbeitungsschritt auf Gerät `d` (kein Transport).
    fn act(&mut self, d: usize) {
        loop {
            if self.try_act(d) {
                return;
            }
        }
    }

    fn try_act(&mut self, d: usize) -> bool {
        let now = self.at(d);
        if self.toggle_again(d, now) {
            self.action = TOGGLE;
            return true;
        }
        if self.rapid && self.rng.below(4) == 0 {
            self.action = STALE;
            return self.save_stale(d, now);
        }
        if self.focus && self.rng.coin() {
            self.action = EDIT_CONFLICTED;
            return self.edit_conflicted(d, now);
        }
        let action = if self.choices && self.rng.below(3) == 0 {
            17
        } else if self.absences && self.rng.coin() {
            *self.rng.pick(&[2, 11, 11, 12, 12, 18]).unwrap()
        } else {
            self.rng.below(if self.sets { 24 } else { 19 })
        };
        self.action = action;
        match action {
            19 => self.remind(d, now),
            20 => self.import_mail(d, now),
            21..=23 => self.change_setting(d, action, now),
            // Notiz mit 1–3 Absätzen bzw. Aufgaben.
            0 | 1 => {
                let id = self.devs[d]
                    .store
                    .create_document(now, TZ, None)
                    .unwrap()
                    .id;
                let n = self.rng.range(1, 3);
                let blocks: Vec<Block> = (0..n).map(|_| self.new_block()).collect();
                self.devs[d].store.save_document(&id, &blocks, now).unwrap();
                true
            }
            // Text eines Blocks ändern.
            2 | 3 => self.edit_blocks(d, |run, blocks| {
                let all = paths(blocks);
                let Some(p) = run.rng.pick(&all).cloned() else {
                    return false;
                };
                let text = run.word();
                run.write(block_at(blocks, &p), &text);
                true
            }),
            // Aufgabe abhaken bzw. zurücknehmen.
            4 => {
                let docs = self.live_docs(d);
                let Some(id) = self.rng.pick(&docs).cloned() else {
                    return false;
                };
                let blocks = self.devs[d].store.get_document(&id).unwrap().blocks;
                let mut tasks = Vec::new();
                for p in paths(&blocks) {
                    let mut list = &blocks;
                    let (last, parent) = p.split_last().unwrap();
                    for &i in parent {
                        list = &list[i].children;
                    }
                    let blk = &list[*last];
                    if blk.kind == TASK_TYPE {
                        tasks.push((blk.id.clone(), blocks::is_checked(&blk.props)));
                    }
                }
                let Some((bid, checked)) = self.rng.pick(&tasks).cloned() else {
                    return false;
                };
                self.devs[d]
                    .store
                    .set_task_checked(&id, &bid, !checked, now)
                    .unwrap();
                true
            }
            // Block einfügen, oben oder als Kind.
            5 | 6 => self.edit_blocks(d, |run, blocks| {
                let all = paths(blocks);
                let parent: Vec<usize> = if run.rng.coin() {
                    run.rng.pick(&all).cloned().unwrap_or_default()
                } else {
                    vec![]
                };
                let b = run.new_block();
                let list = list_at(blocks, &parent);
                let at = run.rng.below(list.len() + 1);
                list.insert(at, b);
                true
            }),
            // Block löschen (samt Kindern).
            7 => self.edit_blocks(d, |run, blocks| {
                let all = paths(blocks);
                let Some(p) = run.rng.pick(&all).cloned() else {
                    return false;
                };
                remove_at(blocks, &p);
                true
            }),
            // Block verschieben.
            8 => self.edit_blocks(d, |run, blocks| {
                let all = paths(blocks);
                let Some(p) = run.rng.pick(&all).cloned() else {
                    return false;
                };
                let b = remove_at(blocks, &p);
                let rest = paths(blocks);
                let parent: Vec<usize> = if run.rng.coin() {
                    run.rng.pick(&rest).cloned().unwrap_or_default()
                } else {
                    vec![]
                };
                let list = list_at(blocks, &parent);
                let at = run.rng.below(list.len() + 1);
                list.insert(at, b);
                true
            }),
            // Titel.
            9 => {
                let docs = self.live_docs(d);
                let Some(id) = self.rng.pick(&docs).cloned() else {
                    return false;
                };
                let title = self.word();
                self.devs[d].store.set_title(&id, &title, now).unwrap();
                true
            }
            // Zeitpunkt.
            10 => {
                let docs = self.live_docs(d);
                let Some(id) = self.rng.pick(&docs).cloned() else {
                    return false;
                };
                let anchor = T0 + self.rng.range(-30, 30) * 86_400_000;
                self.devs[d].store.set_anchor(&id, anchor, TZ, now).unwrap();
                true
            }
            // Papierkorb bzw. zurückholen.
            11 => {
                if self.rng.coin() {
                    let docs = self.live_docs(d);
                    let Some(id) = self.rng.pick(&docs).cloned() else {
                        return false;
                    };
                    self.devs[d].store.trash(&id, now).unwrap();
                } else {
                    let docs = self.trashed_docs(d);
                    let Some(id) = self.rng.pick(&docs).cloned() else {
                        return false;
                    };
                    self.devs[d].store.restore(&id, now).unwrap();
                }
                true
            }
            // Endgültig löschen, nur aus dem Papierkorb.
            12 => {
                let docs = self.trashed_docs(d);
                let Some(id) = self.rng.pick(&docs).cloned() else {
                    return false;
                };
                self.purge(d, SyncObject::Document(id), now);
                true
            }
            // Leeres Dokument anlegen bzw. später verwerfen.
            13 => {
                if self.devs[d].empties.is_empty() || self.rng.coin() {
                    let id = self.devs[d]
                        .store
                        .create_document(now, TZ, None)
                        .unwrap()
                        .id;
                    self.devs[d].empties.push(id);
                } else {
                    let i = self.rng.below(self.devs[d].empties.len());
                    let id = self.devs[d].empties.remove(i);
                    // Inzwischen gefüllt, im Papierkorb oder gelöscht: bleibt bzw. fehlt einfach.
                    if self.devs[d].store.get_meta(&id).is_ok() {
                        self.devs[d].store.discard_if_empty(&id).unwrap();
                    }
                }
                true
            }
            // Person anlegen.
            14 => {
                let data = PersonData {
                    first_name: self.word(),
                    last_name: self.word(),
                    ..PersonData::default()
                };
                self.devs[d].store.create_person(&data, now).unwrap();
                true
            }
            // Person ändern.
            15 => {
                let people = self.live_people(d);
                let Some(id) = self.rng.pick(&people).cloned() else {
                    return false;
                };
                let mut data = self.devs[d].store.get_person(&id).unwrap().data;
                let w = self.word();
                match self.rng.below(4) {
                    0 => data.first_name = w,
                    1 => data.company = w,
                    2 => data.job_title = w,
                    _ => data.note = w,
                }
                self.devs[d].store.update_person(&id, &data, now).unwrap();
                true
            }
            // Person: Papierkorb, zurück oder endgültig.
            16 => {
                match self.rng.below(3) {
                    0 => {
                        let people = self.live_people(d);
                        let Some(id) = self.rng.pick(&people).cloned() else {
                            return false;
                        };
                        self.devs[d].store.trash_person(&id, now).unwrap();
                    }
                    1 => {
                        let people = self.trashed_people(d);
                        let Some(id) = self.rng.pick(&people).cloned() else {
                            return false;
                        };
                        self.devs[d].store.restore_person(&id, now).unwrap();
                    }
                    _ => {
                        let people = self.trashed_people(d);
                        let Some(id) = self.rng.pick(&people).cloned() else {
                            return false;
                        };
                        self.purge(d, SyncObject::Person(id), now);
                    }
                }
                true
            }
            // Offenen Konflikt zufällig auflösen.
            17 => {
                let conflicts = self.devs[d].store.sync_conflicts().unwrap();
                let Some(c) = self.rng.pick(&conflicts).cloned() else {
                    return false;
                };
                let mut uids = vec![c.winner_uid.clone()];
                uids.extend(c.other_uids.iter().cloned());
                let pick = self.rng.pick(&uids).cloned().unwrap();
                let kept = (c.kind == "deleted" && pick == c.winner_uid)
                    .then(|| self.devs[d].store.get_document(&c.object_id).unwrap());
                if let Err(e) = self.devs[d].store.resolve_conflict(&c, &pick, now) {
                    self.fail(format!("resolve_conflict {c:?} mit {pick}: {e}"));
                }
                if let Some(before) = kept {
                    let after = self.devs[d].store.get_document(&c.object_id).unwrap();
                    if before.blocks != after.blocks {
                        self.fail(format!(
                            "„Behalten“ von {c:?} ändert {before:?} in {after:?}"
                        ));
                    }
                }
                self.stats.conflicts_resolved += 1;
                self.chosen = Some(c);
                true
            }
            // Offene Löschabfrage zufällig beantworten.
            _ => {
                let qs = self.devs[d].store.purge_questions().unwrap();
                let Some(q) = self.rng.pick(&qs).cloned() else {
                    return false;
                };
                let keep = self.rng.coin();
                if let Err(e) = self.devs[d].store.answer_purge_question(&q, keep, now) {
                    self.fail(format!("answer_purge_question {q:?}: {e}"));
                }
                self.stats.questions_answered += 1;
                true
            }
        }
    }

    /// Paket von `from` an `to` (mit `limit`), auf Wunsch über eine Datei.
    fn transport(&mut self, from: usize, to: usize, limit: usize) {
        let mut pkg = package_between(&self.devs[from].store, &self.devs[to].store, limit);
        if limit == usize::MAX {
            // Wie die Sitzung: Auch was der Absender endgültig gelöscht hat, gilt als geschickt.
            pkg.covers = self.devs[from].store.version_vector().unwrap();
        }
        self.deliver(pkg, to);
    }

    /// Auf Gerät `d` ist jede offene Eingabe, die es hat, zu sehen oder wählbar (`origin`).
    fn nothing_lost(&mut self, d: usize) {
        match self.history.check(&self.conns[d]) {
            Ok(n) => self.stats.coincidences = self.stats.coincidences.max(n),
            Err(e) => self.fail(format!("{}: {e}", self.devs[d].name)),
        }
        if self.types {
            if let Err(e) = editor::check_loadable(&self.devs[d].store) {
                self.fail(format!("{}: {e}", self.devs[d].name));
            }
        }
    }

    fn deliver(&mut self, pkg: ChangePackage, to: usize) {
        let pkg = if self.via_files {
            let path = pkg.write_to(&self.dir.0.join("pakete")).unwrap();
            let read = ChangePackage::read_from(&path).unwrap();
            assert_eq!(read, pkg, "Seed {}: Paketdatei weicht ab", self.seed);
            std::fs::remove_file(&path).unwrap();
            read
        } else {
            pkg
        };
        let now = self.at(to);
        if let Err(e) = self.devs[to].store.import_changes(&pkg, now) {
            self.fail(format!(
                "Import von {} nach {}: {e}",
                pkg.from_device, self.devs[to].name
            ));
        }
        self.stats.packages += 1;
        self.nothing_lost(to);
    }

    /// Merkt die eigenen Protokolleinträge von Gerät `d`.
    fn remember(&mut self, d: usize) {
        let name = self.devs[d].name.clone();
        // Wie `export_changes(&BTreeMap::new(), usize::MAX)`, nur ohne die schon gemerkten
        // Einträge: fremde Geräte ganz gedeckt, das eigene bis `seen`. (Ersetzte und frei-
        // gegebene Versionen bekommen ein neues `seq`, fehlen also nicht.)
        let mut known = self.devs[d].store.version_vector().unwrap();
        known.insert(name.clone(), self.devs[d].seen);
        let pkg = self.devs[d]
            .store
            .export_changes(&known, usize::MAX)
            .unwrap();
        if let Some(&seq) = pkg.covers.get(&name) {
            self.devs[d].seen = seq;
        }
        let mut entries = pkg.entries;
        // Einstellungen haben kein Ziel, das man löschen kann; sie prüft `check` (g).
        entries.retain(|e| e.origin_device == name && e.kind != ChangeKind::Setting);
        for e in &entries {
            let known = self.memory.get(&e.uid).map(|m| m.seq);
            if known.is_some_and(|s| s >= e.seq) {
                continue;
            }
            let target = target_of(e);
            if self.trace {
                let r = &e.record;
                eprintln!(
                    "    {}/{} {:?} {} rev {} hlc {} -> {:?} op={} type={} block={} title={} del={} bases={} \
                     dec={} known={} props={} text={}",
                    name,
                    e.seq,
                    e.kind,
                    e.uid,
                    e.rev,
                    e.hlc,
                    target,
                    r.get("op").unwrap_or(&Value::Null),
                    r.get("type").unwrap_or(&Value::Null),
                    r.get("block_id").unwrap_or(&Value::Null),
                    r.get("title").unwrap_or(&Value::Null),
                    r.get("deleted_at").unwrap_or(&Value::Null),
                    r.get("bases").unwrap_or(&Value::Null),
                    r.get("decision").unwrap_or(&Value::Null),
                    r.get("known").unwrap_or(&Value::Null),
                    r.get("props").unwrap_or(&Value::Null),
                    r.get("content").unwrap_or(&Value::Null),
                );
            }
            self.memory.insert(
                e.uid.clone(),
                Remembered {
                    origin: name.clone(),
                    seq: e.seq,
                    target,
                },
            );
        }
    }

    /// Versionen des Ziels auf Gerät `d`: `uid` → (Ursprung, `seq`).
    fn versions(&self, d: usize, target: &SyncObject) -> BTreeMap<String, (String, i64)> {
        self.devs[d]
            .store
            .export_objects(std::slice::from_ref(target))
            .unwrap()
            .entries
            .into_iter()
            .filter(|e| e.kind != ChangeKind::Deletion)
            .map(|e| (e.uid, (e.origin_device, e.seq)))
            .collect()
    }

    /// Gerät `d` löscht das Ziel ausdrücklich endgültig. Der Grabstein darf keine Version decken, die
    /// ein anderes Gerät noch hat, `d` aber fehlt (sie würde dort ohne Frage gelöscht), außer sie
    /// stammt von `d` selbst oder eine Löschung, die `d` schon kannte, deckt sie.
    fn purge(&mut self, d: usize, target: SyncObject, now: i64) {
        let mut own = self.versions(d, &target);
        let vector = self.devs[d].store.version_vector().unwrap();
        let mut unseen: Vec<(String, String, i64)> = Vec::new();
        let mut elsewhere: BTreeSet<String> = BTreeSet::new();
        for o in (0..self.devs.len()).filter(|o| *o != d) {
            for (uid, (origin, seq)) in self.versions(o, &target) {
                let deleted = self.devs[d]
                    .store
                    .deletion_covers(&target, &origin, seq)
                    .unwrap();
                elsewhere.insert(uid.clone());
                if own.contains_key(&uid) || deleted {
                    continue;
                }
                // Eigene Bearbeitungen hatte jedes Gerät, auch wenn sie ihm gerade fehlen.
                if origin == self.devs[d].name {
                    own.insert(uid, (origin, seq));
                } else {
                    unseen.push((uid, origin, seq));
                }
            }
        }
        for uid in own.into_keys() {
            let last = !elsewhere.contains(&uid);
            *self.erased.entry(uid).or_default() |= last;
        }
        let store = &mut self.devs[d].store;
        match &target {
            SyncObject::Document(id) => store.purge(id, now).unwrap(),
            SyncObject::Person(id) => store.purge_person(id, now).unwrap(),
        }
        self.stats.purges += 1;
        for (uid, origin, seq) in unseen {
            if self.devs[d]
                .store
                .deletion_covers(&target, &origin, seq)
                .unwrap()
            {
                self.fail(format!(
                    "{} löscht {target:?} und deckt {uid} ({origin}/{seq}), ohne es je gehabt zu haben",
                    self.devs[d].name
                ));
            }
        }
        let cautious = vector.iter().any(|(origin, &seq)| {
            !self.devs[d]
                .store
                .deletion_covers(&target, origin, seq)
                .unwrap()
        });
        // Eine gehaltene leere Notiz bekommt keinen Grabstein.
        let tombstone = self.devs[d].store.version_vector().unwrap() != vector;
        self.stats.cautious_purges += usize::from(cautious && tombstone);
    }

    /// `to` fragt `from` wie die Sitzung, sobald beide denselben Stand haben: jedes Ziel einzeln,
    /// danach gilt `from` nach einer möglichen Lücke als gefragt.
    fn ask(&mut self, from: usize, to: usize) {
        let name = self.devs[from].name.clone();
        let requests = self.devs[to].store.objects_to_request(&name).unwrap();
        let now = self.at(to);
        for r in requests {
            self.stats.requests += 1;
            let pkg = self.devs[from]
                .store
                .export_objects(std::slice::from_ref(&r.object))
                .unwrap();
            let report = match self.devs[to].store.import_repair(&pkg, now) {
                Ok(report) => report,
                Err(e) => self.fail(format!("Antwort von {name}: {e}")),
            };
            self.nothing_lost(to);
            if let Some(gap) = r.gap.filter(|_| report.ahead == 0) {
                self.devs[to]
                    .store
                    .mark_asked(&r.object, &gap, &name)
                    .unwrap();
            }
        }
    }

    /// Eine Sitzung unter den verbundenen Paaren: erst der Paketstrom, dann die Wünsche. Was danach
    /// noch gewünscht ist, konnte keine verbundene Gegenstelle liefern.
    fn session(&mut self, pairs: &[(usize, usize)]) {
        for &(from, to) in pairs {
            self.transport(from, to, usize::MAX);
        }
        for &(from, to) in pairs {
            // Steht zwischen beiden noch etwas aus, fragt die Sitzung nicht.
            let (a, b) = (&self.devs[from].store, &self.devs[to].store);
            if a.version_vector().unwrap() == b.version_vector().unwrap() {
                self.ask(from, to);
            }
        }
        let connected: BTreeSet<usize> = pairs.iter().map(|p| p.1).collect();
        for d in connected {
            let left = self.devs[d].store.wanted_objects().unwrap();
            self.devs[d].store.mark_unservable(&left).unwrap();
        }
    }

    fn step(&mut self) {
        self.tick();
        let n = self.devs.len();
        if self.absences && self.links.below(8) == 0 {
            let a = self.links.below(n);
            let b = (a + 1 + self.links.below(n - 1)) % n;
            if self.trace {
                eprintln!("t={} Sitzung dev-{a} dev-{b}", self.now - T0);
            }
            self.session(&[(a, b), (b, a)]);
            return;
        }
        let d = self.rng.below(n);
        // Etwa jeder vierte Schritt ist ein Paket.
        if self.rng.below(4) == 0 {
            let mut to = self.rng.below(n - 1);
            if to >= d {
                to += 1;
            }
            let limit = self.rng.range(1, 50) as usize;
            if self.trace {
                eprintln!(
                    "t={} Paket dev-{d} -> dev-{to} limit {limit}",
                    self.now - T0
                );
            }
            self.transport(d, to, limit);
        } else {
            let before = self.winners(d);
            let known = origin::before(&self.conns[d]);
            self.chosen = None;
            self.stale.clear();
            if self.rapid {
                self.open_editor(d);
            }
            self.act(d);
            let choice = self.chosen.take();
            let stale = std::mem::take(&mut self.stale);
            if self.trace && self.action == STALE {
                for s in &stale {
                    eprintln!(
                        "    alt {:?}: {:?} -> {:?} ({:?})",
                        s.object, s.was, s.sent, s.known
                    );
                }
            }
            let c = &self.conns[d];
            if let Err(e) = self.history.record(c, &known, choice.as_ref(), &stale) {
                self.fail(e);
            }
            self.nothing_lost(d);
            // 2–10: Blöcke und Metadaten, 15: Person (nicht Wählen, Löschen und Papierkorb).
            if matches!(self.action, 2..=6 | 8..=10 | 15 | EDIT_CONFLICTED) {
                let after = self.winners(d);
                self.stats.edits_beside_conflict += before.difference(&after).count();
            }
            if self.trace {
                eprintln!("t={} dev-{d} Aktion {}", self.now - T0, self.action);
            }
            self.remember(d);
        }
    }

    fn roots(&self) -> Vec<String> {
        self.devs
            .iter()
            .map(|d| d.store.sync_digest().unwrap().root)
            .collect()
    }

    /// Abgleichen bis zur Ruhe: keine offene Frage, nichts mehr zu erfragen, Wurzeln über eine ganze
    /// Runde unverändert. In der ersten Runde ist nur ein Teil der Paare verbunden.
    fn settle(&mut self) {
        let n = self.devs.len();
        let mut prev: Option<Vec<String>> = None;
        for round in 0..MAX_ROUNDS {
            self.stats.rounds += 1;
            self.tick();
            let mut pairs = Vec::new();
            for from in 0..n {
                for to in from + 1..n {
                    if round > 0 || self.links.coin() {
                        pairs.extend([(from, to), (to, from)]);
                    }
                }
            }
            self.session(&pairs);
            let mut asked = false;
            for d in 0..n {
                let qs = self.devs[d].store.purge_questions().unwrap();
                for q in &qs {
                    asked = true;
                    let keep = self.rng.coin();
                    let now = self.at(d);
                    if let Err(e) = self.devs[d].store.answer_purge_question(q, keep, now) {
                        self.fail(format!("answer_purge_question {q:?}: {e}"));
                    }
                    self.stats.questions_answered += 1;
                }
                if !qs.is_empty() {
                    self.remember(d);
                }
            }
            let state = self.roots();
            let open = self.devs.iter().any(|d| d.store.requests_open().unwrap());
            if round > 0 && !asked && !open && prev.as_ref() == Some(&state) {
                return;
            }
            prev = Some(state);
        }
        self.fail(format!("keine Ruhe nach {MAX_ROUNDS} Runden"));
    }

    fn check(&mut self) {
        // (a) gleiche Prüfwerte.
        let roots = self.roots();
        if roots.iter().any(|r| *r != roots[0]) {
            let base = self.devs[0].store.object_digests(None).unwrap();
            let mut msg = String::new();
            for d in &self.devs[1..] {
                let other = d.store.object_digests(None).unwrap();
                let keys: BTreeSet<&String> = base.keys().chain(other.keys()).collect();
                let diff: Vec<&&String> = keys
                    .iter()
                    .filter(|k| base.get(**k) != other.get(**k))
                    .collect();
                msg += &format!("\n  dev-0 gegen {}: {diff:?}", d.name);
            }
            self.fail(format!("Prüfwerte weichen ab:{msg}"));
        }
        // (b) Protokoll in Ordnung.
        for d in &self.devs {
            let v = d.store.sync_invariant_violations().unwrap();
            if !v.is_empty() {
                self.fail(format!("Invarianten auf {}: {v:?}", d.name));
            }
        }
        // (c) gleiche Konflikte.
        let c0 = self.devs[0].store.sync_conflicts().unwrap();
        for d in &self.devs[1..] {
            let c = d.store.sync_conflicts().unwrap();
            if c != c0 {
                self.fail(format!(
                    "Konflikte auf {} weichen ab: {c:?} gegen {c0:?}",
                    d.name
                ));
            }
        }
        // (d) keine verlorene Version.
        let conns: Vec<rusqlite::Connection> = self
            .devs
            .iter()
            .map(|d| rusqlite::Connection::open(&d.path).unwrap())
            .collect();
        let present: Vec<BTreeSet<String>> = conns
            .iter()
            .map(|c| {
                c.prepare("SELECT uid FROM sync_changes")
                    .unwrap()
                    .query_map([], |r| r.get::<_, String>(0))
                    .unwrap()
                    .collect::<rusqlite::Result<_>>()
                    .unwrap()
            })
            .collect();
        let mut r9 = BTreeSet::new();
        let mut keep_lifted = BTreeSet::new();
        for (uid, m) in &self.memory {
            let held = present.iter().filter(|p| p.contains(uid)).count();
            if held == present.len() {
                continue;
            }
            // Ein Gerät, das sie hatte, hat das Ziel ausdrücklich endgültig gelöscht: Entweder stand sie
            // nur noch dort (der Grabstein deckt sie nicht immer, siehe `tombstone_known`), oder ein
            // Löschdatensatz deckt sie auf allen Geräten.
            let excused = |last: &bool| {
                *last
                    || conns
                        .iter()
                        .all(|c| covered_by(c, m, "decision IS NOT 'keep'"))
            };
            if held == 0 && self.erased.get(uid).is_some_and(excused) {
                continue;
            }
            // Regel R11: Eine Version, die auf keinem Gerät mehr steht und die kein löschendes Gerät
            // hatte, ist nur dann zu Recht weg, wenn auf jedem Gerät eine Antwort „löschen“ auf eine
            // Löschabfrage ihres Ziels sie deckt. Ein Grabstein allein genügt nicht: Er behauptet
            // nichts, was sein Gerät nie sah. Ein späteres, gewinnendes „behalten“ holt nur zurück,
            // was noch existiert.
            if held == 0 && conns.iter().all(|c| covered_by(c, m, "decision = 'purge'")) {
                // Nur für die Statistik: Ist die Löschung noch gültig, oder wurde sie aufgehoben
                // – durch R9 (Antworten „behalten“ und „löschen“ auf dieselbe Löschung) oder
                // durch ein schlichtes „behalten“?
                let still_deleted = self.devs.iter().all(|d| {
                    d.store
                        .deletion_covers(&m.target, &m.origin, m.seq)
                        .unwrap()
                });
                if !still_deleted {
                    if conns.iter().all(|c| r9_pattern(c, &m.target)) {
                        r9.insert(m.target.clone());
                    } else {
                        keep_lifted.insert(m.target.clone());
                    }
                }
                continue;
            }
            self.fail(format!(
                "Version {uid} ({}/{}, Ziel {:?}) fehlt auf {} von {} Geräten",
                m.origin,
                m.seq,
                m.target,
                present.len() - held,
                present.len()
            ));
        }
        // (e) Keine Eingabe still verloren.
        self.nothing_lost(0);
        // (f) Mengen: gleiche sichtbare Zeilen.
        if self.sets {
            let visible = |c: &rusqlite::Connection| -> Vec<String> {
                c.prepare(
                    "SELECT 'rem:' || document_id || ':' || block_id || ':' || due_at || '=' || uid \
                     FROM reminders_sent UNION ALL \
                     SELECT 'mail:' || message_key || '=' || document_id || '/' || uid FROM mail_imports \
                     ORDER BY 1",
                )
                .unwrap()
                .query_map([], |r| r.get::<_, String>(0))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap()
            };
            let v0 = visible(&conns[0]);
            let duplicates: i64 = conns[0]
                .query_row(
                    "SELECT COUNT(*) FROM (SELECT key FROM sync_set_records \
                     GROUP BY key HAVING COUNT(*) > 1)",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            self.stats.set_duplicates += duplicates as usize;
            for (c, d) in conns.iter().zip(&self.devs).skip(1) {
                let v = visible(c);
                if v != v0 {
                    self.fail(format!(
                        "Mengen auf {} weichen ab: {v:?} gegen {v0:?}",
                        d.name
                    ));
                }
            }
        }
        // (g) Einstellungen: Überall gilt je Schlüssel die größte je geschriebene Fassung.
        for (c, d) in conns.iter().zip(&self.devs) {
            let rows: BTreeMap<String, (i64, String, String)> = c
                .prepare("SELECT key, hlc, origin_device, value FROM sync_settings")
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            if rows != self.settings {
                self.fail(format!(
                    "Einstellungen auf {}: {rows:?}, erwartet {:?}",
                    d.name, self.settings
                ));
            }
        }
        self.stats.r9_cases += r9.len();
        self.stats.keep_lifted += keep_lifted.len();
        self.stats.remembered += self.memory.len();
    }
}

/// Deckt ein Löschdatensatz des Ziels, auf den `which` zutrifft, die Version?
fn covered_by(c: &rusqlite::Connection, m: &Remembered, which: &str) -> bool {
    let (kind, id) = match &m.target {
        SyncObject::Document(id) => ("document", id),
        SyncObject::Person(id) => ("person", id),
    };
    c.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM sync_deletions, json_each(known) j \
             WHERE target_kind = ?1 AND target_id = ?2 AND {which} \
             AND j.key = ?3 AND j.value >= ?4)"
        ),
        rusqlite::params![kind, id, m.origin, m.seq],
        |r| r.get::<_, bool>(0),
    )
    .unwrap()
}

/// Hat das Ziel zwei Antworten mit verschiedener Entscheidung auf dieselbe Löschung?
fn r9_pattern(c: &rusqlite::Connection, target: &SyncObject) -> bool {
    let (kind, id) = match target {
        SyncObject::Document(id) => ("document", id),
        SyncObject::Person(id) => ("person", id),
    };
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_deletions \
         WHERE target_kind = ?1 AND target_id = ?2 AND parent_uid IS NOT NULL \
         GROUP BY parent_uid HAVING COUNT(DISTINCT decision) = 2)",
        rusqlite::params![kind, id],
        |r| r.get::<_, bool>(0),
    )
    .unwrap()
}

pub fn run_seed(seed: u64, devices: usize, via_files: bool, mode: Mode) -> Stats {
    let mut run = Run::new(seed, devices, via_files, mode);
    for _ in 0..STEPS {
        run.step();
    }
    run.settle();
    run.check();
    run.stats.seeds = 1;
    std::mem::take(&mut run.stats)
}

/// Seeds eines Tests: `base + 0..n`, verschoben um `WEILE_SYNC_OFFSET`. `WEILE_SYNC_SEED` wählt genau einen
/// (vollständigen) Seed, wie ihn die Fehlermeldung nennt; er läuft nur im Test, zu dessen Seed-Raum er gehört.
/// `WEILE_SYNC_PART=k/n` nimmt nur jeden n-ten davon: n aufeinanderfolgende `k` ergeben zusammen alle (CI auf Windows und macOS).
fn seeds(base: u64, default: u64) -> Vec<u64> {
    if let Some(one) = std::env::var("WEILE_SYNC_SEED")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
    {
        return if one / SEED_SPACE == base / SEED_SPACE {
            vec![one]
        } else {
            vec![]
        };
    }
    let n = std::env::var("WEILE_SYNC_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default);
    let offset = std::env::var("WEILE_SYNC_OFFSET")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let all = base + offset..base + offset + n;
    match std::env::var("WEILE_SYNC_PART") {
        Ok(part) if !part.is_empty() => {
            let (k, of) = part
                .split_once('/')
                .and_then(|(k, of)| Some((k.parse::<u64>().ok()?, of.parse::<u64>().ok()?)))
                .filter(|(_, of)| *of > 0)
                .expect("WEILE_SYNC_PART: k/n");
            all.filter(|seed| seed % of == k % of).collect()
        }
        _ => all.collect(),
    }
}

/// Läuft alle Seeds durch, sammelt die gescheiterten und meldet sie am Ende gemeinsam.
pub fn property(name: &str, devices: usize, default_seeds: u64, mode: Mode) -> Stats {
    let start = Instant::now();
    let mut total = Stats::default();
    let mut failed = Vec::new();
    // Eigene Seed-Räume je Geräteanzahl, mit Mengen und mit Konflikten getrennt.
    let space = devices as u64
        + match mode {
            Mode::Plain => 0,
            Mode::Sets => 10,
            Mode::Conflicts => 20,
            Mode::Absences => 30,
            Mode::Rapid => 40,
            Mode::Choices => 50,
            Mode::Types => 60,
        };
    for seed in seeds(SEED_SPACE * space, default_seeds) {
        match catch_unwind(AssertUnwindSafe(|| run_seed(seed, devices, false, mode))) {
            Ok(s) => {
                total.seeds += s.seeds;
                total.rounds += s.rounds;
                total.packages += s.packages;
                total.conflicts_resolved += s.conflicts_resolved;
                total.edits_beside_conflict += s.edits_beside_conflict;
                total.stale_saves += s.stale_saves;
                total.stale_merged += s.stale_merged;
                total.stale_anew += s.stale_anew;
                total.questions_answered += s.questions_answered;
                total.purges += s.purges;
                total.requests += s.requests;
                total.cautious_purges += s.cautious_purges;
                total.remembered += s.remembered;
                total.coincidences += s.coincidences;
                total.r9_cases += s.r9_cases;
                total.keep_lifted += s.keep_lifted;
                total.reminders += s.reminders;
                total.mail_imports += s.mail_imports;
                total.settings += s.settings;
                total.set_duplicates += s.set_duplicates;
            }
            Err(_) => failed.push(seed),
        }
    }
    println!(
        "{name}: {} Seeds in {:.1?}, {} Runden, {} Pakete, {} Konflikte aufgelöst, \
         {} Bearbeitungen neben anderen Köpfen, \
         {} aus altem Stand gespeichert ({} mit Fremdem, {} neu angesetzt), \
         {} Löschabfragen beantwortet, {} endgültig gelöscht, {} Versionen gemerkt, \
         {} R9-Fälle, {} aufgehobene Löschungen, {} Erinnerungen, {} Mail-Importe, {} Einstellungen, {} doppelte Mengenschlüssel, \
         {} Anfragen, {} vorsichtige Grabsteine, {} gleiche Werte unabhängig eingegeben",
        total.seeds,
        start.elapsed(),
        total.rounds,
        total.packages,
        total.conflicts_resolved,
        total.edits_beside_conflict,
        total.stale_saves,
        total.stale_merged,
        total.stale_anew,
        total.questions_answered,
        total.purges,
        total.remembered,
        total.r9_cases,
        total.keep_lifted,
        total.reminders,
        total.mail_imports,
        total.settings,
        total.set_duplicates,
        total.requests,
        total.cautious_purges,
        total.coincidences
    );
    assert!(failed.is_empty(), "{name}: gescheiterte Seeds {failed:?}");
    // Hingenommen, aber selten (gemessen etwa 1 in 700 Seeds): Häuft es sich, verdeckt die Ausnahme einen Fehler.
    assert!(
        total.coincidences <= 1 + total.seeds / 100,
        "{name}: {} gleiche Werte unabhängig eingegeben",
        total.coincidences
    );
    total
}
