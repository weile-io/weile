//! Backups der Datenbank (ARCHITECTURE.md 6.11, F21).
//!
//! - Sichern mit `VACUUM INTO`: konsistenter Schnappschuss auch der laufenden Datenbank, ohne die
//!   WAL-Datei getrennt mitkopieren zu müssen. Jede Sicherung wird danach mit
//!   `PRAGMA integrity_check` geprüft; eine fehlerhafte wird gelöscht und gemeldet. Bis dahin heißt sie
//!   `….db.tmp` und steht in keiner Liste: Wird Weile mitten darin beendet, bleibt nur diese Datei liegen
//!   und wird später aufgeräumt.
//! - Dateiname `weile-JJJJ-MM-TT_hhmmssZ-<anlass>-<dev8>.db` (UTC), damit die Liste ohne Datenbank
//!   auskommt und sich nach Namen sortieren lässt. `<dev8>` sind die letzten 8 Hex-Zeichen der
//!   Gerätekennung ohne Bindestriche (bei UUID v7 der Zufallsteil, der Anfang ist ein Zeitstempel); so überschreiben sich zwei Geräte im selben Ordner nicht und
//!   räumen einander nichts weg (siehe [`prune_library`]). Ältere Namen ohne Kürzel bleiben lesbar.
//! - Aufbewahrung: je Tag, Woche und Monat der jüngste Stand (7/4/12). Sicherungen vor einer
//!   Migration, vor einer Wiederherstellung und von Hand bleiben zusätzlich 30 Tage.
//! - Wiederherstellen über die Backup-API von SQLite in die laufende Verbindung; vorher wird der
//!   aktuelle Stand selbst gesichert.

use crate::tr;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::sync::device;
use crate::{Error, Result};

/// Einstellung mit dem gewählten Zielordner (fehlt sie, gilt der Standardordner).
pub const DIR_SETTING: &str = "backupDir";

const DAY: i64 = 86_400_000;
const PREFIX: &str = "weile-";
const KEEP_DAYS: usize = 7;
const KEEP_WEEKS: usize = 4;
const KEEP_MONTHS: usize = 12;
/// Älter ist keine Sicherung, die bei regelmäßigem Sichern noch aufbewahrt wird (12 Monate).
pub(crate) const LONGEST_KEEP_MS: i64 = 366 * DAY;
/// So lange bleiben Sicherungen vor Migration/Wiederherstellung und von Hand mindestens erhalten.
const KEEP_SPECIAL_MS: i64 = 30 * DAY;

/// Anlass einer Sicherung; steht im Dateinamen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "BackupReason"))]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Daily,
    BeforeMigration,
    BeforeRestore,
    Manual,
    BeforeMove,
    /// Vor dem Beitritt zu einem Verbund (die bisherige Bibliothek wird ersetzt).
    BeforeSync,
}

impl Reason {
    fn slug(self) -> &'static str {
        match self {
            Reason::Daily => "taeglich",
            Reason::BeforeMigration => "vor-migration",
            Reason::BeforeRestore => "vor-wiederherstellung",
            Reason::Manual => "manuell",
            Reason::BeforeMove => "vor-umzug",
            Reason::BeforeSync => "vor-sync",
        }
    }

    const ALL: [Reason; 6] = [
        Reason::Daily,
        Reason::BeforeMigration,
        Reason::BeforeRestore,
        Reason::Manual,
        Reason::BeforeMove,
        Reason::BeforeSync,
    ];
}

/// Eine vorhandene Sicherung.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub file_name: String,
    /// Zeitpunkt der Sicherung (ms UTC, auf die Sekunde genau).
    pub created_at: i64,
    pub size: u64,
    pub reason: Reason,
}

/// Kürzel der Gerätekennung für Dateinamen: bei einer UUID die letzten 8 Hex-Zeichen ohne
/// Bindestriche (klein); bei UUID v7 ist das der Zufallsteil, der Anfang wäre ein Zeitstempel und
/// für gleichzeitig angelegte Geräte gleich. Andere Kennungen (nur in Tests) werden als Hex ihrer
/// Bytes auf 8 Zeichen gebracht, damit der Name immer lesbar bleibt. Leer für ein Gerät ohne
/// Kennung (Name ohne Kürzel).
pub fn device_tag(device_id: &str) -> String {
    let plain: String = device_id
        .chars()
        .filter(|c| *c != '-')
        .collect::<String>()
        .to_ascii_lowercase();
    if plain.len() >= 8 && plain.chars().all(|c| c.is_ascii_hexdigit()) {
        return plain[plain.len() - 8..].to_string();
    }
    let hex: String = device_id.bytes().map(|b| format!("{b:02x}")).collect();
    match hex.len() {
        0 => hex,
        n if n >= 8 => hex[n - 8..].to_string(),
        n => format!("{}{hex}", "0".repeat(8 - n)),
    }
}

