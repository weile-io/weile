//! Liegen gebliebene Zwischendateien: Nach einem Absturz bleiben angefangene Schnappschüsse
//! (`weile.db.snapshot-….tmp`), Reste eines Beitritts und Teildateien von Anhängen
//! (`attachments/.part/`) zurück. Der Knoten räumt sie beim Start weg, aber nichts, was in diesem
//! Programm gerade benutzt wird ([`weile_core::in_use`]; etwa ein anderer Knoten derselben
//! Bibliothek, der noch ausläuft, ein Beitritt oder eine Datei, die der Nutzer gerade anhängt).
//! Teildateien von Anhängen, die noch fehlen, bleiben: Dort geht die Übertragung weiter.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use weile_core::attachments::PART_DIR;
use weile_core::in_use::busy;
use weile_core::library::{DB_FILE, JOIN_TMP_FILE};

use crate::join::PART_FILE;

/// Name eines Schnappschusses in Arbeit.
pub(crate) fn snapshot_name(random: &str) -> String {
    format!("{DB_FILE}.snapshot-{random}.tmp")
}

fn is_snapshot(name: &str) -> bool {
    name.strip_prefix(DB_FILE)
        .and_then(|n| n.strip_prefix(".snapshot-"))
        .is_some_and(|n| n.ends_with(".tmp") || n.ends_with(".tmp-journal"))
}

/// Rest eines Beitritts? Liefert die Datei, zu der `name` gehört (SQLite legt neben der Kopie
/// ein Journal an).
fn join_file(name: &str) -> Option<&'static str> {
    if name == PART_FILE {
        return Some(PART_FILE);
    }
    let rest = name.strip_prefix(JOIN_TMP_FILE)?;
    ["", "-journal", "-wal", "-shm"]
        .contains(&rest)
        .then_some(JOIN_TMP_FILE)
}

