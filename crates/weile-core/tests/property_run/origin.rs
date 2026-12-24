//! Prüfung gegen die wahre Geschichte der Eingaben: Keine Änderung geht still verloren.
//!
//! Nach jeder Aktion wird festgehalten, welche Felder sie änderte und welche früheren Eingaben sie dabei
//! ersetzte: bei einer Bearbeitung die bekannten mit dem Wert, der vorher angezeigt war, nur in den geänderten
//! Feldern; bei einer Wahl die übrigen bekannten im gewählten Feld (am Block: in jedem, in dem mehrere
//! Werte offen waren); beim Wiederanlegen eines gelöschten Blocks alle bekannten, denn es gibt jedes Feld neu
//! ein. Nur wer ihn genau so wieder anlegt, wie er beim Löschen dastand (rückgängig), stellt wieder her, was da
//! offen war. Passt der Inhalt eines Kopfes nicht zur Art eines anderen, kann der Block im Ganzen strittig sein: Dann
//! entscheidet die Wahl auch jedes Feld, das sie ändert oder in dem ein anderer Wert offen war. Alle anderen bleiben
//! offen. „Bekannt“ heißt: Das Gerät hielt ihre Version oder einen Nachfolger.
//!
//! Eine Speicherung mit Ausgangsstand (`Stale`) geht von einem älteren Stand aus: Ein Feld zählt als geändert, wenn das
//! Gesendete von dem abweicht, was der Editor zeigte. Er kennt, was er beim Laden sah und was er selbst eingab. Steht
//! bei einem Titel noch da, was er zeigte, ersetzt die Eingabe, was das Gerät kannte, sonst nur, was der Editor kannte
//! oder worauf seine eigenen Fassungen schon beruhen, falls es noch so lautet. Ebenso löscht er nur, was er kannte. Stand
//! die Eingabe schon da, zählt sie, sobald eine neue Fassung sie wiederholt. Ändert sich dabei ein Feld, das er nicht
//! anfasste, ist das keine Eingabe: Was dort offen war, bleibt es.
//!
//! Geprüft wird nach jeder Aktion und jedem Austausch auf dem betroffenen Gerät, mit dem, was es kennt:
//! Beim Zeitpunkt gilt die späteste Eingabe. Sonst ist jede offene Eingabe angezeigt oder steht in einer
//! Fassung, die eine Konfliktzeile dieses Felds nennt (bei „gelöscht“ in einem lebenden Kopf: Nach dem
//! Behalten folgt die Zeile dafür).

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::Connection;
use serde_json::{json, Value};
use weile_core::SyncConflict;

/// Art, ID und Block bzw. leer.
pub type Object = (String, String, String);
/// `(hlc, Gerät, uid)`.
type Key = (i64, String, String);

/// Fassung: `uid` und Revision.
type At = (String, i64);

/// Eine Eingabe in ein Feld.
struct Input {
    value: Value,
    key: Key,
    /// Der Editor mit älterem Stand, der ihn eingab.
    window: Option<u64>,
    /// Alle Fassungen, in die dieselbe Aktion den Wert schrieb.
    at: Vec<At>,
    /// Eingaben in dasselbe Feld, die das Gerät kannte.
    seen: BTreeSet<usize>,
    /// Je Eingabe oder Wahl, die sie ersetzte: deren Fassungen.
    replaced: Vec<Vec<At>>,
    /// Löschungen des Blocks durch ein Gerät, das sie kannte.
    deleted: Vec<Deletion>,
}

struct Deletion {
    at: Vec<At>,
    /// War die Eingabe da noch offen?
    open: bool,
    /// „Behalten“ (gilt, sobald alle Fassungen davon da sind).
    undone: Vec<Vec<At>>,
}

/// Kennt `known` eine der Fassungen (oder eine spätere Revision)?
fn knows(known: &BTreeMap<String, i64>, at: &[At]) -> bool {
    at.iter()
        .any(|(uid, rev)| known.get(uid).is_some_and(|r| r >= rev))
}

impl Input {
    /// Weder ersetzt noch gelöscht, nach allem, was `known` nennt.
    fn open(&self, known: &BTreeMap<String, i64>) -> bool {
        let undone = |at: &Vec<At>| at.iter().all(|a| knows(known, std::slice::from_ref(a)));
        !self.replaced.iter().any(|at| knows(known, at))
            && !self
                .deleted
                .iter()
                .any(|d| knows(known, &d.at) && !d.undone.iter().any(undone))
    }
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
    /// Was ein Editor mit älterem Stand schrieb, je Editor und Objekt.
    wrote: BTreeMap<(u64, Object), BTreeMap<String, i64>>,
    /// Je Löschung eines Blocks: was vorher angezeigt war.
    removed: BTreeMap<String, BTreeMap<String, Value>>,
}

/// Ein lebender Kopf: was er kennt (`History::known_to_head`) und seine Felder.
struct Head {
    known: BTreeMap<String, i64>,
    fields: BTreeMap<String, Value>,
}

