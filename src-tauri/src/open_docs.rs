//! Welche Dokumente gerade in einem Editor offen sind, je Fenster.
//!
//! Ein KI-Agent darf ein offenes Dokument nicht ändern: Der Editor hält den ganzen Stand und
//! würde die Änderung beim nächsten Speichern überschreiben (siehe `weile_mcp::edit`). Die
//! Oberfläche meldet ein Dokument an, bevor sie es lädt, und ab, nachdem ihre letzte Speicherung
//! durch ist. Schließt ein Fenster, fallen seine Anmeldungen weg.
//!
//! Ausnahmen, die auch bei offenen Dokumenten gehen: Blöcke ans Ende hängen („Neue Aufgabe“) und
//! Phase oder Fälligkeit einer Aufgabe ändern (Aufgabenliste, Board, Archivieren). Die Änderung
//! wird gespeichert und gilt für jedes Fenster, in dem das Dokument offen ist, als *ausstehend*:
//! Fehlt sie in einer Speicherung dieses Fensters (sein Editor kannte sie noch nicht), trägt
//! `merge_pending` sie nach – angehängte Blöcke als Ganzes, Aufgaben-Änderungen als Änderung, damit
//! gleichzeitig getippter Text im selben Block bleibt. Enthält eine Speicherung sie, kennt der
//! Editor sie; ab dann gilt wieder sein Stand. Der Editor übernimmt sie beim Ereignis
//! `blocks-appended` bzw. `task-edited` selbst und speichert sofort.
//!
//! Speichert der Editor mit Ausgangsstand (`SaveBase`), wäre die ausstehende Änderung für den Kern eine ihm
//! unbekannte Fassung und im Gesendeten seine Eingabe. Darum merkt sich jede, welche Marke der Block davor und danach
//! hatte, und `merge_pending_from` stellt den Ausgangsstand auf den Stand nach der Änderung vor.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use weile_core::blocks::{find_mut, TaskEdit};
use weile_core::model::{Block, Heads, SaveBase};

#[derive(Default)]
struct Inner {
    /// Fenster → Dokument → Anzahl der Anmeldungen (dasselbe Dokument kann zweimal offen sein).
    open: HashMap<String, HashMap<String, usize>>,
    /// Dokument → Änderungen, die noch nicht jedes Fenster gespeichert hat.
    pending: HashMap<String, Vec<Pending>>,
    next_id: u64,
}

/// Eine Änderung von außerhalb des Editors.
#[derive(Clone)]
pub enum Op {
    Append(Vec<Block>),
    Task { block_id: String, edit: TaskEdit },
}

struct Pending {
    id: u64,
    op: Op,
    /// Fenster, deren Editor die Änderung noch nicht gespeichert hat.
    windows: HashSet<String>,
    /// Je Block, was die Änderung an seiner Marke änderte; leer, solange sie nicht gespeichert ist.
    steps: HashMap<String, Step>,
    /// Schritt einer überholten Änderung desselben Merkmals, bis der eigene feststeht.
    earlier: Option<Step>,
}

/// Der Weg eines Blocks über eine Änderung hinweg.
struct Step {
    /// Marke eines Editors, der die Änderung nicht kennt (`None`: auch den Block nicht) → Marke desselben Stands mit
    /// ihr. Gilt nur, wenn dazwischen nichts anderes ankam.
    pairs: Vec<(Option<Heads>, Heads)>,
    /// Marke gleich nach der Änderung.
    to: Heads,
    /// Marken aus `saved` für Speicherungen, denen die Änderung fehlte. `merged` nennt dieselben zusammen mit ihr; was
    /// gilt, sagt darum erst der Inhalt dazu.
    without: Vec<Heads>,
}

impl Step {
    fn find<'a>(&'a self, heads: &'a Option<Heads>) -> Option<&'a Heads> {
        let pair = self.pairs.iter().find(|(f, _)| f == heads);
        let same = || heads.as_ref().filter(|h| self.without.contains(h));
        pair.map(|(_, t)| t).or_else(same)
    }
}

/// Was `merge_pending_from` außer an Blöcken und Ausgangsstand ergab.
#[derive(Default)]
pub struct Merged {
    /// Dem Fenster fehlte etwas: Es ist jetzt in den Blöcken, die es nicht so gesendet hat.
    pub added: bool,
    /// Marken von Blöcken, die genau so gesendet wurden, wie der vorgestellte Ausgangsstand sie zeigt.
    pub known: HashMap<String, Heads>,
    /// Nachgetragene Aufgaben-Änderungen mit ihrem Block, für `saved_without`.
    unknown: Vec<(u64, String)>,
}

