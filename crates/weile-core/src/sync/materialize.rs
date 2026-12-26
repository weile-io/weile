//! Aktueller Stand eines Dokuments als Funktion seiner Versionen (Regeln 4.1–4.4).
//!
//! Der Stand hängt nur von den lokal vorhandenen Versionen ab, nicht von der Ankunftsreihenfolge
//! oder der Uhrzeit: Aus den Köpfen jedes Objekts wird feldweise nach der Herkunft der Werte bzw.
//! als Baum gegen die gemeinsame Basis zusammengeführt. Das Ergebnis wird **nicht** als Version gespeichert; die nächste
//! lokale Bearbeitung nennt alle Köpfe als Basis, bei offenem Konflikt nur, was sie ändert
//! (`edit`). Konflikte sind abgeleitete Daten.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{Map, Value};

use super::basis::Mark;
use super::dag::{begun_anew, common_base, heads, load_nodes, parse_bases, VersionNode};
use super::deletion::{erase, gate, Gate};
use super::fields::{chosen, is_marked, offered, FieldConflict, Fields, Zone, DELETED_AT};
use super::log::ChangeKind;
use super::package::SyncObject;
use super::tree::{merge_structure, TreeSide};
use crate::blocks::canonical;
use crate::model::{
    DocumentKind, DocumentMeta, FlatBlock, Heads, Person, PersonData, StructureNode,
};
use crate::people::write_row;
use crate::store::{
    clear_derived, document_title, reindex_document, reindex_linking, reindex_mentions,
};
use crate::{tr, Error, Result};

/// Was das Zusammenführen am Dokument bewirkt hat (für Hinweise).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Materialized {
    pub restored_from_trash: bool,
    pub removed: bool,
}

/// Gelesene Strukturbäume und Blockinhalte beim Zusammenführen seit dem Öffnen (nur für Tests).
#[doc(hidden)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MaterializeStats {
    pub trees_parsed: u64,
    pub blocks_parsed: u64,
}

/// Zähler für [`MaterializeStats`], im Store gehalten.
#[derive(Debug, Default)]
pub(crate) struct ParseCounter {
    trees: AtomicU64,
    blocks: AtomicU64,
}

impl ParseCounter {
    fn tree(&self) {
        self.trees.fetch_add(1, Ordering::Relaxed);
    }

    fn block(&self) {
        self.blocks.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn stats(&self) -> MaterializeStats {
        MaterializeStats {
            trees_parsed: self.trees.load(Ordering::Relaxed),
            blocks_parsed: self.blocks.load(Ordering::Relaxed),
        }
    }
}

/// Eine Konfliktzeile für `sync_conflicts`.
struct ConflictRow {
    object_kind: &'static str,
    target: String,
    kind: &'static str,
    winner: String,
    others: Vec<String>,
}

/// Führt die Köpfe `hs` nach der Herkunft ihrer Felder zusammen (`fields`).
fn merge_heads(
    nodes: &[VersionNode],
    hs: &[&VersionNode],
    fields: &mut BTreeMap<i64, Fields>,
) -> Result<(Fields, Vec<FieldConflict>)> {
    if let [h] = hs {
        return Ok((fields.remove(&h.version_id).expect("geladen"), Vec::new()));
    }
    let zone = Zone::new(nodes, hs, &BTreeSet::new());
    let origins = zone.read(|n| Ok(fields.remove(&n.version_id).expect("geladen")))?;
    Ok(origins.merge(hs))
}

/// Felder einer Dokumentversion.
fn document_fields(
    title: String,
    anchor_at: i64,
    anchor_tz: String,
    kind: String,
    deleted_at: Option<i64>,
) -> Fields {
    BTreeMap::from([
        ("title".to_string(), Value::from(title)),
        ("anchor_at".to_string(), Value::from(anchor_at)),
        ("anchor_tz".to_string(), Value::from(anchor_tz)),
        ("kind".to_string(), Value::from(kind)),
        (
            "deleted_at".to_string(),
            deleted_at.map_or(Value::Null, Value::from),
        ),
    ])
}

fn bad_version(doc: &str) -> Error {
    Error::Invalid(tr!(
        "Ungültige Version im Dokument {}",
        "Invalid version in document {}",
        doc
    ))
}

/// Felder einer Blockversion: `type`, `content` (NULL → `null`) und `props.<Schlüssel>`.
/// Eine Löschung hat keine Felder.
fn block_fields(
    doc: &str,
    kind: Option<String>,
    props: Option<String>,
    content: Option<String>,
) -> Result<Fields> {
    let mut f = Fields::new();
    let Some(kind) = kind else {
        return Ok(f);
    };
    f.insert("type".into(), Value::from(kind));
    let content = match content {
        Some(c) => serde_json::from_str(&c).map_err(|_| bad_version(doc))?,
        None => Value::Null,
    };
    f.insert("content".into(), content);
    let props: Value =
        serde_json::from_str(props.as_deref().unwrap_or("{}")).map_err(|_| bad_version(doc))?;
    let Value::Object(props) = props else {
        return Err(bad_version(doc));
    };
    for (k, v) in props {
        f.insert(format!("props.{k}"), v);
    }
    Ok(f)
}

/// Eine Blockversion ohne Inhalt: Graph, Löschung und Zeitpunkt der letzten Bearbeitung.
struct BlockVersion {
    node: VersionNode,
    delete: bool,
    last_edit: i64,
}

/// Zusammengeführter Block.
struct BlockState {
    kind: String,
    props: String,
    content: Option<String>,
    updated_at: i64,
}

/// Alle Blockversionen des Dokuments (oder nur des Blocks `only`), nach `block_id`, ohne ihre
/// Inhalte zu lesen.
fn load_block_versions(
    conn: &Connection,
    doc: &str,
    only: Option<&str>,
) -> Result<BTreeMap<String, Vec<BlockVersion>>> {
    let mut stmt = conn.prepare_cached(
        "SELECT version_id, block_id, uid, rev, hlc, origin_device, bases, op, last_edit \
         FROM block_versions WHERE document_id = ?1 AND (?2 IS NULL OR block_id = ?2) \
         AND uid IS NOT NULL",
    )?;
    #[allow(clippy::type_complexity)]
    let rows: Vec<(i64, String, String, i64, i64, String, String, String, i64)> = stmt
        .query_map(params![doc, only], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
            ))
        })?
        .collect::<std::result::Result<_, _>>()?;
    let mut out: BTreeMap<String, Vec<BlockVersion>> = BTreeMap::new();
    for (version_id, block_id, uid, rev, hlc, origin, bases, op, last_edit) in rows {
        out.entry(block_id).or_default().push(BlockVersion {
            node: VersionNode {
                version_id,
                uid,
                rev,
                hlc,
                origin,
                bases: parse_bases(&bases)?,
            },
            delete: op == "delete",
            last_edit,
        });
    }
    Ok(out)
}

/// Marken aller vorhandenen Blöcke des Dokuments.
pub(crate) fn block_marks(conn: &Connection, doc: &str) -> Result<BTreeMap<String, Heads>> {
    let mut marks = BTreeMap::new();
    for (id, versions) in load_block_versions(conn, doc, None)? {
        let deleted = deletions(&versions);
        let nodes: Vec<VersionNode> = versions.into_iter().map(|v| v.node).collect();
        let hs = heads(&nodes);
        if hs.iter().any(|h| !deleted.contains(&h.version_id)) {
            marks.insert(id, Mark::of(&hs).to_heads());
        }
    }
    Ok(marks)
}

/// `type`, `props` und `content` einer Blockversion, so wie gespeichert.
type RawBlock = (Option<String>, Option<String>, Option<String>);

