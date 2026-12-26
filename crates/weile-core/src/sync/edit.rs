//! Was eine Eingabe oder eine Wahl schreibt, wenn ein Objekt mehrere Köpfe hat.
//!
//! Jede neue Version löst nur ab, worum es geht:
//! - **Bearbeitung:** Ohne offenen Konflikt nennt eine Version alle Köpfe, außer eine Basis fehlt hier noch
//!   (`Origins::provisional`). Sonst löst jedes geänderte Feld
//!   die Köpfe ab, die den **angezeigten** Wert tragen; je solchem Kopf entsteht eine Version, die allein ihn
//!   nennt und außer den Änderungen nur enthält, was er schon enthielt. So bleibt jede andere Fassung
//!   wählbar, und nach dem Zusammenführen steht genau die Eingabe da: Ihre Ansprüche sind die spätesten.
//! - **Wahl bei Titel und Personenfeld:** je Kopf mit offenem anderem Wert eine Version, nur mit diesem Feld.
//! - **„Behalten“:** Nur die Löschung wird abgelöst; jede Fassung bleibt, wie sie ist.
//! - **Löschen rückgängig (Block):** je Fassung, die beim Löschen zur Wahl stand, eine Version.
//! - **Block im Ganzen** (`fields`): Abgelöst wird, wer die angezeigte Fassung trägt, und die neue enthält die ganze
//!   Eingabe. Stünde sie nach einer Bearbeitung nicht da oder passte in einer der Versionen der Inhalt nicht zur Art,
//!   gibt stattdessen eine Version ohne Basen den Block neu ein (`without_bases`). Sie gilt als späteste und löst nichts ab.
//!
//! Köpfe, die danach gleich aussähen, löst **eine** Version gemeinsam ab (`distinct`). Sonst verdoppelte sich ihre
//! Zahl mit jeder Runde, in der zwei Geräte dasselbe tun.
//!
//! Mehrere Versionen einer Aktion können getrennt ankommen: Jede ist für sich gültig, bis zur letzten
//! bleibt höchstens ein Konflikt stehen.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Transaction};

use super::dag::{bases_json, heads, load_nodes, VersionNode};
use super::fields::{
    changed_fields, chosen, fits_as, is_marked, own_fields, FieldConflict, Fields, Origins, Zone,
    DELETED_AT,
};
use super::log::ChangeKind;
use super::materialize::version_fields;
use crate::{tr, Error, Result};

/// Ausgangspunkt einer Eingabe: eine Version und die Revision, die dabei bekannt war (älter als die jetzige nur
/// bei einem früheren Stand, siehe `basis`).
pub(crate) type Seen<'a> = (&'a VersionNode, i64);

/// Eine zu schreibende Version.
pub(crate) struct Draft<'a> {
    pub bases: Vec<Seen<'a>>,
    /// `None`: die Eingabe, wie sie ist.
    pub fields: Option<Fields>,
    /// In die einzige Basis hinein zusammenfassen, statt eine neue Version anzulegen.
    pub join: bool,
}

impl Draft<'_> {
    pub(crate) fn bases_json(&self) -> String {
        let pairs: Vec<(&str, i64)> = self
            .bases
            .iter()
            .map(|(n, r)| (n.uid.as_str(), *r))
            .collect();
        bases_json(&pairs)
    }
}

/// Gibt ein Objekt neu ein: eine Version ohne Basen.
pub(super) fn without_bases<'a>(fields: Fields) -> Vec<Draft<'a>> {
    vec![Draft {
        bases: vec![],
        fields: Some(fields),
        join: false,
    }]
}

/// Die geschriebenen Versionen einer Aktion.
pub(crate) struct Drafts<'a> {
    pub list: Vec<Draft<'a>>,
    /// Danach gibt es weitere Köpfe: Der Aufrufer muss neu zusammenführen.
    pub beside: bool,
}

impl Drafts<'_> {
    /// Eine Version löste mehrere Köpfe ab und steht jetzt allein: Einen Konflikt gibt es nicht mehr.
    pub(crate) fn settled(&self) -> bool {
        !self.beside && self.list.iter().any(|d| d.bases.len() > 1)
    }
}

