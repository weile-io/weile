//! Feldweises Drei-Wege-Zusammenführen der Köpfe eines Objekts.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// Ein Kopf mit seinen Feldern; `key` ist der `order_key` der Version.
pub(crate) struct Side<'a> {
    pub uid: &'a str,
    pub key: (i64, &'a str, &'a str),
    pub fields: &'a BTreeMap<String, Value>,
}

/// Ein Feld, das mehrere Köpfe verschieden geändert haben.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldConflict {
    pub field: String,
    /// `uid` des Kopfes, dessen Wert gilt.
    pub winner: String,
    /// `uid`s der übrigen Köpfe mit abweichender Änderung, sortiert.
    pub others: Vec<String>,
}

/// Führt die Köpfe feldweise zusammen. Je Schlüssel: Basiswert `b` (fehlt = `None`); geändert
/// haben die Köpfe, deren Wert ≠ `b` ist (ohne Basis alle). Keiner → `b`; alle Änderungen gleich
/// → dieser Wert; sonst gewinnt der geänderte Kopf mit größtem `key` und es gibt einen Konflikt.
pub(crate) fn merge_fields(
    base: Option<&BTreeMap<String, Value>>,
    heads: &[Side],
) -> (BTreeMap<String, Value>, Vec<FieldConflict>) {
    let mut keys: BTreeSet<&String> = BTreeSet::new();
    if let Some(b) = base {
        keys.extend(b.keys());
    }
    for h in heads {
        keys.extend(h.fields.keys());
    }
    let mut merged = BTreeMap::new();
    let mut conflicts = Vec::new();
    for k in keys {
        let b = base.and_then(|m| m.get(k));
        let changed: Vec<&Side> = heads
            .iter()
            .filter(|h| base.is_none() || h.fields.get(k) != b)
            .collect();
        let value = match changed.as_slice() {
            [] => b,
            [first, rest @ ..] => {
                let first_val = first.fields.get(k);
                if rest.iter().all(|h| h.fields.get(k) == first_val) {
                    first_val
                } else {
                    let winner = changed
                        .iter()
                        .max_by(|a, c| a.key.cmp(&c.key))
                        .expect("nicht leer");
                    let win_val = winner.fields.get(k);
                    let mut others: Vec<String> = changed
                        .iter()
                        .filter(|h| h.uid != winner.uid && h.fields.get(k) != win_val)
                        .map(|h| h.uid.to_string())
                        .collect();
                    others.sort();
                    conflicts.push(FieldConflict {
                        field: k.clone(),
                        winner: winner.uid.to_string(),
                        others,
                    });
                    win_val
                }
            }
        };
        if let Some(v) = value {
            merged.insert(k.clone(), v.clone());
        }
    }
    (merged, conflicts)
}

/// Felder einer Version, die nur den Gewinner `winner` ablöst: Geänderte Felder (`input` ≠ `shown`,
/// dem angezeigten Stand davor) kommen aus der Eingabe, die übrigen aus der gespeicherten Fassung des
/// Gewinners. Stünde dort der angezeigte Wert einer anderen Fassung, gälte er als hier geändert und
/// überstimmte still deren nächste Änderung.
///
/// Weicht der Gewinner in einem nicht geänderten Feld selbst vom angezeigten Stand ab, weil dort eine
/// andere Fassung gewann (Felder ohne Konfliktzeile, etwa der Zeitpunkt), zählt der Wert der
/// gemeinsamen Basis `base`: Mit dem des Gewinners gewänne die neue, spätere Version das Feld.
pub(crate) fn own_fields(
    input: &BTreeMap<String, Value>,
    shown: &BTreeMap<String, Value>,
    winner: &BTreeMap<String, Value>,
    base: Option<&BTreeMap<String, Value>>,
) -> BTreeMap<String, Value> {
    let keys: BTreeSet<&String> = [input, shown, winner]
        .into_iter()
        .chain(base)
        .flat_map(|m| m.keys())
        .collect();
    keys.into_iter()
        .filter_map(|k| {
            let value = match base {
                _ if input.get(k) != shown.get(k) => input.get(k),
                Some(b) if winner.get(k) != shown.get(k) => b.get(k),
                _ => winner.get(k),
            };
            value.map(|v| (k.clone(), v.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> BTreeMap<String, Value> {
        v.as_object().unwrap().clone().into_iter().collect()
    }

    fn side<'a>(uid: &'a str, hlc: i64, f: &'a BTreeMap<String, Value>) -> Side<'a> {
        Side {
            uid,
            key: (hlc, "d", uid),
            fields: f,
        }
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
        let base = map(json!({"text":"p","tick":false,"at":1,"gone":1}));
        assert_eq!(
            own_fields(&input, &shown, &winner, Some(&base)),
            map(json!({"text":"w!","tick":false,"at":1}))
        );
        assert_eq!(
            own_fields(&input, &shown, &winner, None),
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