/// Stand eines Geräts vor einer Aktion.
pub struct Before {
    state: State,
    versions: BTreeMap<String, i64>,
}

/// Ein Objekt, das ein Editor mit älterem Stand gespeichert hat.
pub struct Stale {
    pub object: Object,
    /// Welcher Editor: Was er selbst eingab, kennt er.
    pub window: u64,
    /// Köpfe, die er beim Laden oder Übernehmen sah. Beides unabhängig von den Marken, die das Speichern liefert.
    pub known: BTreeMap<String, i64>,
    /// Was dieser Editor früher zeigte und selbst überschrieb. Das kann noch offen sein: Stand seine Eingabe schon da,
    /// schrieb er nichts.
    pub typed_over: Vec<BTreeMap<String, Value>>,
    /// Was er zeigte (leer: neu eingegeben) und was er schickte (`None`: entfernt).
    pub was: BTreeMap<String, Value>,
    pub sent: Option<BTreeMap<String, Value>>,
}

/// Das einzige Feld eines Blocks, das im Generator auch fehlen kann.
const CHECKED: &str = "props.checked";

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

/// Zeigte ein Block der Art `kind` alles, was in dieser Fassung steht?
fn fits_into(kind: &str, fields: &BTreeMap<String, Value>) -> bool {
    let url = fields.get("props.url").is_some_and(|v| v != "");
    super::editor::loadable(kind, &fields["content"]) && (super::editor::is_file(kind) || !url)
}

