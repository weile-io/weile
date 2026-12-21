//! Aktueller Stand eines Dokuments als Funktion seiner Versionen (Regeln 4.1–4.4).
//!
//! Der Stand hängt nur von den lokal vorhandenen Versionen ab, nicht von der Ankunftsreihenfolge
//! oder der Uhrzeit: Aus den Köpfen jedes Objekts wird mit der gemeinsamen Basis feldweise bzw.
//! als Baum zusammengeführt. Das Ergebnis wird **nicht** als Version gespeichert; die nächste
//! lokale Bearbeitung nennt alle Köpfe als Basis. Konflikte sind abgeleitete Daten.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{Map, Value};

use super::dag::{common_base, heads, load_nodes, parse_bases, VersionNode};
use super::deletion::{erase, gate, Gate};
use super::fields::{merge_fields, FieldConflict, Side};
use super::log::ChangeKind;
use super::package::SyncObject;
use super::tree::{merge_structure, TreeSide};
use crate::blocks::canonical;
use crate::model::{FlatBlock, PersonData, StructureNode};
use crate::people::write_row;
use crate::store::{
    clear_derived, load_blocks, reindex_document, reindex_linking, reindex_mentions,
};
use crate::{tr, Error, Result};

/// Was das Zusammenführen am Dokument bewirkt hat (für Hinweise).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Materialized {
    pub restored_from_trash: bool,
    pub removed: bool,
}

type Fields = BTreeMap<String, Value>;

/// Eine Konfliktzeile für `sync_conflicts`.
struct ConflictRow {
    object_kind: &'static str,
    target: String,
    kind: &'static str,
    winner: String,
    others: Vec<String>,
}

/// Führt die Felder der Köpfe gegen ihre gemeinsame Basis zusammen.
fn merge_heads(
    nodes: &[VersionNode],
    hs: &[&VersionNode],
    fields: &BTreeMap<i64, Fields>,
) -> (Fields, Vec<FieldConflict>) {
    let base = common_base(nodes, hs).map(|b| &fields[&b.version_id]);
    let sides: Vec<Side> = hs
        .iter()
        .map(|h| Side {
            uid: &h.uid,
            key: h.order_key(),
            fields: &fields[&h.version_id],
        })
        .collect();
    merge_fields(base, &sides)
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

/// Eine Blockversion mit allem, was das Zusammenführen braucht.
struct BlockVersion {
    node: VersionNode,
    delete: bool,
    last_edit: i64,
    fields: Fields,
}

/// Zusammengeführter Block.
struct BlockState {
    kind: String,
    props: String,
    content: Option<String>,
    updated_at: i64,
}

/// Alle Blockversionen des Dokuments (oder nur des Blocks `only`), nach `block_id`.
fn load_block_versions(
    tx: &Transaction,
    doc: &str,
    only: Option<&str>,
) -> Result<BTreeMap<String, Vec<BlockVersion>>> {
    let mut stmt = tx.prepare_cached(
        "SELECT version_id, block_id, uid, rev, hlc, origin_device, bases, op, type, props, content, last_edit \
         FROM block_versions WHERE document_id = ?1 AND (?2 IS NULL OR block_id = ?2) \
         AND uid IS NOT NULL",
    )?;
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        i64,
        String,
        String,
        i64,
        i64,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        i64,
    )> = stmt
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
                r.get(9)?,
                r.get(10)?,
                r.get(11)?,
            ))
        })?
        .collect::<std::result::Result<_, _>>()?;
    let mut out: BTreeMap<String, Vec<BlockVersion>> = BTreeMap::new();
    for (version_id, block_id, uid, rev, hlc, origin, bases, op, kind, props, content, last_edit) in
        rows
    {
        let delete = op == "delete";
        let fields = if delete {
            Fields::new()
        } else {
            block_fields(doc, kind, props, content)?
        };
        out.entry(block_id).or_default().push(BlockVersion {
            node: VersionNode {
                version_id,
                uid,
                rev,
                hlc,
                origin,
                bases: parse_bases(&bases)?,
            },
            delete,
            last_edit,
            fields,
        });
    }
    Ok(out)
}

