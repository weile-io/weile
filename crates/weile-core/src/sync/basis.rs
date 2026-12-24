//! Speichern mit Ausgangsstand: Was weiß der Editor, und welche Versionen löst seine Eingabe ab?
//!
//! Der Aufrufer reicht je Objekt eine **Marke** zurück: die Köpfe, die er gesehen hat. Sind das die jetzigen, wird
//! gespeichert wie ohne Marke. Sonst zählt je Feld, das er geändert hat (gegenüber dem, was er zeigte):
//! - Es steht schon so da: nichts zu tun.
//! - Es steht noch da, was er zeigte: eine gewöhnliche Bearbeitung der jetzigen Köpfe (`edit`), nur mit diesem Feld.
//!   Außer, eine Version, die die Marke nicht kennt, hat genau das eingegeben (dort geändert und zurückgenommen): Dann
//!   ist es strittig. Nicht bei Dokumenten und ohne Gegenstelle nicht bei eigenen Versionen (`taken_back`).
//! - Sonst ist es **strittig**: Die Version nennt nur, was die Marke nennt, und ist damit nebenläufig zu allem
//!   Unbekannten. Das Zusammenführen macht daraus einen Konflikt, in dem die Eingabe als späteste gilt.
//!
//! Ist ein Feld strittig, stehen in dieser Version auch die geänderten, die schon so dastehen: Sonst hinge seine Eingabe
//! dort allein an einer fremden Fassung und ginge mit ihr.
//!
//! Passt der Inhalt mit den Änderungen nicht zur jetzigen Art des Blocks (hier ein Tag gesetzt, dort ist er inzwischen ein
//! Codeblock), ist alles strittig, was er änderte.
//!
//! Alles andere, was er mitschickt, ist veraltet und wird nie geschrieben, außer ohne es ließe sich der Block nicht laden.
//!
//! Stünde die Eingabe nach dem Zusammenführen nicht da, ersetzt eine Version ohne Basen diese Versionen (`plan` mit
//! `anew`). Abgewiesen wird deshalb keine Eingabe.
//!
//! Fehlt hier eine Version, die die Marke nennt, nennt die neue Version sie trotzdem und enthält den jetzigen Stand mit
//! der Eingabe. Solange die Basis fehlt, gilt sie in jedem Feld als neu; danach nur noch, wo sie von ihr abweicht.
//! Übernommenes von anderen Geräten steht dann auch in ihr: Ändert ein anderes Gerät es gleichzeitig weiter, wird das
//! ein Konflikt mehr. Verloren geht nichts.

use std::collections::BTreeSet;

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};

use super::dag::{bases_json, by_uid, collect_strict, VersionNode};
use super::edit::{assign, per_head, without_bases, Change, Draft, Drafts, Groups, Object, Seen};
use super::fields::{changed_fields, fits_as, Fields, DELETED_AT};
use super::log::ChangeKind;
use super::materialize::version_fields;
use crate::model::Heads;
use crate::{tr, Error, Result};

/// Eine geschriebene Version: `uid` und Revision.
pub(crate) type Written = (String, i64);

/// Eine Version, die der Editor kennt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Known(
    String,
    i64,
    /// Eine eigene Fassung, in der auch steht, was der Editor nicht gesehen hat. Sie zählt nur für Felder, in denen
    /// sie seinen Wert trägt; gelöscht wird sie nicht.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    bool,
);

/// Was der Editor von einem Objekt kennt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Mark(Vec<Known>);

impl Mark {
    /// Marke eines Stands mit diesen Köpfen.
    pub(crate) fn of(heads: &[&VersionNode]) -> Mark {
        let known = |n: &&VersionNode| Known(n.uid.clone(), n.rev, false);
        Mark(heads.iter().map(known).collect())
    }

    /// Marke eines Editors, der nur diese Version kennt.
    pub(crate) fn written((uid, rev): &Written) -> Mark {
        Mark(vec![Known(uid.clone(), *rev, false)])
    }

    pub(crate) fn parse(json: &str) -> Result<Mark> {
        serde_json::from_str(json).map(Mark).map_err(|e| {
            Error::Invalid(tr!(
                "Ungültige Angabe zum Ausgangsstand: {}",
                "Invalid base state: {}",
                e
            ))
        })
    }

    pub(crate) fn to_heads(&self) -> Heads {
        serde_json::to_string(&self.0).expect("Marke serialisieren")
    }

    /// Sind genau diese Köpfe bekannt, mit ihrer jetzigen Revision?
    pub(crate) fn is(&self, heads: &[&VersionNode]) -> bool {
        self.0.len() == heads.len() && heads.iter().all(|h| self.covers(h, h.rev))
    }

