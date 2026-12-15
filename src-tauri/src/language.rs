//! Sprache der Oberfläche (F24): Wahl je Gerät in `language.json` neben `location.json`.
//!
//! Je Gerät statt je Bibliothek, weil die Sprache schon vor dem Öffnen der Datenbank gilt
//! (Dialoge beim Start) und zwei Rechner mit einer Bibliothek verschieden eingestellt sein können.
//! `"system"` folgt der Systemsprache: Deutsch auf deutschsprachigen Systemen, sonst Englisch.

use std::path::Path;

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, Runtime};
use weile_core::i18n;
use weile_core::tr;

const FILE: &str = "language.json";
const CHOICES: [&str; 3] = ["system", "de", "en"];

#[derive(Debug, Serialize)]
pub struct Language {
    /// `"system"`, `"de"` oder `"en"`.
    pub choice: String,
    /// Systemsprache (BCP 47), leer, wenn unbekannt.
    pub system: String,
}

/// Gespeicherte Wahl; `"system"`, wenn keine (gültige) gespeichert ist.
pub fn read_choice(config_dir: &Path) -> String {
    std::fs::read_to_string(config_dir.join(FILE))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("language")?.as_str().map(str::to_string))
        .filter(|c| CHOICES.contains(&c.as_str()))
        .unwrap_or_else(|| "system".to_string())
}

fn write_choice(config_dir: &Path, choice: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(config_dir)?;
    let text = serde_json::to_string_pretty(&json!({ "language": choice }))
        .expect("JSON-Wert ist immer serialisierbar");
    std::fs::write(config_dir.join(FILE), text)
}

fn system_locale() -> String {
    sys_locale::get_locale().unwrap_or_default()
}

fn config_dir<R: Runtime>(app: &AppHandle<R>) -> Result<std::path::PathBuf, String> {
    app.path().app_config_dir().map_err(|e| e.to_string())
}

/// Beim Start, vor allen Dialogen: gespeicherte Wahl anwenden.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    let choice = config_dir(app)
        .map(|d| read_choice(&d))
        .unwrap_or_else(|_| "system".to_string());
    i18n::set_lang(i18n::resolve(&choice, &system_locale()));
}

#[tauri::command]
pub fn get_language(app: AppHandle) -> Result<Language, String> {
    Ok(Language {
        choice: read_choice(&config_dir(&app)?),
        system: system_locale(),
    })
}

#[tauri::command]
pub fn set_language(app: AppHandle, choice: String) -> Result<(), String> {
    if !CHOICES.contains(&choice.as_str()) {
        return Err(tr!(
            "Unbekannte Sprache: {choice}",
            "Unknown language: {choice}"
        ));
    }
    write_choice(&config_dir(&app)?, &choice).map_err(|e| e.to_string())?;
    i18n::set_lang(i18n::resolve(&choice, &system_locale()));
    #[cfg(desktop)]
    crate::background::relabel(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_round_trips_and_falls_back_to_system() {
        let dir = std::env::temp_dir().join(format!("weile-lang-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read_choice(&dir), "system");
        write_choice(&dir, "en").unwrap();
        assert_eq!(read_choice(&dir), "en");
        std::fs::write(dir.join(FILE), r#"{"language":"fr"}"#).unwrap();
        assert_eq!(read_choice(&dir), "system");
        std::fs::write(dir.join(FILE), "kaputt").unwrap();
        assert_eq!(read_choice(&dir), "system");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
