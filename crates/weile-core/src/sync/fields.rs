//! Feldweises Zusammenführen der Köpfe eines Objekts nach der Herkunft der Werte.
//!
//! Je Feld zählt nicht, welcher Kopf einen Wert trägt, sondern welche Version ihn eingeführt hat
//! (ihr „Anspruch“). Eine Version, die ein Feld nicht anfasst, trägt nur die Ansprüche ihrer Basen
//! weiter. So wirkt ein bloß mitgeschriebener Wert nie wie eine neue Änderung.
//!
//! **Blöcke im Ganzen:** Passt danach ein Inhalt nicht zur Art des Blocks (Tabelle auf dem einen Gerät, Text auf dem
//! anderen), im Ergebnis oder in einer Fassung, die zur Wahl stünde, gilt der Block als ein einziges Feld: Die späteste
//! Fassung gilt ganz, jede andere steht ganz zur Wahl.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::dag::{ancestors, by_uid, ByUid, VersionNode};
use super::log::ChangeKind;
use crate::blocks::{self, ContentKind};
use crate::Result;

pub(crate) type Fields = BTreeMap<String, Value>;

/// Feld für den Papierkorb (Dokument, Person).
pub(crate) const DELETED_AT: &str = "deleted_at";

/// Ort einer Karte (`canvasCard`), ein Feld für beide Koordinaten: Getrennt zusammengeführt läge sie, wo niemand
/// sie hingelegt hat.
const CARD_POSITION: &str = "props.pos";

/// Wird ein Konflikt um dieses Feld markiert? Sonst gilt still der späteste Wert.
pub(crate) fn is_marked(kind: ChangeKind, field: &str) -> bool {
    match kind {
        ChangeKind::Document => field == "title",
        // Wo eine Karte auf dem Canvas liegt: Haben beide sie verschoben, gibt es nichts zu entscheiden.
        ChangeKind::Block => field != CARD_POSITION,
        _ => field != DELETED_AT,
    }
}

/// Ein Feld, das mehrere Versionen nebenläufig verschieden geändert haben. Genannt werden **Köpfe**,
/// nicht die Versionen mit dem Anspruch: Ein Kopf trägt den Wert selbst, ist wählbar und kann Basis
/// der nächsten Bearbeitung sein.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldConflict {
    pub field: String,
    /// `uid` des spätesten Kopfes, der den geltenden Anspruch trägt.
    pub winner: String,
    /// Der geltende Wert.
    pub value: Option<Value>,
    /// Alle Köpfe mit offenem Anspruch auf einen anderen Wert: `uid` → dieser.
    pub others: BTreeMap<String, Option<Value>>,
}

impl FieldConflict {
    /// Was gilt, wenn der Kopf `uid` gewählt wird. Trägt er hier keinen offenen Anspruch, bleibt es beim Geltenden.
    pub(crate) fn picked(&self, uid: &str) -> Option<&Value> {
        self.others.get(uid).unwrap_or(&self.value).as_ref()
    }
}

/// Der Stand `shown` mit den Konflikten `conflicts`, wenn der Kopf `uid` gewählt wird: Nur strittige Felder
/// kommen aus ihm.
pub(crate) fn chosen(shown: &Fields, conflicts: &[FieldConflict], uid: &str) -> Fields {
    let mut fields = shown.clone();
    for c in conflicts {
        match c.picked(uid) {
            Some(v) => fields.insert(c.field.clone(), v.clone()),
            None => fields.remove(&c.field),
        };
    }
    fields
}

/// Passt alles in diesem Block zu seiner Art? Neben dem Inhalt auch, was nur ein Datei-Block zeigt: Ein neues Bild in
/// einem Absatz wäre nicht mehr zu sehen. Dokumente und Personen haben keine Art.
fn fits(fields: &Fields) -> bool {
    let Some(kind) = fields.get("type").and_then(Value::as_str) else {
        return true;
    };
    let empty = |key: &&str| fields.get(*key).is_none_or(|v| v == "");
    let file = blocks::content_kind(kind) == Some(ContentKind::None) && kind != "divider";
    (file || FILE_PROPS.iter().all(empty))
        && blocks::fits(kind, fields.get("content").unwrap_or(&Value::Null))
}

const FILE_PROPS: [&str; 3] = ["props.url", "props.name", "props.caption"];

