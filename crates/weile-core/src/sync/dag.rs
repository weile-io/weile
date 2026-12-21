//! Versionsgraph eines Objekts: Köpfe, gemeinsame Basis und die `bases`-Darstellung.
//! Kausalität gibt es nur über `bases`, nie über HLC oder `seq`.

use std::collections::{BTreeMap, BTreeSet};

use crate::{tr, Error, Result};

/// Eine Version im Graphen (nur die für Köpfe und Basis nötigen Angaben).
// Bis die Zusammenführung im Store (spätere Aufgaben) sie nutzt.
#[allow(dead_code)]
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
// Bis die Zusammenführung im Store (spätere Aufgaben) sie nutzt.
#[allow(dead_code)]
pub(crate) fn parse_bases(json: &str) -> Result<Vec<(String, i64)>> {
    serde_json::from_str::<Vec<(String, i64)>>(json)
        .map_err(|e| Error::Invalid(tr!("Ungültige Basisangabe: {}", "Invalid bases: {}", e)))
}

/// `bases` einer neuen Version: alle Köpfe als `[uid, rev]`, sortiert nach `uid`; leer ergibt `[]`.
pub(crate) fn bases_json(heads: &[(&str, i64)]) -> String {
    let mut sorted: Vec<&(&str, i64)> = heads.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let list: Vec<(&str, i64)> = sorted.into_iter().copied().collect();
    serde_json::to_string(&list).expect("Basen serialisieren")
}

/// Köpfe: nicht abgelöste Versionen, aufsteigend nach `order_key`. V ist abgelöst, wenn eine
/// andere Version `[V.uid, r]` mit `r ≥ V.rev` in `bases` hat.
// Bis die Zusammenführung im Store (spätere Aufgaben) sie nutzt.
#[allow(dead_code)]
pub(crate) fn heads(nodes: &[VersionNode]) -> Vec<&VersionNode> {
    let mut out: Vec<&VersionNode> = nodes
        .iter()
        .filter(|v| {
            !nodes.iter().any(|o| {
                !std::ptr::eq(o, *v) && o.bases.iter().any(|(u, r)| *u == v.uid && *r >= v.rev)
            })
        })
        .collect();
    out.sort_by(|a, b| a.order_key().cmp(&b.order_key()));
    out
}

/// Index `uid` -> Version; einmal je Aufruf aufgebaut.
type ByUid<'a> = BTreeMap<&'a str, &'a VersionNode>;

/// Läuft von den Startversionen über deren `bases` und sammelt die Vorfahren in `out`
/// (ohne die Startversionen selbst, außer sie sind Vorfahre einer anderen). Zeigt eine Kante
/// auf einen überschriebenen Stand (`r < rev`), zählt `u` selbst nicht, wohl aber seine
/// Vorfahren. Jede Version wird höchstens einmal entfaltet.
fn collect_strict<'a>(by_uid: &ByUid<'a>, starts: &[&'a VersionNode]) -> BTreeSet<&'a str> {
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
fn ancestors<'a>(by_uid: &ByUid<'a>, start: &'a VersionNode) -> BTreeSet<&'a str> {
    let mut out = collect_strict(by_uid, &[start]);
    out.insert(start.uid.as_str());
    out
}

/// Gemeinsame Basis der Köpfe: Schnitt der Vorfahren, ohne die, die Vorfahre einer anderen
/// gemeinsamen sind; bei mehreren die mit größtem `order_key`. Bei einem Kopf `None`.
// Bis die Zusammenführung im Store (spätere Aufgaben) sie nutzt.
#[allow(dead_code)]
pub(crate) fn common_base<'a>(
    nodes: &'a [VersionNode],
    heads: &[&'a VersionNode],
) -> Option<&'a VersionNode> {
    if heads.len() < 2 {
        return None;
    }
    let by_uid: ByUid<'a> = nodes.iter().map(|n| (n.uid.as_str(), n)).collect();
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
