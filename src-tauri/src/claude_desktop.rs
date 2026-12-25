//! Trägt Weile auf Knopfdruck in die Konfiguration von Claude Desktop ein
//! (`claude_desktop_config.json`), damit niemand die Datei selbst bearbeiten muss.
//!
//! Die Datei gehört einem anderen Programm, und oft stehen schon andere Server darin. Deshalb:
//! - Geändert wird nur der eigene Eintrag unter `mcpServers`; alles andere bleibt Zeichen für Zeichen.
//! - Was sich nicht als JSON lesen lässt, bleibt unangetastet und wird gemeldet.
//! - Vorher entsteht daneben eine Kopie ([`BACKUP_SUFFIX`]), und die neue Fassung kommt in einem Zug.
//!
//! Orte: `Claude/` im Konfigurationsordner des Benutzers. Unter Windows liest die Store-Fassung laut
//! mehreren Nutzerberichten stattdessen aus `Packages\Claude_…\LocalCache\Roaming\Claude`, während
//! „Edit Config“ die erste Datei öffnet; dann bekommen beide den Eintrag.

use std::path::{Path, PathBuf};

use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;
use weile_core::tr;

use crate::env::Env;

const FILE: &str = "claude_desktop_config.json";
const BACKUP_SUFFIX: &str = ".weile-backup";
const SERVERS: &str = "mcpServers";

/// Was die Einstellungen über Claude Desktop zeigen.
#[derive(Debug, Clone, Default, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ClaudeDesktopStatus"))]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Name des Eintrags; je Umgebung ein anderer, damit TEST nicht den von PROD ersetzt.
    pub name: String,
    /// Programm, das Claude Desktop startet (mit `--mcp-stdio`). `None`: macOS führt die App unter
    /// einem wechselnden Pfad aus, weil sie noch nicht verschoben wurde.
    pub program: Option<String>,
    /// Gibt es Claude Desktop auf diesem Rechner?
    pub found: bool,
    /// Steht dieses Weile in seiner Konfiguration?
    pub added: bool,
}

pub fn status(env: Env) -> Status {
    let name = match env {
        Env::Prod => "weile",
        Env::Test => "weile-test",
        Env::Dev => "weile-dev",
        #[cfg(test)]
        Env::NoSync => "weile-nosync",
    };
    let exe = std::env::current_exe().ok();
    let program = exe.and_then(|exe| program_from(appimage(), exe));
    let folders = user_folders();
    let added = |program: &String| folders.iter().all(|dir| contains(dir, name, program));
    Status {
        name: name.into(),
        found: !folders.is_empty(),
        added: !folders.is_empty() && program.as_ref().is_some_and(added),
        program,
    }
}

/// Trägt dieses Weile überall ein, wo Claude Desktop seine Konfiguration haben kann.
pub fn install(env: Env) -> Result<(), String> {
    let status = status(env);
    let Some(program) = status.program else {
        return Err(tr!(
            "Weile zuerst in den Ordner „Programme“ verschieben und neu starten.",
            "First move Weile to the Applications folder and restart it."
        ));
    };
    let folders = user_folders();
    if folders.is_empty() {
        return Err(tr!(
            "Claude Desktop wurde auf diesem Rechner nicht gefunden.",
            "Claude Desktop was not found on this computer."
        ));
    }
    folders
        .iter()
        .try_for_each(|dir| add(dir, &status.name, &program))
}

/// `APPIMAGE` und `APPDIR`: Datei und Einhängepunkt eines AppImage.
fn appimage() -> Option<(PathBuf, PathBuf)> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    Some((var("APPIMAGE")?, var("APPDIR")?))
}

/// Pfad zu Weile, der auch beim nächsten Start noch gilt. Ein AppImage hängt sich bei jedem Start
/// woanders ein und zählt mit seiner Datei (aber nur, wenn Weile wirklich darin steckt: Die Umgebung
/// vererbt sich); macOS startet eine App aus dem Download-Ordner aus einer Kopie an zufälliger Stelle
/// („App Translocation“).
fn program_from(appimage: Option<(PathBuf, PathBuf)>, exe: PathBuf) -> Option<String> {
    let path = match appimage {
        Some((file, mounted)) if exe.starts_with(&mounted) => file,
        _ => exe,
    };
    if path.iter().any(|part| part == "AppTranslocation") {
        return None;
    }
    let path = path.display().to_string();
    // So nennt Linux ein Programm, das ein Update ersetzt hat, während es läuft.
    Some(path.strip_suffix(" (deleted)").unwrap_or(&path).into())
}