    /// Ganz gesehen, mindestens in Revision `rev`?
    fn covers(&self, n: &VersionNode, rev: i64) -> bool {
        self.0.iter().any(|k| k.0 == n.uid && k.1 >= rev && !k.2)
    }

    /// Kennt der Editor den jetzigen Stand dieser Version? Nur dann darf er in sie zusammenfassen.
    fn is_current(&self, n: &VersionNode) -> bool {
        self.0.iter().any(|k| k.0 == n.uid && k.1 >= n.rev)
    }

    /// Ganz gesehene Versionen als `bases`.
    pub(crate) fn seen_json(&self) -> String {
        let seen = self.0.iter().filter(|k| !k.2);
        let pairs: Vec<(&str, i64)> = seen.map(|k| (k.0.as_str(), k.1)).collect();
        bases_json(&pairs)
    }

    /// Versionen aus `nodes`, die in dem Stand mit dieser Marke schon enthalten waren.
    pub(crate) fn contained_in(&self, nodes: &[VersionNode]) -> BTreeSet<String> {
        let by_uid = by_uid(nodes);
        let seen = self.0.iter().filter(|k| !k.2);
        let seen = seen.filter_map(|k| by_uid.get(k.0.as_str()).copied());
        let seen: Vec<&VersionNode> = seen.collect();
        let mut out: BTreeSet<String> = collect_strict(&by_uid, &seen)
            .into_iter()
            .map(String::from)
            .collect();
        // Seither fortgeschrieben: Das Neue daran kennt er nicht.
        out.extend(
            seen.iter()
                .filter(|n| self.is_current(n))
                .map(|n| n.uid.clone()),
        );
        out
    }

    /// Nennt sie ganz gesehene Versionen?
    pub(crate) fn has_seen(&self) -> bool {
        self.0.iter().any(|k| !k.2)
    }
}

/// Ein Objekt mit der Marke des Aufrufers.
pub(crate) struct Basis<'t> {
    pub object: Object<'t>,
    mark: Mark,
    /// Platzhalter für Versionen, die die Marke nennt und die hier fehlen.
    missing: Vec<VersionNode>,
}

/// Was eine Eingabe schreibt.
pub(crate) struct Plan<'a> {
    pub drafts: Drafts<'a>,
    /// Inhalt der Versionen ohne eigene Felder: der jetzige Stand mit den unstrittigen Änderungen.
    pub fields: Fields,
}

