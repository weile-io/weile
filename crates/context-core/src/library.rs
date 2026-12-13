//! Bibliotheksordner (ARCHITECTURE.md 6.11, F22): Datenbank, Anhänge und Backups liegen zusammen in
//! einem Ordner, den der Nutzer wählt.
//!
//! - Die Wahl steht in `location.json` im Konfigurationsordner der App, nicht in der Datenbank (die
//!   man ohne den Pfad nicht findet). Fehlt sie, gilt der bisherige Ordner.
//! - Verschieben kopiert die Datenbank mit `VACUUM INTO` (konsistent auch im laufenden Betrieb),
//!   prüft die Kopie und kopiert Anhänge und Backups dazu. Der alte Ordner bleibt liegen.
//! - Eine Sperrdatei (`context.lock`) zeigt, auf welchem Rechner die Bibliothek offen ist.
//! - Sync-Ordner (Dropbox, iCloud Drive, OneDrive, Google Drive) werden erkannt, damit die App
//!   warnen kann: WAL verträgt es nicht, wenn Datenbank und `-wal` getrennt übertragen werden.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{backup, Error, Result};

pub const DB_FILE: &str = "context.db";
pub const LOCK_FILE: &str = "context.lock";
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

/// Prüft eine vorhandene Bibliothek gründlich (beim Wechseln): lesbar, unbeschädigt, context.
pub fn verify_library(dir: &Path) -> Result<()> {
    if !has_library(dir) {
        return Err(Error::Invalid(format!(
            "In {} liegt keine Weile-Bibliothek",
            dir.display()
        )));
    }
    let version = backup::verify(&dir.join(DB_FILE))?;
    if version > crate::db::SCHEMA_VERSION {
        return Err(Error::Invalid(
            "Die Bibliothek stammt aus einer neueren Version von Weile".into(),
        ));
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
pub fn sync_service(path: &Path) -> Option<&'static str> {
    let parts: Vec<String> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    let has = |f: &dyn Fn(&str) -> bool| parts.iter().any(|p| f(p));
    if has(&|p| p == "mobile documents" || p.starts_with("icloud")) {
        Some("iCloud Drive")
    } else if has(&|p| p == "dropbox" || p.starts_with("dropbox-") || p.starts_with("dropbox (")) {
        Some("Dropbox")
    } else if has(&|p| p == "onedrive" || p.starts_with("onedrive-") || p.starts_with("onedrive -"))
    {
        Some("OneDrive")
    } else if has(&|p| {
        p == "google drive"
            || p == "googledrive"
            || p.starts_with("googledrive-")
            || p == "my drive"
            || p == "meine ablage"
    }) {
        Some("Google Drive")
    } else if has(&|p| p == "cloudstorage") {
        // macOS legt Datei-Anbieter unter ~/Library/CloudStorage/<Anbieter> ab.
        Some("einem Cloud-Speicher")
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

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    if !from.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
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
            return Err(Error::Invalid(format!(
                "{} ist nicht leer. Bitte einen leeren Ordner wählen (oder dort eine vorhandene Bibliothek öffnen).",
                to_dir.display()
            )));
        }
        let result = (|| {
            let db = to_dir.join(DB_FILE);
            let target = db.to_str().ok_or_else(|| {
                Error::Invalid(format!("Pfad ist kein gültiges UTF-8: {}", db.display()))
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
    p.to_str()
        .map(str::to_string)
        .ok_or_else(|| Error::Invalid(format!("Pfad ist kein gültiges UTF-8: {}", p.display())))
}

/// Bibliotheksordner aus `location.json`, sonst `default_dir`.
pub fn resolve(config_dir: &Path, default_dir: &Path) -> (PathBuf, bool) {
    match load_location(config_dir).dir {
        Some(d) if !d.trim().is_empty() => (PathBuf::from(d), false),
        _ => (default_dir.to_path_buf(), true),
    }
}

/// Übernahme nach einer Umbenennung der App (andere Kennung = andere Ordner): Hat die neue App
/// noch keinen Ort gewählt und im eigenen Standardordner keine Bibliothek, wird die Bibliothek der
/// alten App übernommen – ihr gewählter Ort, sonst ihr Standardordner. Es wird nichts kopiert; der
/// neue `location.json` zeigt auf die vorhandenen Daten. Gibt den übernommenen Ordner zurück.
pub fn adopt_previous_app(
    config_dir: &Path,
    default_dir: &Path,
    old_config_dir: &Path,
    old_default_dir: &Path,
) -> Result<Option<PathBuf>> {
    if config_dir.join(LOCATION_FILE).exists() || has_library(default_dir) {
        return Ok(None);
    }
    let old = match load_location(old_config_dir).dir {
        Some(d) if !d.trim().is_empty() => PathBuf::from(d),
        _ => old_default_dir.to_path_buf(),
    };
    if !has_library(&old) {
        return Ok(None);
    }
    save_location(
        config_dir,
        &Location {
            dir: Some(path_string(&old)?),
            previous: None,
        },
    )?;
    Ok(Some(old))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_folders_are_recognized() {
        let s = |p: &str| sync_service(Path::new(p));
        assert_eq!(
            s("/Users/a/Library/Mobile Documents/com~apple~CloudDocs/context"),
            Some("iCloud Drive")
        );
        assert_eq!(s("/Users/a/Dropbox/Notizen"), Some("Dropbox"));
        assert_eq!(
            s("/Users/a/Library/CloudStorage/Dropbox/Notizen"),
            Some("Dropbox")
        );
        assert_eq!(s("/Users/a/OneDrive - Firma/context"), Some("OneDrive"));
        assert_eq!(s("/Users/a/OneDrive/context"), Some("OneDrive"));
        assert_eq!(
            s("/Users/a/Library/CloudStorage/GoogleDrive-a@b.de/Meine Ablage/x"),
            Some("Google Drive")
        );
        assert_eq!(
            s("/Users/a/Library/CloudStorage/Box-Box/x"),
            Some("einem Cloud-Speicher")
        );
        assert_eq!(s("/Volumes/Daten/context"), None);
        assert_eq!(s("/Users/a/Documents/dropboxer"), None);
    }

    #[test]
    fn format_and_location_round_trip() {
        assert_eq!(format_utc(1_765_627_501_000), "13.12.2025, 12:05 UTC");
        let d = std::env::temp_dir().join(format!("context-loc-{}", std::process::id()));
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
    fn adopts_the_library_of_the_renamed_app_once() {
        let root = std::env::temp_dir().join(format!("context-adopt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (cfg, data) = (root.join("neu-cfg"), root.join("neu-data"));
        let (old_cfg, old_data) = (root.join("alt-cfg"), root.join("alt-data"));
        // Ohne alte Bibliothek: nichts.
        assert_eq!(
            adopt_previous_app(&cfg, &data, &old_cfg, &old_data).unwrap(),
            None
        );
        assert!(!cfg.join(LOCATION_FILE).exists());
        // Alte App im Standardordner: übernommen.
        std::fs::create_dir_all(&old_data).unwrap();
        std::fs::write(old_data.join(DB_FILE), b"").unwrap();
        assert_eq!(
            adopt_previous_app(&cfg, &data, &old_cfg, &old_data).unwrap(),
            Some(old_data.clone())
        );
        assert_eq!(resolve(&cfg, &data), (old_data.clone(), false));
        // Nur einmal: Danach gibt es eine eigene location.json.
        assert_eq!(
            adopt_previous_app(&cfg, &data, &old_cfg, &old_data).unwrap(),
            None
        );
        // Alte App mit gewähltem Ort: dieser zählt.
        std::fs::remove_dir_all(&cfg).unwrap();
        let moved = root.join("extern");
        std::fs::create_dir_all(&moved).unwrap();
        std::fs::write(moved.join(DB_FILE), b"").unwrap();
        save_location(
            &old_cfg,
            &Location {
                dir: Some(path_string(&moved).unwrap()),
                previous: None,
            },
        )
        .unwrap();
        assert_eq!(
            adopt_previous_app(&cfg, &data, &old_cfg, &old_data).unwrap(),
            Some(moved)
        );
        // Hat die neue App schon eine eigene Bibliothek, bleibt alles, wie es ist.
        std::fs::remove_dir_all(&cfg).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join(DB_FILE), b"").unwrap();
        assert_eq!(
            adopt_previous_app(&cfg, &data, &old_cfg, &old_data).unwrap(),
            None
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn locks_of_other_hosts_count_own_do_not() {
        let d = std::env::temp_dir().join(format!("context-lock-{}", std::process::id()));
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
}
