//! Was eine Eingabe oder eine Wahl schreibt, wenn ein Objekt mehrere Köpfe hat.
//!
//! Jede neue Version löst nur ab, worum es geht:
//! - **Bearbeitung:** Ohne offenen Konflikt nennt eine Version alle Köpfe. Sonst löst jedes geänderte Feld
//!   die Köpfe ab, die den **angezeigten** Wert tragen; je solchem Kopf entsteht eine Version, die allein ihn
//!   nennt und außer den Änderungen nur enthält, was er schon enthielt. So bleibt jede andere Fassung
//!   wählbar, und nach dem Zusammenführen steht genau die Eingabe da: Ihre Ansprüche sind die spätesten.
//! - **Wahl bei Titel und Personenfeld:** je Kopf mit offenem anderem Wert eine Version, nur mit diesem Feld.
//! - **„Behalten“ neben mehreren strittigen Fassungen:** nur die Löschung wird abgelöst.
//!
//! Mehrere Versionen einer Aktion können getrennt ankommen: Jede ist für sich gültig, bis zur letzten
//! bleibt höchstens ein Konflikt stehen.

use std::collections::BTreeSet;

use rusqlite::{params, Transaction};

use super::dag::{bases_json, heads, load_nodes, VersionNode};
use super::fields::{
    changed_fields, is_marked, own_fields, FieldConflict, Fields, Origins, Zone, DELETED_AT,
};
use super::log::ChangeKind;
use super::materialize::version_fields;
use crate::{tr, Error, Result};

/// Ausgangspunkt einer Eingabe: eine Version und die Revision, die dabei bekannt war.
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

/// Eine Eingabe mit dem angezeigten Stand davor.
pub(crate) struct Change {
    pub input: Fields,
    pub shown: Fields,
}

/// Versionsgraph eines Objekts zum Schreiben.
pub(crate) struct Object<'t> {
    tx: &'t Transaction<'t>,
    kind: ChangeKind,
    id: &'t str,
    nodes: Vec<VersionNode>,
    /// `version_id`s der Löschungen (nur Blöcke).
    deleted: BTreeSet<i64>,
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

    fn origins<'a>(&'a self, starts: &[&'a VersionNode]) -> Result<Origins<'a>> {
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
        if conflicts.is_empty() {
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
        let mut groups: Vec<(&VersionNode, BTreeSet<String>)> = Vec::new();
        for key in first.into_iter().chain(rest) {
            let targets = if key == DELETED_AT {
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
                match groups.iter_mut().find(|(g, _)| g.uid == h.uid) {
                    Some((_, fields)) => fields.insert(key.clone()),
                    None => {
                        groups.push((h, BTreeSet::from([key.clone()])));
                        true
                    }
                };
            }
        }
        // Der Gewinner zuletzt: Seine Fassung kommt der Anzeige am nächsten (Historie).
        groups.sort_by_key(|(h, _)| {
            (
                conflicts.iter().rposition(|c| c.winner == h.uid),
                h.order_key(),
            )
        });
        let mut list = Vec::new();
        for (h, fields) in groups {
            let own = own_fields(origins.stored(h), &input, &shown, &fields);
            list.push(Draft {
                bases: live
                    .iter()
                    .filter(|(n, _)| n.uid == h.uid)
                    .copied()
                    .collect(),
                join: joins(h)? && origins.extendable(h, &fields, own.clone()),
                fields: Some(own),
            });
        }
        Ok(Drafts { list, beside: true })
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
        let list = origins
            .carriers(&nodes, field, |v| v != value)
            .into_iter()
            .map(|h| Draft {
                bases: vec![(h, h.rev)],
                fields: Some(own_fields(origins.stored(h), &input, shown, &fields)),
                join: false,
            })
            .collect();
        Ok(Drafts { list, beside: true })
    }

    /// „Behalten“ eines hier bearbeiteten, dort gelöschten Blocks mit mehreren strittigen Fassungen: Jede wird
    /// für sich behalten, das heißt von einer Version bestätigt, die auch die Löschung ablöst (nur eine zu
    /// bestätigen, überstimmte die übrigen, wenn das löschende Gerät sie kannte). Danach steht ihr Konflikt zur Wahl.
    /// `None`: Es gibt nur eine Fassung oder keinen Streit.
    pub(crate) fn keep(&self) -> Result<Option<Drafts<'_>>> {
        let from = self.heads();
        let (mut live, deletes) = self.split(&from);
        if live.len() < 2 {
            return Ok(None);
        }
        let starts: Vec<&VersionNode> = from.iter().map(|(n, _)| *n).collect();
        let nodes: Vec<&VersionNode> = live.iter().map(|(n, _)| *n).collect();
        let origins = self.origins(&starts)?;
        let conflicts = self.conflicts(&origins, &nodes);
        if conflicts.is_empty() {
            return Ok(None);
        }
        let shown = origins.merge(&nodes).0;
        let gone: Vec<&VersionNode> = deletes.iter().map(|(n, _)| *n).collect();
        // Der Gewinner zuletzt, damit er es bleibt.
        live.sort_by_key(|(h, _)| {
            (
                conflicts.iter().rposition(|c| c.winner == h.uid),
                h.order_key(),
            )
        });
        let list = live
            .into_iter()
            .map(|(h, rev)| Draft {
                bases: [(h, rev)].into_iter().chain(deletes.clone()).collect(),
                fields: Some(origins.kept(&nodes, h, &gone, &shown)),
                join: false,
            })
            .collect();
        Ok(Some(Drafts { list, beside: true }))
    }
}
