//! Jede Einstellung ist ausdrücklich eingestuft (Spec 5): bleibt auf dem Gerät, wird geteilt oder
//! gehört zur Datenbankdatei. Die Tests lesen dafür die Quelltexte. Gelesen werden die Ordner,
//! nicht einzelne genannte Dateien: So zählt auch eine neue Datei.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use weile_core::library::{DEVICE_SETTINGS, LIBRARY_SETTINGS, SHARED_SETTINGS};

/// Quelltext mit seinem Pfad ab der Wurzel des Projekts.
type Source = (String, String);

/// Stellen, an denen der Schlüssel erst zur Laufzeit feststeht. Sie bekommen ihn aus einer
/// Konstante, die [`is_setting_const`] am Namen erkennt, oder (die Befehle) aus der Oberfläche.
/// Kommt eine dazu, schlägt der Test an: Dann hier eintragen, wenn dasselbe gilt.
const DYNAMIC: &[(&str, &str)] = &[
    ("crates/weile-core/src/backup.rs", "k"),
    ("crates/weile-core/src/backup.rs", "key"),
    ("src-tauri/src/agent.rs", "key"),
    ("src-tauri/src/background.rs", "key"),
    ("src-tauri/src/lib.rs", "&key"),
    ("src-tauri/src/lib.rs", "kind.setting()"),
];

/// Heißt eine Konstante so, ist ihr Wert ein Schlüssel, egal wie er benutzt wird.
fn is_setting_const(name: &str) -> bool {
    name.split('_').any(|w| w == "SETTING" || w == "KEY")
}

fn is_const_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// Text zwischen den Anführungszeichen am Anfang von `s`.
fn literal(s: &str) -> Option<&str> {
    let quote = s.chars().next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    s[1..].split(quote).next()
}

/// Ohne Testmodule (`mod … {` bis zur nächsten `}` am Zeilenanfang) und Zeilenkommentare.
fn code(text: &str) -> String {
    let (mut out, mut skip, mut test) = (String::new(), false, false);
    for line in text.lines() {
        if skip {
            skip = line != "}";
            continue;
        }
        if line.starts_with("mod ") && line.ends_with('{') && test {
            skip = true;
            continue;
        }
        test = line.starts_with("#[cfg(") && line.contains("test");
        if !line.trim_start().starts_with("//") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Alle `const NAME = "wert"` (Rust und TypeScript), auch mehrere Werte je Name.
fn constants(sources: &[Source]) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_, text) in sources {
        for part in text.split("const ").skip(1) {
            let name: String = part
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let value = part.split_once('=').map(|(_, v)| v.trim_start());
            let value = value.and_then(literal);
            if let (true, Some(v)) = (is_const_name(&name), value) {
                out.entry(name).or_default().insert(v.to_string());
            }
        }
    }
    out
}

/// Erstes Argument jedes Aufrufs `name(…)` oder `name<…>(…)`.
fn first_arguments<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    for (at, _) in text.match_indices(name) {
        // `fn get_setting(`, `with_setting(`: nicht gemeint.
        if text[..at].ends_with("fn ") || text[..at].ends_with(|c: char| c.is_alphanumeric()) {
            continue;
        }
        let mut rest = &text[at + name.len()..];
        if rest.starts_with('<') {
            let Some(end) = rest.find('(') else { continue };
            rest = &rest[end..];
        }
        let Some(args) = rest.strip_prefix('(') else {
            continue;
        };
        let mut depth = 0;
        let end = args.find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth < 0 || (depth == 0 && c == ',')
        });
        out.push(args[..end.unwrap_or(args.len())].trim());
    }
    out
}

/// Alle Schlüssel mit einer Fundstelle; `Err` nennt Aufrufe, deren Schlüssel nicht zu finden ist.
fn setting_keys(sources: &[Source]) -> Result<BTreeMap<String, String>, Vec<String>> {
    let sources: Vec<Source> = sources
        .iter()
        .map(|(path, text)| (path.clone(), code(text)))
        .collect();
    let consts = constants(&sources);
    let (mut keys, mut unknown) = (BTreeMap::new(), Vec::new());
    for (name, values) in consts.iter().filter(|(name, _)| is_setting_const(name)) {
        for v in values {
            keys.insert(v.clone(), name.clone());
        }
    }
    for (path, text) in &sources {
        for call in ["get_setting", "set_setting", "getSetting", "setSetting"] {
            for arg in first_arguments(text, call) {
                // Schnittstelle der Oberfläche: `getSetting<T>(key: string)`.
                if arg.starts_with("key: ") || arg == "key" && path.starts_with("src/api/") {
                    continue;
                }
                let name = arg.rsplit("::").next().unwrap_or(arg);
                if let Some(key) = literal(arg) {
                    keys.insert(key.to_string(), path.clone());
                } else if let Some(values) = consts.get(name) {
                    for v in values {
                        keys.insert(v.clone(), path.clone());
                    }
                } else if !DYNAMIC.contains(&(path.as_str(), arg)) {
                    unknown.push(format!("{path}: {call}({arg})"));
                }
            }
        }
    }
    if unknown.is_empty() {
        Ok(keys)
    } else {
        Err(unknown)
    }
}