fn user_folders() -> Vec<PathBuf> {
    let local = if cfg!(windows) {
        dirs::data_local_dir()
    } else {
        None
    };
    dirs::config_dir().map_or(Vec::new(), |config| folders(&config, local.as_deref()))
}

/// Ordner von Claude Desktop in `config` und, für die Store-Fassung unter Windows, in den Paketen
/// unter `local`. Ein Paket zählt auch, wenn es seinen Ordner noch nicht angelegt hat.
fn folders(config: &Path, local: Option<&Path>) -> Vec<PathBuf> {
    let usual = Some(config.join("Claude")).filter(|dir| dir.is_dir());
    let packages = local.and_then(|l| std::fs::read_dir(l.join("Packages")).ok());
    let store = packages
        .into_iter()
        .flatten()
        .flatten()
        .filter(|p| p.file_name().to_string_lossy().starts_with("Claude_"))
        .map(|p| p.path().join("LocalCache").join("Roaming").join("Claude"));
    usual.into_iter().chain(store).collect()
}

#[derive(PartialEq, Serialize, Deserialize)]
struct Entry {
    command: String,
    #[serde(default)]
    args: Vec<String>,
}

impl Entry {
    fn new(program: &str) -> Self {
        Self {
            command: program.into(),
            args: vec![crate::mcp_stdio::ARG.into()],
        }
    }
}

/// JSON-Objekt, das Reihenfolge und Schreibweise seiner Werte behält.
#[derive(Default)]
struct Object(Vec<(String, Node)>);

enum Node {
    /// Unverändert aus der Datei.
    Raw(Box<RawValue>),
    Object(Object),
    Entry(Entry),
}

impl Object {
    fn get(&self, key: &str) -> Option<&Node> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn set(&mut self, key: &str, value: Node) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, old)) => *old = value,
            None => self.0.push((key.into(), value)),
        }
    }

    /// Eingetragene Server; `None`, wenn dort etwas anderes als ein Objekt steht.
    fn servers(&self) -> Option<Object> {
        match self.get(SERVERS) {
            None => Some(Object::default()),
            Some(Node::Raw(raw)) => serde_json::from_str(raw.get()).ok(),
            Some(_) => None,
        }
    }
}

impl<'de> Deserialize<'de> for Object {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Object;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Object, A::Error> {
                let mut fields = Vec::new();
                while let Some((key, value)) = map.next_entry()? {
                    fields.push((key, Node::Raw(value)));
                }
                Ok(Object(fields))
            }
        }
        d.deserialize_map(Fields)
    }
}

impl Serialize for Object {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut map = s.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            match value {
                Node::Raw(v) => map.serialize_entry(key, v)?,
                Node::Object(v) => map.serialize_entry(key, v)?,
                Node::Entry(v) => map.serialize_entry(key, v)?,
            }
        }
        map.end()
    }
}

/// Inhalt der Datei; leer, wenn es sie nicht gibt oder nichts darin steht. `None`: kein JSON-Objekt.
fn parse(text: &str) -> Option<Object> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Some(Object::default());
    }
    serde_json::from_str(text).ok()
}

/// Steht genau dieses Programm in der Konfiguration in `dir`?
fn contains(dir: &Path, name: &str, program: &str) -> bool {
    let find = || {
        let servers = parse(&std::fs::read_to_string(dir.join(FILE)).ok()?)?.servers()?;
        let Node::Raw(raw) = servers.get(name)? else {
            return None;
        };
        serde_json::from_str::<Entry>(raw.get()).ok()
    };
    find().is_some_and(|entry| entry == Entry::new(program))
}