/// Sichert die Datenbank von `conn` nach `dir` und prüft die Kopie. `device` ist die
/// Gerätekennung (leer: Name ohne Kürzel).
pub fn create(
    conn: &Connection,
    dir: &Path,
    reason: Reason,
    now: i64,
    device: &str,
) -> Result<BackupInfo> {
    std::fs::create_dir_all(dir)?;
    remove_stale_tmp(dir);
    let tag = device_tag(device);
    let dev = if tag.is_empty() {
        String::new()
    } else {
        format!("-{tag}")
    };
    let base = format!("{PREFIX}{}Z-{}{dev}", stamp(now), reason.slug());
    let mut path = dir.join(format!("{base}.db"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}-{n}.db"));
        n += 1;
    }
    place(&path, |tmp| {
        let target = tmp.to_str().ok_or_else(|| {
            Error::Invalid(tr!(
                "Pfad ist kein gültiges UTF-8: {}",
                "Path is not valid UTF-8: {}",
                path.display()
            ))
        })?;
        conn.execute("VACUUM INTO ?1", [target])?;
        Ok(())
    })?;
    info(&path).ok_or_else(|| {
        Error::Invalid(tr!(
            "Backup nicht lesbar: {}",
            "Backup not readable: {}",
            path.display()
        ))
    })
}

/// Lässt `write` die Sicherung `path` unter einem Namen schreiben, den [`list`] nicht kennt, und benennt sie erst um, wenn
/// sie geprüft ist.
pub(crate) fn place(path: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    via_tmp(path, |tmp| {
        write(tmp)?;
        verify(tmp)?;
        // Sonst steht nach einem Stromausfall womöglich der Name da, aber nicht der Inhalt. Nicht jeder Ordner kann das.
        let _ = std::fs::File::options()
            .write(true)
            .open(tmp)
            .and_then(|f| f.sync_all());
        Ok(())
    })
}

/// Schreibt `path` über `<path>.tmp`. Scheitert etwas, bleibt davon nichts liegen, auch kein Journal von SQLite.
pub(crate) fn via_tmp(path: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let with = |end: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(end);
        PathBuf::from(name)
    };
    let tmp = with(".tmp");
    let done = write(&tmp).and_then(|()| Ok(patiently(|| std::fs::rename(&tmp, path))?));
    if done.is_err() {
        for rest in [tmp, with(".tmp-journal")] {
            let _ = std::fs::remove_file(rest);
        }
    }
    done
}

/// Unter Windows hält ein Virenscanner oder Cloud-Dienst eine neue Datei gern kurz fest, und das Umbenennen scheitert.
fn patiently(mut attempt: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    for _ in 0..5 {
        if attempt().is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    attempt()
}

/// So alt muss eine liegengebliebene Teildatei sein, bevor sie gelöscht wird: Eine jüngere schreibt
/// vielleicht gerade ein anderer Rechner in denselben Ordner.
const STALE_TMP: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Ist `path` eine alte, liegengebliebene Teildatei?
pub(crate) fn is_stale_tmp(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age >= STALE_TMP)
}

/// Entfernt alte Reste abgebrochener Sicherungen (`weile-….db.tmp`, auch mit dem Journal von SQLite). Fremde Dateien
/// bleiben, Fehler werden übergangen.
pub(crate) fn remove_stale_tmp(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with(PREFIX)
            && (name.ends_with(".db.tmp") || name.ends_with(".db.tmp-journal"));
        if ours && is_stale_tmp(&e.path()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Prüft eine Sicherung: `integrity_check` muss „ok“ melden, und es muss eine Weile-Datenbank
/// sein. Gibt die Schema-Version zurück.
pub fn verify(path: &Path) -> Result<i64> {
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    let check: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(Error::Invalid(tr!(
            "Backup {} ist beschädigt: {check}",
            "Backup {} is damaged: {check}",
            path.display()
        )));
    }
    let has_documents: bool = c.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'documents'",
        [],
        |r| r.get(0),
    )?;
    if !has_documents {
        return Err(Error::Invalid(tr!(
            "{} ist keine Weile-Datenbank",
            "{} is not a Weile database",
            path.display()
        )));
    }
    Ok(c.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// Kennung der Bibliothek, aus der eine Sicherung stammt (Einstellung `libraryId`). `None`, wenn
/// die Datei fehlt, nicht lesbar ist oder (bei älteren Sicherungen) keine Kennung enthält.
pub fn library_id_of(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let c = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let raw: String = c
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [crate::LIBRARY_ID_SETTING],
            |r| r.get(0),
        )
        .ok()?;
    serde_json::from_str::<String>(&raw)
        .ok()
        .filter(|s| !s.is_empty())
}

/// Alle Sicherungen in `dir`, neueste zuerst. Fremde Dateien werden übergangen.
pub fn list(dir: &Path) -> Result<Vec<BackupInfo>> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(e.into()),
    };
    for entry in entries {
        if let Some(i) = info(&entry?.path()) {
            out.push(i);
        }
    }
    out.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then(b.file_name.cmp(&a.file_name))
    });
    Ok(out)
}