/// Je verschiedenem Ergebnis eine Version, die alle Köpfe dazu nennt. Entschieden wird damit nichts: Ein
/// nicht angefasstes Feld trägt die Ansprüche aller genannten Köpfe weiter, denn sie gelten demselben Wert.
fn distinct<'a>(results: impl IntoIterator<Item = (Seen<'a>, Fields)>) -> Vec<Draft<'a>> {
    let mut list: Vec<Draft> = Vec::new();
    for (head, fields) in results {
        let mut bases = Vec::new();
        // Die gemeinsame Version steht an der Stelle des letzten Kopfes.
        if let Some(i) = list.iter().position(|d| d.fields.as_ref() == Some(&fields)) {
            bases = list.remove(i).bases;
        }
        bases.push(head);
        list.push(Draft {
            bases,
            fields: Some(fields),
            join: false,
        });
    }
    list
}

/// Abzulösende Versionen mit den Feldern, die dabei aus der Eingabe kommen.
pub(super) type Groups<'a> = Vec<(&'a VersionNode, BTreeSet<String>)>;

/// Das Feld `key` löst (auch) die Version `head` ab.
pub(super) fn assign<'a>(groups: &mut Groups<'a>, head: &'a VersionNode, key: &str) {
    match groups.iter_mut().find(|(g, _)| g.uid == head.uid) {
        Some((_, fields)) => {
            fields.insert(key.into());
        }
        None => groups.push((head, BTreeSet::from([key.into()]))),
    }
}

/// Je Gruppe eine Version, die nur diese Felder ändert (`own_fields`), gleiche gemeinsam (`distinct`). `seen`
/// nennt je Version die bekannte Revision. Zusammengefasst wird nach `joins` und `Origins::extendable`. `None`: In einer
/// passte der Inhalt nicht zur Art des Blocks (`fits_as`; wie in der Eingabe oder der Basis zählt).
pub(super) fn per_head<'a>(
    origins: &mut Origins,
    groups: &Groups<'a>,
    seen: &[Seen<'a>],
    input: &Fields,
    shown: &Fields,
    joins: &dyn Fn(&VersionNode) -> Result<bool>,
) -> Result<Option<Vec<Draft<'a>>>> {
    let mut list = distinct(groups.iter().map(|(h, fields)| {
        let base = seen.iter().find(|(n, _)| n.uid == h.uid);
        let base = *base.expect("eine der bekannten Versionen");
        (base, own_fields(origins.stored(h), input, shown, fields))
    }));
    let fit = |d: &Draft| {
        let bases = d.bases.iter().map(|(h, _)| origins.stored(h));
        let fields = d.fields.as_ref();
        fields.is_none_or(|f| fits_as(f, bases.chain([input])))
    };
    if !list.iter().all(fit) {
        return Ok(None);
    }
    for d in &mut list {
        if let ([(h, _)], Some(after)) = (d.bases.as_slice(), &d.fields) {
            let (_, fields) = groups
                .iter()
                .find(|(g, _)| g.uid == h.uid)
                .expect("eine der Gruppen");
            d.join = joins(h)? && origins.extendable(h, fields, after.clone());
        }
    }
    Ok(Some(list))
}

/// Nach dem Speichern muss genau die Eingabe dastehen (`same`). Sonst ist es ein Fehler in den Regeln: im Test
/// ein Abbruch, beim Nutzer eine Zeile ohne Inhalte.
pub(crate) fn expect_shown(same: bool, kind: ChangeKind, id: &str) {
    if !same {
        eprintln!(
            "weile: Nach dem Speichern steht nicht die Eingabe da ({} {id})",
            kind.as_str()
        );
    }
    debug_assert!(same, "{} {id}", kind.as_str());
}

/// Eine Eingabe mit dem angezeigten Stand davor.
pub(crate) struct Change {
    pub input: Fields,
    pub shown: Fields,
}

/// Versionsgraph eines Objekts zum Schreiben.
pub(crate) struct Object<'t> {
    pub(super) tx: &'t Transaction<'t>,
    pub(super) kind: ChangeKind,
    pub(super) id: &'t str,
    pub(super) nodes: Vec<VersionNode>,
    /// `version_id`s der Löschungen (nur Blöcke).
    pub(super) deleted: BTreeSet<i64>,
}

