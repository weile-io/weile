//! Zielordner des Exports. Gewählt wird er mit dem nativen Ordnerdialog, den das Backend selbst
//! öffnet; gespeichert wird er unter [`SETTING`]. Ein Pfad aus der Webansicht wird nie
//! angenommen: `set_setting` lehnt diesen Schlüssel ab (siehe [`is_protected`]).

use std::path::{Path, PathBuf};
use weile_core::tr;

use serde_json::Value;
use weile_core::Store;

pub const SETTING: &str = "exportDir";

/// Einstellungen, die nur das Backend schreiben darf.
pub fn is_protected(key: &str) -> bool {
    key == SETTING
}

/// Gespeicherter Ordner, wenn es ihn (noch) gibt.
pub fn saved(store: &Store) -> Option<PathBuf> {
    let v = store.get_setting(SETTING).ok().flatten()?;
    let p = PathBuf::from(v.as_str()?);
    (p.is_absolute() && p.is_dir()).then_some(p)
}

/// Basisordner: der gespeicherte, sonst der erste vorhandene Standardordner (Downloads, Dokumente, Home).
pub fn base(store: &Store, defaults: &[Option<PathBuf>]) -> Option<PathBuf> {
    saved(store).or_else(|| defaults.iter().flatten().next().cloned())
}

pub fn remember(store: &mut Store, dir: &Path) -> Result<(), String> {
    let s = dir.to_str().ok_or_else(|| {
        tr!(
            "Ordnername ist kein gültiges UTF-8: {}",
            "Folder name is not valid UTF-8: {}",
            dir.display()
        )
    })?;
    store
        .set_setting(SETTING, &Value::String(s.to_string()))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_dir_must_exist_and_be_absolute() {
        let mut store = Store::open_in_memory().unwrap();
        let tmp = std::env::temp_dir();
        assert_eq!(saved(&store), None);
        remember(&mut store, &tmp).unwrap();
        assert_eq!(saved(&store), Some(tmp.clone()));
        let fallback = Some(PathBuf::from("/fallback"));
        assert_eq!(base(&store, &[None, fallback.clone()]), Some(tmp.clone()));

        // Gelöschter oder relativer Ordner → Standard.
        store
            .set_setting(SETTING, &Value::String("/gibt/es/nicht/xyz".into()))
            .unwrap();
        assert_eq!(base(&store, &[None, fallback.clone()]), fallback);
        store
            .set_setting(SETTING, &Value::String("relativ".into()))
            .unwrap();
        assert_eq!(saved(&store), None);
        store.set_setting(SETTING, &Value::Bool(true)).unwrap();
        assert_eq!(saved(&store), None);
        assert_eq!(base(&store, &[None, None]), None);
    }

    #[test]
    fn only_backend_writes_the_export_dir() {
        assert!(is_protected(SETTING));
        assert!(!is_protected("contextWindowHours"));
    }
}