/// Löscht liegen gebliebene Schnappschüsse und Reste eines Beitritts in `db_dir` und Teildateien
/// unter `attachments`, deren Hash nicht in `needed` steht. Fehler werden übergangen: Der nächste
/// Start versucht es wieder.
pub(crate) fn sweep(db_dir: &Path, attachments: Option<&Path>, needed: &BTreeSet<String>) {
    // Die ganze Zeit gesperrt: So kommt keine benutzte Datei dazu, die hier schon als frei galt.
    let busy = busy();
    for (path, name) in files(db_dir) {
        let base = match join_file(&name) {
            Some(file) => file,
            None if is_snapshot(&name) => name.trim_end_matches("-journal"),
            None => continue,
        };
        if !busy.contains(&path.with_file_name(base)) {
            let _ = std::fs::remove_file(path);
        }
    }
    let Some(attachments) = attachments else {
        return;
    };
    for (path, name) in files(&attachments.join(PART_DIR)) {
        let hash = name.split('.').next().unwrap_or(&name);
        let part = path.with_file_name(hash);
        if busy.contains(&path) || busy.contains(&part) {
            continue;
        }
        if !needed.contains(hash) {
            let _ = std::fs::remove_file(path);
        } else if name != hash {
            // Während der Prüfung heißt die Teildatei `<hash>.….tmp` (`CheckedFile`): zurück an
            // ihren Platz, wenn dort nicht schon mehr liegt.
            let len = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
            if len(&part) >= len(&path) || std::fs::rename(&path, &part).is_err() {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// Dateien in `dir` mit ihrem Namen.
fn files(dir: &Path) -> Vec<(PathBuf, String)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| (e.path(), e.file_name().to_string_lossy().into_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use weile_core::attachments::PreparedFile;
    use weile_core::in_use::InUse;

    fn temp_dir() -> PathBuf {
        let mut rnd = [0u8; 8];
        getrandom::fill(&mut rnd).unwrap();
        let dir = std::env::temp_dir().join(format!("weile-sweep-{:x}", u64::from_ne_bytes(rnd)));
        std::fs::create_dir_all(dir.join("attachments/.part")).unwrap();
        dir
    }

    #[test]
    fn only_unused_leftovers_go() {
        let dir = temp_dir();
        let (att, part) = (dir.join("attachments"), dir.join("attachments/.part"));
        let (h1, h2) = ("1".repeat(64), "2".repeat(64));
        let (snap, taken) = (dir.join(snapshot_name("a")), dir.join(snapshot_name("b")));
        let join = [
            dir.join("weile.db.sync-part"),
            dir.join("weile.db.join.tmp"),
            dir.join("weile.db.join.tmp-journal"),
        ];
        let gone = [
            snap.clone(),
            dir.join("weile.db.snapshot-a.tmp-journal"),
            part.join(&h1),
            part.join(format!("{h1}.x.tmp")),
        ];
        let mut stays = vec![
            dir.join(DB_FILE),
            dir.join("weile.db-wal"),
            dir.join("weile.db.join.tmp.meins"),
            taken.clone(),
            dir.join("weile.db.snapshot-b.tmp-journal"),
            part.join(&h2),
            part.join(format!("{h2}.x.tmp")),
            att.join("datei"),
        ];
        for f in gone.iter().chain(&stays).chain(&join) {
            std::fs::write(f, b"x").unwrap();
        }
        let used = [
            InUse::new(taken.clone()),
            InUse::new(taken.clone()),
            InUse::new(part.join(&h2)),
            InUse::new(join[0].clone()),
            InUse::new(join[1].clone()),
        ];
        // Der Nutzer hängt gerade eine Datei an.
        let mut store = weile_core::Store::open_in_memory()
            .unwrap()
            .with_attachments_dir(att.clone());
        let adding = PreparedFile::write(&att, "a.txt", "", b"neu").unwrap();
        let none = BTreeSet::new();
        sweep(&dir, Some(&att), &none);
        for f in &gone {
            assert!(!f.exists(), "{}", f.display());
        }
        stays.extend(join.clone());
        for f in &stays {
            assert!(f.exists(), "{}", f.display());
        }
        store.add_prepared(adding, 1).unwrap();
        drop(used);
        sweep(&dir, Some(&att), &none);
        assert!(!taken.exists() && !part.join(&h2).exists());
        for f in &join {
            assert!(!f.exists(), "{}", f.display());
        }
        // Ohne Ordner geschieht nichts.
        sweep(Path::new(""), None, &none);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Was noch fehlt, bleibt; eine bei der Prüfung gestrandete Datei kommt an ihren Platz zurück,
    /// wenn dort nicht schon mindestens so viel liegt.
    #[test]
    fn needed_parts_stay_and_stranded_ones_come_back() {
        let dir = temp_dir();
        let (att, part) = (dir.join("attachments"), dir.join("attachments/.part"));
        let hashes: Vec<String> = ["1", "2", "3", "4"].iter().map(|c| c.repeat(64)).collect();
        // (Teildatei, gestrandete Datei, danach an ihrem Platz)
        let cases = [
            (Some("ab"), None, "ab"),
            (None, Some("abcd"), "abcd"),
            (Some("ab"), Some("abcd"), "abcd"),
            (Some("abcdef"), Some("abcd"), "abcdef"),
        ];
        for (h, (own, stranded, _)) in hashes.iter().zip(&cases) {
            if let Some(text) = own {
                std::fs::write(part.join(h), text).unwrap();
            }
            if let Some(text) = stranded {
                std::fs::write(part.join(format!("{h}.x.tmp")), text).unwrap();
            }
        }
        sweep(&dir, Some(&att), &hashes.iter().cloned().collect());
        for (h, (_, _, after)) in hashes.iter().zip(&cases) {
            assert_eq!(std::fs::read_to_string(part.join(h)).unwrap(), *after);
        }
        assert_eq!(files(&part).len(), hashes.len());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
