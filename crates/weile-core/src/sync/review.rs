//! Konflikte und Löschabfragen zum Anzeigen und Beantworten, und von welchem Gerät etwas Übernommenes kam.
//!
//! Beantwortet wird nur, was der Nutzer gesehen hat: Jede Ansicht trägt einen Fingerabdruck (`seen`), den die Antwort
//! zurückgibt. Die Zeile in `sync_conflicts` reicht dafür nicht, denn eine fortgeschriebene Fassung behält ihre `uid`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::Value;

use super::basis::Mark;
use super::conflicts::{load, SyncConflict, SHOWN};
use super::dag::{by_uid, collect_strict, heads, load_nodes, VersionNode};
use super::deletion::{question_for, sha256_lines, target_parts, versions_fingerprint};
use super::fields::Fields;
use super::log::ChangeKind;
use super::materialize::{beside_deletion, flat_fields, resolved_block, version_fields};
use super::{PurgeQuestion, SyncObject};
use crate::blocks::{assemble, canonical};
use crate::model::{Block, FlatBlock, Heads, StructureNode};
use crate::people::load_person;
use crate::{tr, Error, Result, Store};

/// Was die Wahl einer Fassung ergäbe.
#[derive(Debug, Clone, PartialEq)]
pub struct ConflictSide {
    /// Für [`Store::resolve_shown_conflict`].
    pub uid: String,
    /// Gerät, das die Fassung geschrieben hat.
    pub device: String,
    /// Letzte Bearbeitung der Fassung.
    pub at: i64,
    /// Das steht gerade da.
    pub current: bool,
    /// Der ganze Block ohne Unterblöcke; `None`: gelöscht (nur bei `kind == "deleted"`) oder kein Block.
    pub block: Option<Block>,
    /// Titel bzw. Wert des Personenfelds (Listen: ein Eintrag je Zeile).
    pub text: Option<String>,
}

/// Ein offener Konflikt mit den Fassungen, die zur Wahl stehen: jedes Ergebnis einmal, das gezeigte zuerst.
#[derive(Debug, Clone, PartialEq)]
pub struct ConflictView {
    pub conflict: SyncConflict,
    /// Titel der Notiz bzw. Name der Person; kann leer sein.
    pub title: String,
    pub sides: Vec<ConflictSide>,
    /// Nur neben einer Löschung: weitere Fassungen des Blocks. Löschen träfe auch sie; nach „Behalten“ stehen sie zur
    /// Wahl.
    pub more: Vec<ConflictSide>,
    /// Worin sich die Fassungen unterscheiden: `type`, `content` oder `props.<Schlüssel>`, `title` oder der Name des
    /// Personenfelds. Leer, wenn eine davon gelöscht ist.
    pub fields: Vec<String>,
    pub seen: String,
}

/// Eine Fassung, die eine andere ersetzt hat und die niemand mehr ansieht, wo es keine Wahl gibt.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReplacedVersion {
    /// Block-ID oder `title`.
    pub target: String,
    pub uid: String,
    /// Der ersetzte Titel. Anders als ein Block hat er keine Historie.
    pub title: Option<String>,
}

/// Eine offene Löschabfrage.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestionView {
    pub question: PurgeQuestion,
    /// Wann gelöscht wurde, nach der Uhr dort.
    pub deleted_at: i64,
    pub seen: String,
}

/// Marken von vor einer Übernahme, nur von dem, was dabei anders wurde. Je Block `None`: Es gab ihn hier nicht.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct AdoptedOver {
    /// Titel und Metadaten bzw. die Person.
    #[cfg_attr(feature = "ts", ts(optional))]
    pub meta: Option<Heads>,
    #[cfg_attr(feature = "ts", ts(optional))]
    pub structure: Option<Heads>,
    pub blocks: BTreeMap<String, Option<Heads>>,
}

/// Die Antwort kommt zu spät.
pub(super) fn settled() -> Error {
    Error::Settled(tr!(
        "Das ist schon entschieden.",
        "This has already been decided."
    ))
}

