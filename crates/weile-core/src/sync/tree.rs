//! Zusammenführen der Blockreihenfolge (Baum aus IDs) eines Dokuments.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::StructureNode;

/// Ein Kopf der Blockreihenfolge; `key` ist der `order_key` der Version. Eine Seite mit
/// `key.0 == i64::MIN` ist eine Zusatzseite für Blöcke ohne Strukturkopf (Waisen): Sie fügt nur
/// Knoten ein, die im Ergebnis noch fehlen, und verschiebt nie vorhandene.
pub(crate) struct TreeSide<'a> {
    pub key: (i64, &'a str, &'a str),
    pub tree: &'a [StructureNode],
    /// Aufgesetzt auf eine Reihenfolge, die das Gerät mangels Historie nur annahm (`dag::begun_anew`): Auch diese
    /// Seite fügt nur ein, und zwar hinter dem nächsten vorherigen Geschwister, wo immer es jetzt steht.
    pub made_up: bool,
}

/// Position eines Knotens: (Elternteil oder "", vorheriges Geschwister oder "").
type Pos = (String, String);

/// Positionen aller Knoten eines Baums.
fn positions(tree: &[StructureNode]) -> BTreeMap<String, Pos> {
    fn walk(nodes: &[StructureNode], parent: &str, out: &mut BTreeMap<String, Pos>) {
        let mut prev = "";
        for n in nodes {
            out.insert(n.id.clone(), (parent.to_string(), prev.to_string()));
            walk(&n.children, &n.id, out);
            prev = &n.id;
        }
    }
    let mut out = BTreeMap::new();
    walk(tree, "", &mut out);
    out
}

/// Knoten in Vorordnung.
fn preorder<'a>(nodes: &'a [StructureNode], out: &mut Vec<&'a StructureNode>) {
    for n in nodes {
        out.push(n);
        preorder(&n.children, out);
    }
}

