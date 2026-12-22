//! Feldweises Zusammenführen der Köpfe eines Objekts nach der Herkunft der Werte.
//!
//! Je Feld zählt nicht, welcher Kopf einen Wert trägt, sondern welche Version ihn eingeführt hat
//! (ihr „Anspruch“). Eine Version, die ein Feld nicht anfasst, trägt nur die Ansprüche ihrer Basen
//! weiter. So wirkt ein bloß mitgeschriebener Wert nie wie eine neue Änderung.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::dag::{ancestors, by_uid, ByUid, VersionNode};
use crate::Result;

pub(crate) type Fields = BTreeMap<String, Value>;

/// Ein Feld, das mehrere Versionen nebenläufig verschieden geändert haben. Genannt werden **Köpfe**,
/// nicht die Versionen mit dem Anspruch: Ein Kopf trägt den Wert selbst, ist wählbar und kann Basis
/// der nächsten Bearbeitung sein.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldConflict {
    pub field: String,
    /// `uid` des spätesten Kopfes, der den geltenden Anspruch trägt.
    pub winner: String,
    /// `uid`s der übrigen Köpfe mit offenem Anspruch auf einen anderen Wert, sortiert.
    pub others: Vec<String>,
}

/// Anspruch auf einen Feldwert: die Version, die ihn trägt und ältere Ansprüche ablöst, und die,
/// deren `order_key` für die Reihenfolge zählt. Verschieden sind sie nur, wenn die Version auf
/// strittigen Ansprüchen aufsetzt und den ohnehin geltenden Wert übernimmt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Claim {
    by: usize,
    rank: usize,
}

/// Der Teil des Versionsgraphen, der für das Zusammenführen zählt: von den Startversionen bis zu der
/// Version, durch die alles Ältere führt. Diese steht für den gemeinsamen Stand; was davor liegt,
/// wird nicht gelesen.
pub(crate) struct Zone<'a> {
    /// Basen vor ihren Nachfolgern.
    nodes: Vec<&'a VersionNode>,
    /// Basen je Version (Indizes). Leer: Die Version beansprucht alle Felder.
    bases: Vec<Vec<usize>>,
    deleted: Vec<bool>,
    by_uid: ByUid<'a>,
}

