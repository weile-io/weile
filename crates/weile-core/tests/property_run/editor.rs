//! Ein offener Editor: merkt sich je Block, was er zeigte und kannte, und speichert mit `SaveBase`.
//! Genutzt von `sync_open_editor.rs` und den Eigenschaftstests.

#![allow(dead_code)]

use std::collections::BTreeMap;

use serde_json::{json, Value};
use weile_core::*;

/// Arten, deren Inhalt eine Datei ist (`props.url`).
pub fn is_file(kind: &str) -> bool {
    matches!(kind, "image" | "video" | "file")
}

/// Kann der Editor den Block laden? Von `blocks::fits` unabhängig aufgeschrieben, nur für die Arten der Tests.
pub fn loadable(kind: &str, content: &Value) -> bool {
    let items = content.as_array();
    match kind {
        "table" => content["type"] == "tableContent",
        "divider" => content.is_null(),
        kind if is_file(kind) => content.is_null(),
        "codeBlock" => items.is_some_and(|l| {
            let plain = |i: &Value| i["type"] == "text" && i["styles"] == json!({});
            l.iter().all(plain)
        }),
        _ => items.is_some(),
    }
}

/// Alle Blöcke und alles, was zur Wahl steht, lässt sich laden.
pub fn check_loadable(s: &Store) -> std::result::Result<(), String> {
    let check = |place: &str, b: &Block| {
        let content = b.content.clone().unwrap_or(Value::Null);
        // Eine Adresse an einem Block ohne Datei wäre nirgends zu sehen.
        let url = b.props.get("url").is_some_and(|u| u != "");
        match loadable(&b.kind, &content) && (is_file(&b.kind) || !url) {
            true => Ok(()),
            false => Err(format!("{place}: nicht ladbar: {b:?}")),
        }
    };
    for m in s.list_all_documents().unwrap() {
        for b in flat(&s.get_document(&m.id).unwrap().blocks) {
            check(&m.id, &b)?;
        }
    }
    for v in s.conflict_views(None).unwrap() {
        for b in v.sides.iter().filter_map(|x| x.block.as_ref()) {
            check("zur Wahl", b)?;
        }
    }
    Ok(())
}

/// Marke und gezeigter Inhalt eines Blocks (`None`: hier entfernt).
type Known = (Option<Heads>, Option<Block>);

#[derive(Clone)]
pub struct Editor {
    pub id: String,
    /// Was der Editor gerade zeigt.
    pub blocks: Vec<Block>,
    known: BTreeMap<String, Known>,
    /// Köpfe je Block, wie beim Laden oder Übernehmen gezeigt. Anders als `known` nie aus `saved`: Daran prüfen die
    /// Eigenschaftstests, was dieser Editor gesehen hat.
    pub seen: BTreeMap<String, Heads>,
    /// Zuletzt entfernte Blöcke, fürs Rückgängigmachen.
    gone: Vec<Block>,
    /// Was dieser Editor zeigte und selbst überschrieb.
    over: Vec<Block>,
    order: Vec<(String, String)>,
    pub meta: Heads,
    structure: Heads,
}

/// Blöcke ohne Kinder, in Dokument-Reihenfolge.
pub fn flat(blocks: &[Block]) -> Vec<Block> {
    let mut out = vec![];
    for b in blocks {
        out.push(Block {
            children: vec![],
            ..b.clone()
        });
        out.extend(flat(&b.children));
    }
    out
}

/// Reihenfolge und Einrückung: (Elternteil, Block) in Vorordnung.
fn order(blocks: &[Block]) -> Vec<(String, String)> {
    fn walk(blocks: &[Block], parent: &str, out: &mut Vec<(String, String)>) {
        for b in blocks {
            out.push((parent.into(), b.id.clone()));
            walk(&b.children, &b.id, out);
        }
    }
    let mut out = vec![];
    walk(blocks, "", &mut out);
    out
}

impl Editor {
    pub fn open(s: &Store, id: &str) -> Editor {
        let mut e = Editor {
            id: id.into(),
            blocks: vec![],
            known: BTreeMap::new(),
            seen: BTreeMap::new(),
            gone: vec![],
            over: vec![],
            order: vec![],
            meta: String::new(),
            structure: String::new(),
        };
        let heads = s.document_heads(id).unwrap();
        e.meta = heads.meta.clone();
        let Document { meta, blocks } = s.get_document(id).unwrap();
        e.adopt(MergedDocument {
            title: meta.title,
            blocks,
            heads,
        });
        e
    }

