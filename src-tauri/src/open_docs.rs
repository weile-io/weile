//! Welche Dokumente gerade in einem Editor offen sind, je Fenster.
//!
//! Ein KI-Agent darf ein offenes Dokument nicht ändern: Der Editor hält den ganzen Stand und
//! würde die Änderung beim nächsten Speichern überschreiben (siehe `weile_mcp::edit`). Die
//! Oberfläche meldet ein Dokument an, bevor sie es lädt, und ab, nachdem ihre letzte Speicherung
//! durch ist. Schließt ein Fenster, fallen seine Anmeldungen weg.
//!
//! Ausnahme: Blöcke ans Ende hängen („Neue Aufgabe“) geht auch bei offenen Dokumenten. Die Blöcke
//! werden gespeichert und gelten für jedes Fenster, in dem das Dokument offen ist, als
//! *ausstehend*: Fehlen sie in einer Speicherung dieses Fensters (sein Editor kannte sie noch
//! nicht), hängt `merge_pending` sie wieder an. Enthält eine Speicherung sie, kennt der Editor sie
//! – ab dann gilt wieder sein Stand, auch wenn man sie dort löscht. Der Editor fügt sie beim
//! Ereignis `blocks-appended` selbst ein und speichert sofort.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use weile_core::model::Block;

#[derive(Default)]
struct Inner {
    /// Fenster → Dokument → Anzahl der Anmeldungen (dasselbe Dokument kann zweimal offen sein).
    open: HashMap<String, HashMap<String, usize>>,
    /// Dokument → angehängte Blöcke, die noch nicht jedes Fenster gespeichert hat.
    pending: HashMap<String, Vec<Pending>>,
}

struct Pending {
    blocks: Vec<Block>,
    /// Fenster, deren Editor die Blöcke noch nicht gespeichert hat.
    windows: HashSet<String>,
}

#[derive(Default, Clone)]
pub struct OpenDocs(Arc<Mutex<Inner>>);

fn contains_id(blocks: &[Block], id: &str) -> bool {
    blocks
        .iter()
        .any(|b| b.id == id || contains_id(&b.children, id))
}

impl OpenDocs {
    pub fn open(&self, window: &str, doc: &str) {
        let mut inner = self.0.lock().expect("offene Dokumente");
        *inner
            .open
            .entry(window.into())
            .or_default()
            .entry(doc.into())
            .or_default() += 1;
    }

    pub fn close(&self, window: &str, doc: &str) {
        let mut inner = self.0.lock().expect("offene Dokumente");
        let mut gone = false;
        if let Some(docs) = inner.open.get_mut(window) {
            if let Some(n) = docs.get_mut(doc) {
                *n -= 1;
                if *n == 0 {
                    docs.remove(doc);
                    gone = true;
                }
            }
            if docs.is_empty() {
                inner.open.remove(window);
            }
        }
        if gone {
            inner.forget(window, Some(doc));
        }
    }

    pub fn close_window(&self, window: &str) {
        let mut inner = self.0.lock().expect("offene Dokumente");
        inner.open.remove(window);
        inner.forget(window, None);
    }

    pub fn is_open(&self, doc: &str) -> bool {
        self.0
            .lock()
            .map(|m| m.open.values().any(|docs| docs.contains_key(doc)))
            // Im Zweifel als offen behandeln: dann ändert der Agent nichts.
            .unwrap_or(true)
    }

    /// Vor dem Speichern angehängter Blöcke: ausstehend für jedes Fenster, das `doc` offen hat.
    pub fn add_pending(&self, doc: &str, blocks: &[Block]) {
        let mut inner = self.0.lock().expect("offene Dokumente");
        let windows: HashSet<String> = inner
            .open
            .iter()
            .filter(|(_, docs)| docs.contains_key(doc))
            .map(|(w, _)| w.clone())
            .collect();
        if windows.is_empty() || blocks.is_empty() {
            return;
        }
        inner.pending.entry(doc.into()).or_default().push(Pending {
            blocks: blocks.to_vec(),
            windows,
        });
    }