impl<'a> Zone<'a> {
    /// `deleted` nennt die `version_id`s der Löschungen.
    pub(crate) fn new(
        nodes: &'a [VersionNode],
        starts: &[&'a VersionNode],
        deleted: &BTreeSet<i64>,
    ) -> Zone<'a> {
        let by_uid = by_uid(nodes);
        let void = outdated_in_cycles(&by_uid, starts);
        let edges = |n: &'a VersionNode| {
            n.bases.iter().filter_map(|(u, r)| {
                let b = *by_uid.get(u.as_str())?;
                (!void.contains(&(n.uid.as_str(), u.as_str()))).then_some((b, *r))
            })
        };
        // Zahl der noch nicht verarbeiteten Nachfolger je erreichbarer Version.
        let mut open: BTreeMap<&str, usize> = starts.iter().map(|s| (s.uid.as_str(), 0)).collect();
        let mut stack = starts.to_vec();
        while let Some(n) = stack.pop() {
            for (b, _) in edges(n) {
                let e = open.entry(&b.uid).or_insert_with(|| {
                    stack.push(b);
                    0
                });
                *e += 1;
            }
        }
        let is_start: BTreeSet<&str> = starts.iter().map(|s| s.uid.as_str()).collect();
        let mut pending: BTreeSet<&str> = is_start.clone();
        // Versionen, auf die aus dem Bereich ein veralteter Stand verweist.
        let mut outdated: BTreeSet<&str> = BTreeSet::new();
        let mut order: Vec<&VersionNode> = Vec::new();
        let mut end: Option<&str> = None;
        while !pending.is_empty() {
            let next = pending
                .iter()
                .filter(|u| open[**u] == 0)
                .map(|u| by_uid[u])
                .max_by(|a, b| a.order_key().cmp(&b.order_key()))
                .expect("ohne Zyklen ist immer eine Version frei");
            let uid = next.uid.as_str();
            order.push(next);
            // Alles Übrige liegt hinter dieser Version, und alle kannten ihren jetzigen Stand.
            if pending.len() == 1
                && !is_start.contains(uid)
                && !outdated.contains(uid)
                && !deleted.contains(&next.version_id)
            {
                end = Some(uid);
                break;
            }
            pending.remove(uid);
            for (b, r) in edges(next) {
                *open.get_mut(b.uid.as_str()).expect("erreichbar") -= 1;
                pending.insert(&b.uid);
                if r < b.rev {
                    outdated.insert(&b.uid);
                }
            }
        }
        order.reverse();
        let index: BTreeMap<&str, usize> = order
            .iter()
            .enumerate()
            .map(|(i, n)| (n.uid.as_str(), i))
            .collect();
        let bases = order
            .iter()
            .map(|n| {
                // Fehlt eine Basis (oder zählt sie nicht), ist unbekannt, was die Version änderte.
                let known: Vec<usize> = edges(n)
                    .filter_map(|(b, _)| index.get(b.uid.as_str()).copied())
                    .collect();
                if end == Some(n.uid.as_str()) || known.len() < n.bases.len() {
                    Vec::new()
                } else {
                    known
                }
            })
            .collect();
        Zone {
            deleted: order
                .iter()
                .map(|n| deleted.contains(&n.version_id))
                .collect(),
            nodes: order,
            bases,
            by_uid,
        }
    }

    /// Liest die Felder aller Versionen des Bereichs (Löschungen haben keine).
    pub(crate) fn read(
        self,
        mut load: impl FnMut(&VersionNode) -> Result<Fields>,
    ) -> Result<Origins<'a>> {
        let mut fields = Vec::with_capacity(self.nodes.len());
        for (n, deleted) in self.nodes.iter().zip(&self.deleted) {
            fields.push(if *deleted { Fields::new() } else { load(n)? });
        }
        Ok(Origins {
            zone: self,
            fields,
            ancestors: RefCell::default(),
        })
    }
}

/// Verweise (Version, Basis), die einen Zyklus schließen. Er entsteht, wenn eine Version nachträglich
/// eine andere ablöst (`supersede_heads`), die schon ihren früheren Stand nannte; der veraltete
/// Verweis zählt dann als fehlende Basis. Hängt es nur von den Versionen ab, nicht vom Weg dorthin.
/// Bliebe danach noch ein Zyklus (nur mit unzulässigen Daten), zählen auch dessen übrige Verweise nicht.
fn outdated_in_cycles<'a>(
    by_uid: &ByUid<'a>,
    starts: &[&'a VersionNode],
) -> BTreeSet<(&'a str, &'a str)> {
    let mut void = BTreeSet::new();
    for outdated_only in [true, false] {
        let cyclic = in_or_behind_cycles(by_uid, starts, &void);
        if cyclic.is_empty() {
            break;
        }
        let mut found = Vec::new();
        for n in &cyclic {
            for (u, r) in &n.bases {
                let Some(b) = by_uid.get(u.as_str()) else {
                    continue;
                };
                if (!outdated_only || *r < b.rev) && leads_to(by_uid, b, n, &void) {
                    found.push((n.uid.as_str(), b.uid.as_str()));
                }
            }
        }
        void.extend(found);
    }
    void
}

