//! Änderungsprotokoll: Jede geschriebene Version steht mit Gerät und fortlaufender `seq` in
//! `sync_changes`. Wird eine Version neu revidiert (Zusammenfassen), rutscht ihr Eintrag ans Ende.

use rusqlite::{params, Transaction};

use crate::Result;

/// Art der Version im Protokoll.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChangeKind {
    Block,
    Structure,
    Document,
    Person,
}

impl ChangeKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Block => "block",
            ChangeKind::Structure => "structure",
            ChangeKind::Document => "document",
            ChangeKind::Person => "person",
        }
    }

    // Bisher nur von den Tests genutzt; die Sync-Etappen danach brauchen sie.
    #[allow(dead_code)]
    pub(crate) fn table(self) -> &'static str {
        match self {
            ChangeKind::Block => "block_versions",
            ChangeKind::Structure => "structure_versions",
            ChangeKind::Document => "document_versions",
            ChangeKind::Person => "person_versions",
        }
    }
}

/// Trägt die Version ins Protokoll ein. Ein vorhandener Eintrag derselben `uid` wird ersetzt
/// (höhere `seq`), `seq` steigt pro Gerät streng.
pub(crate) fn log_change(
    tx: &Transaction,
    device: &str,
    kind: ChangeKind,
    uid: &str,
    rev: i64,
    hlc: i64,
) -> Result<()> {
    // Nächste `seq` vor dem Löschen berechnen und am Merkwert des Geräts ausrichten, damit sie
    // auch dann steigt, wenn der ersetzte Eintrag der höchste war oder Einträge entfernt wurden.
    let next: i64 = tx.query_row(
        "SELECT MAX(COALESCE((SELECT last_seq FROM sync_seq WHERE origin_device = ?1), 0), \
                    COALESCE((SELECT MAX(seq) FROM sync_changes WHERE origin_device = ?1), 0)) + 1",
        params![device],
        |r| r.get(0),
    )?;
    tx.execute("DELETE FROM sync_changes WHERE uid = ?1", params![uid])?;
    tx.execute(
        "INSERT INTO sync_changes (origin_device, seq, kind, uid, rev, hlc) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![device, next, kind.as_str(), uid, rev, hlc],
    )?;
    tx.execute(
        "INSERT INTO sync_seq (origin_device, last_seq) VALUES (?1, ?2) \
         ON CONFLICT(origin_device) DO UPDATE SET last_seq = excluded.last_seq",
        params![device, next],
    )?;
    Ok(())
}

