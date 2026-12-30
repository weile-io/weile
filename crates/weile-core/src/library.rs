//! Bibliotheksordner (ARCHITECTURE.md 6.11, F22): Datenbank, Anhänge und Backups liegen zusammen in
//! einem Ordner, den der Nutzer wählt.
//!
//! - Die Wahl steht in `location.json` im Konfigurationsordner der App, nicht in der Datenbank (die
//!   man ohne den Pfad nicht findet). Fehlt sie, gilt der bisherige Ordner.
//! - Verschieben kopiert die Datenbank mit `VACUUM INTO` (konsistent auch im laufenden Betrieb),
//!   prüft die Kopie und kopiert Anhänge und Backups dazu. Der alte Ordner bleibt liegen.
//! - Eine Sperrdatei (`weile.lock`) zeigt, auf welchem Rechner die Bibliothek offen ist.
//! - Sync-Ordner (Dropbox, iCloud Drive, OneDrive, Google Drive) werden erkannt, damit die App
//!   warnen kann: WAL verträgt es nicht, wenn Datenbank und `-wal` getrennt übertragen werden.

use crate::tr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::attachments::PART_DIR;
use crate::db::open_copy;
use crate::sync::device;
use crate::sync::digest::sha_hex;
use crate::{backup, Error, Result};

pub const DB_FILE: &str = "weile.db";
pub const LOCK_FILE: &str = "weile.lock";
pub const LOCATION_FILE: &str = "location.json";
const ATTACHMENTS: &str = "attachments";
const BACKUPS: &str = "backups";

/// Inhalt von `location.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Location {
    /// Gewählter Bibliotheksordner; `None` = Standardordner der App.
    pub dir: Option<String>,
    /// Ordner, aus dem die Bibliothek verschoben wurde (zum Löschen angeboten).
    pub previous: Option<String>,
}

