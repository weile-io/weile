//! Prüfung gegen die wahre Geschichte der Eingaben: Keine Änderung geht still verloren.
//!
//! Nach jeder Aktion wird festgehalten, welche Felder sie änderte und welche früheren Eingaben das
//! Gerät dabei kannte (über die Versionen, die es hielt, und deren Vorfahren, die bei abgeschnittenen Paketen
//! noch fehlen können). Am Ende gilt je Feld:
//! ohne Konfliktzeile (Zeitpunkt) der Wert der spätesten Eingabe; sonst ist jede Eingabe, die niemand
//! ersetzte, angezeigt oder als Konflikt markiert.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde_json::{json, Value};

/// Art, ID und Block bzw. leer.
type Object = (String, String, String);
/// `(hlc, Gerät, uid)`.
type Key = (i64, String, String);

/// Eine Eingabe in ein Feld.
struct Input {
    value: Value,
    key: Key,
    rev: i64,
    /// Eingaben in dasselbe Feld, die das Gerät kannte.
    seen: BTreeSet<usize>,
    /// Von einer späteren Eingabe oder einer Wahl abgelöst, die sie kannte.
    replaced: bool,
    /// Der Block wurde gelöscht, als das löschende Gerät sie kannte.
    deleted: bool,
}

struct Written {
    object: Object,
    key: Key,
    rev: i64,
    delete: bool,
    bases: Vec<(String, i64)>,
}

type State = BTreeMap<Object, BTreeMap<String, Value>>;

#[derive(Default)]
pub struct History {
    inputs: BTreeMap<(Object, String), Vec<Input>>,
    /// Alle je geschriebenen Verweise.
    bases: BTreeMap<String, Vec<(String, i64)>>,
}

/// Stand eines Geräts vor einer Aktion.
pub struct Before {
    state: State,
    versions: BTreeMap<String, i64>,
}

const VERSIONS: &str = "\
    SELECT 'block', document_id, block_id, uid, rev, hlc, origin_device, op = 'delete', bases FROM block_versions \
    UNION ALL SELECT 'document', document_id, '', uid, rev, hlc, origin_device, 0, bases FROM document_versions \
    UNION ALL SELECT 'person', person_id, '', uid, rev, hlc, origin_device, 0, bases FROM person_versions";