/// Führt einen Block zusammen. `None`: Der Block fehlt (nur Löschungen als Köpfe).
fn merge_block(
    doc: &str,
    block_id: &str,
    versions: &[BlockVersion],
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
    let fields: BTreeMap<i64, Fields> = versions
        .iter()
        .map(|v| (v.node.version_id, v.fields.clone()))
        .collect();
    let (merged, field_conflicts) = merge_heads(&nodes, &live, &fields);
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
        let others: BTreeSet<String> = field_conflicts
            .iter()
            .flat_map(|c| c.others.iter().cloned())
            .filter(|u| u != winner)
            .collect();
        conflicts.push(ConflictRow {
            object_kind: "block",
            target: block_id.to_string(),
            kind: "edit",
            winner: winner.to_string(),
            others: others.into_iter().collect(),
        });
    }
    let fb = flat_from_fields(doc, block_id, &merged)?;
    let updated_at = live
        .iter()
        .map(|h| by_vid[&h.version_id].last_edit)
        .max()
        .expect("nicht leer");
    Ok(Some(BlockState {
        kind: fb.kind,
        props: fb.props,
        content: fb.content,
        updated_at,
    }))
}

/// Felder (`type`, `content`, `props.<Schlüssel>`) → Block in Speicherform.
fn flat_from_fields(doc: &str, block_id: &str, fields: &Fields) -> Result<FlatBlock> {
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
    let nodes: Vec<VersionNode> = versions.iter().map(|v| v.node.clone()).collect();
    let by_vid: BTreeMap<i64, &BlockVersion> =
        versions.iter().map(|v| (v.node.version_id, v)).collect();
    let live: Vec<&VersionNode> = heads(&nodes)
        .into_iter()
        .filter(|h| !by_vid[&h.version_id].delete)
        .collect();
    let fields: BTreeMap<i64, Fields> = versions
        .iter()
        .map(|v| (v.node.version_id, v.fields.clone()))
        .collect();
    let (mut merged, field_conflicts) = merge_heads(&nodes, &live, &fields);
    for c in field_conflicts {
        if c.winner != pick_uid && !c.others.iter().any(|o| o == pick_uid) {
            continue;
        }
        match picked.fields.get(&c.field) {
            Some(v) => merged.insert(c.field, v.clone()),
            None => merged.remove(&c.field),
        };
    }
    flat_from_fields(doc, block_id, &merged).map(Some)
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

/// Entfernt den Zustand eines Dokuments (Zeilen außerhalb der Versionstabellen).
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
/// Drei-Wege-Zusammenführung der `data`-Schlüssel und von `deleted_at`, Konflikt je Datenfeld,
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
            let Value::Object(data) = serde_json::from_str(&text).map_err(|_| bad_version(id))?
            else {
                return Err(bad_version(id));
            };
            // Ein fehlender Schlüssel zählt als abwesend (kein Eintrag in der Map).
            let mut f: Fields = data.into_iter().collect();
            let deleted: Option<i64> = r.get(2)?;
            f.insert(
                "deleted_at".into(),
                deleted.map_or(Value::Null, Value::from),
            );
            fields.insert(r.get(0)?, f);
            created_at = created_at.min(r.get(3)?);
            updated_at = updated_at.max(r.get(4)?);
        }
    }
    let hs = heads(&nodes);
    let (mut merged, field_conflicts) = merge_heads(&nodes, &hs, &fields);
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
        .filter(|c| c.field != "deleted_at")
    {
        tx.execute(
            "INSERT INTO sync_conflicts (object_kind, object_id, target, kind, winner_uid, other_uids) \
             VALUES ('person', ?1, ?2, 'edit', ?3, ?4)",
            params![id, c.field, c.winner, serde_json::to_string(&c.others)?],
        )?;
    }
    Ok(result)
}

