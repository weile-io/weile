//! Welche Dokumente gerade in einem Editor offen sind, je Fenster.
//!
//! Ein KI-Agent darf ein offenes Dokument nicht ändern: Der Editor hält den ganzen Stand und
//! würde die Änderung beim nächsten Speichern überschreiben (siehe `weile_mcp::edit`). Die
//! Oberfläche meldet ein Dokument an, bevor sie es lädt, und ab, nachdem ihre letzte Speicherung
//! durch ist. Schließt ein Fenster, fallen seine Anmeldungen weg.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Fenster → Dokument → Anzahl der Anmeldungen (dasselbe Dokument kann zweimal offen sein).
#[derive(Default, Clone)]
pub struct OpenDocs(Arc<Mutex<HashMap<String, HashMap<String, usize>>>>);

impl OpenDocs {
    pub fn open(&self, window: &str, doc: &str) {
        let mut map = self.0.lock().expect("offene Dokumente");
        *map.entry(window.into())
            .or_default()
            .entry(doc.into())
            .or_default() += 1;
    }

    pub fn close(&self, window: &str, doc: &str) {
        let mut map = self.0.lock().expect("offene Dokumente");
        if let Some(docs) = map.get_mut(window) {
            if let Some(n) = docs.get_mut(doc) {
                *n -= 1;
                if *n == 0 {
                    docs.remove(doc);
                }
            }
            if docs.is_empty() {
                map.remove(window);
            }
        }
    }

    pub fn close_window(&self, window: &str) {
        self.0.lock().expect("offene Dokumente").remove(window);
    }

    pub fn is_open(&self, doc: &str) -> bool {
        self.0
            .lock()
            .map(|m| m.values().any(|docs| docs.contains_key(doc)))
            // Im Zweifel als offen behandeln: dann ändert der Agent nichts.
            .unwrap_or(true)
    }
}

#[cfg(test)]
mod tests {
    use super::OpenDocs;

    #[test]
    fn counts_per_window_and_forgets_closed_windows() {
        let o = OpenDocs::default();
        o.open("main", "a");
        o.open("main", "a");
        o.open("doc-1", "b");
        o.close("main", "a");
        assert!(o.is_open("a"));
        o.close("main", "a");
        assert!(!o.is_open("a"));
        o.close("main", "a"); // doppelt abmelden schadet nicht
        assert!(o.is_open("b"));
        o.close_window("doc-1");
        assert!(!o.is_open("b"));
    }
}
