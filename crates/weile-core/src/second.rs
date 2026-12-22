//! Zweiter Sicherungsort (Schutz gegen Plattenausfall): Jede geprüfte Sicherung dieser
//! Bibliothek wird zusätzlich in einen zweiten Ordner kopiert, typischerweise einen Cloud-Ordner,
//! dessen Hochladen der Sync-Dienst übernimmt.
//!
//! - Kopiert werden nur Sicherungen mit der eigenen Kennung (`libraryId`); fremde oder ältere ohne
//!   Kennung bleiben, wo sie sind.
//! - Jede Kopie geht über eine temporäre Datei und wird mit [`backup::verify`] geprüft.
//! - Aufgeräumt wird im zweiten Ordner nach derselben Regel wie lokal, aber nur unter den eigenen
//!   Sicherungen. Liegen dort Sicherungen einer anderen Bibliothek, bleiben sie unangetastet.
//!   Kopien dieser Bibliothek von einem anderen Gerät oder ohne Gerätekürzel bleiben 12 Monate, dann
//!   gehen auch sie; nur von einem gekoppelten Gerät bleibt die neueste.
//! - Fehlt der zweite Ordner (Laufwerk nicht eingehängt), wird er **nicht** angelegt: Sonst
//!   landete die „externe“ Kopie unbemerkt auf der lokalen Platte.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::backup::{self, BackupInfo, Tags};
use crate::{tr, Error, Result};

/// Einstellung mit dem zweiten Ordner (JSON-String, leer = aus).
pub const DIR_SETTING: &str = "secondBackupDir";
/// Ab diesem Alter der neuesten Kopie gilt der zweite Sicherungsort als veraltet.
pub const STALE_MS: i64 = 3 * 86_400_000;

/// Ergebnis eines Abgleichs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    /// Neu kopierte Sicherungen (Dateinamen, neueste zuerst).
    pub copied: Vec<String>,
    /// Im zweiten Ordner aufgeräumte Sicherungen.
    pub removed: Vec<String>,
    pub attachments_copied: usize,
}

/// Zustand des zweiten Sicherungsorts für die Oberfläche.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SecondStatus {
    pub dir: String,
    /// Erkannter Sync-Dienst (nur ein Hinweis aus dem Pfad).
    pub service: Option<String>,
    /// Zeitpunkt der neuesten eigenen Sicherung dort (ms UTC).
    pub newest_at: Option<i64>,
    /// Keine eigene Sicherung dort, die jünger als [`STALE_MS`] ist.
    pub stale: bool,
    /// Ordner nicht erreichbar o. Ä.
    pub error: Option<String>,
}

fn unreachable(dir: &Path) -> Error {
    Error::Invalid(tr!(
        "Zweiter Sicherungsort nicht erreichbar: {}",
        "Second backup location not reachable: {}",
        dir.display()
    ))
}

/// Ist die Sicherung `file_name` in `dir` eine dieser Bibliothek?
fn is_ours(dir: &Path, b: &BackupInfo, library_id: &str) -> bool {
    backup::library_id_of(&dir.join(&b.file_name)).as_deref() == Some(library_id)
}

/// Kopiert `src` nach `dst` über `<dst>.tmp`.
fn copy_atomic(src: &Path, dst: &Path) -> Result<()> {
    let mut tmp = dst.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::copy(src, &tmp)?;
    std::fs::rename(&tmp, dst)?;
    Ok(())
}