/// Felder eines Blocks, benannt wie in `state`.
pub fn block_fields(b: &weile_core::Block) -> BTreeMap<String, Value> {
    let mut f = BTreeMap::from([
        ("type".to_string(), json!(b.kind)),
        ("content".to_string(), json!(b.content)),
    ]);
    for (k, v) in b.props.as_object().unwrap() {
        f.insert(format!("props.{k}"), v.clone());
    }
    f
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

/// Felder einer Version in Speicherform, benannt wie in `state`; `None`: Löschung.
fn stored(c: &Connection, kind: &str, uid: &str) -> Option<BTreeMap<String, Value>> {
    let parse = |s: String| serde_json::from_str::<Value>(&s).unwrap();
    let object = |v: Value| v.as_object().unwrap().clone().into_iter();
    match kind {
        "block" => {
            let (op, ty, props, content): (String, Option<String>, Option<String>, Option<String>) =
                c.prepare_cached(
                    "SELECT op, type, props, content FROM block_versions WHERE uid = ?1",
                )
                .unwrap()
                .query_row([uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap();
            (op != "delete").then(|| {
                let mut f: BTreeMap<String, Value> = object(parse(props.unwrap()))
                    .map(|(k, v)| (format!("props.{k}"), v))
                    .collect();
                f.insert("type".into(), json!(ty));
                f.insert("content".into(), content.map_or(Value::Null, parse));
                f
            })
        }
        "document" => c
            .prepare_cached(
                "SELECT title, anchor_at, deleted_at FROM document_versions WHERE uid = ?1",
            )
            .unwrap()
            .query_row([uid], |r| {
                Ok(Some(BTreeMap::from([
                    ("title".to_string(), json!(r.get::<_, String>(0)?)),
                    ("anchor_at".to_string(), json!(r.get::<_, i64>(1)?)),
                    ("deleted_at".to_string(), json!(r.get::<_, Option<i64>>(2)?)),
                ])))
            })
            .unwrap(),
        _ => {
            let (data, deleted): (String, Option<i64>) = c
                .prepare_cached("SELECT data, deleted_at FROM person_versions WHERE uid = ?1")
                .unwrap()
                .query_row([uid], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap();
            let mut f: BTreeMap<String, Value> = object(parse(data)).collect();
            f.insert("deleted_at".into(), json!(deleted));
            Some(f)
        }
    }
}

/// Konfliktzeilen: Objekt und Feld (bei Blöcken gilt die Zeile für alle, `*`) → Art und genannte Fassungen.
fn conflicts(c: &Connection) -> BTreeMap<(Object, String), (String, Vec<String>)> {
    c.prepare_cached(
        "SELECT object_kind, object_id, target, kind, winner_uid, other_uids FROM sync_conflicts",
    )
    .unwrap()
    .query_map([], |r| {
        let (kind, id, target): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let mut uids: Vec<String> = serde_json::from_str(&r.get::<_, String>(5)?).unwrap();
        uids.push(r.get(4)?);
        let row = (r.get::<_, String>(3)?, uids);
        Ok(if kind == "block" {
            (((kind, id, target), "*".into()), row)
        } else {
            (((kind, id, String::new()), target), row)
        })
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// Lebende Köpfe eines Blocks.
fn live_heads<'a>(all: &'a [Written], object: &'a Object) -> impl Iterator<Item = &'a Written> {
    let own = move || all.iter().filter(move |w| w.object == *object);
    own().filter(move |w| {
        !w.delete
            && !own().any(|o| {
                o.key.2 != w.key.2 && o.bases.iter().any(|(u, r)| *u == w.key.2 && *r >= w.rev)
            })
    })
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
        self.known_through(held, |_| true)
    }

    /// Was ein lebender Kopf kennt. Eine „behaltene“ Löschung zählt nicht: Was nur sie kannte, ist nicht ersetzt
    /// und kann als Konflikt wiederkommen.
    fn known_to_head(&self, head: &At) -> BTreeMap<String, i64> {
        self.known_through(&BTreeMap::from([head.clone()]), |bases| {
            bases.iter().all(|(u, _)| self.removed.contains_key(u))
        })
    }

    /// `deletions`: Zählen die Löschungen unter diesen Basen einer Version?
    fn known_through(
        &self,
        held: &BTreeMap<String, i64>,
        deletions: impl Fn(&[(String, i64)]) -> bool,
    ) -> BTreeMap<String, i64> {
        let mut known = held.clone();
        let mut stack: Vec<&String> = held.keys().collect();
        while let Some(uid) = stack.pop() {
            let bases = self.bases.get(uid).map_or(&[][..], Vec::as_slice);
            let all = deletions(bases);
            for (b, r) in bases {
                if !all && self.removed.contains_key(b) {
                    continue;
                }
                let old = known.insert(b.clone(), known.get(b).map_or(*r, |o| *r.max(o)));
                if old.is_none() {
                    stack.push(b);
                }
            }
        }
        known
    }

    /// Macht das Wiederanlegen eines Blocks als `is` die Löschung `uid` rückgängig? Dafür muss alles hier stehen,
    /// was sie ablöste.
    fn undoes(&self, uid: &String, is: &BTreeMap<String, Value>, before: &Before) -> bool {
        let here = |(u, r): &(String, i64)| before.versions.get(u) == Some(r);
        self.removed.get(uid) == Some(is) && self.bases[uid].iter().all(here)
    }

    /// Werte, um die es am Block in diesem Feld geht, nach dem, was das Gerät kennt (`held`): die offenen Eingaben;
    /// Eingaben, die ein Kopf noch trägt, obwohl sie jemand gelöscht oder ersetzt hat, sofern die ersetzende
    /// Fassung nicht hier in den Köpfen steckt (sie kann noch fehlen oder nur unter einer „behaltenen“ Löschung
    /// liegen); und was ein Kopf aus einer Fassung in `unclear` trägt.
    fn open_values(
        &self,
        c: &Connection,
        field: &(Object, String),
        held: &BTreeMap<String, i64>,
        here: &BTreeMap<String, i64>,
        heads: &[Head],
        unclear: &[(At, BTreeMap<String, Value>)],
    ) -> BTreeSet<String> {
        let (object, f) = field;
        let one = std::slice::from_ref::<At>;
        let carried = |at: &At, v: &Value| {
            let mut heads = heads.iter();
            heads.any(|h| knows(&h.known, one(at)) && h.fields.get(f).unwrap_or(&Value::Null) == v)
        };
        let superseded = |i: &Input, at: &At| {
            i.replaced.iter().flatten().any(|by| {
                // Eine Speicherung kann mehrere Fassungen schreiben: Die hier trägt den Wert vielleicht weiter.
                let still = here.contains_key(&by.0)
                    && stored(c, &object.0, &by.0)
                        .is_some_and(|b| b.get(f).unwrap_or(&Value::Null) == &i.value);
                !still
                    && heads.iter().any(|h| knows(&h.known, one(by)))
                    && knows(&self.known_to_head(by), one(at))
            })
        };
        let inputs = self.inputs.get(field);
        let open = inputs.into_iter().flatten().filter(|i| {
            let mut at = i.at.iter();
            knows(held, &i.at)
                && (i.open(held) || at.any(|a| carried(a, &i.value) && !superseded(i, a)))
        });
        let unclear = unclear.iter().filter_map(|(at, s)| {
            let value = s.get(f)?;
            carried(at, value).then_some(value)
        });
        open.map(|i| &i.value)
            .chain(unclear)
            .map(Value::to_string)
            .collect()
    }

    /// Hält fest, was die Aktion seit `before` auf diesem Gerät schrieb; `chosen`: Es war die Wahl
    /// einer Fassung in diesem Konflikt.
    pub fn record(
        &mut self,
        c: &Connection,
        before: &Before,
        chosen: Option<&SyncConflict>,
        stale: &[Stale],
    ) -> Result<(), String> {
        let after = state(c);
        let none = BTreeMap::new();
        let null = Value::Null;
        let held = self.known(&before.versions);
        let mut written: BTreeMap<Object, Vec<Written>> = BTreeMap::new();
        // Fassungen eines Blocks, die keinen, einen überholten oder einen fehlenden Stand nennen, und die spätere
        // Revision dazu: Jeder ihrer Werte zählt als geändert und kann strittig sein, auch einer, den sein Autor
        // längst überschrieb, aber keiner, den einer der Köpfe schon ersetzt hat.
        let mut unclear: Vec<(At, BTreeMap<String, Value>)> = Vec::new();
        let mut deletes: BTreeSet<String> = BTreeSet::new();
        let (old, new): (Vec<Written>, Vec<Written>) = versions(c)
            .into_iter()
            .partition(|w| before.versions.get(&w.key.2) == Some(&w.rev));
        // Lebende Köpfe des Blocks vor der Wahl, mit dem, was sie kennen.
        let heads: Vec<Head> = chosen
            .map(|c| (c.object_kind.clone(), c.object_id.clone(), c.target.clone()))
            .iter()
            .flat_map(|o| live_heads(&old, o))
            .map(|w| Head {
                known: self.known_to_head(&(w.key.2.clone(), w.rev)),
                fields: stored(c, "block", &w.key.2).unwrap(),
            })
            .collect();
        // Ohne Basen neben älteren Fassungen: Der Editor gab den ganzen Block neu ein.
        let first = |o: &Object| old.iter().filter(|w| w.object == *o).map(|w| &w.key).min();
        let anew: BTreeSet<String> = old
            .iter()
            .filter(|w| w.object.0 == "block" && w.bases.is_empty())
            .filter(|w| first(&w.object) != Some(&w.key))
            .map(|w| w.key.2.clone())
            .collect();
        let anew = |w: &Written| anew.contains(&w.key.2);
        // Die erste Fassung gibt auch ein, was es in ihr nicht gibt, etwa keine Farbe. Eine Eingabe steht dafür nicht da, wenn
        // das Feld erst später vorkam. Eine Bearbeitung löst das ab (`overwritten`), eine Fassung ohne Basen nicht.
        let made = |w: &Written| w.object.0 == "block" && w.bases.is_empty() && !anew(w);
        // Auf Löschungen allein beruht, was ein Rückgängigmachen oder Wiederanlegen schrieb: Auch das gibt jedes Feld neu ein.
        let deleted: BTreeSet<String> = self.removed.keys().cloned().collect();
        let reborn = |w: &Written| {
            let mut bases = w.bases.iter();
            !w.bases.is_empty() && bases.all(|(u, _)| deleted.contains(u))
        };
        // Basen, aus denen eine Fassung etwas weiterreicht: Neben einer lebenden zählt eine Löschung nicht („Behalten“).
        let handing = |bases: &[(String, i64)]| -> Vec<(String, i64)> {
            let (gone, live): (Vec<_>, Vec<_>) = bases
                .iter()
                .cloned()
                .partition(|(u, _)| deleted.contains(u));
            if live.is_empty() {
                gone
            } else {
                live
            }
        };
        // Auch was es in einer Fassung nicht gibt, ist ein Wert (Häkchen, Datei eines Bilds).
        let known: BTreeSet<String> = self
            .inputs
            .keys()
            .filter(|(o, _)| chosen.is_some_and(|c| o.1 == c.object_id && o.2 == c.target))
            .map(|(_, f)| f.clone())
            .collect();
        let complete = |fields: &mut BTreeMap<String, Value>| {
            for f in known.iter().map(String::as_str).chain([CHECKED]) {
                fields.entry(f.into()).or_insert(Value::Null);
            }
        };
        // Hat eine Fassung in den Köpfen den Wert in `f` schon durch einen anderen ersetzt? Dann ist er nicht mehr offen.
        let over: Vec<(BTreeMap<String, i64>, BTreeMap<String, Value>)> = old
            .iter()
            .filter(|w| !w.delete && w.object.0 == "block")
            .filter(|w| chosen.is_some_and(|c| w.object.1 == c.object_id && w.object.2 == c.target))
            .filter(|w| {
                let at = (w.key.2.clone(), w.rev);
                heads
                    .iter()
                    .any(|h| knows(&h.known, std::slice::from_ref(&at)))
            })
            .map(|w| {
                let mut known = self.known_to_head(&(w.key.2.clone(), w.rev));
                known.remove(&w.key.2);
                (known, stored(c, "block", &w.key.2).unwrap())
            })
            .collect();
        let overwritten = |at: &At, f: &String, v: &Value| {
            over.iter().any(|(known, fields)| {
                knows(known, std::slice::from_ref(at)) && fields.get(f).unwrap_or(&null) != v
            })
        };
        for w in old.into_iter().chain(new) {
            if w.delete {
                deletes.insert(w.key.2.clone());
            }
            if before.versions.get(&w.key.2) != Some(&w.rev) {
                self.bases.insert(w.key.2.clone(), w.bases.clone());
                written.entry(w.object.clone()).or_default().push(w);
            } else if chosen.is_some_and(|c| w.object.1 == c.object_id && w.object.2 == c.target)
                && (anew(&w)
                    || made(&w)
                    || reborn(&w)
                    || w.bases
                        .iter()
                        .any(|(u, r)| before.versions.get(u).is_none_or(|now| now > r)))
            {
                // Ein Feld, in dem die Basis auch heute so lautet, reicht sie nur weiter.
                let bases: Vec<_> = handing(&w.bases)
                    .iter()
                    .map(|(u, _)| {
                        let here = before.versions.contains_key(u);
                        here.then(|| stored(c, &w.object.0, u)).flatten()
                    })
                    .collect();
                let same = |f: &String, v: &Value| {
                    let v = |b: &BTreeMap<String, Value>| b.get(f).unwrap_or(&null) == v;
                    !bases.is_empty() && bases.iter().all(|b| b.as_ref().is_some_and(v))
                };
                if let Some(mut fields) = stored(c, &w.object.0, &w.key.2) {
                    if made(&w) {
                        // Was in ihr steht, sind schon Eingaben.
                        let own = std::mem::take(&mut fields);
                        complete(&mut fields);
                        fields.retain(|f, _| !own.contains_key(f));
                    } else if w.object.0 == "block" {
                        complete(&mut fields);
                    }
                    let at = (w.key.2.clone(), w.rev);
                    fields.retain(|f, v| !same(f, v) && !overwritten(&at, f, v));
                    // Die spätere Revision der Basis steht daneben, und was darin neu ist, ist nicht mehr zu sehen.
                    for (u, _) in w
                        .bases
                        .iter()
                        .filter(|(u, r)| before.versions.get(u) > Some(r))
                    {
                        if let Some(mut later) = stored(c, &w.object.0, u) {
                            complete(&mut later);
                            let at = (u.clone(), before.versions[u]);
                            // Was sie selbst nur weiterreicht, gab sie nicht ein.
                            let under: Vec<_> = handing(&self.bases[u])
                                .iter()
                                .map(|(b, r)| {
                                    let now = before.versions.get(b) == Some(r);
                                    now.then(|| stored(c, &w.object.0, b)).flatten()
                                })
                                .collect();
                            let passes = |f: &String, v: &Value| {
                                let v =
                                    |b: &BTreeMap<String, Value>| b.get(f).unwrap_or(&null) == v;
                                !under.is_empty() && under.iter().all(|b| b.as_ref().is_some_and(v))
                            };
                            later.retain(|f, v| {
                                fields.contains_key(f) && !passes(f, v) && !overwritten(&at, f, v)
                            });
                            unclear.push((at, later));
                        }
                    }
                    unclear.push(((w.key.2, w.rev), fields));
                }
            }
        }
        for (object, list) in written {
            let all_at: Vec<At> = list.iter().map(|w| (w.key.2.clone(), w.rev)).collect();
            let was = before.state.get(&object).unwrap_or(&none);
            let is = after.get(&object).unwrap_or(&none);
            let editor = stale.iter().find(|s| s.object == object);
            let editor = editor.map(|s| (s, self.known(&s.known)));
            // Worauf seine früheren Fassungen beruhen: Lautet es wie das, was er zeigt, steht es auch in ihnen.
            let under = editor.as_ref().map(|(s, _)| {
                let wrote = self.wrote.entry((s.window, object.clone())).or_default();
                let before = wrote.clone();
                wrote.extend(all_at.iter().cloned());
                (self.known(&before), before)
            });
            // Was der Schreibende kannte.
            let his = |i: &Input| match &editor {
                Some((s, known)) => knows(known, &i.at) || i.window == Some(s.window),
                None => knows(&held, &i.at),
            };
            if list.iter().any(|w| w.delete) {
                // Ein Editor mit älterem Stand löscht, was er zeigte. Was hier inzwischen steht, ging nicht mit.
                let removed = editor.as_ref().map_or(was, |(s, _)| &s.was);
                for w in &list {
                    self.removed.insert(w.key.2.clone(), removed.clone());
                }
                for ((o, _), inputs) in &mut self.inputs {
                    if *o == object {
                        for i in inputs.iter_mut().filter(|i| his(i)) {
                            let open = i.open(&held);
                            i.deleted.push(Deletion {
                                at: all_at.clone(),
                                open,
                                undone: vec![],
                            });
                        }
                    }
                }
                continue;
            }
            let fields: Vec<(&Written, BTreeMap<String, Value>)> = list
                .iter()
                .map(|w| (w, stored(c, &object.0, &w.key.2).unwrap()))
                .collect();
            let choice = chosen.filter(|c| c.object_id == object.1);
            let kept = choice.is_some_and(|c| c.kind == "deleted");
            // Was eine „behaltene“ Fassung fortschreibt: ihre lebenden Basen und deren Vorfahren.
            let carried: Vec<BTreeMap<String, i64>> = fields
                .iter()
                .map(|(w, _)| {
                    let live = w.bases.iter().filter(|(u, _)| !deletes.contains(u));
                    self.known(&live.cloned().collect())
                })
                .collect();
            let undone: BTreeSet<&String> = fields
                .iter()
                .flat_map(|(w, _)| w.bases.iter().map(|(u, _)| u))
                .filter(|u| was.is_empty() && self.undoes(u, is, before))
                .collect();
            let mut names: BTreeSet<String> = was.keys().chain(is.keys()).cloned().collect();
            if object.0 == "block" {
                // Auch dass es kein Häkchen gibt, lässt sich eingeben und wählen.
                names.insert(CHECKED.into());
                // Ebenso, was der Block früher hatte oder nur der Editor mit älterem Stand zeigte, etwa die Datei eines Bilds.
                let before = self.inputs.keys().filter(|(o, _)| *o == object);
                names.extend(before.map(|(_, f)| f.clone()));
                names.extend(editor.iter().flat_map(|(s, _)| s.was.keys().cloned()));
            }
            let misfit = object.0 == "block"
                && heads.iter().any(|a| {
                    let kind = a.fields["type"].as_str().unwrap();
                    heads.iter().any(|b| !fits_into(kind, &b.fields))
                });
            for f in &names {
                let contested = choice.is_some()
                    && self
                        .open_values(
                            c,
                            &(object.clone(), f.clone()),
                            &held,
                            &before.versions,
                            &heads,
                            &unclear,
                        )
                        .len()
                        > 1;
                let inputs = self.inputs.entry((object.clone(), f.clone())).or_default();
                let seen: BTreeSet<usize> = (0..inputs.len())
                    .filter(|i| knows(&held, &inputs[*i].at))
                    .collect();
                let (old, new) = (was.get(f).unwrap_or(&null), is.get(f).unwrap_or(&null));
                // Wer eine Löschung rückgängig macht, gibt nichts neu ein, auch aus älterem Stand (siehe unten).
                let typed = editor.as_ref().filter(|_| undone.is_empty());
                let typed = typed.and_then(|(s, known)| {
                    let shown = s.was.get(f).unwrap_or(&null);
                    let sent = s.sent.as_ref()?.get(f).unwrap_or(&null);
                    (s.was.is_empty() || shown != sent).then_some((s, known, shown, sent))
                });
                if let Some((s, known, shown, sent)) = typed {
                    // Ein Häkchen an einem Block, der keine Aufgabe ist, sieht niemand: Bringt eine nebenläufige Fassung
                    // es mit, ist nichts überschrieben. Eingegeben ist es dann auch nicht.
                    let task = is.get("type") == Some(&json!("checkListItem"));
                    let unseen = f == CHECKED && !task && new != sent;
                    // Einen Block, den er nicht zeigte, gab er neu ein; hier gibt es ihn aber. Was er darin nicht nennt (eine Farbe),
                    // hat er nicht geändert: Es bleibt genau, wie es ist.
                    let unnamed = s.was.is_empty()
                        && !was.is_empty()
                        && s.sent.as_ref().is_some_and(|x| !x.contains_key(f));
                    if unnamed && new != sent && new == old {
                        continue;
                    }
                    if new != sent && !unseen {
                        return Err(format!("{object:?} {f}: gesendet {sent}, danach {new}"));
                    }
                    let mut holding: Vec<&Written> = fields
                        .iter()
                        .filter(|(_, s)| s.get(f).unwrap_or(&null) == sent)
                        .map(|(w, _)| *w)
                        .collect();
                    // Eingegeben ist er dort, wo er nicht schon in der Basis stand. Lautet eine zweite Basis anders, zählt das
                    // nicht, wenn alles, was dort so eingegeben wurde, durch etwas ersetzt ist, das die erste kennt.
                    let passes = |w: &&Written| {
                        let value = |(u, _): &&(String, i64)| {
                            let b =
                                stored(c, &object.0, u).filter(|_| before.versions.contains_key(u));
                            b.map(|b| b.get(f).unwrap_or(&null).clone())
                        };
                        let (same, other): (Vec<_>, Vec<_>) = w
                            .bases
                            .iter()
                            .partition(|b| value(b).as_ref() == Some(sent));
                        let known = self.known(&same.iter().map(|b| (*b).clone()).collect());
                        let outdated = |b: &&(String, i64)| {
                            let there = self.known(&BTreeMap::from([(*b).clone()]));
                            let inputs = &self.inputs[&(object.clone(), f.clone())];
                            let mut inputs = inputs
                                .iter()
                                .filter(|i| {
                                    Some(&i.value) == value(b).as_ref() && knows(&there, &i.at)
                                })
                                .peekable();
                            inputs.peek().is_some()
                                && inputs.all(|i| i.replaced.iter().any(|by| knows(&known, by)))
                        };
                        !same.is_empty() && other.iter().all(outdated)
                    };
                    if !holding.iter().all(passes) {
                        holding.retain(|w| !passes(w));
                    }
                    // Stand schon so da, zählt es nur, wenn eine neue Fassung es wiederholt.
                    let Some(key) = holding.iter().map(|w| &w.key).max() else {
                        continue;
                    };
                    if old == sent
                        && !was.is_empty()
                        && !s.was.is_empty()
                        && holding.iter().all(passes)
                    {
                        continue;
                    }
                    // Steht noch da, was er zeigte, ersetzt er bei Titeln alles, sonst nur, was er kannte oder worauf
                    // seine eigenen Fassungen schon beruhen.
                    let same = old == shown;
                    let known = if same && object.0 == "document" {
                        &held
                    } else {
                        known
                    };
                    let below = under.as_ref().filter(|_| same).map(|(u, _)| u);
                    // Was die neuen Fassungen ablösen können.
                    let named = holding.iter().flat_map(|w| w.bases.iter().cloned());
                    let named = self.known(&named.collect());
                    // Steht inzwischen anderes da, zählen seine früheren Fassungen nur, wo sie tragen, was er zeigte, und die
                    // neuen sie nennen: Dann stand der Wert schon da, als er ihn selbst eingab.
                    let carrying = under.iter().flat_map(|(_, wrote)| wrote).filter(|(u, r)| {
                        knows(&named, &[((*u).clone(), **r)])
                            && stored(c, &object.0, u)
                                .is_some_and(|b| b.get(f).unwrap_or(&null) == shown)
                    });
                    let carrying = self.known(&carrying.map(|(u, r)| (u.clone(), *r)).collect());
                    let inputs = self.inputs.get_mut(&(object.clone(), f.clone())).unwrap();
                    for i in &seen {
                        let i = &mut inputs[*i];
                        let over =
                            |b: &BTreeMap<String, Value>| b.get(f).unwrap_or(&null) == &i.value;
                        let value = s.was.is_empty()
                            || i.value == *shown
                            || (s.typed_over.iter().any(over) && knows(&named, &i.at));
                        let his = knows(known, &i.at) || i.window == Some(s.window);
                        let below = i.value == *shown
                            && (below.is_some_and(|u| knows(u, &i.at)) || knows(&carrying, &i.at));
                        if value && his || below {
                            i.replaced.push(all_at.clone());
                        }
                    }
                    if unseen {
                        continue;
                    }
                    inputs.push(Input {
                        value: sent.clone(),
                        window: Some(s.window),
                        key: key.clone(),
                        at: holding.iter().map(|w| (w.key.2.clone(), w.rev)).collect(),
                        seen: seen.into_iter().collect(),
                        replaced: vec![],
                        deleted: vec![],
                    });
                    continue;
                }
                if editor.is_some() && undone.is_empty() {
                    // Mit der Bearbeitung einer gelöschten Fassung kommt der Rest nur wieder, eingegeben ist er nicht.
                    continue;
                }
                if kept {
                    // Nicht mehr gelöscht ist, was eine der behaltenen Fassungen weiterträgt.
                    for i in &seen {
                        let i = &mut inputs[*i];
                        let mut kept = fields.iter().zip(&carried);
                        if kept.any(|((_, s), carried)| {
                            *s.get(f).unwrap_or(&null) == i.value && knows(carried, &i.at)
                        }) {
                            for d in i.deleted.iter_mut().filter(|d| knows(&held, &d.at)) {
                                d.undone.push(all_at.clone());
                            }
                        }
                    }
                    continue;
                }
                let settles = choice.is_some_and(|c| {
                    if object.0 == "block" {
                        // Die Zeile steht für alle Felder; entschieden sind nur die wirklich strittigen.
                        let other = |i: &usize| inputs[*i].open(&held) && inputs[*i].value != *new;
                        contested || misfit && (old != new || seen.iter().any(other))
                    } else {
                        c.target == *f
                    }
                });
                if choice.is_some() && !settles {
                    if old != new {
                        return Err(format!(
                            "{object:?} {f}: Die Wahl ändert {old} in {new}, darum ging es nicht"
                        ));
                    }
                    continue;
                }
                if !undone.is_empty() {
                    // Was beim Löschen offen war, ist es wieder: durch eine der neuen Fassungen, sonst fehlt es.
                    let mut values: BTreeMap<String, Vec<&Written>> = BTreeMap::new();
                    for (w, s) in &fields {
                        let value = s.get(f).unwrap_or(&null).to_string();
                        values.entry(value).or_default().push(w);
                    }
                    // Welche Werte der Editor kannte: was er schickte, und was er davor sah oder selbst eingab.
                    let known: BTreeSet<String> = editor
                        .iter()
                        .flat_map(|(s, _)| {
                            let sent = s.sent.iter().map(|x| x.get(f).unwrap_or(&null));
                            let before = seen.iter().map(|i| &inputs[*i]).filter(|i| his(i));
                            sent.chain(before.map(|i| &i.value)).map(Value::to_string)
                        })
                        .collect();
                    for i in &seen {
                        let i = &mut inputs[*i];
                        let mut by = i.deleted.iter().filter(|d| d.open);
                        let again = by.any(|d| d.at.iter().any(|(u, _)| undone.contains(u)));
                        if again && !values.contains_key(&i.value.to_string()) {
                            for d in &mut i.deleted {
                                d.undone.push(all_at.clone());
                            }
                        } else {
                            i.replaced.push(all_at.clone());
                        }
                    }
                    for (value, by) in values {
                        let window = editor.as_ref().map(|(s, _)| s.window);
                        inputs.push(Input {
                            value: serde_json::from_str(&value).unwrap(),
                            window: window.filter(|_| known.contains(&value)),
                            key: by.iter().map(|w| &w.key).max().unwrap().clone(),
                            at: by.iter().map(|w| (w.key.2.clone(), w.rev)).collect(),
                            seen: seen.clone(),
                            replaced: vec![],
                            deleted: vec![],
                        });
                    }
                    continue;
                }
                // Um dieses Feld allein ging es nicht: Mit der Fassung gewählt ist dann die Eingabe, die es schon gab.
                let taken = |i: &usize| inputs[*i].open(&held) && inputs[*i].value == *new;
                let taken = settles && !contested && misfit && seen.iter().any(taken);
                for i in &seen {
                    let value = &inputs[*i].value;
                    if was.is_empty() || (settles && value != new) || (old != new && value == old) {
                        inputs[*i].replaced.push(all_at.clone());
                    }
                }
                // Auch wer das Angezeigte wählt, gibt es ein: Es gilt ab jetzt durch diese Fassung.
                if taken || old == new && !was.is_empty() && !settles {
                    continue;
                }
                let holding: Vec<&Written> = fields
                    .iter()
                    .filter(|(_, s)| s.get(f).unwrap_or(&null) == new)
                    .map(|(w, _)| *w)
                    .collect();
                let Some(key) = holding.iter().map(|w| &w.key).max() else {
                    return Err(format!(
                        "{object:?} {f}: {new} steht in keiner neuen Fassung"
                    ));
                };
                inputs.push(Input {
                    value: new.clone(),
                    window: None,
                    key: key.clone(),
                    at: holding.iter().map(|w| (w.key.2.clone(), w.rev)).collect(),
                    seen,
                    replaced: vec![],
                    deleted: vec![],
                });
            }
        }
        Ok(())
    }

    /// Prüft den Stand eines Geräts. Liefert die Zahl der hingenommenen Fälle: Derselbe Wert wurde
    /// auf zwei Geräten unabhängig eingegeben, und die spätere Änderung oder Löschung des einen ersetzte beide.
    pub fn check(&self, c: &Connection) -> Result<usize, String> {
        let shown = state(c);
        let rows = conflicts(c);
        let all = versions(c);
        let held: BTreeMap<String, i64> = all.iter().map(|w| (w.key.2.clone(), w.rev)).collect();
        let known = self.known(&held);
        // Fehlt eine Basis noch (abgeschnittenes Paket), zählt jeder Wert der Version als geändert.
        let partial: BTreeSet<&Object> = all
            .iter()
            .filter(|w| w.bases.iter().any(|(u, _)| !held.contains_key(u)))
            .map(|w| &w.object)
            .collect();
        let deleted: BTreeSet<String> = c
            .prepare_cached("SELECT target_id FROM sync_deletions")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let mut coincidences = 0;
        for ((object, field), list) in &self.inputs {
            let document = ("document".to_string(), object.1.clone(), String::new());
            if deleted.contains(&object.1)
                || !shown.contains_key(if object.0 == "block" {
                    &document
                } else {
                    object
                })
            {
                continue;
            }
            let null = Value::Null;
            let value = shown.get(object).map(|f| f.get(field).unwrap_or(&null));
            let own = |n: &usize| knows(&held, &list[*n].at);
            let fail = |i: &Input| {
                Err(format!(
                    "{object:?} {field}: Eingabe {} ({:?}) ging still verloren, angezeigt {value:?}",
                    i.value, i.key
                ))
            };
            if matches!(field.as_str(), "deleted_at" | "anchor_at") {
                let last = (0..list.len()).filter(own).max_by_key(|n| &list[*n].key);
                if let Some(last) = last.map(|n| &list[n]).filter(|_| !partial.contains(object)) {
                    // Regel 4.5 kann zurückholen; ein späteres Zurückholen gilt aber immer.
                    let held = if field == "anchor_at" {
                        Some(&last.value) == value
                    } else {
                        !last.value.is_null() || value == Some(&null)
                    };
                    if !held {
                        return fail(last);
                    }
                }
                continue;
            }
            let target = if object.0 == "block" { "*" } else { field };
            let row = rows.get(&(object.clone(), target.to_string()));
            for n in (0..list.len()).filter(own) {
                let i = &list[n];
                if !i.open(&known) || value == Some(&i.value) {
                    continue;
                }
                let choosable = |uid: &String| {
                    stored(c, &object.0, uid)
                        .is_some_and(|f| *f.get(field).unwrap_or(&null) == i.value)
                };
                if let Some((kind, named)) = row {
                    if named.iter().any(choosable)
                        || (kind == "deleted"
                            && live_heads(&all, object).any(|w| choosable(&w.key.2)))
                    {
                        continue;
                    }
                }
                let twice = list.iter().enumerate().any(|(m, o)| {
                    m != n
                        && !(o.replaced.is_empty() && o.deleted.is_empty())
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
        Ok(coincidences)
    }
}