/// Ist eine tägliche Sicherung fällig (keine, oder die letzte älter als 24 h)?
pub fn due(dir: &Path, now: i64) -> Result<bool> {
    Ok(list(dir)?.first().is_none_or(|b| now - b.created_at >= DAY))
}

/// Pfad einer Sicherung aus ihrem Dateinamen. Nur Namen, die `list` liefert, sind erlaubt
/// (kein Pfad, keine fremden Dateien).
pub fn path_of(dir: &Path, file_name: &str) -> Result<PathBuf> {
    if file_name.contains(['/', '\\']) || parse_name(file_name).is_none() {
        return Err(Error::Invalid(tr!(
            "Kein Backup: {file_name}",
            "Not a backup: {file_name}"
        )));
    }
    let path = dir.join(file_name);
    if !path.is_file() {
        return Err(Error::NotFound(format!("Backup {file_name}")));
    }
    Ok(path)
}

/// Löscht Sicherungen außerhalb der Aufbewahrung; gibt die gelöschten Dateinamen zurück.
pub fn prune(dir: &Path, now: i64) -> Result<Vec<String>> {
    prune_matching(dir, now, |_| true)
}

/// Kürzel des Geräts im Dateinamen (`None` bei Namen ohne Kürzel).
pub fn device_of(file_name: &str) -> Option<String> {
    parse_full(file_name).and_then(|p| p.2)
}

/// Kürzel in Dateinamen, soweit bekannt ist, zu wem sie gehören ([`crate::Store::backup_tags`]). Alle
/// übrigen sind verwaist: Wird eine Bibliothek abwechselnd auf zwei Rechnern benutzt, bekommt sie bei
/// jedem Wechsel eine neue Gerätekennung, und jeder kennt nur seine letzten.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tags {
    /// Dieses Gerät, auch unter früheren Kennungen. Leer, wenn seine Kennung gerade nicht bekannt ist.
    pub own: Vec<String>,
    /// Gekoppelte Geräte; sie räumen ihre Sicherungen selbst auf.
    pub peers: Vec<String>,
}

impl Tags {
    /// Von `list` (neueste zuerst) je gekoppeltem Gerät die neueste Sicherung.
    pub(crate) fn newest_of_peers(&self, list: &[BackupInfo]) -> HashSet<String> {
        newest_per_tag(list, |tag| self.peers.iter().any(|p| p == tag))
    }
}

/// Von `list` (neueste zuerst) je Kürzel, für das `wanted` zutrifft, die neueste Sicherung.
fn newest_per_tag(list: &[BackupInfo], wanted: impl Fn(&str) -> bool) -> HashSet<String> {
    let mut seen = HashSet::new();
    let newest = list
        .iter()
        .filter(|b| device_of(&b.file_name).is_some_and(|tag| wanted(&tag) && seen.insert(tag)));
    newest.map(|b| b.file_name.clone()).collect()
}