impl<'t> Basis<'t> {
    /// `heads`: die Marke; `None`: Der Aufrufer kannte das Objekt nicht.
    pub(crate) fn load(
        tx: &'t Transaction,
        kind: ChangeKind,
        id: &'t str,
        block: Option<&str>,
        heads: Option<&str>,
    ) -> Result<Basis<'t>> {
        let mark = heads.map(Mark::parse).transpose()?.unwrap_or_default();
        let object = Object::load(tx, kind, id, block)?;
        let here = |k: &&Known| object.nodes.iter().any(|n| n.uid == k.0);
        let missing = mark.0.iter().filter(|k| !k.2 && !here(k));
        let missing = missing.map(|k| VersionNode {
            version_id: 0,
            uid: k.0.clone(),
            rev: k.1,
            hlc: 0,
            origin: String::new(),
            bases: vec![],
        });
        Ok(Basis {
            missing: missing.collect(),
            object,
            mark,
        })
    }

    /// Ist der Stand noch der, den der Editor kennt?
    pub(crate) fn is_current(&self) -> bool {
        let heads = self.object.heads();
        self.mark
            .is(&heads.iter().map(|(n, _)| *n).collect::<Vec<_>>())
    }

    /// Lag das Objekt schon mit dem jetzigen Zeitpunkt `deleted_at` im Papierkorb, als der Editor es sah?
    pub(crate) fn knew_trash(&self, deleted_at: i64) -> Result<bool> {
        for n in self.object.nodes.iter() {
            if self.mark.0.iter().any(|k| k.0 == n.uid)
                && self.fields(n)?.get(DELETED_AT) == Some(&deleted_at.into())
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn fields(&self, n: &VersionNode) -> Result<Fields> {
        version_fields(
            self.object.tx,
            self.object.kind,
            self.object.id,
            n.version_id,
        )
    }

    /// Plant die Eingabe `input` eines Editors, der `before` zeigte (leer: hier neu eingegeben); `now` ist der
    /// jetzige Stand, `None`: gelöscht. `None`: Es gibt nichts zu schreiben. `joins` wie bei
    /// `Object::edit`; `alone`: die Kennung dieses Geräts, falls es keine Gegenstelle hat. Danach muss neu
    /// zusammengeführt werden.
    ///
    /// `anew`: Der erste Versuch zeigte die Eingabe nicht, etwa weil eine Fassung der Marke inzwischen selbst so lautet,
    /// aber eine dritte gilt. Dann gibt eine Version ohne Basen den jetzigen Stand mit allen Änderungen neu ein: Sie
    /// gilt in jedem Feld als späteste und löst nichts ab. Die Versionen des ersten Versuchs entfallen: Sie trügen
    /// dieselbe Eingabe ein zweites Mal in den Konflikt.
    pub(crate) fn plan(
        &self,
        now: Option<&Fields>,
        before: &Fields,
        input: &Fields,
        joins: &dyn Fn(&VersionNode) -> Result<bool>,
        alone: Option<&str>,
        anew: bool,
    ) -> Result<Option<Plan<'_>>> {
        let none = Fields::new();
        let shown = now.unwrap_or(&none);
        let mut changed = changed_fields(input, before);
        if anew {
            let mut fields = now.unwrap_or(input).clone();
            take(&mut fields, input, &changed);
            if !fits_as(&fields, now.into_iter().chain([input])) {
                fields = input.clone();
            }
            let list = without_bases(fields.clone());
            let drafts = Drafts { list, beside: true };
            return Ok(Some(Plan { drafts, fields }));
        }
        let there: Vec<String> = changed
            .extract_if(.., |k| now.is_some() && shown.get(k) == input.get(k))
            .collect();
        if changed.is_empty() {
            return Ok(None);
        }
        let (mut plain, mut contested): (BTreeSet<String>, BTreeSet<String>) = changed
            .into_iter()
            .partition(|k| now.is_some() && shown.get(k) == before.get(k));
        for k in self.taken_back(&plain, alone)? {
            plain.remove(&k);
            contested.insert(k);
        }
        let mut mixed = shown.clone();
        take(&mut mixed, input, &plain);
        if !fits_as(&mixed, [shown, input]) {
            contested.append(&mut plain);
        }
        if !contested.is_empty() {
            contested.extend(there);
        }
        // Beides zugleich: Fasste die eine Version in einen Kopf zusammen, den die andere nennt, bliebe dessen
        // alter Wert offen.
        let single = plain.is_empty() || contested.is_empty();
        let joins = |h: &VersionNode| Ok(single && self.mark.is_current(h) && joins(h)?);
        let mut fields = shown.clone();
        take(&mut fields, input, &plain);
        let mut list = Vec::new();
        if !plain.is_empty() {
            let change = || {
                Ok(Change {
                    input: fields.clone(),
                    shown: shown.clone(),
                })
            };
            let heads = self.object.heads();
            list = self
                .object
                .edit(&heads, Some(&change), &joins, alone.is_none())?
                .list;
        }
        if !contested.is_empty() {
            match self.beside(now, &fields, before, input, &contested, &joins)? {
                Some(beside) => list.extend(beside),
                None => return self.plan(now, before, input, &joins, alone, true),
            }
        }
        Ok(Some(Plan {
            drafts: Drafts { list, beside: true },
            fields,
        }))
    }

    /// Felder aus `plain`, deren jetziger Wert von einer Version stammt, die der Editor nicht kennt: Sie lauten nur wieder
    /// wie das, was er zeigte. Eine spätere Revision einer gezeigten Version kennt er nicht, ihre Vorfahren schon.
    ///
    /// Ohne Gegenstelle (`alone`) nicht bei Versionen dieses Geräts: Die schrieb dieselbe Person in einem anderen Fenster.
    /// Was von einem früher gekoppelten Gerät stammt, zählt weiter.
    /// Nicht bei Dokumenten: Strittige Titel brauchen öfter eine Version ohne Basen, und die gäbe den Zeitpunkt neu ein.
    fn taken_back(&self, plain: &BTreeSet<String>, alone: Option<&str>) -> Result<Vec<String>> {
        if plain.is_empty() || self.object.kind == ChangeKind::Document {
            return Ok(vec![]);
        }
        let heads = self.object.heads();
        let live = heads.iter().map(|(n, _)| *n);
        let live: Vec<&VersionNode> = live
            .filter(|n| !self.object.deleted.contains(&n.version_id))
            .collect();
        let (seen, own) = self.known();
        let mut starts = live.clone();
        for (n, _) in seen.iter().chain(&own) {
            if !starts.iter().any(|s| s.uid == n.uid) {
                starts.push(n);
            }
        }
        let origins = self.object.origins(&starts)?;
        let by_others = |k: &&String| origins.entered_by_others(&live, &seen, &own, alone, k);
        Ok(plain.iter().filter(by_others).cloned().collect())
    }

    /// Eine Version, die das Feld `key` der gezeigten, inzwischen fortgeschriebenen Fassung auf den Wert `before`
    /// zurückstellt. Eine Eingabe darauf ist auch dann neu, wenn die Fassung inzwischen selbst so lautet. Anders als
    /// eine Version ohne Basen (`plan` mit `anew`) gibt sie die übrigen Felder nicht neu ein: Für die Metadaten eines
    /// Dokuments nötig, denn ein anderer Zeitpunkt unterläge sonst, ohne dass eine Konfliktzeile es sagt.
    pub(crate) fn step_back(&self, key: &str, before: &Fields) -> Result<Option<Plan<'_>>> {
        // Wie in `beside`: Was unverändert anders lautet, löst er nicht ab.
        let (seen, _) = self.known();
        let shown = seen.into_iter().filter(|(n, r)| *r < n.rev);
        let Some(base) = shown.max_by_key(|(n, _)| n.order_key()) else {
            return Ok(None);
        };
        let mut fields = self.fields(base.0)?;
        take(&mut fields, before, &BTreeSet::from([key.into()]));
        let list = vec![Draft {
            bases: vec![base],
            fields: Some(fields.clone()),
            join: false,
        }];
        let drafts = Drafts { list, beside: true };
        Ok(Some(Plan { drafts, fields }))
    }

    /// Versionen für strittige Felder. Sie nennen nur, was die Marke nennt, mit deren Revision: Was inzwischen dazukam,
    /// auch als spätere Revision derselben Version, bleibt daneben stehen. `None`: Keine davon zeigte, was er änderte, oder
    /// der Inhalt passte darin nicht zur Art.
    fn beside(
        &self,
        now: Option<&Fields>,
        merged: &Fields,
        before: &Fields,
        input: &Fields,
        contested: &BTreeSet<String>,
        joins: &dyn Fn(&VersionNode) -> Result<bool>,
    ) -> Result<Option<Vec<Draft<'_>>>> {
        let (seen, partly) = self.known();
        let (deletes, live): (Vec<Seen>, Vec<Seen>) = seen
            .iter()
            .partition(|(n, _)| self.object.deleted.contains(&n.version_id));
        if before.is_empty() || live.is_empty() || !self.missing.is_empty() {
            // Neu eingegeben, oder was die Marke zeigte, ist hier nicht (ganz) nachzulesen.
            let whole = before.is_empty() || now.is_none();
            let mut fields = if whole { input } else { merged }.clone();
            take(&mut fields, input, contested);
            if !fits_as(&fields, [merged, input]) {
                fields = input.clone();
            }
            let bases = if live.is_empty() { deletes } else { live };
            return Ok(Some(vec![Draft {
                bases: bases.into_iter().chain(self.stand_ins()).collect(),
                fields: Some(fields),
                join: false,
            }]));
        }
        let all: Vec<Seen> = live.iter().chain(&partly).copied().collect();
        let nodes: Vec<&VersionNode> = all.iter().map(|(n, _)| *n).collect();
        let mut origins = self.object.origins(&nodes)?;
        let mut groups: Groups = Vec::new();
        let whole = origins.is_whole(&nodes);
        for key in contested {
            let old = before.get(key);
            let mut order = nodes.clone();
            order.sort_by_key(|n| {
                let taken = groups.iter().any(|(g, _)| g.uid == n.uid);
                std::cmp::Reverse((taken, n.order_key()))
            });
            let mut targets = if whole {
                origins.whole_carriers(&order, before)
            } else {
                origins.carriers(&order, key, |v| v == old)
            };
            if targets.is_empty() {
                // Die gezeigte Fassung ist fortgeschrieben. Eine genügt, denn die spätere Revision bleibt daneben
                // stehen; trüge sie schon die Eingabe, wäre es keine neue. Was unverändert anders lautet, sah der Editor
                // als andere Fassung des Konflikts: Das löst er nicht ab.
                let value = |n: &VersionNode| origins.stored(n).get(key);
                let shown = live.iter().filter(|(n, r)| value(n) == old || *r < n.rev);
                let likely = shown.max_by_key(|(n, _)| {
                    let v = value(n);
                    (v == old, v != input.get(key), n.order_key())
                });
                let Some((n, _)) = likely else {
                    return Ok(None);
                };
                targets.push(*n);
            }
            for n in targets {
                assign(&mut groups, n, key);
            }
        }
        if now.is_none() {
            // Drüben gelöscht: Mit der Bearbeitung kommen auch die übrigen Fassungen zurück, die hier zu sehen waren.
            for (n, _) in &live {
                if !groups.iter().any(|(g, _)| g.uid == n.uid) {
                    groups.insert(0, (*n, BTreeSet::new()));
                }
            }
        }
        // Zusammengefasst wird nur in einen Kopf: Auf einer abgelösten Version baut schon jemand auf.
        let heads = self.object.heads();
        let joins = |h: &VersionNode| Ok(heads.iter().any(|(n, _)| n.uid == h.uid) && joins(h)?);
        per_head(&mut origins, &groups, &all, input, merged, &joins)
    }

    /// Hier vorhandene Versionen der Marke mit der bekannten Revision: ganz gesehene und eigene, die auch Ungesehenes
    /// enthalten.
    fn known(&self) -> (Vec<Seen<'_>>, Vec<Seen<'_>>) {
        let (mut seen, mut partly) = (Vec::new(), Vec::new());
        for k in &self.mark.0 {
            if let Some(n) = self.object.nodes.iter().find(|n| n.uid == k.0) {
                if k.2 { &mut partly } else { &mut seen }.push((n, k.1));
            }
        }
        (seen, partly)
    }

    fn stand_ins(&self) -> impl Iterator<Item = Seen<'_>> {
        self.missing.iter().map(|n| (n, n.rev))
    }

    /// Marke für einen Editor, der bei seinem Inhalt bleibt, nachdem `drafts` als `written` gespeichert sind: Die
    /// neuen Versionen treten an die Stelle der abgelösten. Beruht eine auf etwas Ungesehenem, bleibt daneben stehen,
    /// was er davor kannte.
    pub(crate) fn after(&self, drafts: &Drafts, written: &[Written]) -> Mark {
        let mut replaced: BTreeSet<&str> = BTreeSet::new();
        let mut new = Vec::new();
        for (d, (uid, rev)) in drafts.list.iter().zip(written) {
            // Eine ungesehene Löschung enthält nichts, was verloren gehen könnte.
            let unseen = |(n, r): &Seen| {
                !self.mark.covers(n, *r) && !self.object.deleted.contains(&n.version_id)
            };
            // Ohne Basen steht der jetzige Stand darin, es sei denn, der Block ist ganz neu.
            let anew = d.bases.is_empty() && !self.mark.0.is_empty();
            let partly = anew || d.bases.iter().any(unseen);
            let old = self.mark.0.iter().filter(|k| !partly || k.2);
            replaced.extend(
                old.filter(|k| d.bases.iter().any(|(n, _)| n.uid == k.0))
                    .map(|k| k.0.as_str()),
            );
            new.push(Known(uid.clone(), *rev, partly));
        }
        let kept = self.mark.0.iter();
        let kept = kept.filter(|k| !replaced.contains(k.0.as_str())).cloned();
        Mark(kept.chain(new).collect())
    }
}