pub fn load_location(config_dir: &Path) -> Location {
    std::fs::read_to_string(config_dir.join(LOCATION_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Schreibt `location.json` atomar (Temporärdatei, dann umbenennen).
pub fn save_location(config_dir: &Path, loc: &Location) -> Result<()> {
    std::fs::create_dir_all(config_dir)?;
    let tmp = config_dir.join(format!("{LOCATION_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(loc)?)?;
    std::fs::rename(&tmp, config_dir.join(LOCATION_FILE))?;
    Ok(())
}

/// Liegt in `dir` eine Bibliothek (Datenbankdatei vorhanden)?
pub fn has_library(dir: &Path) -> bool {
    dir.join(DB_FILE).is_file()
}

/// Prüft eine vorhandene Bibliothek gründlich (beim Wechseln): lesbar, unbeschädigt, eine Weile-Datenbank.
pub fn verify_library(dir: &Path) -> Result<()> {
    if !has_library(dir) {
        return Err(Error::Invalid(tr!(
            "In {} liegt keine Weile-Bibliothek",
            "There is no Weile library in {}",
            dir.display()
        )));
    }
    let version = backup::verify(&dir.join(DB_FILE))?;
    if version > crate::db::SCHEMA_VERSION {
        return Err(Error::Invalid(tr!(
            "Die Bibliothek stammt aus einer neueren Version von Weile",
            "The library comes from a newer version of Weile"
        )));
    }
    Ok(())
}

/// Ist der Ordner leer? Systemdateien wie `.DS_Store` zählen nicht.
pub fn is_empty_dir(dir: &Path) -> Result<bool> {
    let ignorable = |n: &str| matches!(n, ".DS_Store" | "Thumbs.db" | "desktop.ini" | ".localized");
    for entry in std::fs::read_dir(dir)? {
        let name = entry?.file_name();
        if !ignorable(&name.to_string_lossy()) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Erkennt bekannte Sync-Dienste am Pfad. Nur ein Hinweis: Eigene Ordnernamen erkennt das nicht.
pub fn sync_service(path: &Path) -> Option<String> {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    let has = |f: &dyn Fn(&str) -> bool| parts.iter().any(|p| f(p));
    if has(&|p| p == "mobile documents" || p.starts_with("icloud")) {
        Some("iCloud Drive".to_string())
    } else if has(&|p| p == "dropbox" || p.starts_with("dropbox-") || p.starts_with("dropbox (")) {
        Some("Dropbox".to_string())
    } else if has(&|p| p == "onedrive" || p.starts_with("onedrive-") || p.starts_with("onedrive -"))
    {
        Some("OneDrive".to_string())
    } else if has(&|p| {
        p == "google drive"
            || p == "googledrive"
            || p.starts_with("googledrive-")
            || p == "my drive"
            || p == "meine ablage"
    }) {
        Some("Google Drive".to_string())
    } else if has(&|p| p == "cloudstorage") {
        // macOS legt Datei-Anbieter unter ~/Library/CloudStorage/<Anbieter> ab.
        Some(tr!("einem Cloud-Speicher", "a cloud storage service"))
    } else {
        None
    }
}

/// Inhalt der Sperrdatei.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Lock {
    pub host: String,
    pub pid: u32,
    /// Seit wann geöffnet (ms UTC).
    pub since: i64,
}

pub fn read_lock(dir: &Path) -> Option<Lock> {
    std::fs::read_to_string(dir.join(LOCK_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

/// Sperre eines anderen Rechners, falls vorhanden. Eine Sperre dieses Rechners stammt von einem
/// früheren Lauf (es läuft nur eine Instanz) und zählt nicht.
pub fn foreign_lock(dir: &Path, host: &str) -> Option<Lock> {
    read_lock(dir).filter(|l| l.host != host)
}

pub fn write_lock(dir: &Path, host: &str, now: i64) -> Result<()> {
    let lock = Lock {
        host: host.to_string(),
        pid: std::process::id(),
        since: now,
    };
    std::fs::write(dir.join(LOCK_FILE), serde_json::to_vec(&lock)?)?;
    Ok(())
}

/// Entfernt die Sperre, wenn sie von diesem Rechner ist.
pub fn release_lock(dir: &Path, host: &str) {
    if read_lock(dir).is_some_and(|l| l.host == host) {
        let _ = std::fs::remove_file(dir.join(LOCK_FILE));
    }
}

/// Name dieses Rechners (für die Sperrdatei).
pub fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| {
            std::process::Command::new("hostname")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        })
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "unbekannter Rechner".into())
}

/// `13.12.2026, 12:45 UTC`
pub fn format_utc(ms: i64) -> String {
    let s = backup::stamp(ms); // 2026-12-13_124501
    format!(
        "{}.{}.{}, {}:{} UTC",
        &s[8..10],
        &s[5..7],
        &s[0..4],
        &s[11..13],
        &s[13..15]
    )
}

/// Kopiert einen Ordner rekursiv, ohne angefangene Dateien (`.tmp`, [`PART_DIR`]).
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    if !from.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if entry.file_name() == PART_DIR {
            continue;
        }
        if kind.is_dir() {
            copy_tree(&src, &dst)?;
        } else if kind.is_file() && !entry.file_name().to_string_lossy().ends_with(".tmp") {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

impl crate::Store {
    /// Kopiert die Bibliothek (Datenbank, Anhänge, Backups) aus `from_dir` in den leeren Ordner
    /// `to_dir` und prüft die Datenbank-Kopie. Bei einem Fehler wird die Teilkopie entfernt.
    pub fn copy_library(&self, from_dir: &Path, to_dir: &Path) -> Result<()> {
        std::fs::create_dir_all(to_dir)?;
        if !is_empty_dir(to_dir)? {
            return Err(Error::Invalid(tr!(
                "{} ist nicht leer. Bitte einen leeren Ordner wählen (oder dort eine vorhandene Bibliothek öffnen).", "{} is not empty. Please choose an empty folder (or open an existing library there).",
                to_dir.display()
            )));
        }
        let result = (|| {
            let db = to_dir.join(DB_FILE);
            let target = db.to_str().ok_or_else(|| {
                Error::Invalid(tr!(
                    "Pfad ist kein gültiges UTF-8: {}",
                    "Path is not valid UTF-8: {}",
                    db.display()
                ))
            })?;
            self.conn.execute("VACUUM INTO ?1", [target])?;
            backup::verify(&db)?;
            copy_tree(&from_dir.join(ATTACHMENTS), &to_dir.join(ATTACHMENTS))?;
            copy_tree(&from_dir.join(BACKUPS), &to_dir.join(BACKUPS))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = remove_library_files(to_dir);
        }
        result
    }
}

/// Ergebnis von [`create_from_backup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateReport {
    pub attachments_copied: usize,
    /// Neben der Sicherung lag kein Ordner `attachments/`: Anhänge fehlen in der neuen Bibliothek.
    pub attachments_missing: bool,
    /// Den Ordner gab es schon (für [`remove_created`]).
    pub dir_existed: bool,
}

/// Zählt die Dateien unter `dir` (rekursiv).
fn count_files(dir: &Path) -> Result<usize> {
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut n = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            n += count_files(&entry.path())?;
        } else {
            n += 1;
        }
    }
    Ok(n)
}

/// Legt aus einer Sicherung (z. B. aus dem zweiten Sicherungsort) eine neue Bibliothek im leeren
/// Ordner `target_dir` an: Sicherung prüfen, als `weile.db` ablegen, `attachments/` von neben der
/// Sicherung übernehmen. Bei einem Fehler wird die Teilkopie entfernt.
///
/// `reset_settings` nennt Einstellungen mit rechnerspezifischen Pfaden (Backup-, Export-Ordner …),
/// die in der neuen Bibliothek gelöscht werden: Sie stammen vom alten Rechner.
pub fn create_from_backup(
    backup_file: &Path,
    target_dir: &Path,
    reset_settings: &[&str],
) -> Result<CreateReport> {
    let version = backup::verify(backup_file)?;
    if version > crate::db::SCHEMA_VERSION {
        return Err(Error::Invalid(tr!(
            "Die Sicherung stammt aus einer neueren Version von Weile",
            "The backup comes from a newer version of Weile"
        )));
    }
    let existed = target_dir.exists();
    std::fs::create_dir_all(target_dir)?;
    if !is_empty_dir(target_dir)? {
        return Err(Error::Invalid(tr!(
            "{} ist nicht leer. Bitte einen leeren Ordner wählen.",
            "{} is not empty. Please choose an empty folder.",
            target_dir.display()
        )));
    }
    let result = (|| {
        let db = target_dir.join(DB_FILE);
        let tmp = target_dir.join(format!("{DB_FILE}.tmp"));
        std::fs::copy(backup_file, &tmp)?;
        std::fs::rename(&tmp, &db)?;
        backup::verify(&db)?;
        {
            let conn = open_copy(&db)?;
            for key in reset_settings {
                conn.execute("DELETE FROM settings WHERE key = ?1", [key])?;
            }
            // Eine eigene Linie, auch wenn sie so neu ist wie das Original: beim Öffnen gibt es auf
            // jeden Fall eine neue Gerätekennung, und die Gegenstellen des Originals gehen sie
            // nichts an.
            device::begin(&conn, "")?;
        }
        let source = backup_file
            .parent()
            .map(|p| p.join(ATTACHMENTS))
            .filter(|p| p.is_dir());
        Ok(match source {
            Some(src) => {
                copy_tree(&src, &target_dir.join(ATTACHMENTS))?;
                CreateReport {
                    attachments_copied: count_files(&target_dir.join(ATTACHMENTS))?,
                    attachments_missing: false,
                    dir_existed: existed,
                }
            }
            None => CreateReport {
                attachments_copied: 0,
                attachments_missing: true,
                dir_existed: existed,
            },
        })
    })();
    if result.is_err() {
        let _ = remove_created(target_dir, existed);
    }
    result
}

/// Räumt nach einem fehlgeschlagenen [`create_from_backup`] auf, auch wenn erst das Öffnen der neuen
/// Bibliothek gescheitert ist: Datenbank (auch `.tmp`), WAL, Sperre, Anhänge und die Sicherungen vom
/// Öffnen. Der Ordner war vorher leer, also stammt alles davon aus diesem Anlauf. Den Ordner selbst nur, wenn er dafür angelegt wurde (`existed == false`): Einen vom
/// Nutzer gewählten Ordner löscht Weile nicht, auch wenn darin nur `.DS_Store` liegt.
pub fn remove_created(dir: &Path, existed: bool) -> Result<()> {
    for f in [
        DB_FILE.to_string(),
        format!("{DB_FILE}.tmp"),
        format!("{DB_FILE}-wal"),
        format!("{DB_FILE}-shm"),
        LOCK_FILE.to_string(),
    ] {
        match std::fs::remove_file(dir.join(&f)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    for sub in [ATTACHMENTS, BACKUPS] {
        let p = dir.join(sub);
        if p.is_dir() {
            std::fs::remove_dir_all(&p)?;
        }
    }
    if !existed && is_empty_dir(dir).unwrap_or(false) {
        let _ = std::fs::remove_dir_all(dir);
    }
    Ok(())
}

/// Entfernt die Dateien einer Bibliothek (nur bekannte: Datenbank samt WAL, Sperre, Anhänge,
/// Backups) und danach den Ordner, falls er leer ist. Fremde Dateien bleiben.
pub fn remove_library_files(dir: &Path) -> Result<()> {
    for f in [
        DB_FILE.to_string(),
        format!("{DB_FILE}-wal"),
        format!("{DB_FILE}-shm"),
        LOCK_FILE.to_string(),
    ] {
        match std::fs::remove_file(dir.join(&f)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    for sub in [ATTACHMENTS, BACKUPS] {
        let p = dir.join(sub);
        if p.is_dir() {
            std::fs::remove_dir_all(&p)?;
        }
    }
    if is_empty_dir(dir).unwrap_or(false) {
        let _ = std::fs::remove_dir_all(dir); // nur noch .DS_Store o. Ä.
    }
    Ok(())
}

/// Pfad als Text (für Oberfläche und `location.json`).
pub fn path_string(p: &Path) -> Result<String> {
    p.to_str().map(str::to_string).ok_or_else(|| {
        Error::Invalid(tr!(
            "Pfad ist kein gültiges UTF-8: {}",
            "Path is not valid UTF-8: {}",
            p.display()
        ))
    })
}

/// Bibliotheksordner aus `location.json`, sonst `default_dir`.
pub fn resolve(config_dir: &Path, default_dir: &Path) -> (PathBuf, bool) {
    match load_location(config_dir).dir {
        Some(d) if !d.trim().is_empty() => (PathBuf::from(d), false),
        _ => (default_dir.to_path_buf(), true),
    }
}

/// Einstellungen, die pro Gerät bleiben und nie zwischen Geräten wandern (Spec 5, „Was pro Gerät
/// bleibt“). Der Absender eines Schnappschusses übergibt sie als `reset_settings` an
/// [`crate::Store::sync_snapshot`]; [`join_from_snapshot`] behält dafür die Werte des
/// Beitretenden.
///
/// Jede Einstellung steht in genau einer der drei Listen; `every_setting_key_is_classified` in
/// `src-tauri` schlägt sonst an.
pub const DEVICE_SETTINGS: &[&str] = &[
    "backupDir",
    "secondBackupDir",
    "exportDir",
    "agentImportDir",
    "agentToken",
    "agentPort",
    "agentAccess",
    "agentAllowEdit",
    "agentAllowFiles",
    "agentAllowFilesRead",
    "agentAllowPeople",
    "agentAllowPeopleEdit",
    "agentAllowTrash",
    "agentAllowWrite",
    "agentPeopleDetails",
    "quickNoteShortcut",
    "quickTaskShortcut",
    "runInBackground",
    "backgroundAsked",
    "autostart",
    "language",
    "mail",
    "mailInbox",
    "mailInboxStatus",
    "syncEnabled",
    "syncPaused",
    "syncPort",
    "syncName",
    // Nur an/aus; die Uhrzeit ganztägiger Aufgaben ist geteilt (`reminderTime`).
    "reminders",
    // Ansichten; in der Spec nicht genannt, vorläufig hier.
    "graphLocal",
    "graphView",
    "tasks.collapsed",
    "tasks.layout",
    "tasks.sort",
    "timelineAxisZoom",
    "timelineEvents",
];

/// Einstellungen, die auf allen Geräten gleich sind (Spec 5). Sie stehen in `sync_settings`, nicht in
/// `settings` ([`crate::Store::shared_setting`]).
pub const SHARED_SETTINGS: &[&str] = &[
    "contextWindowHours",
    "reminderTime",
    // Listen: je Eintrag ein Schlüssel, der so beginnt.
    "calendar.myEmails",
    "unlinkedHidden",
    // Wer Mails abholt, je Gerätekennung; nicht zu verwechseln mit `mailInbox` oben.
    "mailInbox:",
];

/// Gehört `key` zu [`SHARED_SETTINGS`], auch als Eintrag einer Liste (`name:eintrag`)?
pub fn is_shared_setting(key: &str) -> bool {
    SHARED_SETTINGS.iter().any(|name| {
        let rest = key.strip_prefix(name);
        rest.is_some_and(|r| r.is_empty() || r.starts_with(':') || name.ends_with(':'))
    })
}

/// `key` für Diagnose und Fehlertexte: Der Name der Einstellung bleibt lesbar, der Eintrag danach (Adresse, Notiz
/// und Person, Gerät) wird zum SHA-256. Einen unbekannten Namen hat ein anderes Gerät gewählt; er kann alles
/// enthalten und wird ganz zum SHA-256.
pub fn redacted_setting(key: &str) -> String {
    for name in SHARED_SETTINGS {
        let name = name.trim_end_matches(':');
        if key == name {
            return key.to_string();
        }
        if let Some(entry) = key.strip_prefix(name).and_then(|r| r.strip_prefix(':')) {
            return format!("{name}:{}", sha_hex(entry.as_bytes()));
        }
    }
    sha_hex(key.as_bytes())
}

/// Einstellungen, die zur Datenbankdatei gehören: Sie kommen mit dem Schnappschuss, dürfen danach
/// aber nie übertragen werden. Ausnahmen, die schon der Schnappschuss weglässt: die Kennung eines Geräts
/// ([`device::LAST_DEVICE_SETTING`]) und seine gezeigten Erinnerungen darf kein anderes übernehmen.
pub const LIBRARY_SETTINGS: &[&str] = &[
    crate::LIBRARY_ID_SETTING,
    crate::store::DERIVED_VERSION_KEY,
    crate::store::LINK_COLLECTION_SETTING,
    crate::sync::materialize::MERGE_RULE_KEY,
    crate::reminders::SENT_KEY,
    device::LAST_DEVICE_SETTING,
];

/// Kopie des Schnappschusses, an der [`join_from_snapshot`] arbeitet, neben der Datenbank.
pub const JOIN_TMP_FILE: &str = "weile.db.join.tmp";

/// Ergebnis von [`join_from_snapshot`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinReport {
    /// Dateiname der Sicherung „vor-sync“ im Ordner `backups_dir` (leer, wenn es noch keine
    /// Bibliothek gab).
    pub backup_file: String,
    /// So viele (nicht gelöschte) Dokumente enthielt die bisherige Bibliothek.
    pub previous_documents: usize,
    /// Gerätekennung, mit der die neue Bibliothek zu öffnen ist: `device_id`, außer der
    /// Schnappschuss kennt sie schon (erneuter Beitritt), dann eine neue (R23). Die Bibliothek hat
    /// sie sich gemerkt; in `device.json` bringt sie der Aufrufer ([`device::assign_new`]).
    pub device_id: String,
}

/// Ergänzt in `dst` die Dateien aus `src`, die dort fehlen (rekursiv, ohne angefangene Dateien).
fn mirror_missing(src: &Path, dst: &Path) -> Result<()> {
    if !src.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let (from, to) = (entry.path(), dst.join(entry.file_name()));
        if entry.file_name() == PART_DIR {
            continue;
        }
        if entry.file_type()?.is_dir() {
            mirror_missing(&from, &to)?;
        } else if !to.exists() && !entry.file_name().to_string_lossy().ends_with(".tmp") {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Tritt einem Verbund bei: ersetzt die Bibliothek `db_dir/weile.db` durch den Schnappschuss
/// eines anderen Geräts ([`crate::Store::sync_snapshot`]) und übernimmt dessen Anhänge.
///
/// Ablauf: Schnappschuss neben die Datenbank kopieren und dort prüfen (`integrity_check`, Schema
/// nicht neuer als diese Version), die bisherige Bibliothek samt Anhängen sichern (Anlass
/// „vor-sync“, Name mit Kürzel von `device_id`), die Kopie auf das aktuelle Schema bringen, die Geräteeinstellungen des Beitretenden
/// ([`DEVICE_SETTINGS`]) in die Kopie übertragen (fehlt eine dort, wird sie in der Kopie
/// entfernt, damit Werte des Absenders nie durchsickern), die Anhänge ergänzen und zuletzt
/// `weile.db` durch Umbenennen ersetzen. Schlägt etwas vor dem Umbenennen fehl, bleibt die
/// bisherige Bibliothek unberührt (höchstens liegen zusätzliche, inhaltsadressierte Anhänge im
/// Ordner).
///
/// Der Aufrufer darf `weile.db` währenddessen nicht geöffnet halten und öffnet sie danach neu
/// (`with_device` mit [`JoinReport::device_id`]). Der Schnappschuss nennt die Kennung des anderen
/// Geräts nicht, und hier wird sie ohnehin überschrieben: Das beigetretene übernimmt sie nie.
/// Dessen Protokoll bleibt vollständig erhalten.
///
/// Kennt der Schnappschuss `device_id` schon (das Gerät war früher im Verbund), arbeitet die neue
/// Bibliothek mit einer neuen Kennung: Andere Geräte können von der alten Kennung mehr kennen als
/// der Schnappschuss, und neue Einträge stießen sonst auf schon vergebene `seq` (R23). Die
/// Sicherung „vor-sync“ trägt das Kürzel von `device_id`.
pub fn join_from_snapshot(
    snapshot: &Path,
    attachments_src: Option<&Path>,
    db_dir: &Path,
    backups_dir: &Path,
    device_id: &str,
    now: i64,
) -> Result<JoinReport> {
    let version = backup::verify(snapshot)?;
    if version > crate::db::SCHEMA_VERSION {
        return Err(Error::Invalid(tr!(
            "Der Schnappschuss stammt aus einer neueren Version von Weile",
            "The snapshot comes from a newer version of Weile"
        )));
    }
    std::fs::create_dir_all(db_dir)?;
    let db = db_dir.join(DB_FILE);
    let tmp = db_dir.join(JOIN_TMP_FILE);
    let result = (|| {
        std::fs::copy(snapshot, &tmp)?;
        // Die Kopie wird ersetzt, nicht das Original: Sie selbst muss in Ordnung sein.
        backup::verify(&tmp)?;
        let (mut backup_file, mut previous_documents) = (String::new(), 0);
        let mut own_settings: Vec<(&str, Option<String>)> = Vec::new();
        if db.is_file() {
            // Verbindung nur in diesem Block: Sie ist vor dem Umbenennen wieder zu.
            let conn = rusqlite::Connection::open(&db)?;
            previous_documents = conn.query_row(
                "SELECT count(*) FROM documents WHERE deleted_at IS NULL",
                [],
                |r| r.get::<_, i64>(0),
            )? as usize;
            for key in DEVICE_SETTINGS {
                let value = conn
                    .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                        r.get::<_, String>(0)
                    })
                    .ok();
                own_settings.push((key, value));
            }
            // Anhänge zuerst, wie bei `Store::backup_now`: Die Sicherung allein trägt sie nicht.
            mirror_missing(&db_dir.join(ATTACHMENTS), &backups_dir.join(ATTACHMENTS))?;
            backup_file = backup::create(
                &conn,
                backups_dir,
                backup::Reason::BeforeSync,
                now,
                device_id,
            )?
            .file_name;
        }
        let joined_id;
        {
            let copy = open_copy(&tmp)?;
            let known: bool = copy.query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_seq WHERE origin_device = ?1)
                     OR EXISTS(SELECT 1 FROM sync_changes WHERE origin_device = ?1)",
                [device_id],
                |r| r.get(0),
            )?;
            joined_id = if known && !device_id.is_empty() {
                crate::sync::device::new_id()
            } else {
                device_id.to_string()
            };
            // Kommt mit dem Umbenennen an seinen Platz: Nie steht dort eine Bibliothek, die eine
            // fremde oder die bisherige Kennung nennt.
            device::set_last_device(&copy, &joined_id)?;
            for key in DEVICE_SETTINGS {
                copy.execute("DELETE FROM settings WHERE key = ?1", [key])?;
            }
            for (key, value) in &own_settings {
                if let Some(v) = value {
                    copy.execute(
                        "INSERT INTO settings (key, value) VALUES (?1, ?2)",
                        rusqlite::params![key, v],
                    )?;
                }
            }
            crate::reminders::take_over_due(&copy, now)?;
        }
        backup::verify(&tmp)?;
        if let Some(src) = attachments_src {
            copy_tree(src, &db_dir.join(ATTACHMENTS))?;
        }
        // Reste des Journals der alten Datenbank gehören nicht zur neuen. Lassen sie sich nicht
        // entfernen, wird nicht ersetzt.
        for suffix in ["-wal", "-shm", "-journal"] {
            let side = db_dir.join(format!("{DB_FILE}{suffix}"));
            if side.exists() {
                std::fs::remove_file(&side)?;
            }
        }
        std::fs::rename(&tmp, &db)?;
        Ok(JoinReport {
            backup_file,
            previous_documents,
            device_id: joined_id,
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_folders_are_recognized() {
        let s = |p: &str| sync_service(Path::new(p));
        assert_eq!(
            s("/Users/a/Library/Mobile Documents/com~apple~CloudDocs/Weile").as_deref(),
            Some("iCloud Drive")
        );
        assert_eq!(s("/Users/a/Dropbox/Notizen").as_deref(), Some("Dropbox"));
        assert_eq!(
            s("/Users/a/Library/CloudStorage/Dropbox/Notizen").as_deref(),
            Some("Dropbox")
        );
        assert_eq!(
            s("/Users/a/OneDrive - Firma/Weile").as_deref(),
            Some("OneDrive")
        );
        assert_eq!(s("/Users/a/OneDrive/Weile").as_deref(), Some("OneDrive"));
        assert_eq!(
            s("/Users/a/Library/CloudStorage/GoogleDrive-a@b.de/Meine Ablage/x").as_deref(),
            Some("Google Drive")
        );
        assert_eq!(
            s("/Users/a/Library/CloudStorage/Box-Box/x").as_deref(),
            Some("einem Cloud-Speicher")
        );
        assert_eq!(s("/Volumes/Daten/Weile").as_deref(), None);
        assert_eq!(s("/Users/a/Documents/dropboxer").as_deref(), None);
    }

    #[test]
    fn format_and_location_round_trip() {
        assert_eq!(format_utc(1_765_627_501_000), "13.12.2025, 12:05 UTC");
        let d = std::env::temp_dir().join(format!("weile-loc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(load_location(&d), Location::default());
        assert_eq!(
            resolve(&d, Path::new("/std")),
            (PathBuf::from("/std"), true)
        );
        let loc = Location {
            dir: Some("/x/y".into()),
            previous: Some("/alt".into()),
        };
        save_location(&d, &loc).unwrap();
        assert_eq!(load_location(&d), loc);
        assert_eq!(
            resolve(&d, Path::new("/std")),
            (PathBuf::from("/x/y"), false)
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn locks_of_other_hosts_count_own_do_not() {
        let d = std::env::temp_dir().join(format!("weile-lock-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(foreign_lock(&d, "hier"), None);
        write_lock(&d, "dort", 5).unwrap();
        assert_eq!(foreign_lock(&d, "hier").unwrap().host, "dort");
        release_lock(&d, "hier"); // fremde Sperre bleibt
        assert!(read_lock(&d).is_some());
        write_lock(&d, "hier", 6).unwrap();
        assert_eq!(foreign_lock(&d, "hier"), None);
        release_lock(&d, "hier");
        assert!(read_lock(&d).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn cleanup_after_failed_restore_keeps_the_chosen_folder() {
        let dir = std::env::temp_dir().join(format!("weile-cleanup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(ATTACHMENTS)).unwrap();
        for f in [".DS_Store", DB_FILE, "weile.db.tmp"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        remove_created(&dir, true).unwrap();
        assert!(dir.join(".DS_Store").exists(), "Ordner des Nutzers bleibt");
        assert!(!dir.join(DB_FILE).exists());
        assert!(!dir.join("weile.db.tmp").exists());
        assert!(!dir.join(ATTACHMENTS).exists());

        remove_created(&dir, false).unwrap();
        assert!(!dir.exists(), "selbst angelegter Ordner wird entfernt");
    }
}
