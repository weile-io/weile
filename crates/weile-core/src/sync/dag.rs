//! Versionsgraph eines Objekts: Köpfe, gemeinsame Basis und die `bases`-Darstellung.
//! Kausalität gibt es nur über `bases`, nie über HLC oder `seq`.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection};

use super::log::ChangeKind;
use crate::{tr, Error, Result};

/// Eine Version im Graphen (nur die für Köpfe und Basis nötigen Angaben).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VersionNode {
    pub version_id: i64,
    pub uid: String,
    pub rev: i64,
    pub hlc: i64,
    pub origin: String,
    pub bases: Vec<(String, i64)>,
}

impl VersionNode {
    /// Reihenfolge zwischen Versionen: `(hlc, origin, uid)`; der höchste Wert ist die spätere Fassung.
    pub(crate) fn order_key(&self) -> (i64, &str, &str) {
        (self.hlc, &self.origin, &self.uid)
    }
}

/// Liest `bases` (JSON `[["<uid>", <rev>], …]`).
pub(crate) fn parse_bases(json: &str) -> Result<Vec<(String, i64)>> {
    serde_json::from_str::<Vec<(String, i64)>>(json)
        .map_err(|e| Error::Invalid(tr!("Ungültige Basisangabe: {}", "Invalid bases: {}", e)))
}

/// `known` für eine neue Dokument- bzw. Personenversion: der Versionsvektor, wenn sie in den
/// Papierkorb legt (`deleted_at` gesetzt) und alle Köpfe ein anderes `deleted_at` haben; sonst
/// `None`. Aufzurufen, bevor die neue Version protokolliert wird.
pub(crate) fn trash_known(
    conn: &Connection,
    kind: ChangeKind,
    heads: &[&VersionNode],
    deleted_at: Option<i64>,
) -> Result<Option<String>> {
    if deleted_at.is_none() {
        return Ok(None);
    }
    let sql = format!(
        "SELECT deleted_at FROM {} WHERE version_id = ?1",
        kind.table()
    );
    for h in heads {
        let d: Option<i64> = conn.query_row(&sql, [h.version_id], |r| r.get(0))?;
        if d == deleted_at {
            return Ok(None);
        }
    }
    let vector = super::log::vector_of(conn)?;
    Ok(Some(
        serde_json::to_string(&vector).expect("Vektor serialisieren"),
    ))
}

/// `bases` einer neuen Version: die abgelösten Köpfe als `[uid, rev]`, sortiert nach `uid`; leer ergibt `[]`.
pub(crate) fn bases_json(heads: &[(&str, i64)]) -> String {
    let mut sorted: Vec<&(&str, i64)> = heads.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let list: Vec<(&str, i64)> = sorted.into_iter().copied().collect();
    serde_json::to_string(&list).expect("Basen serialisieren")
}

/// Köpfe: nicht abgelöste Versionen, aufsteigend nach `order_key`. V ist abgelöst, wenn eine
/// andere Version `[V.uid, r]` mit `r ≥ V.rev` in `bases` hat. Linear in der Zahl der Basen.
pub(crate) fn heads(nodes: &[VersionNode]) -> Vec<&VersionNode> {
    // Höchste von anderen Versionen genannte Revision je `uid` (Selbstverweise zählen nicht).
    let mut named: BTreeMap<&str, i64> = BTreeMap::new();
    for n in nodes {
        for (u, r) in &n.bases {
            if *u != n.uid {
                let e = named.entry(u.as_str()).or_insert(*r);
                *e = (*e).max(*r);
            }
        }
    }
    let mut out: Vec<&VersionNode> = nodes
        .iter()
        .filter(|v| named.get(v.uid.as_str()).is_none_or(|r| *r < v.rev))
        .collect();
    out.sort_by(|a, b| a.order_key().cmp(&b.order_key()));
    out
}