/// Räumt den Ordner der Bibliothek `library` nach der Aufbewahrung auf, über alle Kürzel zusammen:
/// Sicherungen dieses Geräts, ohne Kürzel und verwaiste. Unangetastet bleiben die der gekoppelten
/// Geräte (sie räumen selbst auf; Weile kann denselben Ordner auf mehreren Geräten benutzen), solange
/// sie jünger als 12 Monate sind oder die neueste ihres Geräts, und verwaiste einer anderen
/// Bibliothek. Von einem verwaisten Kürzel bleibt eine Woche lang auch die neueste: Vielleicht gehört
/// es doch einem Gerät, das dieses nur noch nicht kennt.
pub(crate) fn prune_library(
    dir: &Path,
    now: i64,
    library: Option<&str>,
    tags: &Tags,
) -> Result<Vec<String>> {
    let own = |b: &BackupInfo| device_of(&b.file_name).is_none_or(|t| tags.own.contains(&t));
    let this = |b: &BackupInfo| {
        library.is_some() && library_id_of(&dir.join(&b.file_name)).as_deref() == library
    };
    let peer = |b: &BackupInfo| device_of(&b.file_name).is_some_and(|t| tags.peers.contains(&t));
    let all = list(dir)?;
    let newest = tags.newest_of_peers(&all);
    let mut removed = Vec::new();
    for b in all.iter().filter(|b| peer(b) && !own(b)) {
        if now - b.created_at > LONGEST_KEEP_MS && !newest.contains(&b.file_name) && this(b) {
            std::fs::remove_file(dir.join(&b.file_name))?;
            removed.push(b.file_name.clone());
        }
    }
    let recent = newest_per_tag(&all, |tag| !tags.own.iter().any(|t| t == tag));
    let spared = |b: &BackupInfo| {
        now - b.created_at < KEEP_DAYS as i64 * DAY && recent.contains(&b.file_name)
    };
    let ours: Vec<_> = all
        .into_iter()
        .filter(|b| own(b) || (!peer(b) && this(b)))
        .collect();
    let keep = keep_set(&ours, now);
    for b in ours {
        if !keep.contains(&b.file_name) && !spared(&b) {
            std::fs::remove_file(dir.join(&b.file_name))?;
            removed.push(b.file_name);
        }
    }
    Ok(removed)
}

/// Wie [`prune`], aber nur für die Sicherungen, für die `ours` zutrifft. Alle anderen bleiben
/// unangetastet und zählen auch nicht für die Aufbewahrung (z. B. Sicherungen einer anderen
/// Bibliothek im selben zweiten Sicherungsort).
pub fn prune_matching(
    dir: &Path,
    now: i64,
    ours: impl Fn(&BackupInfo) -> bool,
) -> Result<Vec<String>> {
    let all: Vec<_> = list(dir)?.into_iter().filter(|b| ours(b)).collect();
    let keep = keep_set(&all, now);
    let mut removed = Vec::new();
    for b in all.into_iter().filter(|b| !keep.contains(&b.file_name)) {
        std::fs::remove_file(dir.join(&b.file_name))?;
        removed.push(b.file_name);
    }
    Ok(removed)
}

/// Welche Sicherungen bleiben (Liste neueste zuerst).
fn keep_set(all: &[BackupInfo], now: i64) -> HashSet<String> {
    let (mut days, mut weeks, mut months) = (HashSet::new(), HashSet::new(), HashSet::new());
    let mut keep = HashSet::new();
    for b in all {
        let day = b.created_at.div_euclid(DAY);
        // Tag 0 (1.1.1970) war ein Donnerstag: +3 lässt Wochen am Montag beginnen.
        let week = (day + 3).div_euclid(7);
        let (y, m, _) = civil_from_days(day);
        let month = y * 12 + m;
        let mut k = false;
        if !days.contains(&day) && days.len() < KEEP_DAYS {
            days.insert(day);
            k = true;
        }
        if !weeks.contains(&week) && weeks.len() < KEEP_WEEKS {
            weeks.insert(week);
            k = true;
        }
        if !months.contains(&month) && months.len() < KEEP_MONTHS {
            months.insert(month);
            k = true;
        }
        if b.reason != Reason::Daily && now - b.created_at < KEEP_SPECIAL_MS {
            k = true;
        }
        if k {
            keep.insert(b.file_name.clone());
        }
    }
    keep
}

fn info(path: &Path) -> Option<BackupInfo> {
    let file_name = path.file_name()?.to_str()?.to_string();
    let (created_at, reason) = parse_name(&file_name)?;
    let size = std::fs::metadata(path).ok().filter(|m| m.is_file())?.len();
    Some(BackupInfo {
        file_name,
        created_at,
        size,
        reason,
    })
}

/// `weile-2026-12-13_120501Z-taeglich(-<dev8>)(-2).db` → (Zeitpunkt, Anlass).
fn parse_name(name: &str) -> Option<(i64, Reason)> {
    parse_full(name).map(|(at, reason, _)| (at, reason))
}