/// Wie `fits`; was in einer der Fassungen `authored` schon so zusammensteht, gilt auch: Das schrieb jemand so, etwa in
/// einer Block-Art, die diese Fassung von Weile nicht kennt.
pub(crate) fn fits_as<'f>(fields: &Fields, authored: impl IntoIterator<Item = &'f Fields>) -> bool {
    let same = |a: &Fields| {
        let mut keys = ["type", "content"].into_iter().chain(FILE_PROPS);
        keys.all(|k| a.get(k) == fields.get(k))
    };
    fits(fields) || authored.into_iter().any(same)
}

/// Was eine Konfliktzeile für `conflicts` neben `winner` zur Wahl stellt: von allen Köpfen, deren Wahl dasselbe
/// ergäbe, nur den mit der kleinsten `uid` (auf jedem Gerät derselbe). Die übrigen löst die Wahl mit ab.
pub(crate) fn offered(conflicts: &[FieldConflict], winner: &str) -> Vec<String> {
    let result =
        |uid: &str| -> Vec<Option<&Value>> { conflicts.iter().map(|c| c.picked(uid)).collect() };
    let heads: BTreeSet<&String> = conflicts
        .iter()
        .flat_map(|c| c.others.keys().chain([&c.winner]))
        .collect();
    let mut seen = vec![result(winner)];
    let mut out = Vec::new();
    for uid in heads {
        let r = result(uid);
        if !seen.contains(&r) {
            seen.push(r);
            out.push(uid.clone());
        }
    }
    out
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
    /// Alle Verweise im Bereich (auch neben einer fehlenden Basis); `true`: auf den jetzigen Stand.
    edges: Vec<Vec<(usize, bool)>>,
    /// Eine Version nennt eine Basis, die hier fehlt, siehe `Origins::provisional`.
    lacking: bool,
    /// Es gab Zyklen: Dann reicht `edges` für die Vorfahren nicht.
    cyclic: bool,
    /// Siehe `ended_deletions`.
    ended: BTreeSet<(&'a str, &'a str)>,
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
        let ended = ended_deletions(nodes, &by_uid, deleted);
        let edges = |n: &'a VersionNode| {
            n.bases.iter().filter_map(|(u, r)| {
                let b = *by_uid.get(u.as_str())?;
                let edge = (n.uid.as_str(), u.as_str());
                (!void.contains(&edge) && !ended.contains(&edge)).then_some((b, *r))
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
            if pending.len() == 1 && !is_start.contains(uid) && !outdated.contains(uid) {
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
        let inside = |n: &'a VersionNode| -> Vec<(usize, bool)> {
            edges(n)
                .filter_map(|(b, r)| Some((*index.get(b.uid.as_str())?, r >= b.rev)))
                .collect()
        };
        let bases = order
            .iter()
            .map(|n| {
                // Fehlt eine Basis (oder zählt sie nicht), ist unbekannt, was die Version änderte.
                let known: Vec<usize> = edges(n)
                    .filter_map(|(b, _)| index.get(b.uid.as_str()).copied())
                    .collect();
                let counted = |(u, _): &&(String, i64)| !ended.contains(&(n.uid.as_str(), u));
                if end == Some(n.uid.as_str())
                    || known.len() < n.bases.iter().filter(counted).count()
                {
                    Vec::new()
                } else {
                    known
                }
            })
            .collect();
        Zone {
            edges: order.iter().map(|n| inside(n)).collect(),
            lacking: order
                .iter()
                .filter(|n| end != Some(n.uid.as_str()))
                .any(|n| {
                    n.bases
                        .iter()
                        .any(|(u, _)| !by_uid.contains_key(u.as_str()))
                }),
            cyclic: !void.is_empty(),
            deleted: order
                .iter()
                .map(|n| deleted.contains(&n.version_id))
                .collect(),
            nodes: order,
            bases,
            by_uid,
            ended,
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
            ancestors: OnceCell::new(),
        })
    }

    /// Vorfahren je Version (Verweis auf den jetzigen Stand), je eine Bitmenge über den Bereich.
    fn ancestors(&self) -> Vec<Vec<u64>> {
        let mut all: Vec<Vec<u64>> = Vec::with_capacity(self.nodes.len());
        if self.cyclic {
            let mut counted: Vec<VersionNode> = self.by_uid.values().copied().cloned().collect();
            for VersionNode { uid, bases, .. } in &mut counted {
                bases.retain(|(u, _)| !self.ended.contains(&(uid.as_str(), u.as_str())));
            }
            let by_uid = by_uid(&counted);
            for n in &self.nodes {
                let known = ancestors(&by_uid, by_uid[n.uid.as_str()]);
                let mut bits = vec![0; self.nodes.len() / 64 + 1];
                for (i, m) in self.nodes.iter().enumerate() {
                    if known.contains(m.uid.as_str()) {
                        bits[i / 64] |= 1 << (i % 64);
                    }
                }
                all.push(bits);
            }
            return all;
        }
        for (i, edges) in self.edges.iter().enumerate() {
            // Basen stehen vor ihren Nachfolgern: Ihre Mengen sind fertig und nicht länger.
            let mut bits = vec![0; i / 64 + 1];
            for (b, current) in edges {
                for (own, theirs) in bits.iter_mut().zip(&all[*b]) {
                    *own |= theirs;
                }
                if *current {
                    bits[b / 64] |= 1 << (b % 64);
                }
            }
            all.push(bits);
        }
        all
    }
}