impl<'t> Object<'t> {
    pub(crate) fn load(
        tx: &'t Transaction,
        kind: ChangeKind,
        id: &'t str,
        block: Option<&str>,
    ) -> Result<Object<'t>> {
        let mut deleted = BTreeSet::new();
        if kind == ChangeKind::Block {
            let mut stmt = tx.prepare_cached(
                "SELECT version_id FROM block_versions \
                 WHERE document_id = ?1 AND block_id = ?2 AND op = 'delete'",
            )?;
            deleted = stmt
                .query_map(params![id, block], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
        }
        Ok(Object {
            tx,
            kind,
            id,
            nodes: load_nodes(tx, kind, id, block)?,
            deleted,
        })
    }

    /// Köpfe mit ihrer jetzigen Revision, aufsteigend.
    pub(crate) fn heads(&self) -> Vec<Seen<'_>> {
        heads(&self.nodes).into_iter().map(|n| (n, n.rev)).collect()
    }

    /// Lebende Köpfe und Löschungen aus `from`.
    fn split<'a>(&self, from: &[Seen<'a>]) -> (Vec<Seen<'a>>, Vec<Seen<'a>>) {
        from.iter()
            .partition(|(n, _)| !self.deleted.contains(&n.version_id))
    }

    pub(super) fn origins<'a>(&'a self, starts: &[&'a VersionNode]) -> Result<Origins<'a>> {
        Zone::new(&self.nodes, starts, &self.deleted)
            .read(|n| version_fields(self.tx, self.kind, self.id, n.version_id))
    }

    /// Markierte Konflikte zwischen `live`, der mit dem spätesten Gewinner zuletzt.
    fn conflicts(&self, origins: &Origins, live: &[&VersionNode]) -> Vec<FieldConflict> {
        let mut all = origins.merge(live).1;
        all.retain(|c| is_marked(self.kind, &c.field));
        all.sort_by_key(|c| live.iter().position(|h| h.uid == c.winner));
        all
    }

    /// Eine Version, die alle Köpfe aus `from` ablöst.
    fn over<'a>(&self, from: &[Seen<'a>], fields: Option<Fields>) -> Vec<Draft<'a>> {
        vec![Draft {
            bases: from.to_vec(),
            fields,
            join: false,
        }]
    }

    /// Entscheidung (Löschen eines Blocks, Wahl am Block): löst alle Köpfe ab.
    pub(crate) fn settle(&self) -> Drafts<'_> {
        Drafts {
            list: self.over(&self.heads(), None),
            beside: false,
        }
    }

    /// Was die Löschung `delete` ablöste, ohne andere Löschungen; `None`, wenn davon hier etwas fehlt oder
    /// inzwischen anders lautet.
    fn removed_by(&self, delete: &VersionNode) -> Option<Vec<&VersionNode>> {
        let mut live = Vec::new();
        for (uid, rev) in &delete.bases {
            let base = self.nodes.iter().find(|n| n.uid == *uid && n.rev == *rev)?;
            if !self.deleted.contains(&base.version_id) {
                live.push(base);
            }
        }
        Some(live)
    }

    /// Ein gelöschter Block kommt als `input` wieder. Stand er beim Löschen genau so da, neben einem offenen
    /// Konflikt, ist es ein Rückgängigmachen: Was zur Wahl stand, tut es wieder, das Angezeigte als spätestes.
    /// Geschrieben wird je Fassung, was ihre Wahl ergäbe, nicht, was in ihr steht: Sonst würden Felder strittig,
    /// die es nicht waren. `None`: Es ist eine neue Eingabe (`edit`).
    pub(crate) fn undo(&self, input: &Fields) -> Result<Option<Drafts<'_>>> {
        let from = self.heads();
        let (live, deletes) = self.split(&from);
        if !live.is_empty() {
            return Ok(None);
        }
        let mut results: Vec<Fields> = Vec::new();
        for (delete, _) in deletes {
            let removed = self.removed_by(delete).unwrap_or_default();
            if removed.len() < 2 {
                continue;
            }
            let (shown, mut conflicts) = self.origins(&removed)?.merge(&removed);
            conflicts.retain(|c| is_marked(self.kind, &c.field));
            if shown != *input {
                continue;
            }
            for head in removed {
                let result = chosen(&shown, &conflicts, &head.uid);
                if result != shown && !results.contains(&result) {
                    results.push(result);
                }
            }
        }
        if results.is_empty() {
            return Ok(None);
        }
        results.push(input.clone());
        let list = results
            .into_iter()
            .flat_map(|fields| self.over(&from, Some(fields)))
            .collect();
        Ok(Some(Drafts { list, beside: true }))
    }

    /// Bearbeitung, ausgehend von den Köpfen `from`. Ohne `change` ist das Objekt hier neu (oder ein
    /// Löschen wird rückgängig gemacht). `joins`: Darf nach Zeit und Gerät zusammengefasst werden? Mit
    /// Gegenstellen (`paired`) zählt zusätzlich `Origins::extendable`, neben anderen Köpfen immer: Sonst
    /// könnte die Version ihren Anspruch verlieren und ein anderer Wert zurückkehren.
    pub(crate) fn edit<'a>(
        &'a self,
        from: &[Seen<'a>],
        change: Option<&dyn Fn() -> Result<Change>>,
        joins: &dyn Fn(&VersionNode) -> Result<bool>,
        paired: bool,
    ) -> Result<Drafts<'a>> {
        let (live, deletes) = self.split(from);
        let beside = !live.is_empty() && !deletes.is_empty();
        let Some(change) = change.filter(|_| !live.is_empty()) else {
            return Ok(Drafts {
                list: self.over(from, None),
                beside: false,
            });
        };
        if let [base] = live.as_slice() {
            let mut join = joins(base.0)?;
            if join && paired {
                let c = change()?;
                let changed = changed_fields(&c.input, &c.shown);
                join = self
                    .origins(&[base.0])?
                    .extendable(base.0, &changed, c.input);
            }
            return Ok(Drafts {
                list: vec![Draft {
                    bases: live,
                    fields: None,
                    join,
                }],
                beside,
            });
        }
        let nodes: Vec<&VersionNode> = live.iter().map(|(n, _)| *n).collect();
        let mut origins = self.origins(&nodes)?;
        let conflicts = self.conflicts(&origins, &nodes);
        // Fehlt eine Basis, schriebe eine Version über alle Köpfe auch vorläufige Werte fest, die niemand eingab.
        if conflicts.is_empty() && !origins.provisional() {
            return Ok(Drafts {
                list: self.over(&live, None),
                beside,
            });
        }
        let Change { input, shown } = change()?;
        let changed = changed_fields(&input, &shown);
        // Strittige Felder zuerst: Danach liegt fest, welche Köpfe ohnehin fortgeschrieben werden.
        let contested = |k: &str| conflicts.iter().any(|c| c.field == k);
        let (first, rest): (Vec<&String>, Vec<&String>) =
            changed.iter().partition(|k| contested(k));
        let mut groups: Groups<'a> = Vec::new();
        let whole = origins.is_whole(&nodes);
        for key in first.into_iter().chain(rest) {
            let targets = if whole {
                origins.whole_carriers(&nodes, &shown)
            } else if key == DELETED_AT {
                // Der Papierkorb gilt dem ganzen Objekt: Bliebe ein Kopf anderer Meinung, müsste jede
                // Bearbeitung an ihm den Zustand neu behaupten und überstimmte ein gleichzeitiges Zurückholen.
                nodes.clone()
            } else {
                // Schon fortgeschriebene Köpfe zuerst, dann Gewinner, dann die späteren.
                let mut order = nodes.clone();
                order.sort_by_key(|h| {
                    std::cmp::Reverse((
                        groups.iter().any(|(g, _)| g.uid == h.uid),
                        conflicts.iter().rposition(|c| c.winner == h.uid),
                        h.order_key(),
                    ))
                });
                let old = shown.get(key);
                origins.carriers(&order, key, |v| v == old)
            };
            for h in targets {
                assign(&mut groups, h, key);
            }
        }
        // Der Gewinner zuletzt: Seine Fassung kommt der Anzeige am nächsten (Historie).
        groups.sort_by_key(|(h, _)| {
            (
                conflicts.iter().rposition(|c| c.winner == h.uid),
                h.order_key(),
            )
        });
        let block = self.kind == ChangeKind::Block;
        let list = match per_head(&mut origins, &groups, &live, &input, &shown, joins)? {
            Some(list) if !block || self.shows(&list, &input)? => list,
            _ => without_bases(input),
        };
        Ok(Drafts { list, beside: true })
    }

    /// Steht nach dem Schreiben von `list` genau `input` da?
    fn shows(&self, list: &[Draft], input: &Fields) -> Result<bool> {
        let mut nodes = self.nodes.clone();
        let latest = nodes.iter().map(|n| n.hlc).max().unwrap_or(0);
        let mut new: BTreeMap<String, &Fields> = BTreeMap::new();
        for (i, d) in (1..).zip(list) {
            let (uid, hlc) = (format!("neu-{i}"), latest + i);
            let joined = d.bases.first().filter(|_| d.join).map(|(h, _)| &h.uid);
            let uid = match nodes.iter_mut().find(|n| Some(&n.uid) == joined) {
                Some(n) => {
                    (n.rev, n.hlc) = (n.rev + 1, hlc);
                    n.uid.clone()
                }
                None => {
                    nodes.push(VersionNode {
                        version_id: -i,
                        uid: uid.clone(),
                        rev: 1,
                        hlc,
                        origin: String::new(),
                        bases: d.bases.iter().map(|(n, r)| (n.uid.clone(), *r)).collect(),
                    });
                    uid
                }
            };
            new.insert(uid, d.fields.as_ref().unwrap_or(input));
        }
        let mut live = heads(&nodes);
        live.retain(|h| !self.deleted.contains(&h.version_id));
        let origins = Zone::new(&nodes, &live, &self.deleted).read(|n| match new.get(&n.uid) {
            Some(f) => Ok((*f).clone()),
            None => version_fields(self.tx, self.kind, self.id, n.version_id),
        })?;
        Ok(origins.merge(&live).0 == *input)
    }

    /// Wahl der Fassung `pick` im Konflikt um `field` (Titel, Personenfeld). `shown` ist der angezeigte Stand.
    pub(crate) fn choose(&self, field: &str, pick: &str, shown: &Fields) -> Result<Drafts<'_>> {
        let from = self.heads();
        let nodes: Vec<&VersionNode> = from.iter().rev().map(|(n, _)| *n).collect();
        let origins = self.origins(&nodes)?;
        let Some(picked) = nodes.iter().find(|n| n.uid == pick) else {
            return Err(Error::Invalid(tr!(
                "Fassung {pick} fehlt",
                "Version {pick} is missing"
            )));
        };
        let mut input = shown.clone();
        match origins.stored(picked).get(field) {
            Some(v) => input.insert(field.into(), v.clone()),
            None => input.remove(field),
        };
        let fields = BTreeSet::from([field.to_string()]);
        let value = input.get(field);
        let heads = origins.carriers(&nodes, field, |v| v != value);
        let own = |h: &VersionNode| own_fields(origins.stored(h), &input, shown, &fields);
        Ok(Drafts {
            list: distinct(heads.into_iter().map(|h| ((h, h.rev), own(h)))),
            beside: true,
        })
    }

    /// „Behalten“ eines hier bearbeiteten, dort gelöschten Blocks: Jede lebende Fassung wird für sich behalten, das
    /// heißt unverändert wiederholt von einer Version, die auch die Löschung ablöst. Angezeigt bleibt dasselbe, und
    /// was zwischen den Fassungen strittig war, steht danach zur Wahl.
    pub(crate) fn keep(&self) -> Result<Drafts<'_>> {
        let from = self.heads();
        let (live, deletes) = self.split(&from);
        let fields = |(h, _): Seen<'_>| version_fields(self.tx, self.kind, self.id, h.version_id);
        let kept: Vec<(Seen<'_>, Fields)> = live
            .into_iter()
            .map(|h| Ok((h, fields(h)?)))
            .collect::<Result<_>>()?;
        let mut list = distinct(kept);
        for d in &mut list {
            d.bases.extend(&deletes);
        }
        Ok(Drafts { list, beside: true })
    }
}