/// Wie [`parse_name`], dazu das Gerätekürzel (8 Hex-Zeichen), falls der Name eines trägt.
fn parse_full(name: &str) -> Option<(i64, Reason, Option<String>)> {
    let rest = name.strip_prefix(PREFIX)?.strip_suffix(".db")?;
    let (st, tail) = rest.split_once("Z-")?;
    let at = parse_stamp(st)?;
    // Der Anlass enthält selbst Bindestriche („vor-migration“): erst ihn abtrennen, dann
    // Kürzel und Zähler.
    for reason in Reason::ALL {
        let Some(after) = tail.strip_prefix(reason.slug()) else {
            continue;
        };
        if after.is_empty() {
            return Some((at, reason, None));
        }
        let mut parts = after.strip_prefix('-')?.split('-').peekable();
        let tag = parts
            .next_if(|p| p.len() == 8 && p.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')))
            .map(str::to_string);
        // Danach höchstens ein Zähler für gleiche Sekunde und Anlass.
        let counter_ok = match (parts.next(), parts.next()) {
            (None, _) => true,
            (Some(n), None) => !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()),
            _ => false,
        };
        if counter_ok {
            return Some((at, reason, tag));
        }
    }
    None
}

/// `2026-12-13_120501` (UTC, ohne „Z“).
pub(crate) fn stamp(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}_{:02}{:02}{:02}",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

fn parse_stamp(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 17 || b[4] != b'-' || b[7] != b'-' || b[10] != b'_' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(13..15)?, num(15..17)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    Some((days_from_civil(y, m, d) * 86_400 + hh * 3600 + mm * 60 + ss) * 1000)
}

// Kalenderrechnung nach Howard Hinnant („chrono-Compatible Low-Level Date Algorithms“).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

// ---------------------------------------------------------------------- Store

impl crate::Store {
    /// Öffnet die Datenbank wie [`crate::Store::open`], sichert aber vor einer Schema-Migration
    /// (schlägt das fehl, wird nicht migriert) und zieht danach die tägliche Sicherung, wenn sie
    /// fällig ist. Fehler der täglichen Sicherung brechen das Öffnen nicht ab; sie stehen in der
    /// zurückgegebenen Liste.
    pub fn open_with_backups(
        path: &Path,
        default_dir: &Path,
        now: i64,
    ) -> Result<(Self, Vec<String>)> {
        Self::open_with_backups_as(path, default_dir, now, None)
    }

    /// Wie [`Self::open_with_backups`], aber gleich für das Gerät aus `config_dir`: Auch die
    /// Sicherungen beim Öffnen tragen sein Kürzel.
    pub(crate) fn open_with_backups_as(
        path: &Path,
        default_dir: &Path,
        now: i64,
        config_dir: Option<&Path>,
    ) -> Result<(Self, Vec<String>)> {
        let mut conn = crate::db::open_unmigrated(path)?;
        let device = match config_dir {
            Some(dir) => device::Choice::new(dir, &conn)?.map(|choice| (dir, choice)),
            None => None,
        };
        let device_id = device.as_ref().map_or("", |(_, choice)| &choice.id);
        let version = crate::db::schema_version(&conn)?;
        if version > 0 && version < crate::db::SCHEMA_VERSION {
            let dir = configured_dir(&conn, default_dir);
            create(&conn, &dir, Reason::BeforeMigration, now, device_id).map_err(|e| {
                Error::Invalid(tr!(
                    "Vor dem Aktualisieren der Datenbank ließ sich kein Backup anlegen, deshalb wurde nichts geändert. {e}", "No backup could be made before updating the database, so nothing was changed. {e}"
                ))
            })?;
        }
        crate::db::migrate(&mut conn)?;
        let mut store = Self::from_connection(conn)?;
        if let Some((dir, choice)) = device {
            choice.apply(dir, &mut store)?;
        }
        store.ensure_library_id()?;
        let mut warnings = Vec::new();
        if let Err(e) = store.daily_backup(default_dir, now) {
            warnings.push(tr!(
                "Tägliches Backup fehlgeschlagen: {e}",
                "Daily backup failed: {e}"
            ));
        }
        Ok((store, warnings))
    }

    /// Frühere Kennungen dieses Geräts ([`device::known_ids`]) setzen.
    pub fn with_former_devices(mut self, ids: Vec<String>) -> Self {
        self.former_devices = ids;
        self
    }