/// Alle Versionen des Objekts: eines Blocks (`block_id`), der Blockreihenfolge oder der
/// Metadaten eines Dokuments bzw. einer Person (`object_id` = deren ID). Die Köpfe berechnet
/// der Aufrufer mit `heads`.
pub(crate) fn load_nodes(
    conn: &Connection,
    kind: ChangeKind,
    object_id: &str,
    block_id: Option<&str>,
) -> Result<Vec<VersionNode>> {
    let (table, col) = match kind {
        ChangeKind::Block => ("block_versions", "document_id"),
        ChangeKind::Structure => ("structure_versions", "document_id"),
        ChangeKind::Document => ("document_versions", "document_id"),
        ChangeKind::Person => ("person_versions", "person_id"),
        ChangeKind::Deletion
        | ChangeKind::Calendar
        | ChangeKind::EventNote
        | ChangeKind::DeviceRemoval
        | ChangeKind::Setting
        | ChangeKind::MailImport
        | ChangeKind::Reminder
        | ChangeKind::Attachment => {
            return Err(Error::Invalid(tr!(
                "Art {} hat keinen Versionsgraphen",
                "Kind {} has no version graph",
                kind.as_str()
            )))
        }
    };
    let extra = if kind == ChangeKind::Block {
        " AND block_id = ?2"
    } else {
        " AND ?2 IS NULL"
    };
    let sql = format!(
        "SELECT version_id, uid, rev, hlc, origin_device, bases FROM {table} \
         WHERE {col} = ?1{extra} AND uid IS NOT NULL"
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let raw = stmt
        .query_map(params![object_id, block_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    raw.into_iter()
        .map(|(version_id, uid, rev, hlc, origin, bases)| {
            Ok(VersionNode {
                version_id,
                uid,
                rev,
                hlc,
                origin,
                bases: parse_bases(&bases)?,
            })
        })
        .collect()
}

/// Index `uid` -> Version; einmal je Aufruf aufgebaut.
pub(crate) type ByUid<'a> = BTreeMap<&'a str, &'a VersionNode>;

pub(crate) fn by_uid(nodes: &[VersionNode]) -> ByUid<'_> {
    nodes.iter().map(|n| (n.uid.as_str(), n)).collect()
}

/// Läuft von den Startversionen über deren `bases` und sammelt die Vorfahren in `out`
/// (ohne die Startversionen selbst, außer sie sind Vorfahre einer anderen). Zeigt eine Kante
/// auf einen überschriebenen Stand (`r < rev`), zählt `u` selbst nicht, wohl aber seine
/// Vorfahren. Jede Version wird höchstens einmal entfaltet.
pub(crate) fn collect_strict<'a>(
    by_uid: &ByUid<'a>,
    starts: &[&'a VersionNode],
) -> BTreeSet<&'a str> {
    let mut out: BTreeSet<&str> = BTreeSet::new();
    let mut visited: BTreeSet<&str> = starts.iter().map(|n| n.uid.as_str()).collect();
    let mut stack: Vec<&VersionNode> = starts.to_vec();
    while let Some(cur) = stack.pop() {
        for (u, r) in &cur.bases {
            let Some(n) = by_uid.get(u.as_str()) else {
                continue;
            };
            if *r >= n.rev {
                out.insert(n.uid.as_str());
            }
            if visited.insert(n.uid.as_str()) {
                stack.push(n);
            }
        }
    }
    out
}

/// Vorfahren einer Version: sie selbst und transitiv alle lokal vorhandenen Basen.
pub(crate) fn ancestors<'a>(by_uid: &ByUid<'a>, start: &'a VersionNode) -> BTreeSet<&'a str> {
    let mut out = collect_strict(by_uid, &[start]);
    out.insert(start.uid.as_str());
    out
}

/// Gemeinsame Basis der Köpfe: Schnitt der Vorfahren, ohne die, die Vorfahre einer anderen
/// gemeinsamen sind; bei mehreren die mit größtem `order_key`. Bei einem Kopf `None`.
pub(crate) fn common_base<'a>(
    nodes: &'a [VersionNode],
    heads: &[&'a VersionNode],
) -> Option<&'a VersionNode> {
    if heads.len() < 2 {
        return None;
    }
    let by_uid = by_uid(nodes);
    let mut common: Option<BTreeSet<&str>> = None;
    for h in heads {
        let a = ancestors(&by_uid, h);
        common = Some(match common {
            None => a,
            Some(c) => c.intersection(&a).copied().collect(),
        });
    }
    let common = common?;
    let cands: Vec<&'a VersionNode> = nodes
        .iter()
        .filter(|n| common.contains(n.uid.as_str()))
        .collect();
    // Eine einzige Wanderung: alles, was Vorfahre einer anderen Kandidatin ist, scheidet aus.
    let dominated = collect_strict(&by_uid, &cands);
    cands
        .into_iter()
        .filter(|c| !dominated.contains(c.uid.as_str()))
        .max_by(|a, b| a.order_key().cmp(&b.order_key()))
}