/// Verweise (Version, Basis) auf Löschungen neben einer lebenden Basis. Sie beenden nur die Löschung
/// („Behalten“): Was diese kannte, kennt und ersetzt die Version damit nicht.
fn ended_deletions<'a>(
    nodes: &'a [VersionNode],
    by_uid: &ByUid,
    deleted: &BTreeSet<i64>,
) -> BTreeSet<(&'a str, &'a str)> {
    let gone = |u: &str| by_uid.get(u).map(|b| deleted.contains(&b.version_id));
    nodes
        .iter()
        .filter(|n| n.bases.iter().any(|(u, _)| gone(u) == Some(false)))
        .flat_map(|n| n.bases.iter().map(|(u, _)| (n.uid.as_str(), u.as_str())))
        .filter(|(_, u)| gone(u) == Some(true))
        .collect()
}

/// Verweise (Version, Basis), die einen Zyklus schließen. Er kann aus früheren Testständen stammen, in
/// denen eine Version nachträglich eine andere ablöste, die schon ihren früheren Stand nannte; der veraltete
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
    /// Siehe `Zone::ancestors`; nur berechnet, wenn mehrere Ansprüche zusammentreffen.
    ancestors: OnceCell<Vec<Vec<u64>>>,
}

impl<'a> Origins<'a> {
    fn keys(&self) -> BTreeSet<&String> {
        self.fields.iter().flat_map(|f| f.keys()).collect()
    }

    fn value(&self, c: Claim, key: &str) -> Option<&Value> {
        self.fields[c.by].get(key)
    }

    /// Die Version, die den Anspruch trägt, im Ganzen.
    fn whole(&self, c: Claim) -> &Fields {
        &self.fields[c.by]
    }

    fn index(&self, head: &VersionNode) -> usize {
        self.zone
            .nodes
            .iter()
            .position(|n| n.uid == head.uid)
            .expect("Startversion des Bereichs")
    }

    /// Kannte `later` den jetzigen Stand von `earlier`?
    fn descends(&self, later: usize, earlier: usize) -> bool {
        let sets = self.ancestors.get_or_init(|| self.zone.ancestors());
        sets[later]
            .get(earlier / 64)
            .is_some_and(|bits| bits & (1 << (earlier % 64)) != 0)
    }

