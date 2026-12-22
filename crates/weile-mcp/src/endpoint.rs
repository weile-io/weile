//! Adresse und Token des laufenden Servers für die Brücke ([`crate::bridge`]).
//!
//! Die App legt beides in `agent.json` in ihrem Konfigurationsordner ab, solange der Server läuft.
//! So braucht die Brücke weder den Ort der Bibliothek noch eine zweite Verbindung zur Datenbank,
//! und ein neues Token oder ein anderer Port gilt sofort. Nach einem Absturz kann die Datei liegen
//! bleiben; dann lehnt der Port die Verbindung ab.

use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const FILE: &str = "agent.json";
const TEMP: &str = "agent.json.tmp";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub url: String,
    pub token: String,
}

/// Ohne Token, damit es in keine Meldung gerät.
impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl Endpoint {
    /// Schreibt die Datei in einem Zug (umbenannt), unter Unix nur für den Benutzer lesbar.
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let temp = dir.join(TEMP);
        // Neu anlegen: Eine vorhandene Datei behielte ihre Rechte.
        let _ = std::fs::remove_file(&temp);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&temp)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        drop(file);
        std::fs::rename(&temp, dir.join(FILE))
    }

    /// `None`, wenn Weile nicht läuft, der Zugang aus ist oder die Datei unlesbar ist.
    pub fn read(dir: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(dir.join(FILE)).ok()?).ok()
    }

    pub fn remove(dir: &Path) {
        let _ = std::fs::remove_file(dir.join(FILE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Dir(PathBuf);

    impl Dir {
        /// Ordner, den es noch nicht gibt.
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("weile-endpoint-{}", crate::new_token())))
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn endpoint() -> Endpoint {
        Endpoint {
            url: "http://127.0.0.1:1/mcp".into(),
            token: "t".repeat(64),
        }
    }

    #[test]
    fn written_endpoint_is_read_and_removed() {
        let dir = Dir::new();
        endpoint().write(&dir.0).unwrap();
        assert_eq!(Endpoint::read(&dir.0), Some(endpoint()));
        Endpoint::remove(&dir.0);
        assert_eq!(Endpoint::read(&dir.0), None);
        Endpoint::remove(&dir.0);
    }

    #[test]
    fn broken_file_reads_as_none() {
        let dir = Dir::new();
        std::fs::create_dir_all(&dir.0).unwrap();
        std::fs::write(dir.0.join(FILE), "{").unwrap();
        assert_eq!(Endpoint::read(&dir.0), None);
    }

    #[test]
    fn debug_hides_the_token() {
        let text = format!("{:?}", endpoint());
        assert!(text.contains("127.0.0.1:1"), "{text}");
        assert!(!text.contains("tttt"), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_may_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Dir::new();
        std::fs::create_dir_all(&dir.0).unwrap();
        for name in [FILE, TEMP] {
            let old = dir.0.join(name);
            std::fs::write(&old, "alt").unwrap();
            std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        endpoint().write(&dir.0).unwrap();
        let mode = std::fs::metadata(dir.0.join(FILE)).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
        assert_eq!(Endpoint::read(&dir.0), Some(endpoint()));
    }
}