/// Köpfe, deren Historie später neu begann als die eines anderen und die mit keinem Kopf des ersten Anfangs eine
/// Version gemeinsam haben. So schreibt ein Gerät, dem die Historie fehlte (nach „Behalten“): Sein Ausgangspunkt war
/// kein Stand, den jemand eingegeben hat. Auch eine Notiz, die ohne Blöcke abgeglichen wurde, kann zweimal beginnen;
/// ihre Köpfe haben dann in der Regel keine gemeinsamen Blöcke. Mit gemeinsamer Version gilt das gewöhnliche
/// Zusammenführen.
/// Wessen Anfang hier unbekannt ist (Basis fehlt), zählt nicht mit.
///
/// `valid_from` je `version_id`: Was früher begann, sagt nicht der `hlc`, denn den hebt das Zusammenfassen an.
pub(crate) fn begun_anew<'a>(
    nodes: &'a [VersionNode],
    heads: &[&'a VersionNode],
    valid_from: &BTreeMap<i64, i64>,
) -> BTreeSet<&'a str> {
    if heads.len() < 2 {
        return BTreeSet::new();
    }
    let by_uid = by_uid(nodes);
    let start = |n: &'a VersionNode| (valid_from[&n.version_id], n.uid.as_str());
    // Je Kopf mit bekanntem Anfang: der Anfang und alles, worauf er aufbaut (samt ihm selbst).
    let mut known = Vec::new();
    for h in heads.iter().copied() {
        let mut begin: Option<&VersionNode> = None;
        let mut line: BTreeSet<&str> = BTreeSet::from([h.uid.as_str()]);
        let mut stack = vec![h];
        while let Some(n) = stack.pop() {
            if n.bases.is_empty() && begin.is_none_or(|b| start(n) < start(b)) {
                begin = Some(n);
            }
            // Auch ein veralteter Verweis führt zum Anfang.
            let bases = n.bases.iter().filter_map(|(u, _)| by_uid.get(u.as_str()));
            stack.extend(bases.filter(|b| line.insert(b.uid.as_str())));
        }
        if let Some(b) = begin {
            known.push((h, start(b), line));
        }
    }
    let first = known.iter().map(|(_, b, _)| *b).min();
    let (original, later): (Vec<_>, Vec<_>) =
        known.into_iter().partition(|(_, b, _)| Some(*b) == first);
    later
        .into_iter()
        .filter(|(_, _, line)| original.iter().all(|(_, _, o)| o.is_disjoint(line)))
        .map(|(h, _, _)| h.uid.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: i64, uid: &str, rev: i64, hlc: i64, bases: &[(&str, i64)]) -> VersionNode {
        VersionNode {
            version_id: id,
            uid: uid.to_string(),
            rev,
            hlc,
            origin: "d".to_string(),
            bases: bases.iter().map(|(u, r)| (u.to_string(), *r)).collect(),
        }
    }

    fn uids<'a>(v: &[&'a VersionNode]) -> Vec<&'a str> {
        v.iter().map(|n| n.uid.as_str()).collect()
    }

    #[test]
    fn single_chain_has_one_head() {
        let n = vec![
            node(1, "a", 1, 10, &[]),
            node(2, "b", 1, 20, &[("a", 1)]),
            node(3, "c", 1, 30, &[("b", 1)]),
        ];
        assert_eq!(uids(&heads(&n)), ["c"]);
    }

    #[test]
    fn fork_has_two_heads_sorted_by_key() {
        let n = vec![
            node(1, "p", 1, 10, &[]),
            node(2, "x", 1, 40, &[("p", 1)]),
            node(3, "y", 1, 30, &[("p", 1)]),
        ];
        assert_eq!(uids(&heads(&n)), ["y", "x"]);
    }

    #[test]
    fn base_covering_old_revision_keeps_head() {
        let n = vec![node(1, "a", 2, 10, &[]), node(2, "b", 1, 20, &[("a", 1)])];
        assert_eq!(uids(&heads(&n)), ["a", "b"]);
    }

    #[test]
    fn common_base_of_fork_is_fork_point() {
        let n = vec![
            node(1, "p", 1, 10, &[]),
            node(2, "x", 1, 40, &[("p", 1)]),
            node(3, "y", 1, 30, &[("p", 1)]),
        ];
        let h = heads(&n);
        assert_eq!(common_base(&n, &h).unwrap().uid, "p");
    }

    #[test]
    fn common_base_skips_overwritten_revision() {
        let n = vec![
            node(1, "p", 1, 10, &[]),
            node(2, "a", 2, 20, &[("p", 1)]),
            node(3, "b", 1, 30, &[("a", 1)]),
        ];
        let h = heads(&n);
        assert_eq!(uids(&h), ["a", "b"]);
        assert_eq!(common_base(&n, &h).unwrap().uid, "p");
    }

    #[test]
    fn begun_anew_names_the_later_start() {
        // "a" ist der Anfang (inzwischen fortgeschrieben), "n" ein zweiter ohne Kenntnis davon.
        let mut n = vec![
            node(1, "a", 2, 10, &[]),
            node(2, "b", 1, 20, &[("a", 1)]),
            node(3, "n", 1, 30, &[]),
            node(4, "m", 1, 40, &[("n", 1)]),
        ];
        let anew = |n: &[VersionNode]| -> Vec<String> {
            // Fassungen beginnen in der Reihenfolge ihrer Nummer, auch wenn "a" später fortgeschrieben wurde.
            let since = n.iter().map(|n| (n.version_id, n.version_id)).collect();
            let found = begun_anew(n, &heads(n), &since);
            found.into_iter().map(String::from).collect()
        };
        assert_eq!(anew(&n), ["m"]);
        let mut raised = n.clone();
        raised[0].hlc = 35;
        assert_eq!(anew(&raised), ["m"]);
        // Wer beide kennt, hat die ganze Historie.
        n.push(node(5, "z", 1, 50, &[("b", 1), ("m", 1)]));
        n.push(node(6, "k", 1, 60, &[("b", 1)]));
        assert_eq!(anew(&n), Vec::<String>::new());
        // Wer den zweiten Anfang fortschreibt, während ein anderer beide kennt, hat mit ihm eine Version gemeinsam.
        let mut shared = n[..5].to_vec();
        shared.push(node(6, "k", 1, 60, &[("n", 1)]));
        assert_eq!(anew(&shared), Vec::<String>::new());
        // Fehlt der Anfang des anderen, ist nichts zu entscheiden.
        let unknown = [n[1].clone(), n[2].clone(), n[3].clone()];
        assert_eq!(anew(&unknown), Vec::<String>::new());
    }

    #[test]
    fn criss_cross_picks_highest_key() {
        let n = vec![
            node(1, "r", 1, 10, &[]),
            node(2, "m1", 1, 20, &[("r", 1)]),
            node(3, "m2", 1, 25, &[("r", 1)]),
            node(4, "x", 1, 40, &[("m1", 1), ("m2", 1)]),
            node(5, "y", 1, 50, &[("m1", 1), ("m2", 1)]),
        ];
        let h = heads(&n);
        assert_eq!(uids(&h), ["x", "y"]);
        assert_eq!(common_base(&n, &h).unwrap().uid, "m2");
    }

    #[test]
    fn common_base_is_fast_on_long_history() {
        let mut n = vec![node(0, "n0", 1, 0, &[])];
        for i in 1..5000_i64 {
            let prev = format!("n{}", i - 1);
            n.push(node(i, &format!("n{i}"), 1, i, &[(prev.as_str(), 1)]));
        }
        n.push(node(5000, "x", 1, 6000, &[("n4999", 1)]));
        n.push(node(5001, "y", 1, 6001, &[("n4999", 1)]));
        let h: Vec<&VersionNode> = n.iter().filter(|v| v.uid == "x" || v.uid == "y").collect();
        let t = std::time::Instant::now();
        assert_eq!(common_base(&n, &h).unwrap().uid, "n4999");
        assert!(
            t.elapsed().as_millis() < 1000,
            "zu langsam: {:?}",
            t.elapsed()
        );
    }

    #[test]
    fn bases_roundtrip_sorted() {
        assert_eq!(bases_json(&[]), "[]");
        assert_eq!(bases_json(&[("b", 2), ("a", 1)]), r#"[["a",1],["b",2]]"#);
        assert_eq!(
            parse_bases(r#"[["a",1],["b",2]]"#).unwrap(),
            vec![("a".to_string(), 1), ("b".to_string(), 2)]
        );
        assert!(matches!(parse_bases("kaputt"), Err(Error::Invalid(_))));
    }
}