#[derive(Default, Clone)]
pub struct OpenDocs(Arc<Mutex<Inner>>);

fn same_block(a: &Block, b: &Block) -> bool {
    a.id == b.id && a.kind == b.kind && a.props == b.props && a.content == b.content
}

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

    /// Was irgendwo offen ist (Dokumente und Personen).
    pub fn open_ids(&self) -> HashSet<String> {
        let inner = self.0.lock().expect("offene Dokumente");
        inner
            .open
            .values()
            .flat_map(|d| d.keys().cloned())
            .collect()
    }

    /// Vor dem Speichern einer Änderung: ausstehend für jedes Fenster, das `doc` offen hat.
    /// Gibt eine Kennung für `cancel_pending` zurück (`None`: niemand hat es offen). Eine frühere
    /// Änderung desselben Merkmals derselben Aufgabe ist damit überholt und fällt weg.
    pub fn add_pending(&self, doc: &str, op: Op) -> Option<u64> {
        let mut inner = self.0.lock().expect("offene Dokumente");
        let windows: HashSet<String> = inner
            .open
            .iter()
            .filter(|(_, docs)| docs.contains_key(doc))
            .map(|(w, _)| w.clone())
            .collect();
        if windows.is_empty() || matches!(&op, Op::Append(b) if b.is_empty()) {
            return None;
        }
        inner.next_id += 1;
        let id = inner.next_id;
        let list = inner.pending.entry(doc.into()).or_default();
        let mut earlier = None;
        if let Op::Task { block_id, edit } = &op {
            list.retain_mut(|p| {
                let overtaken = matches!(&p.op, Op::Task { block_id: b, edit: e } if b == block_id && e.same_field(edit));
                if overtaken {
                    earlier = p.steps.remove(block_id);
                }
                !overtaken
            });
        }
        list.push(Pending {
            id,
            op,
            windows,
            steps: HashMap::new(),
            earlier,
        });
        Some(id)
    }

    /// Nach dem Speichern der Änderung `id`, unter derselben Sperre der Bibliothek: je Block seine Marke davor und
    /// danach.
    pub fn note_step(&self, doc: &str, id: u64, block: &str, from: Option<Heads>, to: Heads) {
        let mut inner = self.0.lock().expect("offene Dokumente");
        let list = inner.pending.get_mut(doc);
        let Some(p) = list.and_then(|l| l.iter_mut().find(|p| p.id == id)) else {
            return;
        };
        let mut pairs = vec![(from.clone(), to.clone())];
        if let Some(earlier) = p.earlier.take() {
            // Folgte diese Änderung direkt auf die überholte, führt der Weg über beide.
            let direct = earlier.pairs.into_iter();
            let direct = direct.filter(|(_, t)| Some(t) == from.as_ref());
            pairs.extend(direct.map(|(f, _)| (f, to.clone())));
        }
        let step = Step {
            pairs,
            to,
            without: vec![],
        };
        p.steps.insert(block.into(), step);
    }

    /// Gespeichert, was `merge_pending_from` nachtrug. Bleibt der Editor bei seinem Inhalt, bekommt er für den Block
    /// die Marke aus `saved`, obwohl ihm die Änderung noch fehlt.
    pub fn saved_without(&self, doc: &str, merged: &Merged, saved: &BTreeMap<String, Heads>) {
        let mut inner = self.0.lock().expect("offene Dokumente");
        let Some(list) = inner.pending.get_mut(doc) else {
            return;
        };
        for (id, block) in &merged.unknown {
            let step = list.iter_mut().find(|p| p.id == *id);
            let step = step.and_then(|p| p.steps.get_mut(block));
            if let (Some(step), Some(mark)) = (step, saved.get(block)) {
                step.without.push(mark.clone());
            }
        }
    }

    /// Speichern ist gescheitert: die Änderung ist nicht mehr ausstehend.
    pub fn cancel_pending(&self, doc: &str, id: Option<u64>) {
        let Some(id) = id else { return };
        let mut inner = self.0.lock().expect("offene Dokumente");
        if let Some(list) = inner.pending.get_mut(doc) {
            list.retain(|p| p.id != id);
            if list.is_empty() {
                inner.pending.remove(doc);
            }
        }
    }

    /// Vor dem Speichern eines Editor-Stands aus `window`: Fehlt eine ausstehende Änderung, wird
    /// sie nachgetragen; ist sie schon drin, kennt dieses Fenster sie und sie ist für es erledigt.
    /// Hat der Editor die Aufgabe inzwischen gelöscht, ist die Änderung ebenfalls erledigt.
    pub fn merge_pending(&self, window: &str, doc: &str, blocks: &mut Vec<Block>) {
        self.merge(window, doc, blocks, None);
    }

    /// Wie `merge_pending`, für eine Speicherung mit Ausgangsstand. Kannte der Editor von einem Block alles außer der
    /// ausstehenden Änderung, gehört sie danach zu `base`: Sie zählt dann nicht als seine Eingabe.
    pub fn merge_pending_from(
        &self,
        window: &str,
        doc: &str,
        blocks: &mut Vec<Block>,
        base: &mut SaveBase,
    ) -> Merged {
        self.merge(window, doc, blocks, Some(base))
    }

    fn merge(
        &self,
        window: &str,
        doc: &str,
        blocks: &mut Vec<Block>,
        mut base: Option<&mut SaveBase>,
    ) -> Merged {
        let mut merged = Merged::default();
        let mut inner = self.0.lock().expect("offene Dokumente");
        let Some(list) = inner.pending.get_mut(doc) else {
            return merged;
        };
        let seen = base.as_deref().map(|b| seen(list, b)).unwrap_or_default();
        let mut moved = HashSet::new();
        for p in list.iter_mut().filter(|p| p.windows.contains(window)) {
            if let Some(base) = base.as_deref_mut() {
                moved.extend(p.advance(base));
            }
            let done = match &p.op {
                Op::Append(appended) => {
                    let missing: Vec<&Block> = appended
                        .iter()
                        .filter(|b| !contains_id(blocks, &b.id))
                        .collect();
                    let done = missing.is_empty();
                    blocks.extend(missing.into_iter().cloned());
                    done
                }
                // Der Editor hat sie aus einem Ergebnis übernommen; was er zeigt, gilt.
                Op::Task { block_id, .. } if seen.get(block_id).is_some_and(|at| p.id <= *at) => {
                    true
                }
                Op::Task { block_id, edit } => match find_mut(blocks, block_id) {
                    None => true,
                    Some(b) if edit.is_applied(b) => true,
                    Some(b) => {
                        edit.apply(b);
                        merged.unknown.push((p.id, block_id.clone()));
                        false
                    }
                },
            };
            merged.added |= !done;
            if done {
                p.windows.remove(window);
            }
        }
        list.retain(|p| !p.windows.is_empty());
        if list.is_empty() {
            inner.pending.remove(doc);
        }
        for e in base.iter().flat_map(|b| &b.edited) {
            let as_sent = moved.contains(&e.id) && merged.unknown.iter().all(|(_, b)| *b != e.id);
            if let (true, Some(before), Some(heads)) = (as_sent, &e.before, &e.heads) {
                if find_mut(blocks, &e.id).is_some_and(|b| same_block(b, before)) {
                    merged.known.insert(e.id.clone(), heads.clone());
                }
            }
        }
        merged
    }
}

