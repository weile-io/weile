//! Gerätekennung (Sync-Etappe 1): Sie steht in `device.json` im Konfigurationsordner der App,
//! nicht in der Datenbank. So bleibt eine kopierte Datenbank von ihrem Ursprungsgerät getrennt:
//! Vorhandene Versionen behalten ihr Gerät, neue bekommen die Kennung des Geräts, auf dem die
//! Kopie geöffnet wird.
//!
//! Eine verlorene oder kaputte Kennung ist harmlos, solange Sync noch nicht eingeschaltet ist;
//! sie wird dann einfach neu erzeugt.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{library, Result, Store};

pub const DEVICE_FILE: &str = "device.json";

/// Inhalt von `device.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceFile {
    device_id: String,
}

/// Liefert die Gerätekennung aus `device.json`. Fehlt die Datei oder ist sie unbrauchbar, wird
/// eine neue UUID v7 erzeugt und atomar geschrieben. Der Konfigurationsordner wird bei Bedarf
/// angelegt.
pub fn load_or_create(config_dir: &Path) -> Result<String> {
    if let Some(id) = read_id(config_dir) {
        return Ok(id);
    }
    renew(config_dir)
}

/// Neue Gerätekennung (UUID v7), noch nicht gespeichert.
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// Erzeugt eine neue Gerätekennung und schreibt sie nach `device.json` (ersetzt die bisherige).
///
/// Gebraucht, wenn die Bibliothek einen Stand bekommt, den dieses Gerät so nie hatte
/// (Sicherung zurückgespielt, Beitritt; Entscheidung R23): Die anderen Geräte kennen vom
/// bisherigen Protokoll dieses Geräts womöglich mehr als die Bibliothek jetzt. Mit neuer Kennung
/// stoßen neue Einträge nie auf eine `seq`, die anderswo schon vergeben ist; die Einträge der
/// alten Kennung laufen wie die eines fremden Geräts weiter zusammen.
pub fn renew(config_dir: &Path) -> Result<String> {
    let id = new_id();
    save(config_dir, &id)?;
    Ok(id)
}

/// Schreibt `device_id` atomar nach `device.json`; der Konfigurationsordner wird bei Bedarf
/// angelegt.
pub fn save(config_dir: &Path, device_id: &str) -> Result<()> {
    std::fs::create_dir_all(config_dir)?;
    let file = DeviceFile {
        device_id: device_id.to_string(),
    };
    // Temporärdatei und Umbenennen, wie bei `location.json`: ein Absturz lässt keine halbe Datei zurück.
    let tmp = config_dir.join(format!("{DEVICE_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&file)?)?;
    std::fs::rename(&tmp, config_dir.join(DEVICE_FILE))?;
    Ok(())
}

/// Öffnet die Bibliothek in `db_dir` (mit Backups, siehe `Store::open_with_backups`) und ordnet
/// sie der Gerätekennung aus `config_dir` zu. Lässt sich `device.json` weder lesen noch anlegen,
/// bleibt der Store ohne Gerät (`device_id() == ""`); der Fehler wird nur protokolliert, in Etappe 1
/// ist er für Nutzer folgenlos und gehört nicht in die sichtbaren Warnungen.
pub fn open_library_store(
    db_dir: &Path,
    backups_dir: &Path,
    config_dir: &Path,
    now: i64,
) -> Result<(Store, Vec<String>)> {
    let (store, warnings) =
        Store::open_with_backups(&db_dir.join(library::DB_FILE), backups_dir, now)?;
    match load_or_create(config_dir) {
        Ok(id) => Ok((store.with_device(&id)?, warnings)),
        Err(e) => {
            eprintln!(
                "weile: Gerätekennung nicht verfügbar, die Bibliothek bleibt ohne Gerät: {e}"
            );
            Ok((store, warnings))
        }
    }
}

/// Gültige Kennung aus der Datei, sonst `None` (fehlend, kaputt oder keine UUID).
fn read_id(config_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(config_dir.join(DEVICE_FILE)).ok()?;
    let file: DeviceFile = serde_json::from_str(&text).ok()?;
    uuid::Uuid::parse_str(&file.device_id).ok()?;
    Some(file.device_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("weile-device-test-{}", uuid::Uuid::now_v7()))
    }

    #[test]
    fn creates_and_reuses_device_id() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();

        let first = load_or_create(&dir).unwrap();
        assert_eq!(first.len(), 36, "Kennung ist eine UUID");
        assert!(dir.join(DEVICE_FILE).is_file());

        let second = load_or_create(&dir).unwrap();
        assert_eq!(first, second);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn renew_replaces_device_id() {
        let dir = temp_dir();
        let first = load_or_create(&dir).unwrap();
        let second = renew(&dir).unwrap();
        assert_ne!(first, second);
        assert_eq!(second.len(), 36);
        assert_eq!(load_or_create(&dir).unwrap(), second);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn creates_missing_config_dir() {
        let dir = temp_dir();
        assert!(!dir.exists());

        let id = load_or_create(&dir).unwrap();
        assert_eq!(id.len(), 36);
        assert!(dir.join(DEVICE_FILE).is_file());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broken_file_is_replaced() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(DEVICE_FILE), "das ist Müll {").unwrap();

        let id = load_or_create(&dir).unwrap();
        assert_eq!(id.len(), 36);

        // Danach ist die Datei gültig und liefert dieselbe Kennung.
        let text = std::fs::read_to_string(dir.join(DEVICE_FILE)).unwrap();
        let file: DeviceFile = serde_json::from_str(&text).unwrap();
        assert_eq!(file.device_id, id);
        assert_eq!(load_or_create(&dir).unwrap(), id);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn open_assigns_device_from_config_dir() {
        let root = temp_dir();
        let (db, cfg) = (root.join("lib"), root.join("cfg"));
        std::fs::create_dir_all(&db).unwrap();

        let (store, warnings) =
            open_library_store(&db, &db.join("backups"), &cfg, 1_000_000).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let text = std::fs::read_to_string(cfg.join(DEVICE_FILE)).unwrap();
        let file: DeviceFile = serde_json::from_str(&text).unwrap();
        assert_eq!(store.device_id(), file.device_id);
        let first = store.device_id().to_string();
        drop(store);

        let (again, _) = open_library_store(&db, &db.join("backups"), &cfg, 1_000_001).unwrap();
        assert_eq!(again.device_id(), first);
        drop(again);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unusable_config_dir_leaves_store_without_device() {
        let root = temp_dir();
        let db = root.join("lib");
        std::fs::create_dir_all(&db).unwrap();
        // Der Konfigurationsordner ist in Wirklichkeit eine Datei.
        let cfg = root.join("cfg");
        std::fs::write(&cfg, "keine Ordner").unwrap();

        let (store, warnings) =
            open_library_store(&db, &db.join("backups"), &cfg, 1_000_000).unwrap();
        assert_eq!(store.device_id(), "");
        assert!(warnings.is_empty(), "{warnings:?}");
        drop(store);

        std::fs::remove_dir_all(&root).unwrap();
    }
}