/// Erreichbare Versionen, die in einem Zyklus liegen oder nur über einen erreichbar sind.
fn in_or_behind_cycles<'a>(
    by_uid: &ByUid<'a>,
    starts: &[&'a VersionNode],
    void: &BTreeSet<(&'a str, &'a str)>,
) -> Vec<&'a VersionNode> {
    let edges = |n: &'a VersionNode| {
        n.bases
            .iter()
            .filter(|(u, _)| !void.contains(&(n.uid.as_str(), u.as_str())))
            .filter_map(|(u, _)| by_uid.get(u.as_str()).copied())
    };
    let mut open: BTreeMap<&str, usize> = starts.iter().map(|s| (s.uid.as_str(), 0)).collect();
    let mut stack = starts.to_vec();
    while let Some(n) = stack.pop() {
        for b in edges(n) {
            let e = open.entry(&b.uid).or_insert_with(|| {
                stack.push(b);
                0
            });
            *e += 1;
        }
    }
    let mut free: Vec<&str> = open
        .iter()
        .filter(|(_, c)| **c == 0)
        .map(|(u, _)| *u)
        .collect();
    while let Some(u) = free.pop() {
        open.remove(u);
        for b in edges(by_uid[u]) {
            let c = open.get_mut(b.uid.as_str()).expect("noch offen");
            *c -= 1;
            if *c == 0 {
                free.push(&b.uid);
            }
        }
    }
    open.into_keys().map(|u| by_uid[u]).collect()
}

/// Führt von `from` ein Weg über Basen zu `to`?
fn leads_to(
    by_uid: &ByUid,
    from: &VersionNode,
    to: &VersionNode,
    void: &BTreeSet<(&str, &str)>,
) -> bool {
    let mut seen: BTreeSet<&str> = BTreeSet::from([from.uid.as_str()]);
    let mut stack = vec![from.uid.as_str()];
    while let Some(u) = stack.pop() {
        if u == to.uid {
            return true;
        }
        for (b, _) in &by_uid[u].bases {
            if by_uid.contains_key(b.as_str()) && !void.contains(&(u, b.as_str())) && seen.insert(b)
            {
                stack.push(b);
            }
        }
    }
    false
}

/// Ein Bereich mit den Feldern seiner Versionen.
pub(crate) struct Origins<'a> {
    zone: Zone<'a>,
    fields: Vec<Fields>,
    /// Vorfahren je Version, nur für strittige Ansprüche berechnet.
    ancestors: RefCell<BTreeMap<usize, BTreeSet<&'a str>>>,
}

impl<'a> Origins<'a> {
    fn keys(&self) -> BTreeSet<&String> {
        self.fields.iter().flat_map(|f| f.keys()).collect()
    }

    fn value(&self, c: Claim, key: &str) -> Option<&Value> {
        self.fields[c.by].get(key)
    }

    /// Ohne die Ansprüche, deren Version Vorfahre einer anderen mit Anspruch ist.
    fn prune(&self, claims: BTreeSet<Claim>) -> BTreeSet<Claim> {
        if claims.len() < 2 {
            return claims;
        }
        let mut cache = self.ancestors.borrow_mut();
        for c in &claims {
            cache
                .entry(c.by)
                .or_insert_with(|| ancestors(&self.zone.by_uid, self.zone.nodes[c.by]));
        }
        let superseded = |c: &Claim| {
            let uid = self.zone.nodes[c.by].uid.as_str();
            claims
                .iter()
                .any(|o| o.by != c.by && cache[&o.by].contains(uid))
        };
        let open: BTreeSet<Claim> = claims.iter().filter(|c| !superseded(c)).copied().collect();
        // Lösen alle einander ab (nur mit unzulässigen Daten), bleiben alle offen.
        if open.is_empty() {
            claims
        } else {
            open
        }
    }

    /// Der geltende von nicht leeren Ansprüchen.
    fn winning(&self, claims: &BTreeSet<Claim>) -> Claim {
        let key = |i: usize| self.zone.nodes[i].order_key();
        *claims
            .iter()
            .max_by(|a, b| (key(a.rank), key(a.by)).cmp(&(key(b.rank), key(b.by))))
            .expect("jede Version trägt einen Anspruch")
    }

