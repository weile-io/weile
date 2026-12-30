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
//! hatte, und `merge_pending_from` stellt den Ausgangsstand auf den Stand nach der Änderung vor. Für ein Fenster erledigt
//! ist sie dann erst, wenn eine Speicherung gelang und es ein Paar (Marke und Inhalt) bekam, das sie enthält: Bis dahin
//! gölte ihr Zurücknehmen dort als unverändert. Dass ein Fenster sie schon zeigte, wird auch nach einer gescheiterten
//! Speicherung vermerkt; danach wird sie dort nicht noch einmal nachgetragen. Scheitert eine Speicherung, bevor sie hier
//! ankommt, erfährt das niemand.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use weile_core::blocks::{find_mut, TaskEdit};
use weile_core::model::{Block, DocumentHeads, EditedBlock, Heads, SaveBase, SaveResult};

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
    /// Fenster, für die die Änderung noch aussteht, mit den Blöcken, für die sie noch kein Paar mit ihr haben.
    windows: HashMap<String, BTreeMap<String, Waiting>>,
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
}

/// Was ein Fenster von einem Block weiß, solange ihm ein Paar mit der Änderung fehlt.
#[derive(Default, Clone)]
struct Waiting {
    /// Es hat die Änderung schon gezeigt.
    shown: Option<Shown>,
    /// Marke aus `saved` für eine Speicherung, der die Änderung fehlte. `merged` nennt vielleicht dieselbe zusammen mit
    /// ihr; was gilt, sagt darum erst der Inhalt dazu.
    without: Option<Heads>,
    /// Paare aus `merged` oder `get_document`, die es übernommen haben kann.
    offered: Vec<(Heads, Block)>,
}

impl Waiting {
    fn offer(&mut self, mark: &Heads, stored: &Block) {
        if !self.offered.iter().any(|(m, _)| m == mark) {
            let stored = Block {
                children: vec![],
                ..stored.clone()
            };
            self.offered.push((mark.clone(), stored));
        }
    }
}

/// Der Eintrag im Ausgangsstand, mit dem ein Fenster die Änderung sandte (`None`: Es nannte den Block nicht).
type Shown = Option<EditedBlock>;

/// Was sich vor einer Speicherung über eine Änderung an einem Block sagen lässt.
enum Fate {
    /// Das Fenster hat ein Paar mit ihr, oder es hat den Block gelöscht.
    Done,
    Shown(Shown),
    /// Nachgetragen; im Fenster steht der Block noch so.
    Added(Option<Block>),
}

/// Was `merge_pending_from` außer an Blöcken und Ausgangsstand ergab.
#[derive(Default)]
pub struct Merged {
    /// Dem Fenster fehlte etwas: Es ist jetzt in den Blöcken, die es nicht so gesendet hat.
    pub added: bool,
    fates: Vec<(u64, String, Fate)>,
    /// Blöcke, die das Fenster im Ausgangsstand nannte.
    listed: HashSet<String>,
}

#[derive(Default, Clone)]
pub struct OpenDocs(Arc<Mutex<Inner>>);

fn same_block(a: &Block, b: &Block) -> bool {
    a.id == b.id && a.kind == b.kind && a.props == b.props && a.content == b.content
}

fn find<'a>(blocks: &'a [Block], id: &str) -> Option<&'a Block> {
    blocks.iter().find_map(|b| {
        if b.id == id {
            Some(b)
        } else {
            find(&b.children, id)
        }
    })
}

fn all_ids(blocks: &[Block]) -> Vec<String> {
    let own = |b: &Block| std::iter::once(b.id.clone()).chain(all_ids(&b.children));
    blocks.iter().flat_map(own).collect()
}

