//! Liegen gebliebene Zwischendateien: Nach einem Absturz bleiben angefangene Schnappschüsse
//! (`weile.db.snapshot-….tmp`) und Teildateien von Anhängen (`attachments/.part/`) zurück. Der
//! Knoten räumt sie beim Start weg, aber nichts, was in diesem Programm gerade benutzt wird (ein
//! anderer Knoten derselben Bibliothek, der noch ausläuft, oder ein Beitritt).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use weile_core::attachments::PART_DIR;
use weile_core::library::DB_FILE;

/// Dateien, die gerade benutzt werden, mit der Zahl ihrer Benutzer.
static IN_USE: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());

fn in_use() -> MutexGuard<'static, BTreeMap<PathBuf, usize>> {
    IN_USE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Meldet eine Zwischendatei als benutzt, solange es lebt. Anlegen, bevor die Datei entsteht.
pub(crate) struct InUse(PathBuf);

impl InUse {
    pub(crate) fn new(path: PathBuf) -> InUse {
        *in_use().entry(path.clone()).or_default() += 1;
        InUse(path)
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        let mut map = in_use();
        if let Some(n) = map.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.0);
            }
        }
    }
}

/// Name eines Schnappschusses in Arbeit.
pub(crate) fn snapshot_name(random: &str) -> String {
    format!("{DB_FILE}.snapshot-{random}.tmp")
}

fn is_snapshot(name: &str) -> bool {
    name.strip_prefix(DB_FILE)
        .and_then(|n| n.strip_prefix(".snapshot-"))
        .is_some_and(|n| n.ends_with(".tmp") || n.ends_with(".tmp-journal"))
}

/// Löscht liegen gebliebene Schnappschüsse in `db_dir` und Teildateien unter `attachments`.
/// Fehler werden übergangen: Der nächste Start versucht es wieder.
pub(crate) fn sweep(db_dir: &Path, attachments: Option<&Path>) {
    // Die ganze Zeit gesperrt: So kommt keine benutzte Datei dazu, die hier schon als frei galt.
    let busy = in_use();
    each_file(db_dir, |path, name| {
        let base = path.with_file_name(name.trim_end_matches("-journal"));
        if is_snapshot(name) && !busy.contains_key(&base) {
            let _ = std::fs::remove_file(path);
        }
    });
    let Some(attachments) = attachments else {
        return;
    };
    each_file(&attachments.join(PART_DIR), |path, name| {
        // Während der Prüfung heißt die Teildatei `<hash>.….tmp` (`CheckedFile`).
        let base = path.with_file_name(name.split('.').next().unwrap_or(name));
        if !busy.contains_key(&base) {
            let _ = std::fs::remove_file(path);
        }
    });
}

fn each_file(dir: &Path, f: impl Fn(&Path, &str)) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_type().is_ok_and(|t| t.is_file()) {
            f(&e.path(), &e.file_name().to_string_lossy());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unused_leftovers_go() {
        let mut rnd = [0u8; 8];
        getrandom::fill(&mut rnd).unwrap();
        let dir = std::env::temp_dir().join(format!("weile-sweep-{:x}", u64::from_ne_bytes(rnd)));
        let (att, part) = (dir.join("attachments"), dir.join("attachments/.part"));
        std::fs::create_dir_all(&part).unwrap();
        let (h1, h2) = ("1".repeat(64), "2".repeat(64));
        let (snap, taken) = (dir.join(snapshot_name("a")), dir.join(snapshot_name("b")));
        let gone = [
            snap.clone(),
            dir.join("weile.db.snapshot-a.tmp-journal"),
            part.join(&h1),
            part.join(format!("{h1}.x.tmp")),
        ];
        let stays = [
            dir.join(DB_FILE),
            dir.join("weile.db-wal"),
            dir.join("weile.db.sync-part"),
            taken.clone(),
            dir.join("weile.db.snapshot-b.tmp-journal"),
            part.join(&h2),
            part.join(format!("{h2}.x.tmp")),
            att.join("datei"),
        ];
        for f in gone.iter().chain(&stays) {
            std::fs::write(f, b"x").unwrap();
        }
        let used = [
            InUse::new(taken.clone()),
            InUse::new(taken.clone()),
            InUse::new(part.join(&h2)),
        ];
        sweep(&dir, Some(&att));
        for f in &gone {
            assert!(!f.exists(), "{}", f.display());
        }
        for f in &stays {
            assert!(f.exists(), "{}", f.display());
        }
        drop(used);
        sweep(&dir, Some(&att));
        assert!(!taken.exists() && !part.join(&h2).exists());
        // Ohne Ordner geschieht nichts.
        sweep(Path::new(""), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