    /// Ansprüche auf das Feld `key` je Version des Bereichs.
    fn claims(&self, key: &str) -> Vec<BTreeSet<Claim>> {
        let mut all: Vec<BTreeSet<Claim>> = Vec::with_capacity(self.fields.len());
        for (i, bases) in self.zone.bases.iter().enumerate() {
            let own = |rank| BTreeSet::from([Claim { by: i, rank }]);
            if bases.is_empty() {
                all.push(own(i));
                continue;
            }
            let passed = self.prune(bases.iter().flat_map(|b| all[*b].iter().copied()).collect());
            let value = self.fields[i].get(key);
            // Eine Löschung fasst kein Feld an: Wird sie rückgängig gemacht, gilt weiter, was war.
            let untouched =
                self.zone.deleted[i] || passed.iter().all(|c| self.value(*c, key) == value);
            all.push(if untouched {
                passed
            } else {
                let w = self.winning(&passed);
                // Strittig, und übernommen ist der geltende Wert: nichts geändert.
                own(if self.value(w, key) == value {
                    w.rank
                } else {
                    i
                })
            });
        }
        all
    }

    /// Führt die Köpfe `heads` (Startversionen des Bereichs) zusammen. Je Feld: alle offenen
    /// Ansprüche auf denselben Wert → dieser; sonst gilt der späteste, und es gibt einen Konflikt.
    pub(crate) fn merge(&self, heads: &[&VersionNode]) -> (Fields, Vec<FieldConflict>) {
        let heads: Vec<usize> = (0..self.fields.len())
            .filter(|i| heads.iter().any(|h| h.uid == self.zone.nodes[*i].uid))
            .collect();
        let mut merged = Fields::new();
        let mut conflicts = Vec::new();
        for key in self.keys() {
            let claims = self.claims(key);
            let open = self.prune(
                heads
                    .iter()
                    .flat_map(|h| claims[*h].iter().copied())
                    .collect(),
            );
            let w = self.winning(&open);
            let value = self.value(w, key);
            if let Some(v) = value {
                merged.insert(key.clone(), v.clone());
            }
            if open.iter().all(|c| self.value(*c, key) == value) {
                continue;
            }
            let node = |h: &usize| self.zone.nodes[*h];
            let winner = heads
                .iter()
                .filter(|h| claims[**h].contains(&w))
                .map(node)
                .max_by(|a, b| a.order_key().cmp(&b.order_key()))
                .expect("ein Kopf trägt den Anspruch");
            let mut others: Vec<String> = heads
                .iter()
                .filter(|h| self.fields[**h].get(key) != value && !claims[**h].is_disjoint(&open))
                .map(|h| node(h).uid.clone())
                .collect();
            others.sort();
            conflicts.push(FieldConflict {
                field: key.clone(),
                winner: winner.uid.clone(),
                others,
            });
        }
        (merged, conflicts)
    }

    /// Darf eine Eingabe, die `changed` ändert, in die Version `uid` (einzige Startversion)
    /// zusammengefasst werden, die danach `after` enthielte? Ein anderes Gerät kann den jetzigen Stand
    /// schon nennen und dann nicht erkennen, was sich in ihm änderte. Deshalb nur, wenn die Eingabe
    /// jedes Feld ändert, das die Version schon beansprucht, und diese danach jedes geänderte
    /// beansprucht (nicht bei Rückkehr zum Stand davor). Nur eine Regel fürs Schreiben.
    pub(crate) fn extendable(
        &mut self,
        uid: &str,
        changed: &BTreeSet<String>,
        after: Fields,
    ) -> bool {
        let i = self.fields.len() - 1;
        debug_assert_eq!(self.zone.nodes[i].uid, uid);
        let claims_all = |o: &Origins, keys: &BTreeSet<String>| {
            keys.iter()
                .all(|k| o.claims(k)[i].contains(&Claim { by: i, rank: i }))
        };
        let keeps = self
            .keys()
            .into_iter()
            .filter(|k| !changed.contains(*k))
            .all(|k| self.claims(k)[i].iter().all(|c| c.by != i));
        if !keeps {
            return false;
        }
        self.fields[i] = after;
        claims_all(self, changed)
    }
}

