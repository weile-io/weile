//! Was beim Zusammenführen entsteht oder zur Wahl steht, lässt sich im Editor laden (`blocks::fits`).

#[path = "property_run/editor.rs"]
mod editor;

use std::path::PathBuf;

use editor::{check_loadable, Editor};
use serde_json::{json, Value};
use weile_core::backup::Reason;
use weile_core::*;

const TZ: &str = "Europe/Berlin";
const MIN: i64 = 60_000;
const DAY: i64 = 24 * 60 * MIN;
const T0: i64 = 1_796_000_000_000;

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn block(kind: &str, props: Value, content: Value) -> Block {
    Block {
        id: "x".into(),
        kind: kind.into(),
        props,
        content: Some(content).filter(|c| !c.is_null()),
        children: vec![],
    }
}

fn text(s: &str) -> Value {
    match s {
        "" => json!([]),
        s => json!([{"type": "text", "text": s, "styles": {}}]),
    }
}

fn tagged(s: &str) -> Value {
    json!([{"type": "text", "text": s, "styles": {}}, {"type": "tag", "props": {"name": "moos"}}])
}

fn para(s: &str) -> Block {
    block("paragraph", json!({}), text(s))
}

fn table(s: &str) -> Block {
    let content = json!({"type": "tableContent", "rows": [{"cells": [text(s)]}]});
    block("table", json!({"textColor": "default"}), content)
}

fn image() -> Block {
    block("image", json!({"url": "attachment:1"}), Value::Null)
}

fn divider() -> Block {
    block("divider", json!({}), Value::Null)
}

fn code(s: &str) -> Block {
    block("codeBlock", json!({"language": "text"}), text(s))
}