/// Hängt an, was von `appended` fehlt. `true`: Es war etwas zu tun.
fn append_missing(blocks: &mut Vec<Block>, appended: &[Block]) -> bool {
    let missing = appended.iter().filter(|b| find(blocks, &b.id).is_none());
    let missing: Vec<Block> = missing.cloned().collect();
    let added = !missing.is_empty();
    blocks.extend(missing);
    added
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
    pub fn add_pending(&self, doc: &str, mut op: Op) -> Option<u64> {
        let mut inner = self.0.lock().expect("offene Dokumente");
        let ids = match &op {
            Op::Append(blocks) => all_ids(blocks),
            Op::Task { block_id, .. } => vec![block_id.clone()],
        };
        let waiting = ids.into_iter().map(|id| (id, Waiting::default()));
        let waiting: BTreeMap<String, Waiting> = waiting.collect();
        let windows: HashMap<String, _> = inner
            .open
            .iter()
            .filter(|(_, docs)| docs.contains_key(doc))
            .map(|(w, _)| (w.clone(), waiting.clone()))
            .collect();
        if windows.is_empty() || matches!(&op, Op::Append(b) if b.is_empty()) {
            return None;
        }
        inner.next_id += 1;
        let id = inner.next_id;
        let list = inner.pending.entry(doc.into()).or_default();
        let mut earlier = None;
        if let Op::Task { block_id, edit } = &mut op {
            list.retain_mut(|p| {
                let overtaken = matches!(&p.op, Op::Task { block_id: b, edit: e } if b == block_id && e.same_field(edit));
                if let (true, Op::Task { edit: before, .. }) = (overtaken, &p.op) {
                    edit.include(before);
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
            let direct = direct.filter(|(f, t)| Some(t) == from.as_ref() && *f != from);
            pairs.extend(direct.map(|(f, _)| (f, to.clone())));
        }
        p.steps.insert(block.into(), Step { pairs, to });
    }

    /// Die Speicherung zu `merged` gelang. Für ein Fenster ist eine Änderung erst erledigt, wenn es ein Paar bekam, das
    /// sie enthält.
    pub fn saved(&self, window: &str, doc: &str, merged: &Merged, result: &SaveResult) {
        self.note(window, doc, merged, Some(result));
    }

    /// Die Speicherung zu `merged` scheiterte: Alles steht weiter aus. Was das Fenster schon zeigte, wird aber nicht noch
    /// einmal nachgetragen, sonst drehte die Wiederholung ein Zurücknehmen um.
    pub fn save_failed(&self, window: &str, doc: &str, merged: &Merged) {
        self.note(window, doc, merged, None);
    }

    fn note(&self, window: &str, doc: &str, merged: &Merged, result: Option<&SaveResult>) {
        let mut inner = self.0.lock().expect("offene Dokumente");
        let Some(list) = inner.pending.get_mut(doc) else {
            return;
        };
        for (id, block, fate) in &merged.fates {
            let p = list.iter_mut().find(|p| p.id == *id);
            let Some(blocks) = p.and_then(|p| p.windows.get_mut(window)) else {
                continue;
            };
            let Some(waiting) = blocks.get_mut(block) else {
                continue;
            };
            let named = result.and_then(|r| r.saved.get(block));
            let stand = result.and_then(|r| r.merged.as_ref());
            let stored = stand.and_then(|m| find(&m.blocks, block));
            let done = match fate {
                Fate::Done => result.is_some(),
                Fate::Shown(entry) => {
                    waiting.shown = Some(entry.clone());
                    named.is_some()
                }
                Fate::Added(sent) => {
                    if let Some(mark) = named {
                        waiting.without = Some(mark.clone());
                    }
                    // Drüben zurückgenommen: Dem Fenster fehlt nichts.
                    let same = matches!((sent, stored), (Some(a), Some(b)) if same_block(a, b));
                    named.is_some() && same
                }
            };
            if done {
                blocks.remove(block);
                continue;
            }
            if result.is_some() && merged.listed.contains(block) {
                // Es nannte ein anderes Paar, hat die früheren also nicht übernommen.
                waiting.offered.clear();
            }
            let mark = stand.and_then(|m| m.heads.blocks.get(block));
            if let (Some(mark), Some(stored)) = (mark, stored) {
                waiting.offer(mark, stored);
            }
        }
        inner.drop_finished();
    }

    /// Der Editor in `window` lädt diesen Stand, unter der Sperre der Bibliothek gelesen. Übernimmt er ihn, kennt er die
    /// gespeicherten Änderungen, auch wenn danach noch etwas kam.
    pub fn loaded(&self, window: &str, doc: &str, blocks: &[Block], heads: &DocumentHeads) {
        let mut inner = self.0.lock().expect("offene Dokumente");
        for p in inner.pending.get_mut(doc).into_iter().flatten() {
            for (id, w) in p.windows.get_mut(window).into_iter().flatten() {
                // Ohne Schritt ist die Änderung noch nicht gespeichert und fehlt in diesem Stand.
                let known = p.steps.contains_key(id);
                if let (true, Some(mark), Some(b)) = (known, heads.blocks.get(id), find(blocks, id))
                {
                    w.offer(mark, b);
                }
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
        let mut inner = self.0.lock().expect("offene Dokumente");
        let Some(list) = inner.pending.get_mut(doc) else {
            return;
        };
        for p in list.iter_mut().filter(|p| p.windows.contains_key(window)) {
            let done = match &p.op {
                Op::Append(appended) => !append_missing(blocks, appended),
                Op::Task { block_id, edit } => match find_mut(blocks, block_id) {
                    Some(b) if !edit.is_applied(b) => {
                        edit.apply(b);
                        false
                    }
                    _ => true,
                },
            };
            if done {
                p.windows.remove(window);
            }
        }
        inner.drop_finished();
    }

    /// Wie `merge_pending`, für eine Speicherung mit Ausgangsstand. Kannte der Editor von einem Block alles außer der
    /// ausstehenden Änderung, gehört sie danach zu `base`: Sie zählt dann nicht als seine Eingabe. Vermerkt wird hier
    /// nichts; das tun danach `saved` oder `save_failed`.
    pub fn merge_pending_from(
        &self,
        window: &str,
        doc: &str,
        blocks: &mut Vec<Block>,
        base: &mut SaveBase,
    ) -> Merged {
        let mut merged = Merged::default();
        let inner = self.0.lock().expect("offene Dokumente");
        let Some(list) = inner.pending.get(doc) else {
            return merged;
        };
        let waiting = |p: &Pending| p.windows.get(window).cloned();
        let list: Vec<_> = list
            .iter()
            .filter_map(|p| waiting(p).map(|w| (p, w)))
            .collect();
        let seen = seen(&list, blocks, base);
        let past = |p: &Pending, id: &String| seen.get(id).is_some_and(|at| p.id <= *at);
        // Zurückgenommenes sieht aus wie unverändert; der Editor nennt es darum nicht.
        for (p, waiting) in &list {
            for (id, w) in waiting.iter().filter(|(id, _)| !past(p, id)) {
                p.name_taken_back(id, w, waiting, blocks, base);
            }
        }
        let listed = base.edited.iter().chain(&base.removed);
        let listed: HashMap<String, EditedBlock> =
            listed.map(|e| (e.id.clone(), e.clone())).collect();
        merged.listed = listed.keys().cloned().collect();
        for (p, waiting) in &list {
            let untouched = waiting
                .iter()
                .all(|(id, w)| w.shown.is_none() && !past(p, id) && find(blocks, id).is_none());
            if let (Op::Append(appended), true) = (&p.op, untouched) {
                merged.added |= append_missing(blocks, appended);
                let added = waiting
                    .keys()
                    .map(|id| (p.id, id.clone(), Fate::Added(None)));
                merged.fates.extend(added);
                continue;
            }
            for (id, w) in waiting {
                if past(p, id) {
                    merged.fates.push((p.id, id.clone(), Fate::Done));
                    continue;
                }
                let entry = listed.get(id).cloned();
                p.advance(id, w, entry.as_ref(), base);
                let fate = match (find_mut(blocks, id), &p.op) {
                    (None, _) => Fate::Done,
                    (Some(b), Op::Task { edit, .. })
                        if !edit.is_applied(b) && w.shown.is_none() =>
                    {
                        let sent = b.clone();
                        edit.apply(b);
                        merged.added = true;
                        Fate::Added(Some(sent))
                    }
                    _ => Fate::Shown(entry),
                };
                merged.fates.push((p.id, id.clone(), fate));
            }
        }
        merged
    }
}

/// Je Block die letzte Änderung, die in dem Paar schon steckt, von dem der Editor ausgeht.
fn seen(
    list: &[(&Pending, BTreeMap<String, Waiting>)],
    blocks: &[Block],
    base: &SaveBase,
) -> HashMap<String, u64> {
    let listed = base.edited.iter().chain(&base.removed);
    let listed: HashMap<&str, &EditedBlock> = listed.map(|e| (e.id.as_str(), e)).collect();
    let mut out = HashMap::new();
    for (p, waiting) in list {
        for (id, w) in waiting {
            let has = match listed.get(id.as_str()) {
                Some(e) => p.is_in(e, w),
                // Nicht genannt heißt: Er zeigt, was in seinem Paar steht.
                None => find(blocks, id)
                    .is_some_and(|b| w.offered.iter().any(|(_, stored)| same_block(b, stored))),
            };
            if has {
                out.insert(id.clone(), p.id);
            }
        }
    }
    out
}

impl Pending {
    /// Steckt die Änderung schon in diesem Paar?
    fn is_in(&self, e: &EditedBlock, w: &Waiting) -> bool {
        let (Some(heads), Op::Task { edit, .. }) = (&e.heads, &self.op) else {
            // Einen angehängten Block kennt der Editor erst mit einer Marke.
            return e.heads.is_some();
        };
        let offered = w.offered.iter().find(|(m, _)| m == heads);
        if w.without.as_ref() == Some(heads) {
            let before = e.before.as_ref();
            return before.is_some_and(|b| {
                edit.is_applied(b) || offered.is_some_and(|(_, stored)| same_block(b, stored))
            });
        }
        let step = self.steps.get(&e.id);
        let loaded = step.is_some_and(|s| s.to == *heads && s.find(&e.heads, w).is_none());
        offered.is_some() || loaded
    }

    /// Der Editor zeigte die Änderung, bekam aber kein Paar mit ihr, und der Block steht jetzt wieder da wie in seinem
    /// alten Paar (ein angehängter fehlt): Nennt ihn in `base`, damit das als Eingabe zählt.
    fn name_taken_back(
        &self,
        id: &str,
        w: &Waiting,
        waiting: &BTreeMap<String, Waiting>,
        blocks: &[Block],
        base: &mut SaveBase,
    ) {
        if base.edited.iter().chain(&base.removed).any(|e| e.id == id) {
            return;
        }
        match (&self.op, find(blocks, id)) {
            (Op::Append(_), None) => {
                // Eingefügt werden alle Blöcke zusammen.
                let shown =
                    |(id, w): (&String, &Waiting)| w.shown.is_some() || find(blocks, id).is_some();
                if waiting.iter().any(shown) {
                    base.removed.push(EditedBlock {
                        id: id.into(),
                        heads: None,
                        before: None,
                    });
                }
            }
            (Op::Task { edit, .. }, Some(b)) if !edit.is_applied(b) => {
                if let Some(Some(e)) = &w.shown {
                    if e.before
                        .as_ref()
                        .is_some_and(|before| same_block(b, before))
                    {
                        base.edited.push(e.clone());
                    }
                }
            }
            _ => {}
        }
    }

    /// Fehlt dem Block in `base` nur diese Änderung, stellt es ihn auf den Stand mit ihr vor: Marke und Inhalt.
    /// `sent`: der Eintrag, wie der Editor ihn sandte.
    fn advance(&self, id: &str, w: &Waiting, sent: Option<&EditedBlock>, base: &mut SaveBase) {
        let mut listed = base.edited.iter_mut().chain(&mut base.removed);
        let Some(e) = listed.find(|e| e.id == id) else {
            return;
        };
        let to = self.steps.get(id).and_then(|s| s.find(&e.heads, w));
        match (&self.op, &mut e.before) {
            (Op::Task { edit, .. }, Some(before)) => {
                // Kam etwas dazwischen, bleibt die Marke; gezeigt hat er die Änderung trotzdem.
                let shown = w.shown.as_ref().and_then(Option::as_ref);
                let shown = shown.is_some_and(|s| sent.is_some_and(|e| e.heads == s.heads));
                if to.is_some() || shown {
                    edit.apply(before);
                }
            }
            (Op::Append(blocks), before @ None) if to.is_some() => {
                *before = find(blocks, id).cloned()
            }
            _ => return,
        }
        if let Some(to) = to {
            e.heads = Some(to.clone());
        }
    }
}

impl Step {
    fn find<'a>(&'a self, heads: &Option<Heads>, w: &'a Waiting) -> Option<&'a Heads> {
        let pair = self.pairs.iter().find(|(f, _)| f == heads);
        let same = || w.without.as_ref().filter(|h| heads.as_ref() == Some(h));
        pair.map(|(_, t)| t).or_else(same)
    }
}

impl Inner {
    /// Ein Fenster hat `doc` (oder alles) geschlossen: dort steht nichts mehr aus.
    fn forget(&mut self, window: &str, doc: Option<&str>) {
        for (d, list) in &mut self.pending {
            if doc.is_none_or(|x| x == d) {
                list.iter_mut().for_each(|p| {
                    p.windows.remove(window);
                });
            }
        }
        self.drop_finished();
    }

    /// Änderungen, die in keinem Fenster mehr ausstehen, fallen weg.
    fn drop_finished(&mut self) {
        self.pending.retain(|_, list| {
            for p in list.iter_mut() {
                p.windows.retain(|_, blocks| !blocks.is_empty());
            }
            list.retain(|p| !p.windows.is_empty());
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

    /// Erst der Titel, dann die Tags desselben Links: Dem Editor fehlt danach beides.
    #[test]
    fn edits_of_a_link_add_up() {
        use weile_core::blocks::LinkEdit;
        let link = |title: Option<&str>, tags: Option<&str>| Op::Task {
            block_id: "l".into(),
            edit: TaskEdit::Link {
                link: LinkEdit {
                    title: title.map(Into::into),
                    description: None,
                    tags: tags.map(|t| vec![t.into()]),
                },
            },
        };
        let o = OpenDocs::default();
        o.open("doc-1", "a");
        o.add_pending("a", link(Some("Titel"), None));
        o.add_pending("a", link(None, Some("verein")));
        let mut stale: Vec<Block> = serde_json::from_value(serde_json::json!([{
            "id": "l", "type": "bookmark", "props": {"url": "https://a.example", "title": "", "description": "selbst"},
        }]))
        .unwrap();
        o.merge_pending("doc-1", "a", &mut stale);
        assert_eq!(
            stale[0].props,
            serde_json::json!({"url": "https://a.example", "title": "Titel", "description": "selbst", "tags": "verein"})
        );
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