/// Trägt `program` als `name` in die Konfiguration in `dir` ein.
fn add(dir: &Path, name: &str, program: &str) -> Result<(), String> {
    let file = dir.join(FILE);
    let failed = |e: std::io::Error| {
        tr!(
            "{} konnte nicht geändert werden: {e}",
            "{} could not be changed: {e}",
            file.display()
        )
    };
    let before = match std::fs::read(&file) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(failed(e)),
    };
    let parsed = std::str::from_utf8(before.as_deref().unwrap_or_default())
        .ok()
        .and_then(parse)
        .and_then(|root| root.servers().map(|servers| (root, servers)));
    let Some((mut root, mut servers)) = parsed else {
        return Err(tr!(
            "{} enthält einen Fehler und bleibt deshalb unverändert. Bitte dort korrigieren oder Weile von Hand eintragen.",
            "{} contains an error and was therefore left unchanged. Please correct it there or add Weile by hand.",
            file.display()
        ));
    };
    servers.set(name, Node::Entry(Entry::new(program)));
    root.set(SERVERS, Node::Object(servers));
    let mut text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::create_dir_all(dir).map_err(failed)?;
    replace(&file, before.is_some(), &text).map_err(failed)
}

/// Ersetzt `file` in einem Zug; eine vorhandene Datei behält ihre Rechte und bekommt eine Kopie.
fn replace(file: &Path, exists: bool, text: &str) -> std::io::Result<()> {
    // Ein Verweis bleibt einer: Ersetzt wird, worauf er zeigt.
    let file = if exists {
        file.canonicalize()?
    } else {
        file.to_path_buf()
    };
    let beside = |suffix: &str| {
        let mut path = file.clone().into_os_string();
        path.push(suffix);
        PathBuf::from(path)
    };
    let temp = beside(".weile-tmp");
    if exists {
        std::fs::copy(&file, beside(BACKUP_SUFFIX))?;
        // `copy` übernimmt die Rechte, `write` behält sie.
        std::fs::copy(&file, &temp)?;
    }
    let done = std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, &file));
    if done.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            let d = std::env::temp_dir().join(format!("weile-claude-{}", weile_mcp::new_token()));
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }

        /// Ordner von Claude Desktop, auf Wunsch mit Konfiguration.
        fn claude(&self, config: Option<&str>) -> PathBuf {
            let dir = self.0.join("Claude");
            std::fs::create_dir_all(&dir).unwrap();
            if let Some(text) = config {
                std::fs::write(dir.join(FILE), text).unwrap();
            }
            dir
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const PROGRAM: &str = r"C:\Program Files\Weile für mich\weile.exe";

    fn text(dir: &Path) -> String {
        std::fs::read_to_string(dir.join(FILE)).unwrap()
    }

    fn json_of(dir: &Path) -> Value {
        serde_json::from_str(&text(dir)).unwrap()
    }

    fn entry() -> Value {
        json!({ "command": PROGRAM, "args": ["--mcp-stdio"] })
    }

    #[test]
    fn creates_the_file_when_there_is_none_or_an_empty_one() {
        for before in [None, Some(""), Some(" \n"), Some("{}"), Some("\u{feff}{}")] {
            let d = Dir::new();
            let dir = d.claude(before);
            assert!(!contains(&dir, "weile", PROGRAM), "{before:?}");
            add(&dir, "weile", PROGRAM).unwrap();
            assert_eq!(json_of(&dir), json!({ "mcpServers": { "weile": entry() } }));
            assert!(contains(&dir, "weile", PROGRAM));
        }
    }

    #[test]
    fn keeps_everything_else_exactly_as_it_was() {
        const BEFORE: &str = r#"{
  "zuletzt": 12345678901234567890123,
  "mcpServers": {
    "zebra": { "command": "npx",   "args": ["-y", "z"], "env": { "KEY": "\u00e4" } },
    "alpha": { "command": "uvx" }
  },
  "preferences": { "b": 1, "a": [1,2] }
}"#;
        let d = Dir::new();
        let dir = d.claude(Some(BEFORE));
        add(&dir, "weile", PROGRAM).unwrap();
        let after = text(&dir);
        for kept in [
            r#""zuletzt": 12345678901234567890123"#,
            r#""zebra": { "command": "npx",   "args": ["-y", "z"], "env": { "KEY": "\u00e4" } }"#,
            r#""alpha": { "command": "uvx" }"#,
            r#""preferences": { "b": 1, "a": [1,2] }"#,
        ] {
            assert!(after.contains(kept), "{kept} fehlt in {after}");
        }
        assert_eq!(json_of(&dir)["mcpServers"]["weile"], entry());
        let at = |s: &str| after.find(s).unwrap();
        assert!(at("zuletzt") < at("zebra") && at("zebra") < at("alpha"));
        assert!(at("alpha") < at("\"weile\"") && at("\"weile\"") < at("preferences"));
        assert_eq!(
            std::fs::read_to_string(dir.join(format!("{FILE}{BACKUP_SUFFIX}"))).unwrap(),
            BEFORE
        );
    }

    #[test]
    fn replaces_only_its_own_outdated_entry() {
        let d = Dir::new();
        let dir = d.claude(None);
        add(&dir, "weile", "/alt/weile").unwrap();
        add(&dir, "weile-test", "/test/weile").unwrap();
        assert!(!contains(&dir, "weile", PROGRAM));
        add(&dir, "weile", PROGRAM).unwrap();
        let servers = json_of(&dir)["mcpServers"].clone();
        assert_eq!(servers["weile"], entry());
        assert_eq!(servers["weile-test"]["command"], "/test/weile");
        assert_eq!(servers.as_object().unwrap().len(), 2);
    }

    #[test]
    fn leaves_a_file_it_does_not_understand_alone() {
        for broken in [
            "{ \"mcpServers\": { ",
            "[]",
            "// Kommentar\n{}",
            r#"{ "mcpServers": [] }"#,
            r#"{ "mcpServers": null }"#,
        ] {
            let d = Dir::new();
            let dir = d.claude(Some(broken));
            assert!(add(&dir, "weile", PROGRAM).is_err(), "{broken}");
            assert_eq!(text(&dir), broken);
            assert!(!contains(&dir, "weile", PROGRAM));
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "{broken}");
        }
    }

    #[test]
    fn finds_the_usual_and_the_store_folder() {
        let d = Dir::new();
        let (config, local) = (d.0.join("Roaming"), d.0.join("Local"));
        assert!(folders(&config, Some(&local)).is_empty());
        let usual = config.join("Claude");
        std::fs::create_dir_all(&usual).unwrap();
        assert_eq!(folders(&config, None), std::slice::from_ref(&usual));
        // Paket ist da, sein Ordner für Claude noch nicht.
        let package = local.join("Packages").join("Claude_pzs8sxrjxfjjc");
        std::fs::create_dir_all(&package).unwrap();
        std::fs::create_dir_all(local.join("Packages").join("Anderes_1")).unwrap();
        let store = package.join("LocalCache").join("Roaming").join("Claude");
        assert_eq!(folders(&config, Some(&local)), [usual, store.clone()]);
        add(&store, "weile", PROGRAM).unwrap();
        assert!(contains(&store, "weile", PROGRAM));
    }

    /// In der Datei können Schlüssel anderer Server stehen: Rechte bleiben, auch die der Kopie. Ein
    /// Verweis (etwa in einen Ordner mit Einstellungen) bleibt ein Verweis.
    #[cfg(unix)]
    #[test]
    fn keeps_permissions_and_links() {
        use std::os::unix::fs::PermissionsExt;
        let d = Dir::new();
        let dir = d.claude(None);
        let real = d.0.join("dotfiles.json");
        std::fs::write(&real, "{}").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, dir.join(FILE)).unwrap();
        add(&dir, "weile", PROGRAM).unwrap();
        assert!(dir.join(FILE).symlink_metadata().unwrap().is_symlink());
        assert!(std::fs::read_to_string(&real)
            .unwrap()
            .contains("--mcp-stdio"));
        for file in [real, d.0.join("dotfiles.json.weile-backup")] {
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{}", file.display());
        }
    }

    #[test]
    fn program_for_claude_desktop_has_a_lasting_path() {
        let from = |image: Option<(&str, &str)>, exe: &str| {
            program_from(
                image.map(|(file, dir)| (file.into(), dir.into())),
                exe.into(),
            )
        };
        let image = Some(("/home/x/Weile.AppImage", "/tmp/.mount_W"));
        assert_eq!(
            from(image, "/tmp/.mount_W/usr/bin/weile").as_deref(),
            Some("/home/x/Weile.AppImage")
        );
        // Aus dem Terminal eines anderen AppImage gestartet, erbt Weile dessen Umgebung.
        let installed = Some("/usr/bin/weile");
        assert_eq!(from(image, "/usr/bin/weile").as_deref(), installed);
        assert_eq!(from(None, "/usr/bin/weile").as_deref(), installed);
        // Linux nach einem Update, während Weile läuft.
        assert_eq!(from(None, "/usr/bin/weile (deleted)").as_deref(), installed);
        let moved = "/private/var/folders/a/AppTranslocation/B/d/Weile.app/Contents/MacOS/weile";
        assert_eq!(from(None, moved), None);
    }
}
