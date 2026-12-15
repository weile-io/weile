//! Sprache für Meldungen, die Menschen lesen (F24): Fehler, Dialoge, Tray, Benachrichtigungen.
//!
//! Die Sprache gilt für den ganzen Prozess (eine App, ein Nutzer). Die App setzt sie beim Start
//! und bei jedem Wechsel in den Einstellungen mit [`set_lang`]; ohne Aufruf gilt Deutsch.
//! Texte stehen direkt im Code nebeneinander: `tr!("Nicht gefunden: {id}", "Not found: {id}")`.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    De,
    En,
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(lang: Lang) {
    LANG.store(matches!(lang, Lang::En) as u8, Ordering::Relaxed);
}

thread_local! {
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// `f` in Sprache `lang` ausführen, nur in diesem Thread. Für Ausgaben, deren Sprache nicht der
/// Oberfläche folgt (MCP-Server für Agenten: immer Englisch).
pub fn with_lang<T>(lang: Lang, f: impl FnOnce() -> T) -> T {
    let before = OVERRIDE.with(|o| o.replace(Some(lang)));
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.with(|o| o.set(self.0));
        }
    }
    let _restore = Restore(before);
    f()
}

pub fn lang() -> Lang {
    if let Some(l) = OVERRIDE.with(Cell::get) {
        return l;
    }
    if LANG.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::De
    }
}

/// Gespeicherte Wahl (`"system"`, `"de"`, `"en"`) und Systemsprache (BCP 47, z. B. `de-AT`) →
/// Sprache. Wie `resolveLang` im Frontend: Deutsch auf deutschsprachigen Systemen, sonst Englisch.
pub fn resolve(choice: &str, system_locale: &str) -> Lang {
    match choice {
        "de" => Lang::De,
        "en" => Lang::En,
        _ if system_locale.to_ascii_lowercase().starts_with("de") => Lang::De,
        _ => Lang::En,
    }
}

/// Text in der aktuellen Sprache wählen. Wie `format!`: `{name}` greift Variablen im Umfeld,
/// weitere Argumente folgen den beiden Texten.
#[macro_export]
macro_rules! tr {
    ($de:literal, $en:literal $(,)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::De => format!($de),
            $crate::i18n::Lang::En => format!($en),
        }
    };
    ($de:literal, $en:literal, $($arg:tt)+) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::De => format!($de, $($arg)+),
            $crate::i18n::Lang::En => format!($en, $($arg)+),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_like_the_frontend() {
        assert_eq!(resolve("system", "de-DE"), Lang::De);
        assert_eq!(resolve("system", "de_AT.UTF-8"), Lang::De);
        assert_eq!(resolve("system", "en-US"), Lang::En);
        assert_eq!(resolve("system", "fr"), Lang::En);
        assert_eq!(resolve("system", ""), Lang::En);
        assert_eq!(resolve("de", "en-US"), Lang::De);
        assert_eq!(resolve("en", "de-DE"), Lang::En);
        assert_eq!(resolve("unsinn", "de"), Lang::De);
    }

    #[test]
    fn with_lang_applies_only_inside() {
        // Die globale Sprache bleibt unberührt (Standard Deutsch), parallele Tests merken nichts.
        let inner = with_lang(Lang::En, || (lang(), with_lang(Lang::De, lang), lang()));
        assert_eq!(inner, (Lang::En, Lang::De, Lang::En));
        assert_eq!(lang(), Lang::De);
    }
}