/// Was an `sources` nicht stimmt: Schlüssel in keiner oder in mehreren Listen, unklare Aufrufe.
fn problems(sources: &[Source]) -> Vec<String> {
    let keys = match setting_keys(sources) {
        Ok(keys) => keys,
        Err(unknown) => return unknown,
    };
    let lists = [DEVICE_SETTINGS, SHARED_SETTINGS, LIBRARY_SETTINGS];
    keys.iter()
        .filter_map(|(key, place)| {
            let n = lists.iter().filter(|l| l.contains(&key.as_str())).count();
            (n != 1).then(|| format!("{key} ({place}): in {n} Listen"))
        })
        .collect()
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<Source>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        let rel = path.strip_prefix(root).unwrap();
        let rel = rel.to_string_lossy().replace('\\', "/");
        if path.is_dir() {
            collect(root, &path, out);
        } else if [".rs", ".ts", ".tsx"].iter().any(|x| rel.ends_with(x))
            && !rel.contains(".test.")
            && !rel.ends_with("setting_keys.rs")
        {
            out.push((rel, std::fs::read_to_string(&path).unwrap()));
        }
    }
}

/// Quelltexte aller Crates, der App und der Oberfläche, ohne Tests.
fn sources() -> Vec<Source> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut out = Vec::new();
    collect(root, &root.join("src"), &mut out);
    collect(root, &root.join("src-tauri/src"), &mut out);
    for krate in std::fs::read_dir(root.join("crates")).unwrap() {
        collect(root, &krate.unwrap().path().join("src"), &mut out);
    }
    out
}

/// Schlägt das an, ist eine Einstellung neu: In `weile_core::library` in genau eine der Listen
/// eintragen.
#[test]
fn every_setting_key_is_classified() {
    let sources = sources();
    assert_eq!(problems(&sources), Vec::<String>::new());
    // Die Suche findet wirklich etwas, auf jeder Seite.
    let keys = setting_keys(&sources).unwrap();
    for key in [
        "backupDir",
        "secondBackupDir",
        "libraryId",
        "mailInbox",
        "mailInboxStatus",
        "exportDir",
        "agentToken",
        "quickNoteShortcut",
        "reminders",
        "contextWindowHours",
        "tasks.layout",
        "graphView",
    ] {
        assert!(keys.contains_key(key), "{key} nicht gefunden");
    }
}

#[test]
fn each_key_is_in_one_list_only() {
    let mut seen = BTreeSet::new();
    for key in [DEVICE_SETTINGS, SHARED_SETTINGS, LIBRARY_SETTINGS].concat() {
        assert!(seen.insert(key), "{key} doppelt");
    }
}

/// Ein neuer Schlüssel fällt auf, wie immer er benutzt wird.
#[test]
fn a_new_key_is_noticed() {
    for (path, text, expected) in [
        ("src/x.ts", "api.getSetting('neu')", "neu ("),
        (
            "src/x.ts",
            "api.setSetting<A<B>>(\n  \"neu\",\n  1)",
            "neu (",
        ),
        (
            "src/x.ts",
            "const X = 'neu';\napi.setSetting(X, 1)",
            "neu (",
        ),
        ("src/x.ts", "export const X_SETTING = 'neu';", "neu ("),
        (
            "src/x.ts",
            "api.getSetting(name)",
            "src/x.ts: getSetting(name)",
        ),
        ("a.rs", "s.get_setting(\"neu\")?;", "neu ("),
        (
            "a.rs",
            "pub const DIR: &str =\n    \"neu\";\ns.set_setting(a::DIR, &v)",
            "neu (",
        ),
        ("a.rs", "const KEY_X: &str = \"neu\";", "neu ("),
        (
            "a.rs",
            "s.get_setting(&f(a, b))",
            "a.rs: get_setting(&f(a, b))",
        ),
        // Auch hinter einem Testmodul.
        (
            "a.rs",
            "#[cfg(test)]\nmod tests {\n    s.get_setting(\"egal\");\n}\ns.get_setting(\"neu\")",
            "neu (",
        ),
    ] {
        let found = problems(&[(path.into(), text.into())]);
        assert_eq!(found.len(), 1, "{text}: {found:?}");
        assert!(found[0].starts_with(expected), "{text}: {found:?}");
    }
    let known = [(
        "a.rs".to_string(),
        "s.get_setting(\"language\")".to_string(),
    )];
    assert_eq!(problems(&known), Vec::<String>::new());
}
