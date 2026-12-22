//! Zwischendateien, die in diesem Programm gerade benutzt werden. Beim Öffnen einer
//! Bibliothek ([`crate::Store::sweep_unfinished_attachments`]) und beim Start des Abgleichs
//! (`weile_sync`, `leftovers`) verschwinden Reste abgebrochener Arbeit; was hier gemeldet ist, bleibt
//! dabei verschont.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Dateien, die gerade benutzt werden, mit der Zahl ihrer Benutzer.
static IN_USE: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());

/// Meldet eine Zwischendatei als benutzt, solange es lebt. Anlegen, bevor die Datei entsteht.
#[derive(Debug)]
pub struct InUse(PathBuf);

impl InUse {
    pub fn new(path: PathBuf) -> InUse {
        *busy().0.entry(path.clone()).or_default() += 1;
        InUse(path)
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        let mut busy = busy();
        if let Some(n) = busy.0.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                busy.0.remove(&self.0);
            }
        }
    }
}

/// Die benutzten Dateien. Solange das lebt, kommt keine dazu ([`InUse::new`] wartet).
pub struct Busy(MutexGuard<'static, BTreeMap<PathBuf, usize>>);

impl Busy {
    pub fn contains(&self, path: &Path) -> bool {
        self.0.contains_key(path)
    }
}

pub fn busy() -> Busy {
    Busy(IN_USE.lock().unwrap_or_else(|e| e.into_inner()))
}