/// Setzt in `fields` die Felder `keys` auf den Wert aus `input`.
fn take(fields: &mut Fields, input: &Fields, keys: &BTreeSet<String>) {
    for k in keys {
        match input.get(k) {
            Some(v) => fields.insert(k.clone(), v.clone()),
            None => fields.remove(k),
        };
    }
}

/// Steht jedes Feld, in dem `input` von `before` abweicht, so auch in `shown`?
pub(crate) fn is_shown(shown: Option<&Fields>, before: &Fields, input: &Fields) -> bool {
    let holds = |k: &String| shown.is_some_and(|s| s.get(k) == input.get(k));
    changed_fields(input, before).iter().all(holds)
}

/// Auch die Fassung mit `anew` zeigte die Eingabe nicht. Das wäre ein Fehler in den Regeln: Das Speichern scheitert,
/// der Editor behält seinen Inhalt.
pub(crate) fn not_shown(id: &str) -> Error {
    debug_assert!(false, "Eingabe in {id} wird nicht angezeigt");
    Error::Invalid(tr!(
        "Die Eingabe in {id} ließ sich nicht speichern; bitte neu laden",
        "The change to {id} could not be saved; please reload"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_read_like_bases() {
        let json = r#"[["a",1],["b",2]]"#;
        assert_eq!(Mark::parse(json).unwrap().to_heads(), json);
        let partly = r#"[["a",1],["b",2,true]]"#;
        let mark = Mark::parse(partly).unwrap();
        assert_eq!(mark.to_heads(), partly);
        assert_eq!(mark.seen_json(), r#"[["a",1]]"#);
        for bad in ["", "kaputt", "{}", r#"[["a"]]"#] {
            assert!(matches!(Mark::parse(bad), Err(Error::Invalid(_))), "{bad}");
        }
    }
}