/// Berechnet den Stand des Dokuments aus seinen Versionen und schreibt ihn samt abgeleiteter
/// Daten und Konflikte. Ohne Dokumentversion wird der Zustand entfernt.
pub(crate) fn materialize_document(tx: &Transaction, doc: &str) -> Result<Materialized> {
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
    let (meta, meta_conflicts) = merge_heads(&doc_nodes, &doc_heads, &doc_fields);
    for c in meta_conflicts.into_iter().filter(|c| c.field == "title") {
        conflicts.push(ConflictRow {
            object_kind: "document",
            target: "title".into(),
            kind: "edit",
            winner: c.winner,
            others: c.others,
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

    // 2. Blöcke.
    let mut blocks: BTreeMap<String, BlockState> = BTreeMap::new();
    for (block_id, versions) in load_block_versions(tx, doc, None)? {
        updated_at = updated_at.max(
            versions
                .iter()
                .map(|v| v.last_edit)
                .max()
                .unwrap_or(i64::MIN),
        );
        if let Some(state) = merge_block(doc, &block_id, &versions, &mut conflicts)? {
            blocks.insert(block_id, state);
        }
    }

    // 3. Blockreihenfolge.
    let present: BTreeSet<String> = blocks.keys().cloned().collect();
    let st_nodes = load_nodes(tx, ChangeKind::Structure, doc, None)?;
    let mut trees: BTreeMap<i64, Vec<StructureNode>> = BTreeMap::new();
    let mut last_edits: BTreeMap<i64, i64> = BTreeMap::new();
    {
        let mut stmt = tx.prepare_cached(
            "SELECT version_id, structure, last_edit FROM structure_versions \
             WHERE document_id = ?1 AND uid IS NOT NULL",
        )?;
        let mut rows = stmt.query([doc])?;
        while let Some(r) = rows.next()? {
            let vid: i64 = r.get(0)?;
            let text: String = r.get(1)?;
            trees.insert(
                vid,
                serde_json::from_str(&text).map_err(|_| bad_version(doc))?,
            );
            last_edits.insert(vid, r.get(2)?);
        }
    }
    let st_heads = heads(&st_nodes);
    let st_base = common_base(&st_nodes, &st_heads).map(|b| trees[&b.version_id].as_slice());
    let mut sides: Vec<TreeSide> = st_heads
        .iter()
        .map(|h| TreeSide {
            key: h.order_key(),
            tree: &trees[&h.version_id],
        })
        .collect();
    // Blöcke, die in keinem Strukturkopf stehen (etwa auf einer Seite entfernt, auf der anderen
    // nur bearbeitet): Die neueste Strukturversion, die sie enthält, kommt als zusätzliche Seite
    // mit kleinstem Schlüssel hinzu. So stehen sie wieder an ihrer letzten bekannten Stelle,
    // statt hinten angefügt zu werden; Primärkopf und Basis bleiben die der echten Köpfe.
    let in_heads: BTreeSet<&str> = st_heads
        .iter()
        .flat_map(|h| ids_of(&trees[&h.version_id]))
        .collect();
    let orphans: Vec<&String> = present
        .iter()
        .filter(|b| !in_heads.contains(b.as_str()))
        .collect();
    if !orphans.is_empty() {
        let mut by_key: Vec<&VersionNode> = st_nodes.iter().collect();
        by_key.sort_by(|a, b| b.order_key().cmp(&a.order_key()));
        let contents: Vec<BTreeSet<&str>> = by_key
            .iter()
            .map(|n| ids_of(&trees[&n.version_id]).collect())
            .collect();
        let mut extra: BTreeSet<usize> = BTreeSet::new();
        for b in orphans {
            if let Some(i) = contents.iter().position(|c| c.contains(b.as_str())) {
                extra.insert(i);
            }
        }
        for i in extra {
            let n = by_key[i];
            sides.push(TreeSide {
                key: (i64::MIN, "", &n.uid),
                tree: &trees[&n.version_id],
            });
        }
    }
    if sides.is_empty() {
        // Ohne Strukturversion: alle Blöcke nach ID.
        sides.push(TreeSide {
            key: (i64::MIN, "", ""),
            tree: &[],
        });
    }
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
    let current = load_blocks(tx, doc)?;
    let mut gone: Vec<&String> = current
        .keys()
        .filter(|k| !blocks.contains_key(*k))
        .collect();
    gone.sort();
    for block_id in gone {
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
    reindex_linking(tx, doc)?;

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
            materialize_document(&tx, d).unwrap();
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
}