/// Ergänzt in `dst` alle Dateien aus `src` (rekursiv), die fehlen oder eine andere Größe haben.
/// Gibt die Zahl der kopierten Dateien zurück.
fn mirror_tree(src: &Path, dst: &Path) -> Result<usize> {
    if !src.is_dir() {
        return Ok(0);
    }
    // Je Ebene nicht rekursiv anlegen: Ist der zweite Ordner inzwischen weg (Laufwerk getrennt),
    // schlägt das fehl, statt ihn auf der lokalen Platte neu anzulegen.
    if !dst.is_dir() {
        std::fs::create_dir(dst)?;
    }
    let mut copied = 0;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let (from, to) = (entry.path(), dst.join(entry.file_name()));
        let kind = entry.file_type()?;
        if entry.file_name() == crate::attachments::PART_DIR {
            continue;
        }
        if kind.is_dir() {
            copied += mirror_tree(&from, &to)?;
        } else if kind.is_file() && !entry.file_name().to_string_lossy().ends_with(".tmp") {
            let same = std::fs::metadata(&to)
                .map(|m| m.len() == entry.metadata().map(|e| e.len()).unwrap_or(u64::MAX))
                .unwrap_or(false);
            if !same {
                copy_atomic(&from, &to)?;
                copied += 1;
            }
        }
    }
    Ok(copied)
}

/// Name, unter den die eigene Sicherung `b` in den zweiten Ordner kopiert werden muss; `None`, wenn
/// sie dort schon vollständig liegt. Belegt eine andere Bibliothek den Namen (gleiche Sekunde,
/// gleicher Anlass), weicht die Kopie auf `…-2.db`, `…-3.db` aus. Eine unlesbare Datei ohne
/// erkennbare Kennung gilt als eigene, halb übertragene Kopie und wird ersetzt.
fn target_name(second_dir: &Path, b: &BackupInfo, library_id: &str) -> Option<String> {
    let stem = b.file_name.strip_suffix(".db").unwrap_or(&b.file_name);
    for n in 1.. {
        let name = if n == 1 {
            b.file_name.clone()
        } else {
            format!("{stem}-{n}.db")
        };
        let path = second_dir.join(&name);
        let Ok(meta) = std::fs::metadata(&path) else {
            return Some(name);
        };
        match backup::library_id_of(&path) {
            Some(id) if id != library_id => continue,
            Some(_) if meta.len() == b.size => return None,
            _ => return Some(name),
        }
    }
    unreachable!("unendliche Zählung")
}

/// So alt muss eine liegengebliebene `.tmp`-Datei sein, bevor sie gelöscht wird: Eine jüngere
/// schreibt vielleicht gerade ein anderer Rechner in denselben Ordner.
const STALE_TMP: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Ist `path` eine alte, liegengebliebene Teilkopie?
fn is_stale_tmp(path: &Path) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age >= STALE_TMP)
}