/// `bases` einer neuen Version: [uid, rev] der bisher letzten Version des Objekts, sonst `[]`.
pub(crate) fn bases_json(prev: Option<(&str, i64)>) -> String {
    match prev {
        Some((uid, rev)) => serde_json::json!([[uid, rev]]).to_string(),
        None => "[]".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, PersonData, Store};
    use serde_json::json;

    const TZ: &str = "Europe/Berlin";
    const T0: i64 = 1_796_000_000_000;
    const ALL: [ChangeKind; 4] = [
        ChangeKind::Block,
        ChangeKind::Structure,
        ChangeKind::Document,
        ChangeKind::Person,
    ];

    fn para(id: &str, t: &str) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(json!([{"type": "text", "text": t, "styles": {}}])),
            children: vec![],
        }
    }

    fn store(dev: &str) -> Store {
        Store::open_in_memory().unwrap().with_device(dev).unwrap()
    }

    struct Dir(std::path::PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// (uid, device, hlc, rev, bases) aller Zeilen einer Versionstabelle, nach version_id.
    fn rows(s: &Store, kind: ChangeKind) -> Vec<(String, String, i64, i64, String)> {
        s.conn
            .prepare(&format!(
                "SELECT uid, origin_device, hlc, rev, bases FROM {} ORDER BY version_id",
                kind.table()
            ))
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap()
    }

    /// (seq, kind, rev, hlc, device) der Protokolleinträge zu `uid` (leer, wenn keiner da ist).
    fn change(s: &Store, uid: &str) -> Vec<(i64, String, i64, i64, String)> {
        s.conn
            .prepare("SELECT seq, kind, rev, hlc, origin_device FROM sync_changes WHERE uid = ?1")
            .unwrap()
            .query_map([uid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn new_version_is_stamped_and_logged() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        for kind in ALL {
            for (uid, dev, hlc, rev, _) in rows(&s, kind) {
                assert_eq!(uid.len(), 36);
                assert_eq!(dev, "dev-a");
                assert!(hlc > 0);
                assert_eq!(rev, 1);
                let c = change(&s, &uid);
                assert_eq!(c.len(), 1, "genau ein Eintrag je uid");
                assert_eq!(c[0].1, kind.as_str());
                assert_eq!((c[0].2, c[0].3, c[0].4.as_str()), (rev, hlc, "dev-a"));
            }
        }
        assert_eq!(rows(&s, ChangeKind::Block).len(), 1);
        assert_eq!(rows(&s, ChangeKind::Structure).len(), 1);
        assert_eq!(rows(&s, ChangeKind::Document).len(), 1);
    }

    #[test]
    fn coalescing_bumps_revision_and_moves_change() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        let before = rows(&s, ChangeKind::Block).remove(0);
        let seq_before = change(&s, &before.0)[0].0;
        s.save_document(&id, &[para("a", "xy")], T0 + 5_000)
            .unwrap();
        let after = rows(&s, ChangeKind::Block);
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].0, before.0);
        assert_eq!(after[0].3, 2);
        assert!(after[0].2 > before.2);
        let c = change(&s, &before.0);
        assert_eq!(c.len(), 1);
        assert!(c[0].0 > seq_before);
        assert_eq!((c[0].2, c[0].3), (2, after[0].2));
    }

    #[test]
    fn foreign_version_is_never_coalesced() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        s.conn
            .execute("UPDATE block_versions SET origin_device = 'dev-x'", [])
            .unwrap();
        let foreign = rows(&s, ChangeKind::Block).remove(0);
        s.save_document(&id, &[para("a", "xy")], T0 + 5_000)
            .unwrap();
        let r = rows(&s, ChangeKind::Block);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0], foreign);
        assert_ne!(r[1].0, foreign.0);
        assert_eq!(r[1].4, json!([[foreign.0, 1]]).to_string());
        assert_eq!(r[1].1, "dev-a");
    }

    #[test]
    fn revision_of_highest_entry_gets_higher_seq() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        let uid = rows(&s, ChangeKind::Block).remove(0).0;
        let mut last = change(&s, &uid)[0].0;
        for i in 1..4 {
            s.save_document(&id, &[para("a", &"x".repeat(i + 1))], T0 + i as i64 * 1000)
                .unwrap();
            // Block ist der zuletzt protokollierte Eintrag des Geräts.
            let seq = change(&s, &uid)[0].0;
            assert!(seq > last, "seq {seq} muss über {last} liegen");
            last = seq;
        }
        // Titel zweimal im Fenster: Dokumenteintrag ist der höchste.
        s.set_title(&id, "A", T0 + 10_000).unwrap();
        let duid = rows(&s, ChangeKind::Document).remove(0).0;
        let before = change(&s, &duid)[0].0;
        s.set_title(&id, "AB", T0 + 11_000).unwrap();
        s.set_title(&id, "ABC", T0 + 12_000).unwrap();
        assert!(change(&s, &duid)[0].0 > before);
    }

    #[test]
    fn seq_never_drops_after_deleting_highest_entry() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        let max: i64 = s
            .conn
            .query_row("SELECT MAX(seq) FROM sync_changes", [], |r| r.get(0))
            .unwrap();
        s.conn
            .execute("DELETE FROM sync_changes WHERE seq = ?1", [max])
            .unwrap();
        s.save_document(&id, &[para("a", "x"), para("b", "y")], T0 + 60_000)
            .unwrap();
        let new_max: i64 = s
            .conn
            .query_row("SELECT MAX(seq) FROM sync_changes", [], |r| r.get(0))
            .unwrap();
        assert!(new_max > max);
    }

    #[test]
    fn bases_name_previous_revision() {
        let mut s = store("dev-a");
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.save_document(&id, &[para("a", "x")], T0).unwrap();
        s.save_document(&id, &[para("a", "xy")], T0 + 5_000)
            .unwrap(); // rev 2
        s.save_document(&id, &[para("a", "xyz")], T0 + 31_000 + 5_000)
            .unwrap();
        let r = rows(&s, ChangeKind::Block);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].4, "[]");
        assert_eq!(r[1].4, json!([[r[0].0, 2]]).to_string());
    }

    #[test]
    fn all_write_paths_are_logged() {
        let mut s = store("dev-a").with_coalesce_ms(0);
        let id = s.create_document(T0, TZ, None).unwrap().id;
        s.as_agent(|s| s.save_document(&id, &[para("a", "agent")], T0 + 1_000))
            .unwrap();
        s.save_document(&id, &[para("a", "eins"), para("b", "zwei")], T0 + 2_000)
            .unwrap();
        s.restore_version(&id, T0 + 1_000, T0 + 3_000).unwrap();
        let vid: i64 = s
            .conn
            .query_row(
                "SELECT MIN(version_id) FROM block_versions WHERE block_id = 'a'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        s.restore_block(&id, vid, T0 + 4_000).unwrap();
        s.set_title(&id, "Titel", T0 + 5_000).unwrap();
        s.set_anchor(&id, T0 + 6_000, TZ, T0 + 6_000).unwrap();
        s.set_kind(&id, crate::DocumentKind::Topic, T0 + 7_000)
            .unwrap();
        s.trash(&id, T0 + 8_000).unwrap();
        s.restore(&id, T0 + 9_000).unwrap();
        s.create_topic(T0 + 10_000, TZ, "Thema").unwrap();
        let data = PersonData {
            first_name: "Anna".into(),
            ..Default::default()
        };
        let p = s.create_person(&data, T0 + 11_000).unwrap();
        let data2 = PersonData {
            first_name: "Berta".into(),
            ..Default::default()
        };
        s.update_person(&p.id, &data2, T0 + 12_000).unwrap();
        s.trash_person(&p.id, T0 + 13_000).unwrap();
        s.restore_person(&p.id, T0 + 14_000).unwrap();

        let mut total = 0;
        for kind in ALL {
            let r = rows(&s, kind);
            assert!(!r.is_empty(), "{}", kind.as_str());
            total += r.len() as i64;
            for (uid, _, hlc, rev, _) in r {
                let c = change(&s, &uid);
                assert_eq!(c.len(), 1, "{uid}");
                assert_eq!((c[0].1.as_str(), c[0].2, c[0].3), (kind.as_str(), rev, hlc));
            }
        }
        let logged: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM sync_changes", [], |r| r.get(0))
            .unwrap();
        assert_eq!(logged, total);
    }

    #[test]
    fn copied_library_keeps_origin_of_old_versions() {
        let d = std::env::temp_dir().join(format!("weile-log-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let _guard = Dir(d.clone());
        let path = d.join("lib.db");
        {
            let mut s = Store::open(&path).unwrap().with_device("dev-a").unwrap();
            let id = s.create_document(T0, TZ, None).unwrap().id;
            s.save_document(&id, &[para("a", "x")], T0).unwrap();
        }
        let mut s = Store::open(&path).unwrap().with_device("dev-b").unwrap();
        let id: String = s
            .conn
            .query_row("SELECT id FROM documents", [], |r| r.get(0))
            .unwrap();
        s.save_document(&id, &[para("a", "y")], T0 + 60_000)
            .unwrap();

        let r = rows(&s, ChangeKind::Block);
        assert_eq!(r.len(), 2, "fremde Version wird nicht zusammengefasst");
        assert_eq!(r[0].1, "dev-a");
        assert_eq!(r[1].1, "dev-b");
        let seqs: Vec<(String, i64)> = s
            .conn
            .prepare("SELECT origin_device, seq FROM sync_changes ORDER BY origin_device, seq")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<std::result::Result<_, _>>()
            .unwrap();
        let a: Vec<i64> = seqs
            .iter()
            .filter(|x| x.0 == "dev-a")
            .map(|x| x.1)
            .collect();
        let b: Vec<i64> = seqs
            .iter()
            .filter(|x| x.0 == "dev-b")
            .map(|x| x.1)
            .collect();
        assert_eq!(a.len(), 3, "Dokument, Struktur, Block bleiben bei dev-a");
        assert_eq!(b.len(), 1);
        assert!(a.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(b, vec![1]);
    }
}