    /// Kürzel aller Sicherungen dieses Geräts: das der aktuellen Kennung und die der früheren.
    /// Leer ohne Gerät.
    pub fn device_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = std::iter::once(self.device_id())
            .chain(self.former_devices.iter().map(String::as_str))
            .map(device_tag)
            .filter(|t| !t.is_empty())
            .collect();
        tags.sort();
        tags.dedup();
        tags
    }

    /// Zu wem die Kürzel in den Namen der Sicherungen gehören.
    pub fn backup_tags(&self) -> Result<Tags> {
        let peers = self.sync_peers()?;
        let mut tags = Tags {
            own: self.device_tags(),
            peers: peers.iter().map(|p| device_tag(&p.device_id)).collect(),
        };
        tags.peers.retain(|t| !tags.own.contains(t));
        Ok(tags)
    }

    fn prune_backups(&self, dir: &Path, now: i64) -> Result<Vec<String>> {
        prune_library(
            dir,
            now,
            self.library_id()?.as_deref(),
            &self.backup_tags()?,
        )
    }

    /// Zielordner der Sicherungen: der gewählte, sonst `default_dir`.
    pub fn backup_dir(&self, default_dir: &Path) -> PathBuf {
        configured_dir(&self.conn, default_dir)
    }

    /// Sichert jetzt und räumt danach nach der Aufbewahrungsregel auf.
    pub fn backup_now(&self, default_dir: &Path, reason: Reason, now: i64) -> Result<BackupInfo> {
        let dir = self.backup_dir(default_dir);
        // Anhänge zuerst: Sie ändern sich nie und werden nur ergänzt, nie neu kopiert.
        self.mirror_attachments(&dir)?;
        let info = create(&self.conn, &dir, reason, now, self.device_id())?;
        self.prune_backups(&dir, now)?;
        Ok(info)
    }

    /// Kopiert Anhänge, die im Backup-Ordner noch fehlen, nach `<dir>/attachments/`.
    fn mirror_attachments(&self, dir: &Path) -> Result<usize> {
        let mut copied = 0;
        for (rel, src) in self.attachment_files()? {
            let dst = dir.join("attachments").join(&rel);
            if dst.is_file() || !src.is_file() {
                continue;
            }
            std::fs::create_dir_all(dst.parent().expect("Unterordner"))?;
            let tmp = dst.with_extension("tmp");
            std::fs::copy(&src, &tmp)?;
            std::fs::rename(&tmp, &dst)?;
            copied += 1;
        }
        Ok(copied)
    }

    /// Nach dem Wiederherstellen: fehlende Anhänge aus dem Backup-Ordner zurückholen.
    fn restore_attachments(&self, dir: &Path) -> Result<()> {
        for (rel, dst) in self.attachment_files()? {
            let src = dir.join("attachments").join(&rel);
            if dst.is_file() || !src.is_file() {
                continue;
            }
            std::fs::create_dir_all(dst.parent().expect("Unterordner"))?;
            std::fs::copy(&src, &dst)?;
        }
        Ok(())
    }

    /// Tägliche Sicherung, wenn die letzte älter als 24 h ist (sonst `None`).
    pub fn daily_backup(&self, default_dir: &Path, now: i64) -> Result<Option<BackupInfo>> {
        if !due(&self.backup_dir(default_dir), now)? {
            return Ok(None);
        }
        self.backup_now(default_dir, Reason::Daily, now).map(Some)
    }

    /// Spielt eine Sicherung in die laufende Datenbank zurück. Vorher wird der aktuelle Stand
    /// gesichert; ein älteres Schema wird danach migriert.
    ///
    /// Danach ist das Gerät nicht mehr im Verbund und hat eine **neue Gerätekennung**
    /// (Entscheidung R23): Sie kommt unmittelbar vor dem Ersetzen in die `device.json` in
    /// `config_dir`, zusammen mit dem Höchststand der bisherigen, und der Store arbeitet sofort
    /// damit. Scheitert etwas, bevor die Bibliothek ersetzt ist, behält sie Kennung und
    /// Gegenstellen. Andere Geräte kennen vom Protokoll dieses Geräts
    /// womöglich mehr als die Sicherung; unter der alten Kennung stießen neue Einträge auf schon
    /// vergebene `seq` und kämen nie an. Was nach der Sicherung unter der alten Kennung entstand,
    /// kommt beim erneuten Koppeln als fremder Eintrag zurück. Das gilt auch, wenn der Store
    /// gerade ohne Gerät läuft, weil `device.json` beim Start nicht zu lesen war: Lässt sie sich
    /// weder lesen noch ersetzen, wird nicht zurückgespielt. Ohne Gerät bleibt es nur, wenn es die
    /// Datei nicht gibt und sie sich nicht anlegen lässt. Liefert die Gerätekennung, mit der der
    /// Store jetzt arbeitet.
    pub fn restore_backup(
        &mut self,
        default_dir: &Path,
        config_dir: &Path,
        file_name: &str,
        now: i64,
    ) -> Result<String> {
        let dir = self.backup_dir(default_dir);
        let src = path_of(&dir, file_name)?;
        let version = verify(&src)?;
        if version > crate::db::SCHEMA_VERSION {
            return Err(Error::Invalid(tr!(
                "Das Backup stammt aus einer neueren Version von Weile",
                "The backup comes from a newer version of Weile"
            )));
        }
        self.mirror_attachments(&dir)?;
        create(
            &self.conn,
            &dir,
            Reason::BeforeRestore,
            now,
            self.device_id(),
        )?;
        // Ältere Sicherungen tragen noch keine Kennung; die Bibliothek behält dann ihre. Die
        // Sicherungsorte gelten wie heute eingestellt, nicht wie zur Zeit der Sicherung: Sonst
        // schaltete das Zurückspielen den zweiten Sicherungsort still ab.
        let id = self.ensure_library_id()?;
        let kept: Vec<_> = [DIR_SETTING, crate::second::DIR_SETTING]
            .into_iter()
            .map(|k| Ok((k, self.get_setting(k)?)))
            .collect::<Result<_>>()?;
        // Neue Gerätekennung (R23) erst jetzt, wenn alles Übrige vorbereitet ist, aber vor dem
        // Ersetzen: Nie darf die zurückgespielte Bibliothek mit der alten Kennung laufen, deren
        // `seq`-Werte andere Geräte schon kennen. Umgekehrt soll die alte Bibliothek ihre
        // Kennung behalten: Mit einer neuen wiesen ihre Gegenstellen sie ab. Scheitert das
        // Speichern, ist nichts geändert; scheitert das Ersetzen (SQLite nimmt es dann ganz
        // zurück), steht in der Bibliothek weiter die alte Kennung. Die zurückgespielte nennt bis
        // `begin` ebenfalls eine frühere: Stürzt es dort ab, liegt sie hinter deren Höchststand
        // und bekommt beim Öffnen wieder eine neue.
        let restored = library_id_of(&src).unwrap_or_else(|| id.clone());
        let new = device::new_id();
        let assigned = device::assign_new(config_dir, self, &restored, &new).map_err(|e| {
            Error::Invalid(tr!(
                "Die neue Gerätekennung ließ sich nicht speichern, die Sicherung wurde nicht zurückgespielt: {e}",
                "The new device ID could not be saved, the backup was not restored: {e}"
            ))
        })?;
        let replaced = self.conn.restore(
            rusqlite::MAIN_DB,
            &src,
            None::<fn(rusqlite::backup::Progress)>,
        );
        if let Err(e) = replaced {
            if let Err(e) = device::record(config_dir, self) {
                eprintln!("weile: Stand der Gerätekennung nicht gespeichert: {e}");
            }
            return Err(e.into());
        }
        self.renew_generation();
        // Sofort und ohne Fehlerweg; `refresh_after_restore` lädt danach die Uhr dazu.
        if assigned {
            self.stamper.rename(&new);
            self.former_devices = device::known_ids(config_dir, &restored);
        }
        // Der zurückgespielte Stand kennt Gegenstellen, die es nicht mehr gibt (oder nie gab).
        device::begin(&self.conn, if assigned { &new } else { "" })?;
        crate::db::migrate(&mut self.conn)?;
        if self.library_id()?.is_none() {
            self.set_setting(crate::LIBRARY_ID_SETTING, &serde_json::Value::String(id))?;
        }
        for (key, value) in kept {
            let value = value.unwrap_or_else(|| serde_json::Value::String(String::new()));
            self.set_setting(key, &value)?;
        }
        self.refresh_after_restore()?;
        self.restore_attachments(&dir)?;
        self.prune_backups(&dir, now)?;
        Ok(self.device_id().to_string())
    }
}

