//! Gerätekennung (Sync-Etappe 1): Sie steht in `device.json` im Konfigurationsordner der App,
//! nicht in der Datenbank. So bleibt eine kopierte Datenbank von ihrem Ursprungsgerät getrennt:
//! Vorhandene Versionen behalten ihr Gerät, neue bekommen die Kennung des Geräts, auf dem die
//! Kopie geöffnet wird.
//!
//! Eine verlorene oder kaputte Kennung ist harmlos, solange Sync noch nicht eingeschaltet ist;
//! sie wird dann einfach neu erzeugt.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::Result;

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
    std::fs::create_dir_all(config_dir)?;
    let id = uuid::Uuid::now_v7().to_string();
    let file = DeviceFile {
        device_id: id.clone(),
    };
    // Temporärdatei und Umbenennen, wie bei `location.json`: ein Absturz lässt keine halbe Datei zurück.
    let tmp = config_dir.join(format!("{DEVICE_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&file)?)?;
    std::fs::rename(&tmp, config_dir.join(DEVICE_FILE))?;
    Ok(id)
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
}