fn versions(c: &Connection) -> Vec<Written> {
    c.prepare_cached(VERSIONS)
        .unwrap()
        .query_map([], |r| {
            Ok(Written {
                object: (r.get(0)?, r.get(1)?, r.get(2)?),
                rev: r.get(4)?,
                key: (r.get(5)?, r.get(6)?, r.get(3)?),
                delete: r.get(7)?,
                bases: serde_json::from_str(&r.get::<_, String>(8)?).unwrap(),
            })
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

/// Was das Gerät anzeigt, je Objekt und Feld (so getrennt wie beim Zusammenführen).
fn state(c: &Connection) -> State {
    let mut out = State::new();
    let object = |k: &str, a: String, b: String| (k.to_string(), a, b);
    let parse = |s: String| serde_json::from_str::<Value>(&s).unwrap();
    let mut stmt = c
        .prepare_cached("SELECT document_id, block_id, type, props, content FROM blocks")
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    while let Some(r) = rows.next().unwrap() {
        let mut f = BTreeMap::from([
            ("type".to_string(), json!(r.get::<_, String>(2).unwrap())),
            (
                "content".to_string(),
                r.get::<_, Option<String>>(4)
                    .unwrap()
                    .map_or(Value::Null, parse),
            ),
        ]);
        for (k, v) in parse(r.get(3).unwrap()).as_object().unwrap() {
            f.insert(format!("props.{k}"), v.clone());
        }
        out.insert(object("block", r.get(0).unwrap(), r.get(1).unwrap()), f);
    }
    let mut stmt = c
        .prepare_cached("SELECT id, title, anchor_at, deleted_at FROM documents")
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    while let Some(r) = rows.next().unwrap() {
        let f = BTreeMap::from([
            ("title".to_string(), json!(r.get::<_, String>(1).unwrap())),
            ("anchor_at".to_string(), json!(r.get::<_, i64>(2).unwrap())),
            (
                "deleted_at".to_string(),
                json!(r.get::<_, Option<i64>>(3).unwrap()),
            ),
        ]);
        out.insert(object("document", r.get(0).unwrap(), String::new()), f);
    }
    let mut stmt = c
        .prepare_cached("SELECT id, data, deleted_at FROM people")
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    while let Some(r) = rows.next().unwrap() {
        let mut f: BTreeMap<String, Value> = parse(r.get(1).unwrap())
            .as_object()
            .unwrap()
            .clone()
            .into_iter()
            .collect();
        f.insert(
            "deleted_at".into(),
            json!(r.get::<_, Option<i64>>(2).unwrap()),
        );
        out.insert(object("person", r.get(0).unwrap(), String::new()), f);
    }
    out
}

/// Konfliktzeilen als (Objekt, Feld); bei Blöcken gilt die Zeile für alle Felder (`*`).
fn conflicts(c: &Connection) -> BTreeSet<(Object, String)> {
    c.prepare_cached("SELECT object_kind, object_id, target FROM sync_conflicts")
        .unwrap()
        .query_map([], |r| {
            let (kind, id, target): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            Ok(if kind == "block" {
                ((kind, id, target), "*".into())
            } else {
                ((kind, id, String::new()), target)
            })
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

pub fn before(c: &Connection) -> Before {
    Before {
        state: state(c),
        versions: versions(c).into_iter().map(|v| (v.key.2, v.rev)).collect(),
    }
}

impl History {
    /// Höchste bekannte Revision je Version: gehalten oder Vorfahre einer gehaltenen.
    fn known(&self, held: &BTreeMap<String, i64>) -> BTreeMap<String, i64> {
        let mut known = held.clone();
        let mut stack: Vec<&String> = held.keys().collect();
        while let Some(uid) = stack.pop() {
            for (b, r) in self.bases.get(uid).into_iter().flatten() {
                let old = known.insert(b.clone(), known.get(b).map_or(*r, |o| *r.max(o)));
                if old.is_none() {
                    stack.push(b);
                }
            }
        }
        known
    }

    /// Hält fest, was die Aktion seit `before` auf diesem Gerät schrieb.
    pub fn record(&mut self, c: &Connection, before: &Before) {
        let after = state(c);
        let open = conflicts(c);
        let none = BTreeMap::new();
        let held = self.known(&before.versions);
        for w in versions(c) {
            if before
                .versions
                .get(&w.key.2)
                .is_some_and(|rev| *rev == w.rev)
            {
                continue;
            }
            let was = before.state.get(&w.object).unwrap_or(&none);
            let is = after.get(&w.object).unwrap_or(&none);
            self.bases.insert(w.key.2.clone(), w.bases.clone());
            let known = |i: &Input| held.get(&i.key.2).is_some_and(|rev| *rev >= i.rev);
            if w.delete {
                for ((o, _), list) in &mut self.inputs {
                    if *o == w.object {
                        for i in list.iter_mut().filter(|i| known(i)) {
                            i.deleted = true;
                        }
                    }
                }
                continue;
            }
            let beside = open.iter().any(|(o, _)| *o == w.object);
            let fields: BTreeSet<&String> = was.keys().chain(is.keys()).collect();
            for f in fields {
                let list = self
                    .inputs
                    .entry((w.object.clone(), f.clone()))
                    .or_default();
                let seen: BTreeSet<usize> = (0..list.len()).filter(|i| known(&list[*i])).collect();
                let null = Value::Null;
                let (old, new) = (was.get(f).unwrap_or(&null), is.get(f).unwrap_or(&null));
                for i in &seen {
                    // Neben offenem Konflikt löst eine Eingabe nur den angezeigten Wert ab, sonst alles
                    // Bekannte; auch eine Wahl ohne sichtbare Änderung entscheidet.
                    list[*i].replaced |= if beside {
                        old != new && list[*i].value == *old
                    } else {
                        list[*i].value != *new
                    };
                }
                // Ein rückgängig gemachtes Löschen gibt keinen Wert neu ein.
                // Maßgeblich ist, was dieses Gerät kannte.
                let back = was.is_empty()
                    && seen.iter().any(|i| {
                        list[*i].value == *new && !seen.iter().any(|j| list[*j].seen.contains(i))
                    });
                if !back && (old != new || was.is_empty()) {
                    list.push(Input {
                        value: new.clone(),
                        key: w.key.clone(),
                        rev: w.rev,
                        seen,
                        replaced: false,
                        deleted: false,
                    });
                }
            }
        }
    }

    /// Prüft den abgeglichenen Endstand. Liefert die Zahl der hingenommenen Fälle: Derselbe Wert wurde
    /// auf zwei Geräten unabhängig eingegeben, und die spätere Änderung des einen ersetzte beide.
    pub fn check(&self, c: &Connection) -> Result<usize, String> {
        let shown = state(c);
        let open = conflicts(c);
        let deleted: BTreeSet<String> = c
            .prepare("SELECT target_id FROM sync_deletions")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let mut coincidences = 0;
        for ((object, field), list) in &self.inputs {
            let Some(fields) = shown.get(object) else {
                continue;
            };
            if deleted.contains(&object.1) {
                continue;
            }
            let value = fields.get(field).unwrap_or(&Value::Null);
            let last = list.iter().max_by_key(|i| &i.key).unwrap();
            let fail = |i: &Input| {
                Err(format!(
                    "{object:?} {field}: Eingabe {} ({:?}) ging still verloren, angezeigt {value}",
                    i.value, i.key
                ))
            };
            match field.as_str() {
                // Regel 4.5 kann zurückholen; ein späteres Zurückholen gilt aber immer.
                "deleted_at" => {
                    if last.value.is_null() && !value.is_null() {
                        return fail(last);
                    }
                }
                "anchor_at" => {
                    if last.value != *value {
                        return fail(last);
                    }
                }
                _ => {
                    let target = if object.0 == "block" { "*" } else { field };
                    if open.contains(&(object.clone(), target.to_string())) {
                        continue;
                    }
                    for (n, i) in list.iter().enumerate() {
                        if i.replaced || i.deleted || i.value == *value {
                            continue;
                        }
                        let twice = list.iter().enumerate().any(|(m, o)| {
                            m != n
                                && o.replaced
                                && o.value == i.value
                                && o.key.1 != i.key.1
                                && !o.seen.contains(&n)
                                && !i.seen.contains(&m)
                        });
                        if !twice {
                            return fail(i);
                        }
                        coincidences += 1;
                    }
                }
            }
        }
        Ok(coincidences)
    }
}