/// Gewählter Zielordner aus den Einstellungen (JSON-String), sonst `default_dir`. Liest direkt aus
/// der Tabelle, weil das auch vor den Migrationen gehen muss (`settings` gibt es seit Version 1).
fn configured_dir(conn: &Connection, default_dir: &Path) -> PathBuf {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        [DIR_SETTING],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|v| serde_json::from_str::<String>(&v).ok())
    .filter(|s| !s.trim().is_empty())
    .map(PathBuf::from)
    .unwrap_or_else(|| default_dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_765_627_501_000; // 2025-12-13 12:05:01 UTC

    #[test]
    fn stamp_round_trip() {
        assert_eq!(stamp(T), "2025-12-13_120501");
        assert_eq!(parse_stamp("2025-12-13_120501"), Some(T));
        assert_eq!(stamp(0), "1970-01-01_000000");
        assert_eq!(parse_stamp("2024-02-29_235959"), Some(1_709_251_199_000));
        assert_eq!(parse_stamp("2025-13-01_000000"), None);
        assert_eq!(parse_stamp("2025-12-13 120501"), None);
    }

    #[test]
    fn names_are_parsed_strictly() {
        assert_eq!(
            parse_name("weile-2025-12-13_120501Z-taeglich.db"),
            Some((T, Reason::Daily))
        );
        assert_eq!(
            parse_name("weile-2025-12-13_120501Z-vor-migration-2.db"),
            Some((T, Reason::BeforeMigration))
        );
        assert_eq!(parse_name("weile-2025-12-13_120501Z-sonstwas.db"), None);
        assert_eq!(parse_name("weile.db"), None);
        assert_eq!(parse_name("weile-2025-12-13_120501Z-taeglich.db-wal"), None);
    }

    fn b(at: i64, reason: Reason) -> BackupInfo {
        BackupInfo {
            file_name: format!("{PREFIX}{}Z-{}.db", stamp(at), reason.slug()),
            created_at: at,
            size: 1,
            reason,
        }
    }

    #[test]
    fn retention_keeps_7_days_4_weeks_12_months() {
        // Zwei Jahre lang jeden Tag eine Sicherung, neueste zuerst.
        let all: Vec<_> = (0..730).map(|i| b(T - i * DAY, Reason::Daily)).collect();
        let keep = keep_set(&all, T);
        let kept: Vec<_> = all.iter().filter(|x| keep.contains(&x.file_name)).collect();
        // 7 Tage, dazu ältere Wochen- und Monatsstände; nie mehr als 7 + 4 + 12.
        assert!(kept.len() <= 23 && kept.len() >= 12, "{}", kept.len());
        assert!(kept[..7]
            .iter()
            .enumerate()
            .all(|(i, x)| x.created_at == T - i as i64 * DAY));
        let oldest = kept.last().unwrap().created_at;
        assert!(T - oldest > 300 * DAY && T - oldest < 400 * DAY);
    }

    #[test]
    fn special_backups_stay_30_days() {
        let all = vec![
            b(T, Reason::Daily),
            b(T - 1000, Reason::BeforeMigration),
            b(T - 2000, Reason::Manual),
        ];
        let keep = keep_set(&all, T);
        assert_eq!(keep.len(), 3);
        let keep = keep_set(&all, T + 31 * DAY);
        assert_eq!(keep.len(), 1); // nur noch der jüngste des Tages
    }

    #[test]
    fn prune_matching_ignores_others() {
        let dir = std::env::temp_dir().join(format!("weile-prune-matching-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut ours = HashSet::new();
        // Je 10 tägliche Sicherungen „unsere“ (12:05) und „fremde“ (12:06), im Abstand eines Tages.
        for i in 0..10 {
            let a = b(T - i * DAY, Reason::Daily);
            let f = b(T + 60_000 - i * DAY, Reason::Daily);
            std::fs::write(dir.join(&a.file_name), b"x").unwrap();
            std::fs::write(dir.join(&f.file_name), b"x").unwrap();
            ours.insert(a.file_name);
        }
        let now = T + 120_000;
        let removed = prune_matching(&dir, now, |b| ours.contains(&b.file_name)).unwrap();
        // 7 Tage + 1 weitere Woche/Monat bleiben von unseren; gelöscht wird nur aus unseren.
        assert!(!removed.is_empty());
        assert!(removed.iter().all(|f| ours.contains(f)));
        let left = list(&dir).unwrap();
        assert_eq!(
            left.iter().filter(|b| !ours.contains(&b.file_name)).count(),
            10
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renaming_is_tried_again_for_a_moment() {
        let mut left = 3;
        let mut attempt = || {
            left -= 1;
            match left {
                0 => Ok(()),
                _ => Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
            }
        };
        assert!(patiently(&mut attempt).is_ok());
        let mut tries = 0;
        let held = patiently(|| {
            tries += 1;
            Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
        });
        assert_eq!((held.is_err(), tries), (true, 6));
    }
}