/// Entfernt alte Teilkopien von Weile: `weile-….db.tmp` im zweiten Ordner und `*.tmp` unter
/// `attachments/`. Fremde Dateien bleiben. Fehler beim Löschen werden übergangen.
fn remove_stale_tmp(second_dir: &Path) {
    fn walk(dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let path = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                walk(&path);
            } else if path.extension().is_some_and(|x| x == "tmp") && is_stale_tmp(&path) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(second_dir) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with("weile-") && name.ends_with(".db.tmp") && is_stale_tmp(&e.path()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    walk(&second_dir.join("attachments"));
}

/// Gleicht den zweiten Ordner mit dem lokalen Backup-Ordner ab: Anhänge ergänzen, fehlende (oder
/// unvollständige) eigene Sicherungen kopieren und prüfen, dann eigene Sicherungen aufräumen.
pub fn sync(
    library_id: &str,
    tags: &Tags,
    local_dir: &Path,
    second_dir: &Path,
    now: i64,
) -> Result<SyncReport> {
    if !second_dir.is_dir() {
        return Err(unreachable(second_dir));
    }
    remove_stale_tmp(second_dir);
    let mut report = SyncReport::default();
    // Im zweiten Ordner liegen vielleicht Sicherungen anderer Geräte derselben Bibliothek (nach
    // einem Beitritt tragen sie dieselbe Kennung): Nach der Aufbewahrung aufgeräumt wird nur, was
    // ein Kürzel dieses Geräts trägt.
    let own =
        |b: &BackupInfo| backup::device_of(&b.file_name).is_some_and(|tag| tags.own.contains(&tag));
    // Älter als jede Aufbewahrung: Die braucht auch ein anderes Gerät nicht mehr. Ist die eigene
    // Kennung gerade nicht bekannt, könnte jedes Kürzel das eigene sein.
    let newest = tags.newest_of_peers(&backup::list(second_dir)?);
    let expired = |b: &BackupInfo| {
        let foreign = match backup::device_of(&b.file_name) {
            Some(_) => !tags.own.is_empty() && !own(b) && !newest.contains(&b.file_name),
            None => true,
        };
        foreign && now - b.created_at > backup::LONGEST_KEEP_MS
    };
    // Erst die Sicherungen (das Wichtigste), dann die Anhänge: Ein Anhang, den der Sync-Dienst
    // gerade festhält, soll die Kopie der Datenbank nicht verhindern.
    for b in backup::list(local_dir)? {
        if expired(&b) || !is_ours(local_dir, &b, library_id) {
            continue;
        }
        let Some(name) = target_name(second_dir, &b, library_id) else {
            continue;
        };
        let dst = second_dir.join(&name);
        copy_atomic(&local_dir.join(&b.file_name), &dst)?;
        if let Err(e) = backup::verify(&dst) {
            let _ = std::fs::remove_file(&dst);
            return Err(e);
        }
        report.copied.push(name);
    }
    report.removed = backup::prune_matching(second_dir, now, |b| {
        own(b) && is_ours(second_dir, b, library_id)
    })?;
    for b in backup::list(second_dir)? {
        if expired(&b) && is_ours(second_dir, &b, library_id) {
            std::fs::remove_file(second_dir.join(&b.file_name))?;
            report.removed.push(b.file_name);
        }
    }
    report.attachments_copied = mirror_tree(
        &local_dir.join("attachments"),
        &second_dir.join("attachments"),
    )
    .map_err(|e| {
        Error::Invalid(tr!(
            "Anhänge ließen sich nicht an den zweiten Sicherungsort kopieren: {e}",
            "Attachments could not be copied to the second backup location: {e}"
        ))
    })?;
    Ok(report)
}

/// Zustand des zweiten Ordners für diese Bibliothek.
pub fn status(library_id: &str, second_dir: &Path, now: i64) -> SecondStatus {
    let service = crate::library::sync_service(second_dir);
    let (newest_at, error) = if second_dir.is_dir() {
        match backup::list(second_dir) {
            Ok(all) => (
                all.into_iter()
                    .find(|b| is_ours(second_dir, b, library_id))
                    .map(|b| b.created_at),
                None,
            ),
            Err(e) => (None, Some(e.to_string())),
        }
    } else {
        (None, Some(unreachable(second_dir).to_string()))
    };
    SecondStatus {
        dir: second_dir.display().to_string(),
        service,
        newest_at,
        stale: newest_at.is_none_or(|t| now - t > STALE_MS),
        error,
    }
}

impl crate::Store {
    /// Der gewählte zweite Sicherungsort; `None`, wenn keiner eingerichtet ist.
    pub fn second_backup_dir(&self) -> Option<PathBuf> {
        self.get_setting(DIR_SETTING)
            .ok()
            .flatten()
            .and_then(|v| v.as_str().map(str::to_string))
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_tree_never_creates_a_missing_second_folder() {
        let base = std::env::temp_dir().join(format!("weile-mirror-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let src = base.join("lokal").join("attachments").join("ab");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("abcd.pdf"), b"x").unwrap();
        // Das Laufwerk ist zwischen Prüfung und Kopie verschwunden.
        let gone = base.join("Laufwerk");
        assert!(mirror_tree(
            &base.join("lokal").join("attachments"),
            &gone.join("attachments")
        )
        .is_err());
        assert!(!gone.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