    /// Ohne die Ansprüche, deren Version Vorfahre einer anderen mit Anspruch ist.
    fn prune(&self, claims: BTreeSet<Claim>) -> BTreeSet<Claim> {
        if claims.len() < 2 {
            return claims;
        }
        let superseded = |c: &Claim| {
            claims
                .iter()
                .any(|o| o.by != c.by && self.descends(o.by, c.by))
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
            .expect("jede lebende Version trägt einen Anspruch")
    }

    /// Ansprüche auf das Feld `key` je Version des Bereichs. Eine Löschung trägt keine: Wer nur auf Löschungen
    /// aufsetzt (rückgängig, neu geschrieben), gibt jedes Feld selbst ein. Neben einer lebenden Basis zählt sie
    /// gar nicht (`ended_deletions`).
    fn claims(&self, key: &str) -> Vec<BTreeSet<Claim>> {
        self.claims_on(|i| self.fields[i].get(key))
    }

    /// Ansprüche auf den Block als Ganzes, nach denselben Regeln.
    fn claims_on_whole(&self) -> Vec<BTreeSet<Claim>> {
        self.claims_on(|i| &self.fields[i])
    }

    /// `value`: worum es geht, je Version.
    fn claims_on<T: PartialEq>(&self, value: impl Fn(usize) -> T) -> Vec<BTreeSet<Claim>> {
        let mut all: Vec<BTreeSet<Claim>> = Vec::with_capacity(self.fields.len());
        for (i, bases) in self.zone.bases.iter().enumerate() {
            if self.zone.deleted[i] {
                all.push(BTreeSet::new());
                continue;
            }
            let passed = self.prune(bases.iter().flat_map(|b| all[*b].iter().copied()).collect());
            let own = |rank| BTreeSet::from([Claim { by: i, rank }]);
            if passed.is_empty() {
                all.push(own(i));
                continue;
            }
            let own_value = value(i);
            let w = self.winning(&passed);
            all.push(if passed.iter().all(|c| value(c.by) == own_value) {
                passed
            } else if value(w.by) == own_value {
                // Strittig, und übernommen ist der geltende Wert: nichts geändert.
                own(w.rank)
            } else {
                own(i)
            });
        }
        all
    }

    /// Die Köpfe `heads` (Startversionen des Bereichs) im Bereich, Basen vor ihren Nachfolgern.
    fn indices(&self, heads: &[&VersionNode]) -> Vec<usize> {
        (0..self.fields.len())
            .filter(|i| heads.iter().any(|h| h.uid == self.zone.nodes[*i].uid))
            .collect()
    }

    /// Die offenen Ansprüche der Köpfe, der geltende und der späteste Kopf, der ihn trägt.
    fn decide(
        &self,
        heads: &[usize],
        claims: &[BTreeSet<Claim>],
    ) -> (BTreeSet<Claim>, Claim, &'a VersionNode) {
        let all = heads.iter().flat_map(|h| claims[*h].iter().copied());
        let open = self.prune(all.collect());
        let w = self.winning(&open);
        let winner = heads
            .iter()
            .filter(|h| claims[**h].contains(&w))
            .map(|h| self.zone.nodes[*h])
            .max_by(|a, b| a.order_key().cmp(&b.order_key()))
            .expect("ein Kopf trägt den Anspruch");
        (open, w, winner)
    }

    /// Führt die Köpfe `heads` (Startversionen des Bereichs) zusammen: Feld für Feld, oder im Ganzen, wenn dabei etwas
    /// nicht zusammenpasst.
    pub(crate) fn merge(&self, heads: &[&VersionNode]) -> (Fields, Vec<FieldConflict>) {
        let heads = self.indices(heads);
        let free = self.merge_fields(&heads);
        if self.holds(&heads, &free) {
            free
        } else {
            self.merge_whole(&heads)
        }
    }

    /// Gilt für die Köpfe `heads` der Block im Ganzen?
    pub(crate) fn is_whole(&self, heads: &[&VersionNode]) -> bool {
        let heads = self.indices(heads);
        !self.holds(&heads, &self.merge_fields(&heads))
    }

    /// Passt in dem Ergebnis `merged`, und was auch immer davon gewählt wird, der Inhalt zur Art? Was ein Kopf selbst so
    /// enthält, bleibt gültig: Das schrieb jemand zusammen.
    fn holds(&self, heads: &[usize], (merged, conflicts): &(Fields, Vec<FieldConflict>)) -> bool {
        let ok = |f: &Fields| fits_as(f, heads.iter().map(|h| &self.fields[*h]));
        let picks = conflicts
            .iter()
            .flat_map(|c| c.others.keys().chain([&c.winner]));
        ok(merged)
            && picks
                .collect::<BTreeSet<_>>()
                .into_iter()
                .all(|uid| ok(&chosen(merged, conflicts, uid)))
    }

    /// Je Feld: alle offenen Ansprüche auf denselben Wert → dieser; sonst gilt der späteste, und es gibt einen Konflikt.
    fn merge_fields(&self, heads: &[usize]) -> (Fields, Vec<FieldConflict>) {
        let mut merged = Fields::new();
        let mut conflicts = Vec::new();
        for key in self.keys() {
            let claims = self.claims(key);
            let (open, w, winner) = self.decide(heads, &claims);
            let value = self.value(w, key);
            if let Some(v) = value {
                merged.insert(key.clone(), v.clone());
            }
            if open.iter().all(|c| self.value(*c, key) == value) {
                continue;
            }
            let others = heads
                .iter()
                .filter(|h| self.fields[**h].get(key) != value && !claims[**h].is_disjoint(&open))
                .map(|h| {
                    let uid = self.zone.nodes[*h].uid.clone();
                    (uid, self.fields[*h].get(key).cloned())
                })
                .collect();
            conflicts.push(FieldConflict {
                field: key.clone(),
                winner: winner.uid.clone(),
                value: value.cloned(),
                others,
            });
        }
        (merged, conflicts)
    }

    /// Alle Felder als eines: Die späteste Fassung gilt, wie sie ist. Strittig ist jedes Feld, in dem eine andere mit
    /// offenem Anspruch abweicht; wer sie wählt, bekommt so genau sie (`chosen`).
    fn merge_whole(&self, heads: &[usize]) -> (Fields, Vec<FieldConflict>) {
        let claims = self.claims_on_whole();
        let (open, w, winner) = self.decide(heads, &claims);
        let merged = self.whole(w).clone();
        let mut conflicts = Vec::new();
        for key in self.keys() {
            let value = merged.get(key);
            let others: BTreeMap<String, Option<Value>> = heads
                .iter()
                .filter(|h| !claims[**h].is_disjoint(&open) && self.fields[**h].get(key) != value)
                .map(|h| {
                    let uid = self.zone.nodes[*h].uid.clone();
                    (uid, self.fields[*h].get(key).cloned())
                })
                .collect();
            if !others.is_empty() {
                conflicts.push(FieldConflict {
                    field: key.clone(),
                    winner: winner.uid.clone(),
                    value: value.cloned(),
                    others,
                });
            }
        }
        (merged, conflicts)
    }

    /// Welche der Köpfe `heads` eine neue Version ablösen muss, damit kein offener Anspruch auf das
    /// Feld `key` bleibt, dessen Wert `replaced` erfüllt. So wenige wie möglich; bevorzugt wird, wer
    /// früher in `heads` steht.
    pub(crate) fn carriers<'h>(
        &self,
        heads: &[&'h VersionNode],
        key: &str,
        replaced: impl Fn(Option<&Value>) -> bool,
    ) -> Vec<&'h VersionNode> {
        let claims = self.claims(key);
        self.carriers_of(heads, &claims, |c| replaced(self.value(c, key)))
    }