/// Es ist noch offen, sieht aber anders aus als das, worauf die Antwort sich bezieht.
fn changed() -> Error {
    Error::Settled(tr!(
        "Hier hat sich inzwischen etwas geändert. Bitte noch einmal ansehen.",
        "Something has changed here in the meantime. Please take another look."
    ))
}

fn version_kind(c: &SyncConflict) -> Result<ChangeKind> {
    match c.object_kind.as_str() {
        "block" => Ok(ChangeKind::Block),
        "document" => Ok(ChangeKind::Document),
        "person" => Ok(ChangeKind::Person),
        kind => Err(Error::Invalid(tr!(
            "Unbekannte Art von Konflikt: {kind}",
            "Unknown kind of conflict: {kind}"
        ))),
    }
}

fn single(fb: FlatBlock) -> Option<Block> {
    let node = StructureNode {
        id: fb.id.clone(),
        children: Vec::new(),
    };
    assemble(&[node], &HashMap::from([(fb.id.clone(), fb)])).pop()
}

/// Ein Personenfeld zum Lesen. Listen haben je Eintrag eine Zeile, die Bezeichnung zuerst.
fn field_text(value: &Value) -> String {
    let entry = |v: &Value| {
        let text = |key: &str| v[key].as_str().filter(|t| !t.is_empty());
        let keys = ["value", "street", "postalCode", "city", "region", "country"];
        let values = keys.iter().filter_map(|k| text(k));
        let values = values.collect::<Vec<_>>().join(", ");
        match text("label") {
            Some(label) => format!("{label}: {values}"),
            None => values,
        }
    };
    match value {
        Value::Array(list) => list.iter().map(entry).collect::<Vec<_>>().join("\n"),
        v => v.as_str().unwrap_or_default().to_string(),
    }
}