    /// Übernimmt Blöcke und Reihenfolge. `meta` bleibt: Den Titel zeigt dieser Editor nicht.
    pub fn adopt(&mut self, m: MergedDocument) {
        self.known = flat(&m.blocks)
            .into_iter()
            .map(|b| (b.id.clone(), (m.heads.blocks.get(&b.id).cloned(), Some(b))))
            .collect();
        self.seen = m.heads.blocks;
        self.gone.clear();
        self.over.clear();
        self.order = order(&m.blocks);
        self.blocks = m.blocks;
        self.structure = m.heads.structure;
    }

    /// Hier entfernte Blöcke, wie zuletzt gezeigt.
    pub fn removed(&self) -> Vec<Block> {
        self.gone.clone()
    }

    /// Frühere Inhalte des Blocks, die dieser Editor zeigte und selbst überschrieb.
    pub fn typed_over<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Block> {
        self.over.iter().filter(move |b| b.id == id)
    }

    pub fn base(&self) -> SaveBase {
        let now = flat(&self.blocks);
        let entry = |id: &String| {
            let (heads, before) = self.known.get(id).cloned().unwrap_or((None, None));
            EditedBlock {
                id: id.clone(),
                heads,
                before,
            }
        };
        let shown = |id: &String| self.known.get(id).and_then(|(_, b)| b.as_ref());
        SaveBase {
            meta: self.meta.clone(),
            edited: now
                .iter()
                .filter(|b| shown(&b.id) != Some(b))
                .map(|b| entry(&b.id))
                .collect(),
            removed: self
                .known
                .keys()
                .filter(|id| shown(id).is_some() && !now.iter().any(|b| b.id == **id))
                .map(entry)
                .collect(),
            structure: (order(&self.blocks) != self.order).then(|| self.structure.clone()),
        }
    }

    /// Speichert und bleibt beim eigenen Inhalt, auch wenn anderes dazukam.
    pub fn save(&mut self, s: &mut Store, now: i64) -> Result<SaveResult> {
        let base = self.base();
        let r = s.save_document_from(&self.id, &self.blocks, &base, now)?;
        self.saved(&base, &r);
        Ok(r)
    }

    /// Nach dem Speichern mit `base`: eigener Inhalt, je geschriebenem Block mit der Marke aus `saved`.
    pub fn saved(&mut self, base: &SaveBase, r: &SaveResult) {
        let sent = flat(&self.blocks);
        self.gone = base
            .removed
            .iter()
            .filter_map(|e| e.before.clone())
            .collect();
        // Marke und gezeigter Inhalt sind ein Paar: Wurde nichts geschrieben, bleiben beide.
        for e in base.edited.iter().chain(&base.removed) {
            let Some(mark) = r.saved.get(&e.id) else {
                // Entfernt und schon nicht mehr da: Wieder eingefügt ist er eine neue Eingabe.
                if base.removed.iter().any(|x| x.id == e.id) {
                    self.known.insert(e.id.clone(), (e.heads.clone(), None));
                }
                continue;
            };
            self.over.extend(e.before.clone());
            let b = sent.iter().find(|b| b.id == e.id).cloned();
            self.known.insert(e.id.clone(), (Some(mark.clone()), b));
        }
        if let Some(h) = &r.saved_structure {
            self.order = order(&self.blocks);
            self.structure = h.clone();
        }
    }

    /// Setzt oder ersetzt den Block mit dieser ID auf oberster Ebene und speichert.
    pub fn put(&mut self, s: &mut Store, b: Block, now: i64) -> SaveResult {
        match self.blocks.iter_mut().find(|o| o.id == b.id) {
            Some(o) => *o = b,
            None => self.blocks.push(b),
        }
        self.save(s, now).unwrap()
    }

    /// Entfernt einen Block der obersten Ebene und speichert.
    pub fn remove(&mut self, s: &mut Store, block: &str, now: i64) -> SaveResult {
        self.blocks.retain(|b| b.id != block);
        self.save(s, now).unwrap()
    }
}