    /// Speichern ist gescheitert: die Blöcke sind nicht mehr ausstehend.
    pub fn cancel_pending(&self, doc: &str, blocks: &[Block]) {
        let Some(first) = blocks.first() else { return };
        let mut inner = self.0.lock().expect("offene Dokumente");
        if let Some(list) = inner.pending.get_mut(doc) {
            list.retain(|p| p.blocks.first().map(|b| &b.id) != Some(&first.id));
            if list.is_empty() {
                inner.pending.remove(doc);
            }
        }
    }

    /// Vor dem Speichern eines Editor-Stands aus `window`: Fehlen ausstehende Blöcke, werden sie
    /// wieder angehängt; sind sie alle da, kennt dieses Fenster sie und sie sind für es erledigt.
    pub fn merge_pending(&self, window: &str, doc: &str, blocks: &mut Vec<Block>) {
        let mut inner = self.0.lock().expect("offene Dokumente");
        let Some(list) = inner.pending.get_mut(doc) else {
            return;
        };
        for p in list.iter_mut().filter(|p| p.windows.contains(window)) {
            let missing: Vec<&Block> = p
                .blocks
                .iter()
                .filter(|b| !contains_id(blocks, &b.id))
                .collect();
            if missing.is_empty() {
                p.windows.remove(window);
            } else {
                blocks.extend(missing.into_iter().cloned());
            }
        }
        list.retain(|p| !p.windows.is_empty());
        if list.is_empty() {
            inner.pending.remove(doc);
        }
    }
}

impl Inner {
    /// Ein Fenster hat `doc` (oder alles) geschlossen: dort steht nichts mehr aus.
    fn forget(&mut self, window: &str, doc: Option<&str>) {
        self.pending.retain(|d, list| {
            if doc.is_none_or(|x| x == d) {
                list.iter_mut().for_each(|p| {
                    p.windows.remove(window);
                });
                list.retain(|p| !p.windows.is_empty());
            }
            !list.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::OpenDocs;
    use weile_core::model::Block;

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

    fn block(id: &str) -> Block {
        serde_json::from_value(serde_json::json!({"id": id, "type": "paragraph"})).unwrap()
    }
    fn ids(blocks: &[Block]) -> Vec<&str> {
        blocks.iter().map(|b| b.id.as_str()).collect()
    }

    #[test]
    fn pending_blocks_survive_stale_saves_until_the_window_saved_them() {
        let o = OpenDocs::default();
        o.add_pending("a", &[block("t")]); // nicht offen: nichts ausstehend
        let mut saved = vec![block("x")];
        o.merge_pending("main", "a", &mut saved);
        assert_eq!(ids(&saved), ["x"]);

        o.open("main", "a");
        o.open("doc-1", "a");
        o.add_pending("a", &[block("t")]);
        // Alter Stand aus „main“: die Aufgabe kommt wieder dazu.
        let mut stale = vec![block("x")];
        o.merge_pending("main", "a", &mut stale);
        assert_eq!(ids(&stale), ["x", "t"]);
        // Der Editor hat sie eingefügt (auch eingerückt) und gespeichert: für „main“ erledigt.
        let mut nested = vec![block("x")];
        nested[0].children.push(block("t"));
        o.merge_pending("main", "a", &mut nested);
        // Danach darf man sie in „main“ löschen.
        let mut deleted = vec![block("x")];
        o.merge_pending("main", "a", &mut deleted);
        assert_eq!(ids(&deleted), ["x"]);
        // „doc-1“ kannte sie noch nicht; schließt es das Dokument, steht nichts mehr aus.
        let mut other = vec![block("x")];
        o.merge_pending("doc-1", "a", &mut other);
        assert_eq!(ids(&other), ["x", "t"]);
        o.close("doc-1", "a");
        let mut other = vec![block("x")];
        o.merge_pending("doc-1", "a", &mut other);
        assert_eq!(ids(&other), ["x"]);
    }

    #[test]
    fn closing_the_window_or_a_failed_save_clears_pending() {
        let o = OpenDocs::default();
        o.open("main", "a");
        o.add_pending("a", &[block("t")]);
        o.close_window("main");
        let mut saved = vec![];
        o.merge_pending("main", "a", &mut saved);
        assert!(saved.is_empty());

        o.open("main", "a");
        o.add_pending("a", &[block("u")]);
        o.cancel_pending("a", &[block("u")]);
        o.merge_pending("main", "a", &mut saved);
        assert!(saved.is_empty());
    }
}