/// `n` gekoppelte Geräte mit derselben Notiz aus dem Block `base`.
fn devices(n: usize, base: Block) -> (TempDir, Vec<Store>, String) {
    let dir = std::env::temp_dir().join(format!("weile-fit-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = TempDir(dir);
    let mut a = Store::open(&dir.0.join("dev-0.db")).unwrap();
    a = a.with_device("dev-0").unwrap();
    a.ensure_library_id().unwrap();
    a.add_sync_peer(&SyncPeer {
        device_id: "dev-x".into(),
        name: "x".into(),
        fingerprint: "f".repeat(64),
        address: String::new(),
        acked: Default::default(),
        last_seen: None,
        last_sync: None,
        last_error: String::new(),
        app_version: String::new(),
        schema_version: 0,
        paired_at: 1,
        last_check: None,
    })
    .unwrap();
    let id = a.create_document(T0, TZ, None).unwrap().id;
    // Mit etwas Inhalt, sonst wäre die Notiz leer und bliebe hier.
    let other = Block {
        id: "y".into(),
        ..para("bleibt")
    };
    a.save_document(&id, &[base, other], T0).unwrap();
    let mut all = vec![];
    for i in 1..n {
        let name = format!("dev-{i}");
        let info = a.backup_now(&dir.0, Reason::Manual, T0).unwrap();
        let path = dir.0.join(format!("{name}.db"));
        std::fs::rename(a.backup_dir(&dir.0).join(&info.file_name), &path).unwrap();
        all.push(Store::open(&path).unwrap().with_device(&name).unwrap());
    }
    all.insert(0, a);
    (dir, all, id)
}

fn pull(all: &mut [Store], from: usize, to: usize) {
    let known = all[to].version_vector().unwrap();
    let pkg = all[from].export_changes(&known, usize::MAX).unwrap();
    all[to].import_changes(&pkg, T0 + 10 * DAY).unwrap();
}

/// Tauscht alles aus, in der angegebenen Reihenfolge; danach sind alle gleich und alles ist ladbar.
#[track_caller]
fn exchange(all: &mut [Store], turned: bool) {
    for _ in 0..2 {
        let n = all.len();
        for i in 0..n * n {
            let i = if turned { n * n - 1 - i } else { i };
            if i / n != i % n {
                pull(all, i / n, i % n);
                check_loadable(&all[i % n]).unwrap();
            }
        }
    }
    let first = (
        all[0].sync_digest().unwrap(),
        all[0].sync_conflicts().unwrap(),
    );
    for s in &all[1..] {
        assert_eq!(
            (s.sync_digest().unwrap(), s.sync_conflicts().unwrap()),
            first
        );
    }
}

fn shown(s: &Store, id: &str) -> Block {
    let blocks = s.get_document(id).unwrap().blocks;
    blocks.into_iter().find(|b| b.id == "x").unwrap()
}

fn save(s: &mut Store, id: &str, b: Block, at: i64) {
    let mut blocks = s.get_document(id).unwrap().blocks;
    *blocks.iter_mut().find(|o| o.id == "x").unwrap() = b;
    s.save_document(id, &blocks, T0 + at * MIN).unwrap();
}

/// Was zur Wahl steht, das Gezeigte zuerst.
fn sides(s: &Store) -> Vec<Block> {
    let mut views = s.conflict_views(None).unwrap();
    assert!(views.len() < 2, "{views:?}");
    let sides = views.pop().map(|v| v.sides).unwrap_or_default();
    sides.into_iter().map(|x| x.block.unwrap()).collect()
}

/// Ein Block bekommt auf dem einen Gerät eine andere Art, auf dem anderen Inhalt, den sie nicht zulässt: Eine Fassung gilt
/// ganz, beide stehen ganz zur Wahl, und die Wahl gilt überall.
#[test]
fn content_that_does_not_fit_the_other_type_is_contested_as_a_whole() {
    let cases = [
        (para(""), table("Zelle"), para("Brot")),
        (para(""), image(), para("Brot")),
        (para(""), divider(), para("Brot")),
        (para("alt"), image(), para("Brot")),
        (
            para("wort"),
            code("wort"),
            block("paragraph", json!({}), tagged("wort")),
        ),
        (table("alt"), para("weg damit"), table("neu")),
        (
            image(),
            para(""),
            block("image", json!({"url": "attachment:2"}), Value::Null),
        ),
    ];
    for (base, typed, filled) in cases {
        for (first, turned, pick) in (0..8).map(|i| (i & 1, i & 2 > 0, i as usize / 4)) {
            let (_d, mut all, id) = devices(2, base.clone());
            save(&mut all[1], &id, typed.clone(), 2 + first);
            save(&mut all[0], &id, filled.clone(), 3 - first);
            exchange(&mut all, turned);
            let (won, lost) = if first == 1 {
                (&typed, &filled)
            } else {
                (&filled, &typed)
            };
            assert_eq!(shown(&all[0], &id), *won);
            assert_eq!(sides(&all[0]), [won.clone(), lost.clone()]);
            let c = all[pick].sync_conflicts().unwrap().remove(0);
            let uid = [&c.winner_uid, &c.other_uids[0]][pick].clone();
            all[pick].resolve_conflict(&c, &uid, T0 + 5 * MIN).unwrap();
            exchange(&mut all, turned);
            assert_eq!(shown(&all[0], &id), *[won, lost][pick]);
            assert!(sides(&all[0]).is_empty());
        }
    }
}

/// Passt der Text in beide Arten, bleibt es beim freien Zusammenführen ohne Konflikt.
#[test]
fn content_that_fits_both_types_merges_freely() {
    for (kind, props) in [
        ("heading", json!({"level": 2})),
        ("bulletListItem", json!({})),
        ("quote", json!({})),
        ("checkListItem", json!({"checked": true})),
        ("codeBlock", json!({"language": "text"})),
    ] {
        for first in [0, 1] {
            let (_d, mut all, id) = devices(2, para("alt"));
            save(
                &mut all[1],
                &id,
                block(kind, props.clone(), text("alt")),
                2 + first,
            );
            save(&mut all[0], &id, para("Brot"), 3 - first);
            exchange(&mut all, false);
            assert_eq!(
                shown(&all[0], &id),
                block(kind, props.clone(), text("Brot"))
            );
            assert!(sides(&all[0]).is_empty());
        }
    }
}

/// Eine Block-Art, die diese Fassung nicht kennt, und ein Absatz ohne Inhalt passen zu nichts. Wo nur jemand daran
/// weiterschreibt, bleibt es trotzdem beim freien Zusammenführen.
#[test]
fn an_unknown_type_still_merges_freely() {
    let future = |s: &str, props| block("ausDerZukunft", props, text(s));
    let empty = |props| block("paragraph", props, Value::Null);
    let red = json!({"color": "red"});
    let both = json!({"color": "red", "size": 2});
    let cases = [
        (
            future("alt", json!({})),
            future("alt", red.clone()),
            future("neu", json!({})),
            future("neu", red.clone()),
        ),
        (
            empty(json!({})),
            empty(red.clone()),
            empty(json!({"size": 2})),
            empty(both),
        ),
    ];
    for (base, there, here, merged) in cases {
        for stale in [false, true] {
            let (_d, mut all, id) = devices(2, base.clone());
            let mut e = Editor::open(&all[0], &id);
            save(&mut all[1], &id, there.clone(), 2);
            if stale {
                pull(&mut all, 1, 0);
                e.put(&mut all[0], here.clone(), T0 + 3 * MIN);
            } else {
                save(&mut all[0], &id, here.clone(), 3);
            }
            pull(&mut all, 1, 0);
            pull(&mut all, 0, 1);
            for s in &all {
                assert_eq!(shown(s, &id), merged);
                assert!(sides(s).is_empty());
            }
        }
    }
}

/// Drei Geräte: Tabelle, Text, Überschrift. Jede Fassung bleibt ganz wählbar.
#[test]
fn three_devices_offer_every_variant_whole() {
    let heading = block("heading", json!({"level": 1}), text(""));
    for turned in [false, true] {
        for order in [[2, 3, 4], [4, 3, 2], [3, 4, 2], [2, 4, 3]] {
            let (_d, mut all, id) = devices(3, para(""));
            let variants = [table("Zelle"), para("Brot"), heading.clone()];
            for i in 0..3 {
                save(&mut all[i], &id, variants[i].clone(), order[i]);
            }
            exchange(&mut all, turned);
            let open = sides(&all[0]);
            assert_eq!(open[0], shown(&all[0], &id));
            if order[0] == 2 {
                // Die spätere Überschrift und der spätere Text passen zusammen.
                let body = |b: &Block| (b.kind.clone(), b.content.clone());
                let heading = ("heading".to_string(), Some(text("Brot")));
                assert_eq!(open.len(), 2);
                assert_eq!(
                    [body(&open[0]), body(&open[1])],
                    [heading, body(&table("Zelle"))]
                );
            } else {
                assert_eq!(open.len(), 3);
                assert!(variants.iter().all(|v| open.contains(v)));
            }
            // Während auf einem Gerät gewählt wird, schreibt ein anderes weiter.
            let c = all[0].sync_conflicts().unwrap().remove(0);
            all[0]
                .resolve_conflict(&c, &c.other_uids[0], T0 + 6 * MIN)
                .unwrap();
            save(&mut all[1], &id, para("Brot und Butter"), 7);
            exchange(&mut all, turned);
            assert_eq!(shown(&all[2], &id), para("Brot und Butter"));
        }
    }
}

/// Weiterschreiben im Konflikt: Die Eingabe steht danach da, auch wenn der Text jetzt in die andere Art passte.
#[test]
fn typing_in_a_whole_conflict_is_shown() {
    let with_tag = block("paragraph", json!({}), tagged("wort"));
    for stale in [false, true] {
        let (_d, mut all, id) = devices(2, para("wort"));
        save(&mut all[1], &id, code("wort"), 2);
        save(&mut all[0], &id, with_tag.clone(), 3);
        let mut e = Editor::open(&all[0], &id);
        if !stale {
            exchange(&mut all, false);
            e = Editor::open(&all[0], &id);
        }
        assert_eq!(shown(&all[0], &id), with_tag);
        exchange(&mut all, false);
        let typed = para("wort ohne Tag");
        if stale {
            e.blocks[0] = typed.clone();
            e.save(&mut all[0], T0 + 5 * MIN).unwrap();
        } else {
            save(&mut all[0], &id, typed.clone(), 5);
        }
        exchange(&mut all, false);
        assert_eq!(shown(&all[1], &id), typed);
        // Die Art allein ist jetzt noch strittig, und der Text passt hinein.
        assert_eq!(
            sides(&all[1]),
            [typed, code("wort ohne Tag"), with_tag.clone()]
        );
    }
}

/// Ein offener Editor setzt ein Tag, während dort schon ein Codeblock angekommen ist: Beides steht ganz zur Wahl.
#[test]
fn an_open_editor_adds_a_tag_to_what_became_code() {
    let (_d, mut all, id) = devices(2, para("wort"));
    let mut e = Editor::open(&all[0], &id);
    save(&mut all[1], &id, code("wort"), 2);
    exchange(&mut all, false);
    assert_eq!(shown(&all[0], &id).kind, "codeBlock");
    let typed = block("paragraph", json!({}), tagged("wort"));
    let r = e.put(&mut all[0], typed.clone(), T0 + 3 * MIN);
    assert!(r.merged.is_none(), "{r:?}");
    exchange(&mut all, false);
    assert_eq!(sides(&all[1]), [typed, code("wort")]);
}

/// Art und Text kommen von verschiedenen Fassungen, um den Text wird gestritten: Eine Umwandlung löst nichts still ab.
#[test]
fn converting_a_block_mixed_from_two_variants_keeps_the_third() {
    let heading = |s: &str| block("heading", json!({"level": 1}), text(s));
    let (_d, mut all, id) = devices(3, para("alt"));
    save(&mut all[0], &id, heading("alt"), 2);
    save(&mut all[1], &id, para("eins"), 3);
    save(&mut all[2], &id, para("zwei"), 4);
    exchange(&mut all, false);
    assert_eq!(sides(&all[0]), [heading("zwei"), heading("eins")]);
    save(&mut all[0], &id, divider(), 5);
    exchange(&mut all, true);
    assert_eq!(shown(&all[1], &id), divider());
    let texts: Vec<_> = sides(&all[1]).into_iter().map(|b| b.content).collect();
    assert!(texts.contains(&Some(text("eins"))), "{texts:?}");
}

/// Zweimal rasch hintereinander umgewandelt, während zwei andere Geräte um den Text streiten und eines davon dieselbe Art
/// gewählt hat: Auch wo die Umwandlung in
/// die eigene Fassung hinein zusammengefasst würde, entsteht darin kein Trenner mit Text.
#[test]
fn converting_twice_in_a_row_leaves_no_unloadable_variant() {
    let quote = |s: &str| block("quote", json!({}), text(s));
    for typed in [divider(), image(), table("Zelle")] {
        let (_d, mut all, id) = devices(3, para("alt"));
        save(&mut all[1], &id, para("eins"), 2);
        save(&mut all[2], &id, quote("zwei"), 3);
        let at = T0 + 4 * MIN;
        let put = |s: &mut Store, b: Block, sec: i64| {
            let mut blocks = s.get_document(&id).unwrap().blocks;
            blocks[0] = b;
            s.save_document(&id, &blocks, at + sec * 1000).unwrap();
        };
        put(&mut all[0], quote("alt"), 0);
        pull(&mut all, 1, 0);
        pull(&mut all, 2, 0);
        put(&mut all[0], typed.clone(), 5);
        check_loadable(&all[0]).unwrap();
        assert_eq!(shown(&all[0], &id), typed);
        exchange(&mut all, false);
        assert_eq!(shown(&all[1], &id), typed);
        let texts: Vec<_> = sides(&all[1]).into_iter().map(|b| b.content).collect();
        assert!(texts.contains(&Some(text("eins"))), "{texts:?}");
    }
}

/// Eine Bibliothek mit dem Ergebnis der vorigen Regel führt beim Öffnen einmal neu zusammen.
#[test]
fn a_library_merged_by_the_previous_rule_is_merged_again() {
    let (d, mut all, id) = devices(2, para(""));
    save(&mut all[1], &id, table("Zelle"), 2);
    save(&mut all[0], &id, para("Brot"), 3);
    exchange(&mut all, false);
    drop(all.pop());
    let path = d.0.join("dev-1.db");
    let c = rusqlite::Connection::open(&path).unwrap();
    c.execute("UPDATE blocks SET type = 'table' WHERE block_id = 'x'", [])
        .unwrap();
    c.execute(
        "UPDATE settings SET value = '1' WHERE key = 'merge_rule'",
        [],
    )
    .unwrap();
    drop(c);
    let s = Store::open(&path).unwrap();
    assert_eq!(shown(&s, &id), para("Brot"));
    assert_eq!(s.sync_digest().unwrap(), all[0].sync_digest().unwrap());
    check_loadable(&s).unwrap();
}