fn raw_block(tx: &Transaction, version_id: i64) -> Result<RawBlock> {
    let mut stmt =
        tx.prepare_cached("SELECT type, props, content FROM block_versions WHERE version_id = ?1")?;
    Ok(stmt.query_row([version_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)
}

/// Felder einer Version des Objekts `id` (bei Blöcken das Dokument; nur lebende).
pub(crate) fn version_fields(
    tx: &Transaction,
    kind: ChangeKind,
    id: &str,
    version_id: i64,
) -> Result<Fields> {
    match kind {
        ChangeKind::Block => {
            let (kind, props, content) = raw_block(tx, version_id)?;
            block_fields(id, kind, props, content)
        }
        ChangeKind::Document => meta_version_fields(tx, version_id),
        ChangeKind::Person => person_version_fields(tx, id, version_id),
        _ => unreachable!("ohne Felder"),
    }
}

/// Führt die lebenden Köpfe eines Blocks zusammen und nennt die Konflikte, die zu markieren sind; jede gelesene Version zählt in `parsed`.
fn merge_live(
    tx: &Transaction,
    doc: &str,
    nodes: &[VersionNode],
    live: &[&VersionNode],
    deleted: &BTreeSet<i64>,
    parsed: &ParseCounter,
) -> Result<(Fields, Vec<FieldConflict>)> {
    let read = |n: &VersionNode| {
        parsed.block();
        version_fields(tx, ChangeKind::Block, doc, n.version_id)
    };
    match live {
        [h] => Ok((read(h)?, Vec::new())),
        _ => {
            let (merged, mut conflicts) = Zone::new(nodes, live, deleted).read(read)?.merge(live);
            conflicts.retain(|c| is_marked(ChangeKind::Block, &c.field));
            Ok((merged, conflicts))
        }
    }
}

/// [`merge_live`] über die lebenden Köpfe von `versions`. Keine Zusammenführung eines Dokuments: nicht in dessen Zählern.
fn merge_versions(
    tx: &Transaction,
    doc: &str,
    versions: &[BlockVersion],
) -> Result<(Fields, Vec<FieldConflict>)> {
    let nodes: Vec<VersionNode> = versions.iter().map(|v| v.node.clone()).collect();
    let deleted = deletions(versions);
    let live: Vec<&VersionNode> = heads(&nodes)
        .into_iter()
        .filter(|h| !deleted.contains(&h.version_id))
        .collect();
    merge_live(tx, doc, &nodes, &live, &deleted, &ParseCounter::default())
}

/// `version_id`s der Löschungen.
fn deletions(versions: &[BlockVersion]) -> BTreeSet<i64> {
    versions
        .iter()
        .filter(|v| v.delete)
        .map(|v| v.node.version_id)
        .collect()
}

/// Führt einen Block zusammen. `None`: Der Block fehlt (nur Löschungen als Köpfe). Gelesen
/// werden nur die Inhalte der lebenden Köpfe und der Versionen seit ihrem gemeinsamen Stand; bei genau einem Kopf
/// ohne Löschung gar keiner, wenn `current` (die bisherige Zeile in `blocks`) schon genau dessen
/// gespeicherte Fassung ist.
fn merge_block(
    tx: &Transaction,
    doc: &str,
    block_id: &str,
    versions: &[BlockVersion],
    current: Option<&BlockState>,
    parsed: &ParseCounter,
    conflicts: &mut Vec<ConflictRow>,
) -> Result<Option<BlockState>> {
    let nodes: Vec<VersionNode> = versions.iter().map(|v| v.node.clone()).collect();
    let by_vid: BTreeMap<i64, &BlockVersion> =
        versions.iter().map(|v| (v.node.version_id, v)).collect();
    let hs = heads(&nodes);
    let (deletes, live): (Vec<&VersionNode>, Vec<&VersionNode>) =
        hs.iter().partition(|h| by_vid[&h.version_id].delete);
    if live.is_empty() {
        return Ok(None);
    }
    let updated_at = live
        .iter()
        .map(|h| by_vid[&h.version_id].last_edit)
        .max()
        .expect("nicht leer");
    if let ([head], [], Some(cur)) = (live.as_slice(), deletes.as_slice(), current) {
        // Ein Kopf, kein Konflikt: Ergebnis ist die kanonische Form seiner Fassung. Gleicht die
        // gespeicherte Fassung Zeichen für Zeichen der bisherigen Zeile (selbst kanonisch, weil
        // aus `canonical` geschrieben; `serde_json::Map` ist sortiert, Gleitkommazahlen liest
        // `float_roundtrip` verlustfrei), ist sie es schon.
        let (kind, props, content) = raw_block(tx, head.version_id)?;
        if cur.updated_at == updated_at
            && kind.as_deref() == Some(cur.kind.as_str())
            && props.as_deref() == Some(cur.props.as_str())
            && content == cur.content
        {
            return Ok(Some(BlockState {
                kind: cur.kind.clone(),
                props: cur.props.clone(),
                content: cur.content.clone(),
                updated_at,
            }));
        }
    }
    let (merged, field_conflicts) =
        merge_live(tx, doc, &nodes, &live, &deletions(versions), parsed)?;
    let key_of: BTreeMap<&str, (i64, &str, &str)> = nodes
        .iter()
        .map(|n| (n.uid.as_str(), n.order_key()))
        .collect();
    if let Some(del) = deletes
        .iter()
        .max_by(|a, b| a.order_key().cmp(&b.order_key()))
    {
        let winner = live
            .iter()
            .max_by(|a, b| a.order_key().cmp(&b.order_key()))
            .expect("nicht leer");
        conflicts.push(ConflictRow {
            object_kind: "block",
            target: block_id.to_string(),
            kind: "deleted",
            winner: winner.uid.clone(),
            others: vec![del.uid.clone()],
        });
    } else if let Some(winner) = field_conflicts
        .iter()
        .map(|c| c.winner.as_str())
        .max_by_key(|u| key_of[u])
    {
        conflicts.push(ConflictRow {
            object_kind: "block",
            target: block_id.to_string(),
            kind: "edit",
            winner: winner.to_string(),
            others: offered(&field_conflicts, winner),
        });
    }
    let fb = flat_from_fields(doc, block_id, &merged)?;
    Ok(Some(BlockState {
        kind: fb.kind,
        props: fb.props,
        content: fb.content,
        updated_at,
    }))
}

/// Felder (`type`, `content`, `props.<Schlüssel>`) → Block in Speicherform.
pub(crate) fn flat_from_fields(doc: &str, block_id: &str, fields: &Fields) -> Result<FlatBlock> {
    let kind = fields
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| bad_version(doc))?
        .to_string();
    let content = match fields.get("content") {
        None | Some(Value::Null) => None,
        Some(c) => Some(canonical(c)),
    };
    let props: Map<String, Value> = fields
        .iter()
        .filter_map(|(k, v)| k.strip_prefix("props.").map(|k| (k.to_string(), v.clone())))
        .collect();
    Ok(FlatBlock {
        id: block_id.to_string(),
        kind,
        props: canonical(&Value::Object(props)),
        content,
    })
}

/// Konfliktauflösung am Block (Spec 4.1, feldweise): Stand des Blocks, wenn die Fassung
/// `pick_uid` gewählt wird. Ausgangspunkt ist der zusammengeführte Stand der lebenden Köpfe;
/// nur die Felder, um die `pick_uid` mit anderen Köpfen streitet, kommen aus der gewählten
/// Fassung. Unstrittige Änderungen anderer Köpfe (etwa ein Häkchen) bleiben so erhalten.
/// `Ok(None)`: Die gewählte Fassung ist eine Löschung.
pub(crate) fn resolved_block(
    tx: &Transaction,
    doc: &str,
    block_id: &str,
    pick_uid: &str,
) -> Result<Option<FlatBlock>> {
    let versions = load_block_versions(tx, doc, Some(block_id))?
        .remove(block_id)
        .unwrap_or_default();
    let Some(picked) = versions.iter().find(|v| v.node.uid == pick_uid) else {
        return Err(Error::Invalid(tr!(
            "Fassung {pick_uid} fehlt",
            "Version {pick_uid} is missing"
        )));
    };
    if picked.delete {
        return Ok(None);
    }
    let (merged, field_conflicts) = merge_versions(tx, doc, &versions)?;
    let fields = chosen(&merged, &field_conflicts, pick_uid);
    flat_from_fields(doc, block_id, &fields).map(Some)
}

/// Was neben einer Löschung außer `winner` an lebenden Fassungen da ist, jedes Ergebnis einmal: Nach „Behalten“ stehen
/// sie zur Wahl.
pub(crate) fn beside_deletion(
    tx: &Transaction,
    doc: &str,
    block_id: &str,
    winner: &str,
) -> Result<Vec<String>> {
    let versions = load_block_versions(tx, doc, Some(block_id))?
        .remove(block_id)
        .unwrap_or_default();
    let (_, conflicts) = merge_versions(tx, doc, &versions)?;
    Ok(offered(&conflicts, winner))
}

/// Felder eines Blocks in Speicherform.
pub(crate) fn flat_fields(doc: &str, b: &FlatBlock) -> Result<Fields> {
    block_fields(
        doc,
        Some(b.kind.clone()),
        Some(b.props.clone()),
        b.content.clone(),
    )
}

/// Felder der Metadaten `m`.
pub(crate) fn meta_fields(m: &DocumentMeta) -> Fields {
    document_fields(
        m.title.clone(),
        m.anchor_at,
        m.anchor_tz.clone(),
        m.kind.as_str().to_string(),
        m.deleted_at,
    )
}

fn meta_version_fields(tx: &Transaction, version_id: i64) -> Result<Fields> {
    let mut stmt = tx.prepare_cached(
        "SELECT title, anchor_at, anchor_tz, kind, deleted_at \
         FROM document_versions WHERE version_id = ?1",
    )?;
    Ok(stmt.query_row([version_id], |r| {
        Ok(document_fields(
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
        ))
    })?)
}

/// Metadaten `m` mit den Feldern `fields`.
pub(crate) fn meta_from_fields(m: &DocumentMeta, fields: &Fields) -> Result<DocumentMeta> {
    let bad = || bad_version(&m.id);
    let text = |k: &str| fields.get(k).and_then(Value::as_str).ok_or_else(bad);
    Ok(DocumentMeta {
        title: text("title")?.to_string(),
        anchor_at: fields
            .get("anchor_at")
            .and_then(Value::as_i64)
            .ok_or_else(bad)?,
        anchor_tz: text("anchor_tz")?.to_string(),
        kind: DocumentKind::parse(text("kind")?).ok_or_else(bad)?,
        deleted_at: fields.get(DELETED_AT).and_then(Value::as_i64),
        ..m.clone()
    })
}

/// Felder einer Person aus ihren Angaben (JSON-Objekt; ein fehlender Schlüssel fehlt auch hier).
fn person_fields(id: &str, data: Value, deleted_at: Option<i64>) -> Result<Fields> {
    let Value::Object(data) = data else {
        return Err(bad_version(id));
    };
    let mut f: Fields = data.into_iter().collect();
    f.insert(
        "deleted_at".into(),
        deleted_at.map_or(Value::Null, Value::from),
    );
    Ok(f)
}

fn person_version_fields(tx: &Transaction, id: &str, version_id: i64) -> Result<Fields> {
    let mut stmt =
        tx.prepare_cached("SELECT data, deleted_at FROM person_versions WHERE version_id = ?1")?;
    let (data, deleted): (String, Option<i64>) =
        stmt.query_row([version_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let data = serde_json::from_str(&data).map_err(|_| bad_version(id))?;
    person_fields(id, data, deleted)
}

pub(crate) fn fields_of_person(p: &Person) -> Result<Fields> {
    person_fields(&p.id, serde_json::to_value(&p.data)?, p.deleted_at)
}

/// Angaben einer Person in Speicherform und Papierkorb aus ihren Feldern.
pub(crate) fn person_from_fields(mut fields: Fields) -> (String, Option<i64>) {
    let deleted = fields.remove(DELETED_AT).and_then(|v| v.as_i64());
    (
        canonical(&Value::Object(fields.into_iter().collect())),
        deleted,
    )
}

/// IDs aller Knoten eines Baums.
fn ids_of(tree: &[StructureNode]) -> impl Iterator<Item = &str> {
    let mut out = Vec::new();
    let mut stack: Vec<&StructureNode> = tree.iter().collect();
    while let Some(n) = stack.pop() {
        out.push(n.id.as_str());
        stack.extend(n.children.iter());
    }
    out.into_iter()
}

/// Seiten für das Zusammenführen der Köpfe eines Anfangs; `later` ist die Reihenfolge der späteren Anfänge.
fn start_sides<'a>(
    heads: &[&'a VersionNode],
    trees: &'a BTreeMap<i64, Vec<StructureNode>>,
    later: Option<&'a [StructureNode]>,
) -> Vec<TreeSide<'a>> {
    let heads = heads.iter().map(|h| TreeSide {
        key: h.order_key(),
        tree: &trees[&h.version_id],
        made_up: false,
    });
    let later = later.map(|tree| TreeSide {
        key: (i64::MIN, "", ""),
        tree,
        made_up: true,
    });
    heads.chain(later).collect()
}

/// Entfernt den Zustand eines Dokuments (Zeilen außerhalb der Versionstabellen). `event_notes` und
/// `mail_imports` bleiben (ohne Fremdschlüssel): Kommt das Dokument zurück, zählen sie wieder.
fn remove_state(tx: &Transaction, doc: &str) -> Result<()> {
    for sql in [
        "DELETE FROM blocks WHERE document_id = ?1",
        "DELETE FROM document_structure WHERE document_id = ?1",
        "DELETE FROM links WHERE source_document_id = ?1",
        "DELETE FROM tags WHERE document_id = ?1",
        "DELETE FROM mentions WHERE document_id = ?1",
        "DELETE FROM search_text WHERE document_id = ?1",
        "DELETE FROM tasks WHERE document_id = ?1",
        "DELETE FROM sync_conflicts WHERE object_kind IN ('block', 'document') AND object_id = ?1",
        "DELETE FROM documents WHERE id = ?1",
    ] {
        tx.execute(sql, [doc])?;
    }
    Ok(())
}

/// Entfernt den Zustand einer Person (ihre Versionen bleiben). Erwähnungen bleiben stehen.
fn remove_person_state(tx: &Transaction, id: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM sync_conflicts WHERE object_kind = 'person' AND object_id = ?1",
        [id],
    )?;
    let n = tx.execute("DELETE FROM people WHERE id = ?1", [id])?;
    if n > 0 {
        reindex_mentions(tx, id)?;
    }
    Ok(())
}

/// Regel 4.5: Gibt es eine Version des Dokuments (Block, Struktur oder Dokument mit
/// `deleted_at` NULL) von einem anderen Gerät als dem der Papierkorb-Version, die deren
/// `known` nicht deckt? Papierkorb-Version X: `deleted_at = t`, `known` gesetzt, größter
/// `order_key`; ohne solche gilt die Regel nicht.
fn edited_unseen(tx: &Transaction, doc: &str, nodes: &[VersionNode], t: i64) -> Result<bool> {
    edited_unseen_in(
        tx,
        doc,
        nodes,
        t,
        "SELECT version_id, known FROM document_versions \
         WHERE document_id = ?1 AND deleted_at = ?2 AND known IS NOT NULL AND uid IS NOT NULL",
        "SELECT uid, origin_device FROM block_versions WHERE document_id = ?1 \
         UNION ALL SELECT uid, origin_device FROM structure_versions WHERE document_id = ?1 \
         UNION ALL SELECT uid, origin_device FROM document_versions \
                   WHERE document_id = ?1 AND deleted_at IS NULL",
    )
}

/// Dasselbe für eine Person: Versionen mit `deleted_at` NULL von einem anderen Gerät als dem
/// von X, die X.`known` nicht deckt.
fn person_edited_unseen(tx: &Transaction, id: &str, nodes: &[VersionNode], t: i64) -> Result<bool> {
    edited_unseen_in(
        tx,
        id,
        nodes,
        t,
        "SELECT version_id, known FROM person_versions \
         WHERE person_id = ?1 AND deleted_at = ?2 AND known IS NOT NULL AND uid IS NOT NULL",
        "SELECT uid, origin_device FROM person_versions \
         WHERE person_id = ?1 AND deleted_at IS NULL",
    )
}

/// Gemeinsamer Teil von Regel 4.5. `x_sql` liefert `(version_id, known)` der Papierkorb-
/// Versionen (Parameter `?1` Objekt, `?2` Zeitpunkt); `versions_sql` liefert `(uid,
/// origin_device)` aller Versionen, die eine Bearbeitung sein können (Parameter `?1`).
fn edited_unseen_in(
    tx: &Transaction,
    id: &str,
    nodes: &[VersionNode],
    t: i64,
    x_sql: &str,
    versions_sql: &str,
) -> Result<bool> {
    let mut stmt = tx.prepare_cached(x_sql)?;
    let candidates: Vec<(i64, String)> = stmt
        .query_map(params![id, t], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let Some((x, known)) = candidates
        .into_iter()
        .filter_map(|(vid, k)| nodes.iter().find(|n| n.version_id == vid).map(|n| (n, k)))
        .max_by(|a, b| a.0.order_key().cmp(&b.0.order_key()))
    else {
        return Ok(false);
    };
    let known: BTreeMap<String, i64> = serde_json::from_str(&known).map_err(|_| bad_version(id))?;
    let x_origin = x.origin.clone();
    // Ein Eintrag ohne Protokollzeile (seq NULL) gilt als nicht gedeckt. Gerät wie in
    // `deletion::target_versions` aus dem Protokoll (dazu gehört `seq`), sonst aus der Zeile.
    let mut stmt = tx.prepare_cached(&format!(
        "SELECT COALESCE(c.origin_device, v.origin_device) AS origin, c.seq \
         FROM ({versions_sql}) v LEFT JOIN sync_changes c ON c.uid = v.uid \
         WHERE v.uid IS NOT NULL AND COALESCE(c.origin_device, v.origin_device) <> ?2"
    ))?;
    let mut rows = stmt.query(params![id, x_origin])?;
    while let Some(r) = rows.next()? {
        let origin: String = r.get(0)?;
        let seq: Option<i64> = r.get(1)?;
        if seq.is_none_or(|s| s > known.get(&origin).copied().unwrap_or(0)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Berechnet den Stand der Person aus ihren Versionen (Regel 4.7 ohne Löschen): feldweise
/// Zusammenführung der `data`-Schlüssel und von `deleted_at`, Konflikt je Datenfeld,
/// Regel 4.5 gegen den Papierkorb. Schreibt `people` und zieht die Erwähnungen nach.
pub(crate) fn materialize_person(tx: &Transaction, id: &str) -> Result<Materialized> {
    let mut result = Materialized::default();
    // Regel 4.7: endgültig gelöscht.
    match gate(tx, &SyncObject::Person(id.to_string()))? {
        Gate::Erase => {
            result.removed = erase(tx, &SyncObject::Person(id.to_string()))?;
            return Ok(result);
        }
        Gate::Hide => {
            remove_person_state(tx, id)?;
            return Ok(result);
        }
        Gate::Normal => {}
    }
    let nodes = load_nodes(tx, ChangeKind::Person, id, None)?;
    if nodes.is_empty() {
        return Ok(result);
    }
    let mut fields: BTreeMap<i64, Fields> = BTreeMap::new();
    let mut created_at = i64::MAX;
    let mut updated_at = i64::MIN;
    {
        let mut stmt = tx.prepare_cached(
            "SELECT version_id, data, deleted_at, valid_from, last_edit \
             FROM person_versions WHERE person_id = ?1 AND uid IS NOT NULL",
        )?;
        let mut rows = stmt.query([id])?;
        while let Some(r) = rows.next()? {
            let text: String = r.get(1)?;
            let data = serde_json::from_str(&text).map_err(|_| bad_version(id))?;
            fields.insert(r.get(0)?, person_fields(id, data, r.get(2)?)?);
            created_at = created_at.min(r.get(3)?);
            updated_at = updated_at.max(r.get(4)?);
        }
    }
    let hs = heads(&nodes);
    let (mut merged, field_conflicts) = merge_heads(&nodes, &hs, &mut fields)?;
    let mut deleted_at = merged.remove("deleted_at").and_then(|v| v.as_i64());
    // Regel 4.5: Der Papierkorb gilt nicht gegen eine Bearbeitung, die der Löschende nie sah.
    if let Some(t) = deleted_at {
        if person_edited_unseen(tx, id, &nodes, t)? {
            deleted_at = None;
        }
    }
    let data: PersonData = serde_json::from_value(Value::Object(merged.into_iter().collect()))
        .map_err(|_| bad_version(id))?;

    let previous: Option<Option<i64>> = tx
        .query_row("SELECT deleted_at FROM people WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    result.restored_from_trash = matches!(previous, Some(Some(_))) && deleted_at.is_none();
    if previous.is_none() {
        tx.execute(
            "INSERT INTO people (id, data, display_name, sort_key, created_at, updated_at, agent_created) \
             VALUES (?1, '{}', '', '', ?2, ?3, 0)",
            params![id, created_at, updated_at],
        )?;
    }
    write_row(tx, id, &data, updated_at)?;
    tx.execute(
        "UPDATE people SET deleted_at = ?2, created_at = ?3 WHERE id = ?1",
        params![id, deleted_at, created_at],
    )?;
    reindex_mentions(tx, id)?;

    tx.execute(
        "DELETE FROM sync_conflicts WHERE object_kind = 'person' AND object_id = ?1",
        [id],
    )?;
    for c in field_conflicts
        .into_iter()
        .filter(|c| is_marked(ChangeKind::Person, &c.field))
    {
        tx.execute(
            "INSERT INTO sync_conflicts (object_kind, object_id, target, kind, winner_uid, other_uids) \
             VALUES ('person', ?1, ?2, 'edit', ?3, ?4)",
            params![
                id,
                c.field,
                c.winner,
                serde_json::to_string(&offered(std::slice::from_ref(&c), &c.winner))?
            ],
        )?;
    }
    Ok(result)
}

/// Berechnet den Stand des Dokuments aus seinen Versionen und schreibt ihn samt abgeleiteter
/// Daten und Konflikte. Ohne Dokumentversion wird der Zustand entfernt.
pub(crate) fn materialize_document(
    tx: &Transaction,
    doc: &str,
    parsed: &ParseCounter,
) -> Result<Materialized> {
    let mut result = Materialized::default();
    let mut conflicts: Vec<ConflictRow> = Vec::new();

    // 0. Regel 4.6: endgültig gelöscht.
    match gate(tx, &SyncObject::Document(doc.to_string()))? {
        Gate::Erase => {
            result.removed = erase(tx, &SyncObject::Document(doc.to_string()))?;
            return Ok(result);
        }
        Gate::Hide => {
            remove_state(tx, doc)?;
            return Ok(result);
        }
        Gate::Normal => {}
    }

    // 1. Metadaten.
    let doc_nodes = load_nodes(tx, ChangeKind::Document, doc, None)?;
    if doc_nodes.is_empty() {
        remove_state(tx, doc)?;
        return Ok(result);
    }
    let mut doc_fields: BTreeMap<i64, Fields> = BTreeMap::new();
    let mut created_at = i64::MAX;
    let mut updated_at = i64::MIN;
    {
        let mut stmt = tx.prepare_cached(
            "SELECT version_id, title, anchor_at, anchor_tz, kind, deleted_at, valid_from, last_edit \
             FROM document_versions WHERE document_id = ?1 AND uid IS NOT NULL",
        )?;
        let mut rows = stmt.query([doc])?;
        while let Some(r) = rows.next()? {
            doc_fields.insert(
                r.get(0)?,
                document_fields(r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?),
            );
            created_at = created_at.min(r.get(6)?);
            updated_at = updated_at.max(r.get(7)?);
        }
    }
    let doc_heads = heads(&doc_nodes);
    let (meta, meta_conflicts) = merge_heads(&doc_nodes, &doc_heads, &mut doc_fields)?;
    for c in meta_conflicts
        .into_iter()
        .filter(|c| is_marked(ChangeKind::Document, &c.field))
    {
        conflicts.push(ConflictRow {
            object_kind: "document",
            target: "title".into(),
            kind: "edit",
            others: offered(std::slice::from_ref(&c), &c.winner),
            winner: c.winner,
        });
    }
    let title = meta
        .get("title")
        .and_then(Value::as_str)
        .ok_or_else(|| bad_version(doc))?;
    let anchor_at = meta
        .get("anchor_at")
        .and_then(Value::as_i64)
        .ok_or_else(|| bad_version(doc))?;
    let anchor_tz = meta
        .get("anchor_tz")
        .and_then(Value::as_str)
        .ok_or_else(|| bad_version(doc))?;
    let kind = meta
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| bad_version(doc))?;
    let mut deleted_at = meta.get("deleted_at").and_then(Value::as_i64);
    // Regel 4.5: Der Papierkorb gilt nicht gegen eine Bearbeitung, die der Löschende nie sah.
    if let Some(t) = deleted_at {
        if edited_unseen(tx, doc, &doc_nodes, t)? {
            deleted_at = None;
        }
    }

    // 2. Blöcke. Die bisherige Zeile in `blocks` erspart bei unverändertem Block das Lesen.
    let current: BTreeMap<String, BlockState> = {
        let mut stmt = tx.prepare_cached(
            "SELECT block_id, type, props, content, updated_at FROM blocks WHERE document_id = ?1",
        )?;
        let rows = stmt.query_map([doc], |r| {
            Ok((
                r.get::<_, String>(0)?,
                BlockState {
                    kind: r.get(1)?,
                    props: r.get(2)?,
                    content: r.get(3)?,
                    updated_at: r.get(4)?,
                },
            ))
        })?;
        rows.collect::<std::result::Result<_, _>>()?
    };
    let mut blocks: BTreeMap<String, BlockState> = BTreeMap::new();
    for (block_id, versions) in load_block_versions(tx, doc, None)? {
        updated_at = updated_at.max(
            versions
                .iter()
                .map(|v| v.last_edit)
                .max()
                .unwrap_or(i64::MIN),
        );
        let cur = current.get(&block_id);
        if let Some(state) =
            merge_block(tx, doc, &block_id, &versions, cur, parsed, &mut conflicts)?
        {
            blocks.insert(block_id, state);
        }
    }

    // 3. Blockreihenfolge. Gelesen werden nur die Bäume der Köpfe, der gemeinsamen Basis und,
    // falls nötig, der Versionen für verwaiste Blöcke (neueste zuerst, bis jeder gefunden ist).
    let present: BTreeSet<String> = blocks.keys().cloned().collect();
    let st_nodes = load_nodes(tx, ChangeKind::Structure, doc, None)?;
    let mut last_edits: BTreeMap<i64, i64> = BTreeMap::new();
    let mut valid_from: BTreeMap<i64, i64> = BTreeMap::new();
    {
        let mut stmt = tx.prepare_cached(
            "SELECT version_id, last_edit, valid_from FROM structure_versions \
             WHERE document_id = ?1 AND uid IS NOT NULL",
        )?;
        let mut rows = stmt.query([doc])?;
        while let Some(r) = rows.next()? {
            last_edits.insert(r.get(0)?, r.get(1)?);
            valid_from.insert(r.get(0)?, r.get(2)?);
        }
    }
    let load_tree = |vid: i64| -> Result<Vec<StructureNode>> {
        let mut stmt =
            tx.prepare_cached("SELECT structure FROM structure_versions WHERE version_id = ?1")?;
        let text: String = stmt.query_row([vid], |r| r.get(0))?;
        parsed.tree();
        serde_json::from_str(&text).map_err(|_| bad_version(doc))
    };
    let st_heads = heads(&st_nodes);
    // Köpfe je Anfang, der früheste zuerst, jeweils mit ihrer gemeinsamen Basis.
    let mut starts: Vec<(Vec<&VersionNode>, Option<&VersionNode>)> = Vec::new();
    let mut rest = st_heads.clone();
    while !rest.is_empty() {
        let anew = begun_anew(&st_nodes, &rest, &valid_from);
        let (later, first): (Vec<_>, Vec<_>) = rest
            .into_iter()
            .partition(|h| anew.contains(h.uid.as_str()));
        let base = common_base(&st_nodes, &first);
        starts.push((first, base));
        rest = later;
    }
    let mut trees: BTreeMap<i64, Vec<StructureNode>> = BTreeMap::new();
    let bases = starts.iter().filter_map(|(_, base)| *base);
    for n in st_heads.iter().copied().chain(bases) {
        if let std::collections::btree_map::Entry::Vacant(e) = trees.entry(n.version_id) {
            e.insert(load_tree(n.version_id)?);
        }
    }
    // Blöcke, die in keinem Strukturkopf stehen (etwa auf einer Seite entfernt, auf der anderen
    // nur bearbeitet): Die neueste Strukturversion, die sie enthält, kommt als zusätzliche Seite
    // mit kleinstem Schlüssel hinzu. So stehen sie wieder an ihrer letzten bekannten Stelle,
    // statt hinten angefügt zu werden; Primärkopf und Basis bleiben die der echten Köpfe.
    let mut extra: Vec<&VersionNode> = Vec::new();
    {
        let in_heads: BTreeSet<&str> = st_heads
            .iter()
            .flat_map(|h| ids_of(&trees[&h.version_id]))
            .collect();
        let mut orphans: BTreeSet<&str> = present
            .iter()
            .map(String::as_str)
            .filter(|b| !in_heads.contains(b))
            .collect();
        if !orphans.is_empty() {
            let mut by_key: Vec<&VersionNode> = st_nodes.iter().collect();
            by_key.sort_by(|a, b| b.order_key().cmp(&a.order_key()));
            let mut loaded: Vec<(i64, Vec<StructureNode>)> = Vec::new();
            for n in by_key {
                let fresh = if trees.contains_key(&n.version_id) {
                    None
                } else {
                    Some(load_tree(n.version_id)?)
                };
                let hit = {
                    let tree = fresh.as_ref().unwrap_or_else(|| &trees[&n.version_id]);
                    let ids: BTreeSet<&str> = ids_of(tree).collect();
                    let before = orphans.len();
                    orphans.retain(|b| !ids.contains(b));
                    orphans.len() < before
                };
                if hit {
                    extra.push(n);
                    loaded.extend(fresh.map(|t| (n.version_id, t)));
                }
                if orphans.is_empty() {
                    break;
                }
            }
            trees.extend(loaded);
        }
    }
    let tree_of = |n: &VersionNode| trees[&n.version_id].as_slice();
    let first = starts.first();
    // Die Köpfe eines späteren Anfangs erst untereinander: So steht dort schon, was die Geräte zeigten, die den
    // ersten noch nicht kannten. Das Ergebnis kommt als eine Seite zum nächstfrüheren.
    let mut later: Option<Vec<StructureNode>> = None;
    for (heads, base) in starts.iter().skip(1).rev() {
        let sides = start_sides(heads, &trees, later.as_deref());
        let ids: BTreeSet<&str> = sides.iter().flat_map(|s| ids_of(s.tree)).collect();
        let here = present.iter().filter(|b| ids.contains(b.as_str()));
        let here = here.cloned().collect();
        later = Some(merge_structure(base.map(tree_of), &sides, &here));
    }
    let heads = first.map_or(&[][..], |(heads, _)| heads);
    let mut sides = start_sides(heads, &trees, later.as_deref());
    sides.extend(extra.into_iter().map(|n| TreeSide {
        key: (i64::MIN, "", &n.uid),
        tree: tree_of(n),
        made_up: false,
    }));
    if sides.is_empty() {
        // Ohne Strukturversion: alle Blöcke nach ID.
        sides.push(TreeSide {
            key: (i64::MIN, "", ""),
            tree: &[],
            made_up: false,
        });
    }
    let st_base = first.and_then(|(_, base)| base.map(tree_of));
    let structure = merge_structure(st_base, &sides, &present);
    let structure_updated = st_heads
        .iter()
        .map(|h| last_edits[&h.version_id])
        .max()
        .unwrap_or(created_at);
    updated_at = updated_at.max(last_edits.values().copied().max().unwrap_or(i64::MIN));

    // 4. Zustand schreiben.
    let previous: Option<Option<i64>> = tx
        .query_row(
            "SELECT deleted_at FROM documents WHERE id = ?1",
            [doc],
            |r| r.get(0),
        )
        .optional()?;
    // Name in Links (Titel, Papierkorb, bei Notiz ohne Titel der Zeitpunkt) vor dem Schreiben.
    let link_name = document_title(tx, doc);
    let exists = previous.is_some();
    result.restored_from_trash = matches!(previous, Some(Some(_))) && deleted_at.is_none();
    if exists {
        tx.execute(
            "UPDATE documents SET title = ?2, anchor_at = ?3, anchor_tz = ?4, kind = ?5, \
             deleted_at = ?6, created_at = ?7, updated_at = ?8 WHERE id = ?1",
            params![doc, title, anchor_at, anchor_tz, kind, deleted_at, created_at, updated_at],
        )?;
    } else {
        tx.execute(
            "INSERT INTO documents (id, title, anchor_at, anchor_tz, kind, deleted_at, created_at, \
             updated_at, agent_created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)",
            params![doc, title, anchor_at, anchor_tz, kind, deleted_at, created_at, updated_at],
        )?;
    }
    // Titel suchbar wie in `Store::set_title`.
    tx.execute(
        "DELETE FROM search_text WHERE document_id = ?1 AND block_id = ''",
        [doc],
    )?;
    if !title.trim().is_empty() {
        tx.execute(
            "INSERT INTO search_text (document_id, block_id, text) VALUES (?1, '', ?2)",
            params![doc, title],
        )?;
    }
    // `current` ist nach `block_id` sortiert und seit Schritt 2 unverändert.
    for block_id in current.keys().filter(|k| !blocks.contains_key(*k)) {
        tx.execute(
            "DELETE FROM blocks WHERE document_id = ?1 AND block_id = ?2",
            params![doc, block_id],
        )?;
        clear_derived(tx, doc, block_id)?;
    }
    for (block_id, b) in &blocks {
        tx.execute(
            "INSERT INTO blocks (document_id, block_id, type, props, content, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(document_id, block_id) DO UPDATE SET \
             type = excluded.type, props = excluded.props, content = excluded.content, \
             updated_at = excluded.updated_at",
            params![doc, block_id, b.kind, b.props, b.content, b.updated_at],
        )?;
    }
    tx.execute(
        "INSERT INTO document_structure (document_id, structure, updated_at) VALUES (?1, ?2, ?3) \
         ON CONFLICT(document_id) DO UPDATE SET structure = excluded.structure, \
         updated_at = excluded.updated_at",
        params![doc, serde_json::to_string(&structure)?, structure_updated],
    )?;
    reindex_document(tx, doc)?;
    // Die verlinkenden Dokumente hängen nur vom Namen ab; sonst bleibt ihr Index, wie er ist.
    if document_title(tx, doc) != link_name {
        reindex_linking(tx, doc)?;
    }

    // 5. Konflikte neu schreiben.
    tx.execute(
        "DELETE FROM sync_conflicts WHERE object_kind IN ('block', 'document') AND object_id = ?1",
        [doc],
    )?;
    for c in conflicts {
        tx.execute(
            "INSERT INTO sync_conflicts (object_kind, object_id, target, kind, winner_uid, other_uids) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                c.object_kind,
                doc,
                c.target,
                c.kind,
                c.winner,
                serde_json::to_string(&c.others)?
            ],
        )?;
    }
    Ok(result)
}

/// Nummer der Regeln in diesem Modul, `fields` und `tree`. Erhöhen, wenn dieselben Versionen einen anderen Stand
/// oder andere Konflikte ergeben; beim nächsten Öffnen wird dann neu zusammengeführt.
/// 1: nach Herkunft der Werte (Etappe 4); alle Gewinner stehen in der Konfliktzeile.
/// 2: Passen Art und Inhalt nicht zusammen, gilt ein Block im Ganzen.
const MERGE_RULE: i64 = 2;
pub(crate) const MERGE_RULE_KEY: &str = "merge_rule";

/// Führt nach einer Änderung der Regeln einmalig alle Objekte mit mehreren Köpfen neu zusammen. Sonst
/// behielten sie das alte Ergebnis bis zum nächsten Einspielen, und zwei Geräte zeigten Verschiedenes.
/// Scheitert es (etwa an einer beschädigten Fassung), bleibt alles, wie es war, und die Bibliothek geht
/// trotzdem auf; beim nächsten Öffnen wird es wieder versucht.
pub(crate) fn refresh_merged(conn: &mut Connection, parsed: &ParseCounter) {
    if let Err(e) = merge_again(conn, parsed) {
        eprintln!("weile: Nach dem Update nicht neu zusammengeführt: {e}");
    }
}

fn merge_again(conn: &mut Connection, parsed: &ParseCounter) -> Result<()> {
    let done: Option<i64> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [MERGE_RULE_KEY],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|v| v.parse().ok());
    if done >= Some(MERGE_RULE) || crate::db::reads_only(conn)? {
        return Ok(());
    }
    let tx = conn.transaction()?;
    for doc in with_several_heads(
        &tx,
        "SELECT document_id, 'b' || block_id, uid, rev, bases FROM block_versions WHERE uid IS NOT NULL \
         UNION ALL SELECT document_id, 's', uid, rev, bases FROM structure_versions WHERE uid IS NOT NULL \
         UNION ALL SELECT document_id, 'd', uid, rev, bases FROM document_versions WHERE uid IS NOT NULL",
    )? {
        materialize_document(&tx, &doc, parsed)?;
    }
    for person in with_several_heads(
        &tx,
        "SELECT person_id, '', uid, rev, bases FROM person_versions WHERE uid IS NOT NULL",
    )? {
        materialize_person(&tx, &person)?;
    }
    tx.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![MERGE_RULE_KEY, MERGE_RULE.to_string()],
    )?;
    tx.commit()?;
    Ok(())
}

/// Dokumente bzw. Personen, von denen ein Teil mehrere Köpfe hat. `sql` liefert (Objekt, Teil, `uid`,
/// Revision, Basen).
fn with_several_heads(tx: &Transaction, sql: &str) -> Result<BTreeSet<String>> {
    let mut revs: BTreeMap<String, ((String, String), i64)> = BTreeMap::new();
    let mut named: BTreeMap<String, i64> = BTreeMap::new();
    let mut stmt = tx.prepare(sql)?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let uid: String = r.get(2)?;
        for (base, rev) in parse_bases(&r.get::<_, String>(4)?)? {
            if base != uid {
                let e = named.entry(base).or_insert(rev);
                *e = rev.max(*e);
            }
        }
        revs.insert(uid, ((r.get(0)?, r.get(1)?), r.get(3)?));
    }
    let mut parts: BTreeSet<(String, String)> = BTreeSet::new();
    let mut out = BTreeSet::new();
    for (uid, (part, rev)) in revs {
        if named.get(&uid).is_none_or(|n| *n < rev) && !parts.insert(part.clone()) {
            out.insert(part.0);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::Reason;
    use crate::sync::record::{affected_targets, read_entry, store_foreign};
    use crate::{Block, Document, Store};
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};

    const TZ: &str = "Europe/Berlin";
    const T0: i64 = 1_796_000_000_000;
    const MIN: i64 = 60_000;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tmp() -> Dir {
        let d = std::env::temp_dir().join(format!("weile-merge-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn inline(t: &str) -> Value {
        json!([{"type": "text", "text": t, "styles": {}}])
    }

    fn para(id: &str, t: &str) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(inline(t)),
            children: vec![],
        }
    }

    fn task(id: &str, t: &str, checked: bool) -> Block {
        Block {
            id: id.into(),
            kind: "checkListItem".into(),
            props: json!({ "checked": checked }),
            content: Some(inline(t)),
            children: vec![],
        }
    }

    fn store_a() -> Store {
        let mut a = Store::open_in_memory()
            .unwrap()
            .with_device("dev-a")
            .unwrap();
        a.ensure_library_id().unwrap();
        a
    }

    /// Zweites Gerät derselben Bibliothek: Sicherung von `a`, als eigene Datei geöffnet.
    fn twin(a: &Store, dir: &Path, device: &str) -> Store {
        let info = a.backup_now(dir, Reason::Manual, T0).unwrap();
        let path = dir.join(format!("{device}.db"));
        std::fs::rename(a.backup_dir(dir).join(&info.file_name), &path).unwrap();
        Store::open(&path).unwrap().with_device(device).unwrap()
    }

    /// Spielt alle Einträge von `from` ein, die `to` noch nicht hat (eine Transaktion).
    fn pull(from: &Store, to: &mut Store) {
        let known = to.version_vector().unwrap();
        let mut entries = Vec::new();
        for dev in from.version_vector().unwrap().keys() {
            let after = known.get(dev).copied().unwrap_or(0);
            for c in from.changes_since(dev, after, usize::MAX).unwrap() {
                entries.push(read_entry(&from.conn, &c).unwrap());
            }
        }
        let tx = to.conn.transaction().unwrap();
        for e in &entries {
            store_foreign(&tx, e).unwrap();
        }
        let (docs, _) = affected_targets(&entries);
        for d in &docs {
            materialize_document(&tx, d, &to.parsed).unwrap();
        }
        tx.commit().unwrap();
    }

    fn sync_both(a: &mut Store, b: &mut Store) {
        pull(a, b);
        pull(b, a);
    }

    type Conflict = (String, String, String, String, String, String);

    fn conflicts(s: &Store) -> Vec<Conflict> {
        s.conn
            .prepare(
                "SELECT object_kind, object_id, target, kind, winner_uid, other_uids \
                 FROM sync_conflicts ORDER BY object_kind, object_id, target",
            )
            .unwrap()
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            })
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap()
    }

    fn texts(d: &Document) -> Vec<String> {
        d.blocks
            .iter()
            .map(|b| {
                b.content
                    .as_ref()
                    .and_then(|c| c.get(0))
                    .and_then(|c| c.get("text"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            })
            .collect()
    }

    /// `uid` der neuesten Fassung eines Blocks von `device`.
    fn block_uid(s: &Store, block: &str, device: &str) -> String {
        s.conn
            .query_row(
                "SELECT uid FROM block_versions WHERE block_id = ?1 AND origin_device = ?2 \
                 ORDER BY hlc DESC LIMIT 1",
                [block, device],
                |r| r.get(0),
            )
            .unwrap()
    }

    /// Dokument mit Blöcken auf A, dazu Zwilling B.
    fn setup(dir: &Path, blocks: &[Block]) -> (Store, Store, String) {
        let mut a = store_a();
        let id = a.create_document(T0, TZ, None).unwrap().id;
        a.save_document(&id, blocks, T0 + MIN).unwrap();
        let b = twin(&a, dir, "dev-b");
        (a, b, id)
    }

    #[test]
    fn fast_forward_edit_arrives() {
        let d = tmp();
        let (mut a, mut b, id) = setup(&d.0, &[para("x", "eins")]);
        a.save_document(&id, &[para("x", "zwei")], T0 + 2 * MIN)
            .unwrap();
        pull(&a, &mut b);
        assert_eq!(b.get_document(&id).unwrap(), a.get_document(&id).unwrap());
        assert!(conflicts(&b).is_empty());
    }

    #[test]
    fn new_document_arrives() {
        let d = tmp();
        let mut a = store_a();
        let mut b = twin(&a, &d.0, "dev-b");
        let id = a.create_document(T0 + MIN, TZ, None).unwrap().id;
        a.save_document(
            &id,
            &[
                para("x", "Apfelkuchen backen"),
                task("t", "Milch kaufen", false),
            ],
            T0 + 2 * MIN,
        )
        .unwrap();
        pull(&a, &mut b);
        let doc = b.get_document(&id).unwrap();
        assert_eq!(doc, a.get_document(&id).unwrap());
        assert_eq!(doc.meta.created_at, T0 + MIN);
        let hits = b.search("Apfelkuchen", 10).unwrap();
        assert!(hits.iter().any(|h| h.meta.id == id));
        let tasks = b.list_tasks(false, 10).unwrap();
        assert!(tasks
            .iter()
            .any(|t| t.document_id == id && t.text == "Milch kaufen"));
    }

    #[test]
    fn concurrent_edits_of_different_blocks_both_survive() {
        let d = tmp();
        let (mut a, mut b, id) = setup(&d.0, &[para("x", "eins"), para("y", "zwei")]);
        a.save_document(&id, &[para("x", "eins A"), para("y", "zwei")], T0 + 2 * MIN)
            .unwrap();
        b.save_document(&id, &[para("x", "eins"), para("y", "zwei B")], T0 + 3 * MIN)
            .unwrap();
        sync_both(&mut a, &mut b);
        let da = a.get_document(&id).unwrap();
        assert_eq!(texts(&da), ["eins A", "zwei B"]);
        assert_eq!(b.get_document(&id).unwrap().blocks, da.blocks);
        assert!(conflicts(&a).is_empty());
        assert!(conflicts(&b).is_empty());
    }

    #[test]
    fn checked_and_text_changes_merge_without_conflict() {
        let d = tmp();
        let (mut a, mut b, id) = setup(&d.0, &[task("t", "Milch", false)]);
        a.save_document(&id, &[task("t", "Milch", true)], T0 + 2 * MIN)
            .unwrap();
        b.save_document(&id, &[task("t", "Hafermilch", false)], T0 + 3 * MIN)
            .unwrap();
        sync_both(&mut a, &mut b);
        for s in [&a, &b] {
            let doc = s.get_document(&id).unwrap();
            assert_eq!(doc.blocks, vec![task("t", "Hafermilch", true)]);
            assert!(conflicts(s).is_empty());
        }
    }

    #[test]
    fn concurrent_text_edits_conflict_higher_hlc_wins() {
        let d = tmp();
        let (mut a, mut b, id) = setup(&d.0, &[para("x", "eins")]);
        a.save_document(&id, &[para("x", "Variante A")], T0 + 2 * MIN)
            .unwrap();
        b.save_document(&id, &[para("x", "Variante B")], T0 + 3 * MIN)
            .unwrap();
        let (ua, ub) = (block_uid(&a, "x", "dev-a"), block_uid(&b, "x", "dev-b"));
        sync_both(&mut a, &mut b);
        // B hat später bearbeitet: größerer HLC.
        for s in [&a, &b] {
            assert_eq!(texts(&s.get_document(&id).unwrap()), ["Variante B"]);
        }
        let expected = vec![(
            "block".to_string(),
            id.clone(),
            "x".to_string(),
            "edit".to_string(),
            ub,
            format!("[\"{ua}\"]"),
        )];
        assert_eq!(conflicts(&a), expected);
        assert_eq!(conflicts(&b), expected);
    }

    #[test]
    fn same_content_is_no_conflict() {
        let d = tmp();
        let (mut a, mut b, id) = setup(&d.0, &[para("x", "eins")]);
        a.save_document(&id, &[para("x", "gleich")], T0 + 2 * MIN)
            .unwrap();
        b.save_document(&id, &[para("x", "gleich")], T0 + 3 * MIN)
            .unwrap();
        sync_both(&mut a, &mut b);
        for s in [&a, &b] {
            assert_eq!(texts(&s.get_document(&id).unwrap()), ["gleich"]);
            assert!(conflicts(s).is_empty());
        }
    }

    #[test]
    fn deleted_vs_edited_block_keeps_block() {
        let d = tmp();
        let (mut a, mut b, id) = setup(
            &d.0,
            &[para("x", "eins"), para("y", "zwei"), para("z", "drei")],
        );
        a.save_document(&id, &[para("x", "eins"), para("z", "drei")], T0 + 2 * MIN)
            .unwrap();
        b.save_document(
            &id,
            &[para("x", "eins"), para("y", "zwei B"), para("z", "drei")],
            T0 + 3 * MIN,
        )
        .unwrap();
        let (ua, ub) = (block_uid(&a, "y", "dev-a"), block_uid(&b, "y", "dev-b"));
        sync_both(&mut a, &mut b);
        let expected = vec![(
            "block".to_string(),
            id.clone(),
            "y".to_string(),
            "deleted".to_string(),
            ub,
            format!("[\"{ua}\"]"),
        )];
        for s in [&a, &b] {
            assert_eq!(
                texts(&s.get_document(&id).unwrap()),
                ["eins", "zwei B", "drei"]
            );
            assert_eq!(conflicts(s), expected);
        }
    }

    #[test]
    fn structure_inserts_from_both_sides_survive() {
        let d = tmp();
        let (mut a, mut b, id) = setup(&d.0, &[para("x", "eins"), para("y", "zwei")]);
        a.save_document(
            &id,
            &[para("x", "eins"), para("p", "von A"), para("y", "zwei")],
            T0 + 2 * MIN,
        )
        .unwrap();
        b.save_document(
            &id,
            &[para("x", "eins"), para("y", "zwei"), para("q", "von B")],
            T0 + 3 * MIN,
        )
        .unwrap();
        sync_both(&mut a, &mut b);
        for s in [&a, &b] {
            assert_eq!(
                texts(&s.get_document(&id).unwrap()),
                ["eins", "von A", "zwei", "von B"]
            );
            assert!(conflicts(s).is_empty());
        }
    }

    #[test]
    fn title_conflict_marked_anchor_not() {
        let d = tmp();
        let (mut a, mut b, id) = setup(&d.0, &[para("x", "eins")]);
        a.set_title(&id, "Titel A", T0 + 2 * MIN).unwrap();
        a.set_anchor(&id, T0 - 10 * MIN, TZ, T0 + 2 * MIN + 1)
            .unwrap();
        b.set_title(&id, "Titel B", T0 + 3 * MIN).unwrap();
        b.set_anchor(&id, T0 - 20 * MIN, TZ, T0 + 3 * MIN + 1)
            .unwrap();
        sync_both(&mut a, &mut b);
        for s in [&a, &b] {
            let m = s.get_meta(&id).unwrap();
            assert_eq!(m.title, "Titel B");
            assert_eq!(m.anchor_at, T0 - 20 * MIN, "Zeitpunkt nach HLC");
            let c = conflicts(s);
            assert_eq!(c.len(), 1);
            assert_eq!((c[0].0.as_str(), c[0].2.as_str()), ("document", "title"));
            assert_eq!(c[0].3, "edit");
        }
        assert_eq!(conflicts(&a), conflicts(&b));
        assert_eq!(a.get_document(&id).unwrap(), b.get_document(&id).unwrap());
    }

    #[test]
    fn edit_on_overwritten_revision_is_concurrent() {
        let d = tmp();
        let mut a = store_a();
        let id = a.create_document(T0, TZ, None).unwrap().id;
        let mut b = twin(&a, &d.0, "dev-b");
        a.save_document(&id, &[task("t", "Milch", false)], T0 + MIN)
            .unwrap();
        pull(&a, &mut b);
        b.save_document(&id, &[task("t", "Milch", true)], T0 + MIN + 2_000)
            .unwrap();
        // Im Zusammenfassungsfenster: dieselbe Version, Revision 2.
        a.save_document(&id, &[task("t", "Hafermilch", false)], T0 + MIN + 5_000)
            .unwrap();
        let rev: i64 = a
            .conn
            .query_row(
                "SELECT rev FROM block_versions WHERE block_id = 't'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rev, 2);
        sync_both(&mut a, &mut b);
        for s in [&a, &b] {
            let c = conflicts(s);
            assert_eq!(c.len(), 1, "{c:?}");
            assert_eq!((c[0].2.as_str(), c[0].3.as_str()), ("t", "edit"));
        }
        assert_eq!(conflicts(&a), conflicts(&b));
        assert_eq!(
            a.get_document(&id).unwrap().blocks,
            b.get_document(&id).unwrap().blocks
        );
    }

    #[test]
    fn pull_order_does_not_matter() {
        let d = tmp();
        let (mut a, mut b, id) = setup(
            &d.0,
            &[
                para("x", "eins"),
                para("y", "zwei"),
                task("t", "Milch", false),
            ],
        );
        let mut c = twin(&a, &d.0, "dev-c");
        let mut e = twin(&a, &d.0, "dev-d");
        a.save_document(
            &id,
            &[
                para("x", "eins A"),
                para("n", "neu A"),
                task("t", "Milch", true),
            ],
            T0 + 2 * MIN,
        )
        .unwrap();
        a.set_title(&id, "Titel A", T0 + 2 * MIN + 1).unwrap();
        b.save_document(
            &id,
            &[
                para("y", "zwei B"),
                para("x", "eins B"),
                task("t", "Hafermilch", false),
                para("m", "neu B"),
            ],
            T0 + 3 * MIN,
        )
        .unwrap();
        b.set_title(&id, "Titel B", T0 + 3 * MIN + 1).unwrap();
        pull(&a, &mut c);
        pull(&b, &mut c);
        pull(&b, &mut e);
        pull(&a, &mut e);
        assert_eq!(c.get_document(&id).unwrap(), e.get_document(&id).unwrap());
        assert_eq!(conflicts(&c), conflicts(&e));
        assert!(!conflicts(&c).is_empty());
    }

    fn linking_para(id: &str, target: &str) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(json!([
                {"type": "text", "text": "Siehe", "styles": {}},
                {"type": "docLink", "props": {"documentId": target}}
            ])),
            children: vec![],
        }
    }

    #[test]
    fn linking_not_reindexed_without_title_change() {
        let d = tmp();
        let mut a = store_a();
        let target = a.create_document(T0, TZ, None).unwrap().id;
        a.set_title(&target, "Vereinsheim", T0).unwrap();
        a.save_document(&target, &[para("x", "eins")], T0 + MIN)
            .unwrap();
        let linking: Vec<String> = (0..20)
            .map(|i| {
                let id = a.create_document(T0, TZ, None).unwrap().id;
                a.save_document(&id, &[linking_para(&format!("l{i}"), &target)], T0 + MIN)
                    .unwrap();
                id
            })
            .collect();
        let mut b = twin(&a, &d.0, "dev-b");
        assert_eq!(
            b.get_meta(&linking[0]).unwrap().snippet,
            "Siehe @Vereinsheim"
        );
        // Merkzeichen im Suchtext: Bliebe es nicht stehen, wäre neu indiziert worden.
        b.conn
            .execute(
                "UPDATE search_text SET text = 'Merkzeichen' WHERE block_id LIKE 'l%'",
                [],
            )
            .unwrap();
        let state = |s: &Store| -> Vec<(i64, String)> {
            linking
                .iter()
                .map(|id| {
                    let updated = s.get_meta(id).unwrap().updated_at;
                    let text: String = s
                        .conn
                        .query_row(
                            "SELECT text FROM search_text WHERE document_id = ?1 AND block_id <> ''",
                            [id],
                            |r| r.get(0),
                        )
                        .unwrap();
                    (updated, text)
                })
                .collect()
        };
        let before = state(&b);
        assert!(before.iter().all(|(_, t)| t == "Merkzeichen"));

        // Fremde Blockänderung am Ziel: die verlinkenden Dokumente bleiben unberührt.
        a.save_document(&target, &[para("x", "zwei")], T0 + 2 * MIN)
            .unwrap();
        pull(&a, &mut b);
        assert_eq!(texts(&b.get_document(&target).unwrap()), ["zwei"]);
        assert_eq!(state(&b), before);

        // Fremde Titeländerung: die Linkanzeige zeigt den neuen Titel.
        a.set_title(&target, "Clubhaus", T0 + 3 * MIN).unwrap();
        pull(&a, &mut b);
        for id in &linking {
            assert_eq!(b.get_meta(id).unwrap().snippet, "Siehe @Clubhaus");
            assert!(b
                .search("Clubhaus", 50)
                .unwrap()
                .iter()
                .any(|h| &h.meta.id == id));
        }
    }

    /// Wer nur liest, schreibt auch nach einem Update nichts.
    #[test]
    fn readers_never_merge_again() {
        let mut s = Store::open_in_memory().unwrap();
        let has = |s: &Store| s.get_setting(MERGE_RULE_KEY).unwrap().is_some();
        assert!(!has(&s));
        s.conn.pragma_update(None, "query_only", true).unwrap();
        refresh_merged(&mut s.conn, &s.parsed);
        assert!(!has(&s));
        s.conn.pragma_update(None, "query_only", false).unwrap();
        refresh_merged(&mut s.conn, &s.parsed);
        assert!(has(&s));
    }
}