/// Je Block die letzte Änderung, nach der der Editor ihn schon geladen oder übernommen hat.
fn seen(list: &[Pending], base: &SaveBase) -> HashMap<String, u64> {
    let mut out = HashMap::new();
    for e in base.edited.iter().chain(&base.removed) {
        let after = |p: &&Pending| {
            let (Some(step), Some(heads)) = (p.steps.get(&e.id), &e.heads) else {
                return false;
            };
            let shown = matches!((&p.op, &e.before), (Op::Task { edit, .. }, Some(b)) if edit.is_applied(b));
            (step.to == *heads && step.find(&e.heads).is_none())
                || (step.without.contains(heads) && shown)
        };
        if let Some(p) = list.iter().rfind(after) {
            out.insert(e.id.clone(), p.id);
        }
    }
    out
}

impl Pending {
    /// Stellt die Blöcke in `base`, denen nur diese Änderung fehlt, auf den Stand mit ihr vor: Marke und Inhalt.
    fn advance(&self, base: &mut SaveBase) -> Vec<String> {
        let mut moved = Vec::new();
        for e in base.edited.iter_mut().chain(&mut base.removed) {
            let step = self.steps.get(&e.id);
            let Some(to) = step.and_then(|s| s.find(&e.heads)) else {
                continue;
            };
            match (&self.op, &mut e.before) {
                (Op::Task { edit, .. }, Some(before)) => edit.apply(before),
                (Op::Append(blocks), before @ None) => {
                    *before = find_mut(&mut blocks.clone(), &e.id).cloned();
                }
                _ => continue,
            }
            e.heads = Some(to.clone());
            moved.push(e.id.clone());
        }
        moved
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
    use super::{Op, OpenDocs};
    use weile_core::blocks::{TaskEdit, TaskStatus};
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
        assert_eq!(o.add_pending("a", Op::Append(vec![block("t")])), None); // nicht offen
        let mut saved = vec![block("x")];
        o.merge_pending("main", "a", &mut saved);
        assert_eq!(ids(&saved), ["x"]);

        o.open("main", "a");
        o.open("doc-1", "a");
        o.add_pending("a", Op::Append(vec![block("t")]));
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
        o.add_pending("a", Op::Append(vec![block("t")]));
        o.close_window("main");
        let mut saved = vec![];
        o.merge_pending("main", "a", &mut saved);
        assert!(saved.is_empty());

        o.open("main", "a");
        let id = o.add_pending("a", Op::Append(vec![block("u")]));
        o.cancel_pending("a", id);
        o.merge_pending("main", "a", &mut saved);
        assert!(saved.is_empty());
    }