/// Felder, in denen `input` von `shown` abweicht.
pub(crate) fn changed_fields(input: &Fields, shown: &Fields) -> BTreeSet<String> {
    input
        .keys()
        .chain(shown.keys())
        .filter(|k| input.get(*k) != shown.get(*k))
        .cloned()
        .collect()
}

/// Felder einer Version, die nur den Gewinner `winner` ablöst: Geänderte Felder (`input` ≠ `shown`,
/// dem angezeigten Stand davor) kommen aus der Eingabe, die übrigen aus der gespeicherten Fassung des
/// Gewinners und gelten damit als nicht angefasst.
pub(crate) fn own_fields(input: &Fields, shown: &Fields, winner: &Fields) -> Fields {
    let mut own = winner.clone();
    for k in changed_fields(input, shown) {
        match input.get(&k) {
            Some(v) => own.insert(k, v.clone()),
            None => own.remove(&k),
        };
    }
    own
}

#[cfg(test)]
mod tests {
    use super::super::dag::heads;
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> BTreeMap<String, Value> {
        v.as_object().unwrap().clone().into_iter().collect()
    }

    struct Side<'a>(&'a str, i64, &'a Fields);

    fn side<'a>(uid: &'a str, hlc: i64, f: &'a Fields) -> Side<'a> {
        Side(uid, hlc, f)
    }

    /// Köpfe über einer gemeinsamen Basis (oder ohne) als kleinster Graph.
    fn merge_fields(base: Option<&Fields>, heads: &[Side]) -> (Fields, Vec<FieldConflict>) {
        let bases: &[(&str, i64)] = if base.is_some() { &[("p", 1)] } else { &[] };
        let mut g = Graph::default();
        if let Some(b) = base {
            g.add("p", 1, 0, &[], Some(b.clone()));
        }
        for Side(uid, hlc, f) in heads {
            g.add(uid, 1, *hlc, bases, Some((*f).clone()));
        }
        g.merge()
    }

    /// Versionen mit Feldern; ohne Felder ist es eine Löschung.
    #[derive(Default, Clone)]
    struct Graph(Vec<(VersionNode, Option<Fields>)>);

    impl Graph {
        fn add(&mut self, uid: &str, rev: i64, hlc: i64, bases: &[(&str, i64)], f: Option<Fields>) {
            self.0.push((
                VersionNode {
                    version_id: self.0.len() as i64,
                    uid: uid.into(),
                    rev,
                    hlc,
                    origin: "d".into(),
                    bases: bases.iter().map(|(u, r)| (u.to_string(), *r)).collect(),
                },
                f,
            ));
        }

        /// Versionen mit den Feldern `t` und `a`.
        fn ta(&mut self, uid: &str, hlc: i64, bases: &[(&str, i64)], t: &str, a: i64) {
            self.add(uid, 1, hlc, bases, Some(map(json!({"t": t, "a": a}))));
        }

        /// Zusammenführen der lebenden Köpfe; dazu, wie viele Versionen gelesen wurden.
        fn merge_reading(&self) -> (Fields, Vec<FieldConflict>, usize) {
            let nodes: Vec<VersionNode> = self.0.iter().map(|(n, _)| n.clone()).collect();
            let fields: BTreeMap<i64, &Option<Fields>> =
                self.0.iter().map(|(n, f)| (n.version_id, f)).collect();
            let deleted: BTreeSet<i64> = fields
                .iter()
                .filter(|(_, f)| f.is_none())
                .map(|(v, _)| *v)
                .collect();
            let live: Vec<&VersionNode> = heads(&nodes)
                .into_iter()
                .filter(|h| !deleted.contains(&h.version_id))
                .collect();
            let mut read = 0;
            let origins = Zone::new(&nodes, &live, &deleted)
                .read(|n| {
                    read += 1;
                    Ok(fields[&n.version_id].clone().unwrap())
                })
                .unwrap();
            let (m, c) = origins.merge(&live);
            (m, c, read)
        }