/// `tx` nur zum Lesen, für einen einheitlichen Stand.
fn conflict_view(tx: &Transaction, conflict: SyncConflict) -> Result<ConflictView> {
    let kind = version_kind(&conflict)?;
    let id = conflict.object_id.as_str();
    let title = if kind == ChangeKind::Person {
        load_person(tx, id)?.display_name
    } else {
        tx.query_row("SELECT title FROM documents WHERE id = ?1", [id], |r| {
            r.get(0)
        })?
    };
    // Dazu die strittigen Felder der Fassung; für Blöcke alle.
    let side = |uid: &String| -> Result<(ConflictSide, Option<Fields>)> {
        let (version, device, at): (i64, String, i64) = tx
            .prepare_cached(&format!(
                "SELECT version_id, origin_device, last_edit FROM {} WHERE uid = ?1",
                kind.table()
            ))?
            .query_row([uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let (mut block, mut text) = (None, None);
        let content = if kind == ChangeKind::Block {
            let flat = resolved_block(tx, id, &conflict.target, uid)?;
            let fields = flat.as_ref().map(|b| flat_fields(id, b)).transpose()?;
            block = flat.and_then(single);
            fields
        } else {
            let mut fields = version_fields(tx, kind, id, version)?;
            fields.retain(|k, _| *k == conflict.target);
            text = Some(
                fields
                    .get(&conflict.target)
                    .map_or_else(String::new, field_text),
            );
            Some(fields)
        };
        let side = ConflictSide {
            uid: uid.clone(),
            device,
            at,
            current: *uid == conflict.winner_uid,
            block,
            text,
        };
        Ok((side, content))
    };
    let shown = [&conflict.winner_uid];
    let all = shown.into_iter().chain(&conflict.other_uids).map(side);
    let (sides, contents): (Vec<_>, Vec<_>) = all.collect::<Result<Vec<_>>>()?.into_iter().unzip();
    let more = if conflict.kind == "deleted" {
        beside_deletion(tx, id, &conflict.target, &conflict.winner_uid)?
    } else {
        Vec::new()
    };
    let more = more.iter().map(|uid| Ok(side(uid)?.0));
    let more = more.collect::<Result<Vec<_>>>()?;

    let mut lines = vec![serde_json::to_string(&conflict)?];
    lines.extend(contents.iter().map(|f| match f {
        Some(f) => canonical(&Value::Object(f.clone().into_iter().collect())),
        None => String::new(),
    }));
    if kind == ChangeKind::Block {
        // Neben einer Löschung steht nicht jede Fassung zur Wahl; „Löschen“ träfe sie trotzdem.
        let nodes = load_nodes(tx, kind, id, Some(&conflict.target))?;
        lines.push(Mark::of(&heads(&nodes)).to_heads());
    }

    let mut fields = BTreeSet::new();
    if let Some(all) = contents
        .iter()
        .map(Option::as_ref)
        .collect::<Option<Vec<_>>>()
    {
        let keys: BTreeSet<&String> = all.iter().flat_map(|f| f.keys()).collect();
        let differs = |k: &&String| all.iter().any(|f| f.get(*k) != all[0].get(*k));
        fields = keys.into_iter().filter(differs).cloned().collect();
    }
    Ok(ConflictView {
        title,
        sides,
        more,
        fields: fields.into_iter().collect(),
        seen: sha256_lines(&lines),
        conflict,
    })
}

/// Steht der Konflikt noch so da, wie ihn der Nutzer sah, und das Objekt nicht im Papierkorb?
pub(super) fn check_conflict(tx: &Transaction, c: &SyncConflict, seen: &str) -> Result<()> {
    let find = |filter| -> Result<Option<SyncConflict>> {
        let same = |o: &SyncConflict| o.object_kind == c.object_kind && o.target == c.target;
        let open = load(tx, Some(&c.object_id), filter)?;
        Ok(open.into_iter().find(same))
    };
    let Some(open) = find(SHOWN)? else {
        // Im Papierkorb: Die Wahl wäre eine Bearbeitung und holte es heraus.
        let trashed = find("1")?.is_some();
        return Err(if trashed { changed() } else { settled() });
    };
    if conflict_view(tx, open)?.seen != seen {
        return Err(changed());
    }
    Ok(())
}

fn question_seen(conn: &Connection, q: &PurgeQuestion) -> Result<String> {
    let versions = versions_fingerprint(conn, &q.target)?;
    Ok(sha256_lines(&[q.deletion_uid.clone(), versions]))
}

/// Ist die Frage noch offen und, vor dem Löschen, noch die, die der Nutzer sah? „Behalten“ nimmt nichts weg.
pub(super) fn check_question(
    conn: &Connection,
    q: &PurgeQuestion,
    seen: &str,
    keep: bool,
) -> Result<()> {
    match question_for(conn, &q.target)? {
        Some(open) if open.deletion_uid == q.deletion_uid => {
            if !keep && question_seen(conn, &open)? != seen {
                return Err(changed());
            }
            Ok(())
        }
        _ => Err(settled()),
    }
}

/// Versionen, die ein Stand mit der Marke `over` nicht enthielt.
fn unseen(nodes: Vec<VersionNode>, over: Option<&Heads>) -> Result<Vec<VersionNode>> {
    let mark = over.map(|h| Mark::parse(h)).transpose()?;
    let known: BTreeSet<String> = match &mark {
        Some(mark) => mark.contained_in(&nodes),
        None => BTreeSet::new(),
    };
    Ok(nodes
        .into_iter()
        .filter(|n| !known.contains(&n.uid))
        .collect())
}

impl Store {
    /// Offene Konflikte, alle oder nur die eines Objekts: je Notiz erst der Titel, dann die Blöcke von oben nach unten;
    /// danach die Personen. Was im Papierkorb liegt, steht erst nach dem Wiederherstellen wieder zur Wahl.
    pub fn conflict_views(&self, object_id: Option<&str>) -> Result<Vec<ConflictView>> {
        let mut open = load(&self.conn, object_id, SHOWN)?;
        if open.is_empty() {
            return Ok(Vec::new());
        }
        let mut places: HashMap<String, HashMap<String, usize>> = HashMap::new();
        for c in open.iter().filter(|c| c.object_kind == "block") {
            if !places.contains_key(&c.object_id) {
                let order = self.structure_order(&c.object_id)?;
                let order = order.into_iter().enumerate().map(|(i, b)| (b, i));
                places.insert(c.object_id.clone(), order.collect());
            }
        }
        open.sort_by_cached_key(|c| {
            // Den Titel hat die Reihenfolge nicht (`None` steht vorn), einen gelöschten Block auch nicht (ans Ende).
            let place = (c.object_kind == "block").then(|| {
                let place = places[&c.object_id].get(&c.target);
                place.copied().unwrap_or(usize::MAX)
            });
            (c.object_kind == "person", c.object_id.clone(), place)
        });
        let tx = self.conn.unchecked_transaction()?;
        open.into_iter().map(|c| conflict_view(&tx, c)).collect()
    }

    /// Was in dieser Notiz neben dem Gezeigten offen ist: der Ersatz für [`Store::conflict_views`], wo es keine Wahl gibt.
    pub fn replaced_versions(&self, document_id: &str) -> Result<Vec<ReplacedVersion>> {
        let mut replaced = Vec::new();
        let tx = self.conn.unchecked_transaction()?;
        for c in load(&tx, Some(document_id), SHOWN)? {
            // Hier gelöscht, dort geändert: Die geänderte Zeile bleibt immer stehen, ersetzt wurde nichts.
            if c.kind == "deleted" {
                continue;
            }
            let kind = version_kind(&c)?;
            for uid in c.other_uids {
                let title = (kind == ChangeKind::Document)
                    .then(|| -> Result<String> {
                        let version = tx.query_row(
                            "SELECT version_id FROM document_versions WHERE uid = ?1",
                            [&uid],
                            |r| r.get(0),
                        )?;
                        let fields = version_fields(&tx, kind, document_id, version)?;
                        Ok(fields.get(&c.target).map_or_else(String::new, field_text))
                    })
                    .transpose()?;
                replaced.push(ReplacedVersion {
                    target: c.target.clone(),
                    uid,
                    title,
                });
            }
        }
        Ok(replaced)
    }

    /// Wie viele Konflikte [`Store::conflict_views`] zeigt.
    pub fn open_conflict_count(&self) -> Result<usize> {
        let sql = format!("SELECT count(*) FROM sync_conflicts WHERE {SHOWN}");
        let n: i64 = self.conn.query_row(&sql, [], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// [`Store::purge_questions`] mit Fingerabdruck.
    pub fn question_views(&self) -> Result<Vec<QuestionView>> {
        let view = |question| {
            let seen = question_seen(&self.conn, &question)?;
            let deleted_at = self.conn.query_row(
                "SELECT at FROM sync_deletions WHERE uid = ?1",
                [&question.deletion_uid],
                |r| r.get(0),
            )?;
            Ok(QuestionView {
                question,
                deleted_at,
                seen,
            })
        };
        self.purge_questions()?.into_iter().map(view).collect()
    }

    /// Gerät der neuesten Änderung, die ein Editor eben übernommen hat; `None`: Sie entstand auf diesem Gerät (in einem
    /// anderen Fenster). Die neueste Version des Objekts wäre es oft nicht: Das kann die eigene Speicherung sein.
    pub fn last_foreign_device(
        &self,
        object: &SyncObject,
        over: &AdoptedOver,
    ) -> Result<Option<String>> {
        let mut new = Vec::new();
        let mut add = |kind, id: &str, block: Option<&str>, over: Option<&Heads>| -> Result<()> {
            let mut nodes = load_nodes(&self.conn, kind, id, block)?;
            if over.is_none() {
                // Den Block gab es im Fenster nicht. Vielleicht war er hier gelöscht, und jemand holte ihn zurück.
                let own = nodes.iter().filter(|n| n.origin == self.device_id());
                let known = collect_strict(&by_uid(&nodes), &own.collect::<Vec<_>>());
                let known: BTreeSet<String> = known.into_iter().map(String::from).collect();
                nodes.retain(|n| !known.contains(&n.uid));
            }
            new.extend(unseen(nodes, over)?);
            Ok(())
        };
        match object {
            SyncObject::Person(id) => {
                add(ChangeKind::Person, id, None, over.meta.as_ref())?;
            }
            SyncObject::Document(id) => {
                if over.meta.is_some() {
                    add(ChangeKind::Document, id, None, over.meta.as_ref())?;
                }
                if over.structure.is_some() {
                    add(ChangeKind::Structure, id, None, over.structure.as_ref())?;
                }
                for (block, heads) in &over.blocks {
                    add(ChangeKind::Block, id, Some(block), heads.as_ref())?;
                }
            }
        }
        new.retain(|n| n.origin != self.device_id());
        let newest = new
            .into_iter()
            .max_by(|a, b| a.order_key().cmp(&b.order_key()));
        Ok(newest.map(|n| n.origin))
    }

    /// Gerät, dessen Bearbeitung (oder „Wiederherstellen“) das Objekt aus dem Papierkorb holte.
    pub fn restored_by(&self, object: &SyncObject) -> Result<Option<String>> {
        let (_, id) = target_parts(object);
        let (table, column, blocks) = match object {
            SyncObject::Document(_) => (
                "document_versions",
                "document_id",
                " UNION ALL SELECT uid, origin_device, hlc FROM block_versions WHERE document_id = ?1 \
                 UNION ALL SELECT uid, origin_device, hlc FROM structure_versions WHERE document_id = ?1",
            ),
            SyncObject::Person(_) => ("person_versions", "person_id", ""),
        };
        let trash: Option<(String, String)> = self
            .conn
            .query_row(
                &format!(
                    "SELECT origin_device, known FROM {table} WHERE {column} = ?1 \
                     AND deleted_at IS NOT NULL AND known IS NOT NULL \
                     ORDER BY hlc DESC, origin_device DESC, uid DESC LIMIT 1"
                ),
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((by, known)) = trash else {
            return Ok(None);
        };
        // Wie Regel 4.5: was der Löschende nicht kannte. Holte er es selbst zurück, ist es seine Version danach.
        let found = self.conn.query_row(
            &format!(
                "SELECT v.origin_device FROM ( \
                   SELECT uid, origin_device, hlc FROM {table} WHERE {column} = ?1 AND deleted_at IS NULL{blocks} \
                 ) v JOIN sync_changes c ON c.uid = v.uid \
                 WHERE c.seq > COALESCE((SELECT value FROM json_each(?2) WHERE key = v.origin_device), 0) \
                 ORDER BY v.origin_device = ?3, v.hlc DESC, v.origin_device DESC LIMIT 1"
            ),
            params![id, known, by],
            |r| r.get(0),
        );
        Ok(found.optional()?)
    }

    /// Wie [`Store::resolve_conflict`], aber nur, wenn alles noch so ist, wie [`Store::conflict_views`] es mit `seen`
    /// lieferte; sonst [`Error::Settled`].
    pub fn resolve_shown_conflict(
        &mut self,
        c: &SyncConflict,
        seen: &str,
        pick_uid: &str,
        now: i64,
    ) -> Result<()> {
        self.resolve(c, pick_uid, Some(seen), now)
    }

    /// Wie [`Store::answer_purge_question`], aber gelöscht wird nur, was [`Store::question_views`] mit `seen` lieferte;
    /// sonst [`Error::Settled`].
    pub fn answer_shown_question(
        &mut self,
        q: &PurgeQuestion,
        seen: &str,
        keep: bool,
        now: i64,
    ) -> Result<()> {
        self.answer(q, Some(seen), keep, now)
    }
}