    fn task(id: &str, text: &str, checked: bool) -> Block {
        serde_json::from_value(serde_json::json!({
            "id": id, "type": "checkListItem", "props": {"checked": checked},
            "content": [{"type": "text", "text": text, "styles": {}}],
        }))
        .unwrap()
    }
    fn status(blocks: &[Block]) -> (bool, String) {
        let b = &blocks[0];
        (
            b.props["checked"].as_bool().unwrap(),
            b.content.as_ref().unwrap()[0]["text"]
                .as_str()
                .unwrap()
                .into(),
        )
    }
    fn closed() -> Op {
        Op::Task {
            block_id: "t".into(),
            edit: TaskEdit::Status {
                status: TaskStatus::Closed,
            },
        }
    }

    #[test]
    fn task_edits_are_reapplied_without_losing_typed_text() {
        let o = OpenDocs::default();
        o.open("doc-1", "a");
        o.add_pending("a", closed());
        // Der Editor in „doc-1“ kannte den Haken nicht, hat aber im selben Block getippt.
        let mut stale = vec![task("t", "Milch und Brot", false)];
        o.merge_pending("doc-1", "a", &mut stale);
        assert_eq!(status(&stale), (true, "Milch und Brot".into()));
        // Er hat das Ereignis übernommen und gespeichert: erledigt; danach darf er den Haken lösen.
        let mut synced = vec![task("t", "Milch und Brot", true)];
        o.merge_pending("doc-1", "a", &mut synced);
        let mut unchecked = vec![task("t", "Milch und Brot", false)];
        o.merge_pending("doc-1", "a", &mut unchecked);
        assert_eq!(status(&unchecked), (false, "Milch und Brot".into()));
    }

    #[test]
    fn a_later_edit_of_the_same_field_replaces_the_earlier_one() {
        let o = OpenDocs::default();
        o.open("doc-1", "a");
        o.add_pending("a", closed());
        o.add_pending(
            "a",
            Op::Task {
                block_id: "t".into(),
                edit: TaskEdit::Status {
                    status: TaskStatus::Open,
                },
            },
        );
        // Abgehakt und gleich wieder geöffnet: der Editor mit „offen“ ist auf dem Stand.
        let mut open = vec![task("t", "x", false)];
        o.merge_pending("doc-1", "a", &mut open);
        // Hakt er danach selbst ab, bleibt das so (nichts steht mehr aus).
        let mut checked = vec![task("t", "x", true)];
        o.merge_pending("doc-1", "a", &mut checked);
        assert_eq!(status(&checked), (true, "x".into()));
    }

    #[test]
    fn a_task_deleted_in_the_editor_ends_the_edit() {
        let o = OpenDocs::default();
        o.open("doc-1", "a");
        o.add_pending("a", closed());
        let mut without = vec![block("x")];
        o.merge_pending("doc-1", "a", &mut without);
        assert_eq!(ids(&without), ["x"]);
        let mut back = vec![task("t", "x", false)]; // z. B. per Rückgängig zurück
        o.merge_pending("doc-1", "a", &mut back);
        assert_eq!(status(&back), (false, "x".into()));
    }
}