        fn merge(&self) -> (Fields, Vec<FieldConflict>) {
            let (m, c, _) = self.merge_reading();
            // Die Reihenfolge der Versionen (Ankunft) spielt keine Rolle.
            let mut turned = self.clone();
            turned.0.reverse();
            assert_eq!(turned.merge_reading().0, m);
            assert_eq!(turned.merge_reading().1, c);
            (m, c)
        }
    }

    fn values(m: &Fields) -> (&str, i64) {
        (m["t"].as_str().unwrap(), m["a"].as_i64().unwrap())
    }

    /// Strittig ohne Konfliktzeile: Wer den geltenden Wert nur mitschreibt, ändert ihn nicht.
    #[test]
    fn a_copied_winner_keeps_its_old_rank() {
        let mut g = Graph::default();
        g.ta("p", 1, &[], "p", 0);
        g.ta("a1", 2, &[("p", 1)], "p", -1);
        g.ta("b1", 3, &[("p", 1)], "p", -2);
        g.ta("b2", 4, &[("a1", 1), ("b1", 1)], "p", -3);
        g.ta("a2", 5, &[("a1", 1), ("b1", 1)], "T", -2);
        let (m, c) = g.merge();
        assert_eq!(values(&m), ("T", -3));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].field, "a");
    }

    /// Eine Wahl gilt auch gegen einen Kopf, der die abgelehnte Fassung unberührt weiterträgt,
    /// gleich ob der geltende oder der andere Wert gewählt wurde.
    #[test]
    fn a_choice_settles_untouched_copies() {
        for pick in ["A", "B"] {
            let mut g = Graph::default();
            g.ta("p", 1, &[], "p", 0);
            g.ta("a1", 2, &[("p", 1)], "A", 0);
            g.ta("b1", 3, &[("p", 1)], "B", 0);
            g.ta("c1", 9, &[("a1", 1)], "A", 7);
            g.ta("c2", 8, &[("b1", 1)], "B", 0);
            g.ta("v", 5, &[("a1", 1), ("b1", 1)], pick, 0);
            let (m, c) = g.merge();
            assert_eq!(values(&m), (pick, 7));
            assert!(c.is_empty(), "{c:?}");
        }
    }

    #[test]
    fn a_deletion_touches_no_field() {
        let mut g = Graph::default();
        g.ta("p", 1, &[], "alt", 0);
        g.ta("b", 2, &[("p", 1)], "neu", 0);
        g.add("d", 1, 3, &[("p", 1)], None);
        g.ta("a", 4, &[("d", 1)], "alt", 0);
        let (m, c) = g.merge();
        assert_eq!(values(&m), ("neu", 0));
        assert!(c.is_empty());
    }

    /// Aus dem alten Stand gespeichert: Basis ist eine frühere Revision, unveränderte Felder tragen
    /// deren jetzigen Wert (Task 2).
    #[test]
    fn a_current_value_on_an_old_revision_is_untouched() {
        let mut g = Graph::default();
        g.ta("p", 1, &[], "p", 0);
        g.add(
            "b",
            3,
            9,
            &[("p", 1)],
            Some(map(json!({"t": "B!!", "a": 0}))),
        );
        g.ta("a", 5, &[("b", 1)], "B!!", 4);
        let (m, c) = g.merge();
        assert_eq!(values(&m), ("B!!", 4));
        assert!(c.is_empty(), "{c:?}");
    }

    #[test]
    fn a_missing_base_claims_everything() {
        let mut g = Graph::default();
        g.ta("p", 1, &[], "p", 0);
        g.ta("a", 5, &[("weg", 1)], "p", 0);
        g.ta("b", 3, &[("p", 1)], "p", 4);
        let (m, c) = g.merge();
        assert_eq!(values(&m), ("p", 0));
        assert_eq!(c.len(), 1);
    }

    /// `b` (Revision 3) löste nachträglich `a` ab, das `b` in Revision 1 nennt. `c` setzt auf `a` auf.
    #[test]
    fn a_reference_cycle_ends_and_depends_on_nothing_but_the_versions() {
        let f = |t: &str, a: i64| Some(map(json!({"t": t, "a": a})));
        let mut g = Graph::default();
        g.add("p", 1, 1, &[], f("p", 0));
        g.add("b", 3, 9, &[("a", 1), ("p", 1)], f("B", 0));
        g.add("a", 1, 5, &[("b", 1)], f("A", 0));
        g.add("c", 1, 7, &[("a", 1)], f("A", 4));
        let (m, c) = g.merge();
        assert_eq!(values(&m), ("B", 4));
        assert!(c.is_empty(), "{c:?}");
        // Unzulässig: beide nennen den jetzigen Stand des anderen.
        let mut g = Graph::default();
        g.add("a", 1, 1, &[("b", 1)], f("A", 0));
        g.add("b", 1, 2, &[("a", 1)], f("B", 0));
        g.add("x", 1, 3, &[("a", 1)], f("X", 0));
        g.add("y", 1, 4, &[("b", 1)], f("Y", 0));
        assert_eq!(values(&g.merge().0), ("Y", 0));
    }

    /// Was alle Köpfe gemeinsam haben, wird nicht gelesen.
    #[test]
    fn only_the_divergent_part_is_read() {
        let mut g = Graph::default();
        g.ta("n0", 0, &[], "0", 0);
        for i in 1..500 {
            let prev = format!("n{}", i - 1);
            g.ta(&format!("n{i}"), i, &[(&prev, 1)], &i.to_string(), 0);
        }
        g.ta("x", 600, &[("n499", 1)], "x", 0);
        g.ta("y", 601, &[("n499", 1)], "y", 0);
        let (m, c, read) = g.merge_reading();
        assert_eq!((values(&m).0, c.len(), read), ("y", 1, 3));
    }

    #[test]
    fn extendable_only_if_the_same_fields_change() {
        let mut g = Graph::default();
        g.ta("p", 1, &[], "p", 0);
        g.ta("a", 2, &[("p", 1)], "A", 0);
        let nodes: Vec<VersionNode> = g.0.iter().map(|(n, _)| n.clone()).collect();
        let check = |changed: &[&str], after: Value| {
            Zone::new(&nodes, &[&nodes[1]], &BTreeSet::new())
                .read(|n| Ok(g.0[n.version_id as usize].1.clone().unwrap()))
                .unwrap()
                .extendable(
                    "a",
                    &changed.iter().map(|s| s.to_string()).collect(),
                    map(after),
                )
        };
        assert!(check(&["t"], json!({"t": "A!", "a": 0})));
        assert!(check(&["t", "a"], json!({"t": "A!", "a": 1})));
        assert!(!check(&["a"], json!({"t": "A", "a": 1})));
        // Zurück auf den Stand davor: Die Version beanspruchte nichts mehr.
        assert!(!check(&["t"], json!({"t": "p", "a": 0})));
    }

    #[test]
    fn merge_takes_one_sided_changes() {
        let base = map(json!({"a":1,"b":1}));
        let x = map(json!({"a":2,"b":1}));
        let y = map(json!({"a":1,"b":3}));
        let (m, c) = merge_fields(Some(&base), &[side("x", 1, &x), side("y", 2, &y)]);
        assert_eq!(m, map(json!({"a":2,"b":3})));
        assert!(c.is_empty());
    }

    #[test]
    fn merge_equal_changes_no_conflict() {
        let base = map(json!({"a":1}));
        let x = map(json!({"a":5}));
        let y = map(json!({"a":5}));
        let (m, c) = merge_fields(Some(&base), &[side("x", 1, &x), side("y", 2, &y)]);
        assert_eq!(m, map(json!({"a":5})));
        assert!(c.is_empty());
    }

    #[test]
    fn merge_different_changes_higher_key_wins_with_conflict() {
        let base = map(json!({"a":1}));
        let x = map(json!({"a":2}));
        let y = map(json!({"a":3}));
        let (m, c) = merge_fields(Some(&base), &[side("x", 1, &x), side("y", 2, &y)]);
        assert_eq!(m, map(json!({"a":3})));
        assert_eq!(
            c,
            vec![FieldConflict {
                field: "a".into(),
                winner: "y".into(),
                others: vec!["x".into()]
            }]
        );
    }

    #[test]
    fn merge_removed_key() {
        let base = map(json!({"a":1}));
        let x = map(json!({}));
        let y = map(json!({"a":1}));
        let (m, c) = merge_fields(Some(&base), &[side("x", 1, &x), side("y", 2, &y)]);
        assert!(m.is_empty());
        assert!(c.is_empty());
    }

    #[test]
    fn merge_without_base_treats_all_as_changed() {
        let x = map(json!({"a":1,"b":1}));
        let y = map(json!({"a":2}));
        let (m, c) = merge_fields(None, &[side("x", 1, &x), side("y", 2, &y)]);
        // b: x=1 gegen fehlend bei y; der Gewinner y hat keinen Wert, also fehlt b.
        assert_eq!(m, map(json!({"a":2})));
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].field, "a");
        assert_eq!(c[1].field, "b");
        assert_eq!(c[1].winner, "y");
    }

    #[test]
    fn merge_three_distinct_values_lists_both_losers() {
        let base = map(json!({"a":1}));
        let x = map(json!({"a":2}));
        let y = map(json!({"a":3}));
        let z = map(json!({"a":4}));
        let (m, c) = merge_fields(
            Some(&base),
            &[side("x", 1, &x), side("y", 3, &y), side("z", 2, &z)],
        );
        assert_eq!(m, map(json!({"a":3})));
        assert_eq!(c[0].winner, "y");
        assert_eq!(c[0].others, vec!["x".to_string(), "z".to_string()]);
    }

    #[test]
    fn merge_three_equal_changes_no_conflict() {
        let base = map(json!({"a":1}));
        let x = map(json!({"a":2}));
        let (m, c) = merge_fields(
            Some(&base),
            &[side("x", 1, &x), side("y", 2, &x), side("z", 3, &x)],
        );
        assert_eq!(m, map(json!({"a":2})));
        assert!(c.is_empty());
    }

    #[test]
    fn own_fields_leaves_foreign_values_out() {
        let shown = map(json!({"text":"w","tick":true,"at":3,"gone":1}));
        let input = map(json!({"text":"w!","tick":true,"at":3}));
        let winner = map(json!({"text":"w","tick":false,"at":2,"gone":1}));
        assert_eq!(
            own_fields(&input, &shown, &winner),
            map(json!({"text":"w!","tick":false,"at":2}))
        );
    }

    #[test]
    fn merge_three_heads() {
        let base = map(json!({"a":1}));
        let x = map(json!({"a":2}));
        let y = map(json!({"a":2}));
        let z = map(json!({"a":9}));
        let (m, c) = merge_fields(
            Some(&base),
            &[side("x", 3, &x), side("y", 2, &y), side("z", 1, &z)],
        );
        assert_eq!(m, map(json!({"a":2})));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].winner, "x");
        assert_eq!(c[0].others, vec!["z".to_string()]);
    }
}