    /// Dasselbe, wenn der Block im Ganzen gilt: Abzulösen ist, wer genau die Fassung `shown` trägt.
    pub(crate) fn whole_carriers<'h>(
        &self,
        heads: &[&'h VersionNode],
        shown: &Fields,
    ) -> Vec<&'h VersionNode> {
        self.carriers_of(heads, &self.claims_on_whole(), |c| self.whole(c) == shown)
    }

    fn carriers_of<'h>(
        &self,
        heads: &[&'h VersionNode],
        claims: &[BTreeSet<Claim>],
        replaced: impl Fn(Claim) -> bool,
    ) -> Vec<&'h VersionNode> {
        let own: Vec<(usize, &'h VersionNode)> =
            heads.iter().map(|h| (self.index(h), *h)).collect();
        let open = self.prune(
            own.iter()
                .flat_map(|(i, _)| claims[*i].iter().copied())
                .collect(),
        );
        let mut chosen: Vec<usize> = Vec::new();
        let mut out = Vec::new();
        for (i, h) in own {
            let needed = claims[i].iter().any(|c| {
                open.contains(c)
                    && replaced(*c)
                    && !chosen.iter().any(|o| *o == c.by || self.descends(*o, c.by))
            });
            if needed {
                chosen.push(i);
                out.push(h);
            }
        }
        out
    }

    /// Ist ein offener Anspruch der Köpfe `heads` auf das Feld `key` von einer Version, die `seen` weder in der jetzigen
    /// Revision nennt noch als Vorfahren hat? `own` zählt nur selbst: Was darunter liegt, ist nicht gesehen. Versionen des
    /// Geräts `alone` zählen nie.
    pub(crate) fn entered_by_others(
        &self,
        heads: &[&VersionNode],
        seen: &[(&VersionNode, i64)],
        own: &[(&VersionNode, i64)],
        alone: Option<&str>,
        key: &str,
    ) -> bool {
        let claims = self.claims(key);
        let all = heads.iter().flat_map(|h| claims[self.index(h)].iter());
        let open = self.prune(all.copied().collect());
        let is = |n: &VersionNode, rev: i64, by: usize| self.index(n) == by && rev >= n.rev;
        open.iter().any(|c| {
            alone != Some(&self.zone.nodes[c.by].origin)
                && !seen.iter().chain(own).any(|(n, r)| is(n, *r, c.by))
                && !seen.iter().any(|(n, _)| self.descends(self.index(n), c.by))
        })
    }

    /// Fehlt hier eine Basis, gilt ihr Nachfolger in jedem Feld als neu. Der geltende Wert kann dann ein bloß
    /// mitgeschriebener sein, bis sie ankommt; auch „alle Köpfe sind sich einig“ steht erst danach fest.
    pub(crate) fn provisional(&self) -> bool {
        self.zone.lacking
    }

    pub(crate) fn stored(&self, head: &VersionNode) -> &Fields {
        &self.fields[self.index(head)]
    }

    /// Darf eine Eingabe, die `changed` ändert, in die Version `head` (eine Startversion)
    /// zusammengefasst werden, die danach `after` enthielte? Ein anderes Gerät kann den jetzigen Stand
    /// schon nennen und dann nicht erkennen, was sich in ihm änderte. Deshalb nur, wenn die Eingabe
    /// jedes Feld ändert, das die Version schon beansprucht, und diese danach jedes geänderte
    /// beansprucht (nicht bei Rückkehr zum Stand davor). Nur eine Regel fürs Schreiben.
    pub(crate) fn extendable(
        &mut self,
        head: &VersionNode,
        changed: &BTreeSet<String>,
        after: Fields,
    ) -> bool {
        let i = self.index(head);
        let keeps = self
            .keys()
            .into_iter()
            .filter(|k| !changed.contains(*k))
            .all(|k| self.claims(k)[i].iter().all(|c| c.by != i));
        if !keeps {
            return false;
        }
        let before = std::mem::replace(&mut self.fields[i], after);
        let own = Claim { by: i, rank: i };
        let claimed = changed.iter().all(|k| self.claims(k)[i].contains(&own));
        if !claimed {
            self.fields[i] = before;
        }
        claimed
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

/// Felder einer Version, die nur den Kopf mit den Feldern `stored` ablöst: `changed` kommt aus der Eingabe,
/// der Rest bleibt, wie er dort steht, und gilt damit als nicht angefasst. Ausnahme Papierkorb: Läge der
/// Kopf darin und angezeigt wäre das Gegenteil (oder umgekehrt), gilt der angezeigte Stand. Regel 4.5 fragt,
/// ob eine Version eine Bearbeitung ist (`deleted_at` NULL), nicht nur nach dem zusammengeführten Wert.
pub(crate) fn own_fields(
    stored: &Fields,
    input: &Fields,
    shown: &Fields,
    changed: &BTreeSet<String>,
) -> Fields {
    let mut own = stored.clone();
    for k in changed {
        match input.get(k) {
            Some(v) => own.insert(k.clone(), v.clone()),
            None => own.remove(k),
        };
    }
    if let (false, Some(was), Some(is)) = (
        changed.contains(DELETED_AT),
        stored.get(DELETED_AT),
        shown.get(DELETED_AT),
    ) {
        if was.is_null() != is.is_null() {
            own.insert(DELETED_AT.into(), is.clone());
        }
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

    /// Rückgängig gemacht ist neu eingegeben, auch mit dem alten Wert: Ein nebenläufiger Text bleibt wählbar.
    #[test]
    fn an_undone_deletion_claims_every_field() {
        let mut g = Graph::default();
        g.ta("p", 1, &[], "alt", 0);
        g.ta("b", 2, &[("p", 1)], "neu", 0);
        g.add("d", 1, 3, &[("p", 1)], None);
        g.ta("a", 4, &[("d", 1)], "alt", 0);
        let (m, c) = g.merge();
        assert_eq!(values(&m), ("alt", 0));
        assert_eq!((c.len(), offered(&c, "a")), (1, vec!["b".to_string()]));
    }

    /// „Behalten“ neben einer Löschung, die einen anderen Text kannte: weiter nur der Anspruch von `b`.
    #[test]
    fn keeping_repeats_only_the_claims_of_its_head() {
        let mut g = Graph::default();
        g.ta("p", 1, &[], "p", 0);
        g.ta("x", 2, &[("p", 1)], "x", 0);
        g.ta("b", 3, &[("p", 1)], "p", 5);
        g.add("d", 1, 4, &[("x", 1)], None);
        g.ta("k", 6, &[("b", 1), ("d", 1)], "p", 5);
        g.ta("c", 5, &[("p", 1)], "c", 0);
        let (m, c) = g.merge();
        assert_eq!((values(&m), c.len()), (("c", 5), 0));
    }

    /// Die Löschung kannte beide Texte, wurde aber nur beendet: Wer danach über „y“ schreibt, ersetzt „x“ nicht.
    #[test]
    fn an_ended_deletion_replaces_nothing() {
        for cyclic in [false, true] {
            let mut g = Graph::default();
            let p = Some(map(json!({"t": "p", "a": 0})));
            if cyclic {
                g.add("p", 3, 1, &[("z", 1)], p);
                g.ta("z", 1, &[("p", 1)], "p", 0);
            } else {
                g.add("p", 3, 1, &[], p);
            }
            g.ta("x", 2, &[("p", 3)], "x", 0);
            g.ta("y", 3, &[("p", 3)], "y", 0);
            g.add("d", 1, 4, &[("x", 1), ("y", 1)], None);
            g.ta("kx", 5, &[("x", 1), ("d", 1)], "x", 0);
            g.ta("ky", 6, &[("d", 1), ("y", 1)], "y", 0);
            g.ta("v", 7, &[("ky", 1)], "y!", 0);
            let (m, c) = g.merge();
            assert_eq!(
                (values(&m), offered(&c, "v")),
                (("y!", 0), vec!["kx".to_string()])
            );
        }
    }

    /// Gleiche Köpfe stehen einmal zur Wahl, auch wenn sie denselben Wert unabhängig eingaben.
    #[test]
    fn equal_heads_are_offered_once() {
        let mut g = Graph::default();
        g.ta("p", 1, &[], "p", 0);
        for (uid, hlc, t, a) in [
            ("a", 2, "A", 0),
            ("b", 3, "A", 0),
            ("c", 4, "C", 1),
            ("e", 5, "E", 0),
        ] {
            g.ta(uid, hlc, &[("p", 1)], t, a);
        }
        let (_, c) = g.merge();
        assert_eq!(c[0].others.len(), 3);
        assert_eq!(offered(&c, "e"), ["a", "c"]);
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
                    &nodes[1],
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
                value: Some(json!(3)),
                others: BTreeMap::from([("x".into(), Some(json!(2)))])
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
        assert_eq!(offered(&c, "y"), ["x", "z"]);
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
        let stored = map(json!({"text":"w","tick":false,"at":2,"gone":1}));
        assert_eq!(
            own_fields(&stored, &input, &shown, &changed_fields(&input, &shown)),
            map(json!({"text":"w!","tick":false,"at":2}))
        );
    }

    /// Die eine Bestätigung kennt über die Löschung auch, was die andere nur weiterträgt, oder deren Text wurde
    /// nach dem Löschen neu geschrieben: Beides bleibt offen, auch gegen jemanden, der den alten Text ersetzte.
    #[test]
    fn a_value_back_from_a_deletion_stays_open() {
        let mut g = Graph::default();
        g.ta("p", 0, &[], "p", 0);
        g.ta("x", 10, &[("p", 1)], "x", 0);
        g.ta("y", 20, &[("p", 1)], "y", 0);
        g.add("weg", 1, 30, &[("y", 1)], None);
        g.ta("kx", 40, &[("x", 1), ("weg", 1)], "x", 0);
        g.ta("ky", 41, &[("y", 1), ("weg", 1)], "y", 0);
        let (f, c) = g.merge();
        assert_eq!((&f["t"], c.len()), (&json!("y"), 1));
        // Nur das Löschen zurückgenommen.
        g.0[5].0.bases = vec![("weg".into(), 1)];
        assert_eq!(g.merge(), (f.clone(), c.clone()));
        // Ebenso über einer zweiten Löschung, die `kx` nicht kannte.
        let mut chain = g.clone();
        chain.add("weg2", 1, 35, &[("weg", 1)], None);
        chain.0[5].0.bases = vec![("weg2".into(), 1)];
        assert_eq!(chain.merge(), (f.clone(), c.clone()));
        // `kx` wusste von der Löschung nichts und schrieb über „y“. Der neu geschriebene Text war das nicht.
        g.0[4].0.bases = vec![("y".into(), 1)];
        let (f, c) = g.merge();
        assert_eq!((&f["t"], c.len()), (&json!("y"), 1));
        assert_eq!(offered(&c, "ky"), ["kx"]);
    }

    /// Eine Version für zwei gleiche Köpfe entscheidet nichts, auch wenn beide ihren Text unabhängig eingaben: Wer
    /// nur den einen kannte, ersetzt den anderen nicht.
    #[test]
    fn naming_equal_heads_together_changes_nothing() {
        let mut g = Graph::default();
        g.ta("p", 1, &[], "p", 0);
        g.ta("a", 2, &[("p", 1)], "A", 0);
        g.ta("b", 3, &[("p", 1)], "A", 0);
        g.ta("e", 5, &[("a", 1)], "E", 0);
        let (m, c) = g.merge();
        assert_eq!(
            (values(&m), offered(&c, "e")),
            (("E", 0), vec!["b".to_string()])
        );
        g.ta("v", 6, &[("a", 1), ("b", 1)], "A", 7);
        let (m, c) = g.merge();
        assert_eq!(
            (values(&m), offered(&c, "e")),
            (("E", 7), vec!["v".to_string()])
        );
    }

    /// „Behalten“ bestätigt jede Fassung für sich. Was gilt, bleibt, auch wenn die Löschung für die eine
    /// Fassung einen ihr unbekannten alten Wert mitbringt und für die andere nicht.
    #[test]
    fn keeping_both_variants_does_not_change_the_winner() {
        let mut g = Graph::default();
        g.ta("p", 0, &[], "p", 0);
        g.ta("alt", 5, &[("p", 1)], "alt", 0);
        g.ta("a", 10, &[("p", 1)], "a", 0);
        g.ta("b", 20, &[("alt", 1)], "b", 0);
        g.add("weg", 1, 30, &[("alt", 1)], None);
        g.ta("ka", 40, &[("a", 1), ("weg", 1)], "a", 0);
        g.ta("kb", 41, &[("b", 1), ("weg", 1)], "b", 0);
        let (f, c) = g.merge();
        assert_eq!((&f["t"], c.len()), (&json!("b"), 1));
        // Ebenso, wenn die Löschung beide kannte.
        g.0[4].0.bases = vec![("a".into(), 1), ("b".into(), 1)];
        let (f, c) = g.merge();
        assert_eq!((&f["t"], c.len()), (&json!("b"), 1));
    }

    /// Eine Leiter aus 2.000 Fassungen: Jede nennt die vorige der eigenen Seite und den vorletzten Stand
    /// der anderen, die Ansprüche beider Seiten treffen also in jeder Fassung neu zusammen.
    #[test]
    fn a_long_ladder_merges_quickly() {
        let mut g = Graph::default();
        g.ta("n0", 0, &[], "0", 0);
        g.ta("n1", 1, &[("n0", 1)], "1", 0);
        for i in 2..2000_i64 {
            let (own, other) = (format!("n{}", i - 2), format!("n{}", (i - 3).max(0)));
            let mut bases = vec![(own.as_str(), 1)];
            if own != other {
                bases.push((&other, 1));
            }
            g.ta(&format!("n{i}"), i, &bases, &i.to_string(), 0);
        }
        let t = std::time::Instant::now();
        let (m, c, _) = g.merge_reading();
        let took = t.elapsed();
        assert_eq!((values(&m).0, c.len()), ("1999", 1));
        assert!(took.as_millis() < 1500, "zu langsam: {took:?}");
    }

    /// Bitmengen und Wanderung über `bases` ergeben dieselben Vorfahren, auch bei veralteten
    /// Verweisen und fehlenden Basen.
    #[test]
    fn ancestor_sets_match_the_walk() {
        let mut g = Graph::default();
        let mut x: u64 = 7;
        let mut next = |n: u64| {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 33) % n
        };
        for i in 0..200_u64 {
            let bases: Vec<(String, i64)> = (0..next(4))
                .map(|_| (format!("n{}", next(i + 2)), 1 + next(2) as i64))
                .filter(|(u, _)| *u != format!("n{i}") && *u != format!("n{}", i + 1))
                .collect();
            let bases: Vec<(&str, i64)> = bases.iter().map(|(u, r)| (u.as_str(), *r)).collect();
            let f = map(json!({"t": i, "a": 0}));
            g.add(
                &format!("n{i}"),
                1 + next(2) as i64,
                i as i64,
                &bases,
                Some(f),
            );
        }
        let nodes: Vec<VersionNode> = g.0.iter().map(|(n, _)| n.clone()).collect();
        let zone = Zone::new(&nodes, &heads(&nodes), &BTreeSet::new());
        assert!(!zone.cyclic && zone.nodes.len() > 100);
        let sets = zone.ancestors();
        for (i, n) in zone.nodes.iter().enumerate() {
            let walk = ancestors(&zone.by_uid, n);
            for (j, m) in zone.nodes.iter().enumerate() {
                let bit = sets[i]
                    .get(j / 64)
                    .is_some_and(|b| b & (1 << (j % 64)) != 0);
                assert_eq!(
                    bit,
                    i != j && walk.contains(m.uid.as_str()),
                    "{} {}",
                    n.uid,
                    m.uid
                );
            }
        }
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
        assert_eq!(offered(&c, "x"), ["z"]);
    }
}