#[cfg(test)]
thread_local! {
    /// Zellen der zuletzt angelegten LCS-Tabellen (nur Tests).
    static CELLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Längste gemeinsame Teilfolge; bei mehreren gewinnt die mit lexikografisch kleinsten
/// Basis-Indizes. Gibt die Positionen in `x` zurück.
fn lcs_positions(base: &[&str], x: &[&str]) -> Vec<usize> {
    // Gemeinsamen Anfang und gemeinsames Ende abschneiden: Die IDs einer Liste sind eindeutig,
    // daher liegen beide Ränder in jeder längsten Teilfolge (sonst ließe sich diese um den
    // Randknoten verlängern), und die Wahl der kleinsten Basis-Indizes bleibt dieselbe.
    let max = base.len().min(x.len());
    let pre = (0..max).take_while(|&i| base[i] == x[i]).count();
    let suf = (0..max - pre)
        .take_while(|&i| base[base.len() - 1 - i] == x[x.len() - 1 - i])
        .count();
    let mut out: Vec<usize> = (0..pre).collect();
    let mid = lcs_table_positions(&base[pre..base.len() - suf], &x[pre..x.len() - suf]);
    out.extend(mid.into_iter().map(|j| j + pre));
    out.extend(x.len() - suf..x.len());
    out
}

/// LCS ohne Abschneiden (Kern von [`lcs_positions`]).
fn lcs_table_positions(base: &[&str], x: &[&str]) -> Vec<usize> {
    let (n, m) = (base.len(), x.len());
    #[cfg(test)]
    CELLS.with(|c| c.set(c.get() + (n + 1) * (m + 1)));
    let mut l = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            l[i][j] = if base[i] == x[j] {
                l[i + 1][j + 1] + 1
            } else {
                l[i + 1][j].max(l[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m && l[i][j] > 0 {
        let pick = (i..n).find_map(|bi| {
            let xj = x.iter().position(|v| *v == base[bi])?;
            (xj >= j && 1 + l[bi + 1][xj + 1] == l[i][j]).then_some((bi, xj))
        });
        let Some((bi, xj)) = pick else { break };
        out.push(xj);
        i = bi + 1;
        j = xj + 1;
    }
    out
}

/// Knoten von `tree`, die gegenüber `base` geändert sind: neu, anderer Elternteil oder nicht in
/// der längsten gemeinsamen Teilfolge der Geschwisterliste.
fn changed_set(base: Option<&[StructureNode]>, tree: &[StructureNode]) -> BTreeSet<String> {
    let x = Forest::from_tree(tree);
    let mut all: BTreeSet<String> = x.parent.keys().cloned().collect();
    let Some(base) = base else { return all };
    let b = Forest::from_tree(base);
    for (p, xs) in &x.children {
        let xl: Vec<&str> = xs
            .iter()
            .filter(|id| b.parent.get(*id) == Some(p))
            .map(String::as_str)
            .collect();
        let bl: Vec<&str> = b
            .kids(p)
            .iter()
            .filter(|id| x.parent.get(*id) == Some(p))
            .map(String::as_str)
            .collect();
        for j in lcs_positions(&bl, &xl) {
            all.remove(xl[j]);
        }
    }
    all
}

/// Veränderlicher Baum: Kinderlisten je Elternteil (`""` = oberste Ebene).
struct Forest {
    children: BTreeMap<String, Vec<String>>,
    parent: BTreeMap<String, String>,
}

impl Forest {
    fn from_tree(tree: &[StructureNode]) -> Self {
        fn walk(nodes: &[StructureNode], parent: &str, f: &mut Forest) {
            let list = nodes.iter().map(|n| n.id.clone()).collect();
            f.children.insert(parent.to_string(), list);
            for n in nodes {
                f.parent.insert(n.id.clone(), parent.to_string());
                walk(&n.children, &n.id, f);
            }
        }
        let mut f = Forest {
            children: BTreeMap::new(),
            parent: BTreeMap::new(),
        };
        walk(tree, "", &mut f);
        f
    }

    fn contains(&self, id: &str) -> bool {
        self.parent.contains_key(id)
    }

    fn kids(&self, parent: &str) -> &[String] {
        self.children.get(parent).map_or(&[], |v| v.as_slice())
    }

    /// Liegt `id` gleich `root` oder unterhalb davon?
    fn within(&self, id: &str, root: &str) -> bool {
        let mut cur = id;
        loop {
            if cur == root {
                return true;
            }
            match self.parent.get(cur) {
                Some(p) if !p.is_empty() => cur = p,
                _ => return false,
            }
        }
    }

    fn position(&self, id: &str) -> Option<Pos> {
        let p = self.parent.get(id)?;
        let list = self.kids(p);
        let i = list.iter().position(|x| x == id)?;
        let prev = if i == 0 { "" } else { &list[i - 1] };
        Some((p.clone(), prev.to_string()))
    }

    /// Hängt `id` samt Teilbaum ab (der Teilbaum bleibt über `children` erhalten).
    fn detach(&mut self, id: &str) {
        if let Some(p) = self.parent.remove(id) {
            if let Some(list) = self.children.get_mut(&p) {
                list.retain(|x| x != id);
            }
        }
    }

    /// Fügt den abgehängten oder neuen Knoten `id` unter `parent` an `index` ein.
    fn attach(&mut self, id: &str, parent: &str, index: usize) {
        self.parent.insert(id.to_string(), parent.to_string());
        self.children.entry(id.to_string()).or_default();
        let list = self.children.entry(parent.to_string()).or_default();
        list.insert(index.min(list.len()), id.to_string());
    }

    /// Entfernt `id`; seine Kinder rücken der Reihe nach an seine Stelle.
    fn remove_promoting(&mut self, id: &str) {
        let Some(p) = self.parent.remove(id) else {
            return;
        };
        let kids = self.children.remove(id).unwrap_or_default();
        for k in &kids {
            self.parent.insert(k.clone(), p.clone());
        }
        let list = self.children.entry(p).or_default();
        if let Some(i) = list.iter().position(|x| x == id) {
            list.splice(i..=i, kids);
        }
    }

    fn to_nodes(&self, parent: &str) -> Vec<StructureNode> {
        self.kids(parent)
            .iter()
            .map(|id| StructureNode {
                id: id.clone(),
                children: self.to_nodes(id),
            })
            .collect()
    }
}

/// Führt die Köpfe der Blockreihenfolge zusammen (Drei-Wege über Positionen). Der Kopf mit
/// größtem `key` ist der Primärkopf und gibt die Grundform vor; Verschiebungen und neue Knoten
/// der anderen Köpfe kommen hinzu. Nur Knoten aus `present` bleiben, alle fehlenden werden
/// nach ID sortiert hinten angefügt. Zusatzseiten (`key.0 == i64::MIN`, siehe [`TreeSide`])
/// fügen nur fehlende Knoten ein: Ihre Fassung kann älter als die Basis sein, und eine damals
/// abgelöste Reihenfolge darf nicht als Änderung zurückkommen. Die angenommene Reihenfolge (`made_up`, höchstens
/// eine Seite) kommt danach; mindestens eine Seite ist keine solche.
pub(crate) fn merge_structure(
    base: Option<&[StructureNode]>,
    heads: &[TreeSide],
    present: &BTreeSet<String>,
) -> Vec<StructureNode> {
    let mut sorted: Vec<&TreeSide> = heads.iter().collect();
    sorted.sort_by(|a, b| a.key.cmp(&b.key));
    let (made_up, known): (Vec<&TreeSide>, Vec<&TreeSide>) =
        sorted.into_iter().partition(|h| h.made_up);
    let Some((primary, others)) = known.split_last() else {
        return Vec::new();
    };

    let primary_changed = changed_set(base, primary.tree);

    let mut r = Forest::from_tree(primary.tree);
    let absent: Vec<String> = r
        .parent
        .keys()
        .filter(|id| !present.contains(*id))
        .cloned()
        .collect();
    for id in &absent {
        r.remove_promoting(id);
    }

    for h in others.iter().chain(&made_up) {
        let insert_only = h.made_up || h.key.0 == i64::MIN;
        let h_pos = positions(h.tree);
        let h_changed = changed_set(base, h.tree);
        let h_forest = Forest::from_tree(h.tree);
        let mut order = Vec::new();
        preorder(h.tree, &mut order);
        for node in order {
            let n = node.id.as_str();
            if !present.contains(n) {
                continue;
            }
            if r.contains(n)
                && (insert_only || !h_changed.contains(n) || primary_changed.contains(n))
            {
                continue;
            }
            // Elternteil bestimmen.
            let h_parent = h_pos[n].0.as_str();
            let parent_ok = h_parent.is_empty()
                || (r.contains(h_parent) && !(r.contains(n) && r.within(h_parent, n)));
            if !parent_ok && r.contains(n) {
                continue;
            }
            let parent = if parent_ok { h_parent } else { "" };
            // Stelle: hinter dem nächsten stabilen vorherigen Geschwister.
            let h_siblings = h_forest.kids(h_parent);
            let at = h_siblings.iter().position(|x| x == n).unwrap_or(0);
            // Stabilität wird gegen R geprüft, solange n noch an seinem alten Platz steht.
            let mut anchor = None;
            if parent_ok {
                for s in h_siblings[..at].iter().rev() {
                    if r.parent.get(s).map(String::as_str) == Some(parent)
                        && !r.within(s, n)
                        && (h.made_up || r.position(s) == h_pos.get(s).cloned())
                    {
                        anchor = Some(s.as_str());
                        break;
                    }
                }
            }
            r.detach(n);
            let index = anchor.map_or(0, |s| {
                r.kids(parent).iter().position(|x| x == s).unwrap() + 1
            });
            r.attach(n, parent, index);
        }
    }

    for id in present {
        if !r.contains(id) {
            let end = r.kids("").len();
            r.attach(id, "", end);
        }
    }
    r.to_nodes("")
}

/// `tree` mit den Blöcken `ids` aus `older` dazu, jeder hinter seinem nächsten vorherigen Geschwister von dort, das noch
/// unter demselben Elternteil steht. Sonst ändert sich nichts.
pub(crate) fn insert_missing(
    tree: &[StructureNode],
    older: &[StructureNode],
    ids: BTreeSet<String>,
) -> Vec<StructureNode> {
    let side = |tree, time, made_up| TreeSide {
        key: (time, "", ""),
        tree,
        made_up,
    };
    let mut present = ids;
    present.extend(crate::blocks::order(tree));
    merge_structure(
        None,
        &[side(tree, 0, false), side(older, i64::MIN, true)],
        &present,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parst `"A,B{C},D"` in einen Baum.
    fn t(s: &str) -> Vec<StructureNode> {
        fn parse(chars: &[char], i: &mut usize) -> Vec<StructureNode> {
            let mut out = Vec::new();
            while *i < chars.len() && chars[*i] != '}' {
                if chars[*i] == ',' {
                    *i += 1;
                    continue;
                }
                let start = *i;
                while *i < chars.len() && !matches!(chars[*i], ',' | '{' | '}') {
                    *i += 1;
                }
                let id: String = chars[start..*i].iter().collect();
                let mut children = Vec::new();
                if *i < chars.len() && chars[*i] == '{' {
                    *i += 1;
                    children = parse(chars, i);
                    *i += 1; // '}'
                }
                out.push(StructureNode { id, children });
            }
            out
        }
        let chars: Vec<char> = s.chars().collect();
        parse(&chars, &mut 0)
    }

    /// Gegenstück zu `t`.
    fn p(nodes: &[StructureNode]) -> String {
        nodes
            .iter()
            .map(|n| {
                if n.children.is_empty() {
                    n.id.clone()
                } else {
                    format!("{}{{{}}}", n.id, p(&n.children))
                }
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    fn set(ids: &str) -> BTreeSet<String> {
        ids.split(',')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect()
    }

    fn merge(base: Option<&str>, heads: &[(i64, &str)], present: &str) -> String {
        let base_tree = base.map(t);
        let trees: Vec<Vec<StructureNode>> = heads.iter().map(|(_, s)| t(s)).collect();
        let sides: Vec<TreeSide> = heads
            .iter()
            .zip(&trees)
            .map(|((k, _), tree)| TreeSide {
                key: (*k, "d", "u"),
                tree,
                made_up: false,
            })
            .collect();
        p(&merge_structure(
            base_tree.as_deref(),
            &sides,
            &set(present),
        ))
    }

    #[test]
    fn lcs_prefers_smallest_base_indices() {
        // Basis A,B,C gegen A,C,B: LCS A,B (nicht A,C), C gilt als verschoben.
        assert_eq!(
            lcs_positions(&["A", "B", "C"], &["A", "C", "B"]),
            vec![0, 2]
        );
        assert_eq!(lcs_positions(&["A", "B"], &["B", "A"]), vec![1]);
        assert!(lcs_positions(&["A"], &["B"]).is_empty());
    }

    /// Unabgeschnittene Referenz.
    fn lcs_reference(base: &[&str], x: &[&str]) -> Vec<usize> {
        lcs_table_positions(base, x)
    }

    #[test]
    fn lcs_trims_common_ends() {
        let ids: Vec<String> = (0..5000).map(|i| format!("b{i:05}")).collect();
        let base: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut moved = base.clone();
        let m = moved.remove(2500);
        moved.insert(10, m);
        CELLS.with(|c| c.set(0));
        let got = lcs_positions(&base, &moved);
        // Mittelstück: Indizes 10..=2500 (k = 2491), Tabelle höchstens (k+1)^2.
        let k = 2500 - 10 + 1;
        assert!(CELLS.with(|c| c.get()) <= (k + 1) * (k + 1));
        // Ergebnis wie ohne Abschneiden (Referenz auf kleinerer Liste, gleiche Form).
        assert_eq!(got.len(), 4999);
        assert!(!got.contains(&10));
        // Gleiche Form klein gegen die Referenz.
        let sb: Vec<&str> = base[..300].to_vec();
        let mut sx = sb.clone();
        let m = sx.remove(150);
        sx.insert(5, m);
        assert_eq!(lcs_positions(&sb, &sx), lcs_reference(&sb, &sx));
    }

    #[test]
    fn lcs_trim_matches_reference_on_random_lists() {
        // Einfacher Zufall (xorshift), unabhängig von Fremd-Crates.
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move |n: usize| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % n as u64) as usize
        };
        for _ in 0..3000 {
            let n = next(9);
            let pool: Vec<String> = (0..n + 3).map(|i| format!("i{i}")).collect();
            let pick = |next: &mut dyn FnMut(usize) -> usize| {
                let mut v: Vec<&str> = pool.iter().map(String::as_str).collect();
                for i in (1..v.len()).rev() {
                    v.swap(i, next(i + 1));
                }
                v.truncate(next(v.len() + 1));
                v
            };
            let mut base = pick(&mut next);
            // Ränder oft gemeinsam: x aus base ableiten, dann mischen.
            let mut x = base.clone();
            for _ in 0..next(4) {
                if x.len() > 1 {
                    let a = next(x.len());
                    let b = next(x.len());
                    x.swap(a, b);
                }
                if next(3) == 0 && !x.is_empty() {
                    x.remove(next(x.len()));
                }
                if next(3) == 0 {
                    let extra = format!("n{}", next(100));
                    if !x.contains(&extra.as_str()) && !base.contains(&extra.as_str()) {
                        // Neue ID: nur dauerhaft gültig, wenn sie lebt; leak ist im Test egal.
                        x.insert(next(x.len() + 1), Box::leak(extra.into_boxed_str()));
                    }
                }
            }
            if next(5) == 0 {
                base = pick(&mut next);
            }
            assert_eq!(
                lcs_positions(&base, &x),
                lcs_reference(&base, &x),
                "{base:?} gegen {x:?}"
            );
        }
    }

    #[test]
    fn single_head_filters_absent_and_appends_missing() {
        assert_eq!(merge(None, &[(1, "A,B")], "A,C"), "A,C");
    }

    #[test]
    fn insertions_from_both_sides_survive() {
        let heads = [(1, "A,X,B"), (2, "A,B,Y")];
        assert_eq!(merge(Some("A,B"), &heads, "A,B,X,Y"), "A,X,B,Y");
    }

    #[test]
    fn same_spot_inserts_ordered_by_key() {
        let heads = [(1, "A,X"), (2, "A,Y")];
        assert_eq!(merge(Some("A"), &heads, "A,X,Y"), "A,X,Y");
    }

    #[test]
    fn move_on_one_side_kept() {
        let heads = [(2, "C,A,B"), (1, "A,B,C,D")];
        assert_eq!(merge(Some("A,B,C"), &heads, "A,B,C,D"), "C,A,B,D");
        let heads = [(1, "C,A,B"), (2, "A,B,C,D")];
        assert_eq!(merge(Some("A,B,C"), &heads, "A,B,C,D"), "C,A,B,D");
    }

    #[test]
    fn both_move_same_block_higher_key_wins() {
        let heads = [(1, "C,A,B"), (2, "A,C,B")];
        assert_eq!(merge(Some("A,B,C"), &heads, "A,B,C"), "A,C,B");
        let heads = [(2, "C,A,B"), (1, "A,C,B")];
        assert_eq!(merge(Some("A,B,C"), &heads, "A,B,C"), "C,A,B");
    }

    #[test]
    fn deleted_parent_promotes_children() {
        assert_eq!(merge(None, &[(1, "P{K1,K2},Q")], "K1,K2,Q"), "K1,K2,Q");
    }

    #[test]
    fn move_into_own_subtree_is_skipped() {
        let heads = [(2, "B,C{D{A}}"), (1, "A{C{D}},B")];
        assert_eq!(merge(Some("A,B,C{D}"), &heads, "A,B,C,D"), "B,C{D{A}}");
    }

    #[test]
    fn kept_block_missing_in_primary_is_reinserted() {
        let heads = [(2, "A,C"), (1, "A,B,C")];
        assert_eq!(merge(Some("A,B,C"), &heads, "A,B,C"), "A,B,C");
    }

    #[test]
    fn orphan_side_only_inserts_never_moves() {
        // S0 = Y,B,A; S1 = A,B entfernt Y und ordnet um; S2 und S3 bauen auf S1 auf. Y wurde
        // nebenläufig bearbeitet und kommt über S0 als Zusatzseite (Schlüssel i64::MIN) zurück,
        // ohne A und B in die alte Reihenfolge zurückzuschieben.
        let heads = [(2, "A,B,C"), (3, "A,B,D"), (i64::MIN, "Y,B,A")];
        assert_eq!(merge(Some("A,B"), &heads, "A,B,C,D,Y"), "Y,A,B,C,D");
    }

    #[test]
    fn result_is_independent_of_head_input_order() {
        let a = [(1, "A,X,B"), (2, "A,B,Y"), (3, "B,A")];
        let b = [(3, "B,A"), (1, "A,X,B"), (2, "A,B,Y")];
        let present = "A,B,X,Y";
        assert_eq!(
            merge(Some("A,B"), &a, present),
            merge(Some("A,B"), &b, present)
        );
    }
}
