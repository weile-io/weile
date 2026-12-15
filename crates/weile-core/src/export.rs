//! Export in einen Ordner: `json/` (verlustfrei, mit Historie; Personen unter `json/personen/`),
//! `markdown/` (lesbar), `anhaenge/` (Dateien, auf die JSON oder Markdown verweisen) und
//! `personen.vcf` (vCard, vom Frontend erzeugt).

use crate::tr;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::attachments::{is_hash, URL_PREFIX};
use crate::model::ExportFile;
use crate::{Error, Result, Store};

/// Unterordner des Exports mit den Anhängen.
pub const ATTACHMENTS_FOLDER: &str = "anhaenge";

/// Alle `attachment:<sha256>` in einem Text (JSON oder Markdown).
fn attachment_hashes(text: &str, out: &mut BTreeSet<String>) {
    for (i, _) in text.match_indices(URL_PREFIX) {
        let rest = &text[i + URL_PREFIX.len()..];
        if let Some(h) = rest.get(..64).filter(|h| is_hash(h)) {
            out.insert(h.to_string());
        }
    }
}

/// Kopiert die Anhänge nach `dir/anhaenge/<sha256>.<endung>` und gibt je Hash den Dateinamen
/// zurück. Fehlt eine Datei (oder ist kein Ordner für Anhänge eingerichtet), fehlt sie auch hier.
fn copy_attachments(
    store: &Store,
    dir: &Path,
    hashes: &BTreeSet<String>,
) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for h in hashes {
        let Ok((_, src)) = store.attachment_path(h) else {
            continue;
        };
        let name = match src.extension().and_then(|e| e.to_str()) {
            Some(ext) => format!("{h}.{ext}"),
            None => h.clone(),
        };
        let adir = dir.join(ATTACHMENTS_FOLDER);
        fs::create_dir_all(&adir)?;
        fs::copy(&src, adir.join(&name))?;
        out.insert(h.clone(), name);
    }
    Ok(out)
}

/// Ersetzt `attachment:<sha256>` durch den relativen Pfad der kopierten Datei.
fn link_attachments(markdown: &str, files: &BTreeMap<String, String>) -> String {
    let mut text = markdown.to_string();
    for (h, name) in files {
        text = text.replace(
            &format!("{URL_PREFIX}{h}"),
            &format!("../{ATTACHMENTS_FOLDER}/{name}"),
        );
    }
    text
}

/// Datei-/Ordnername ohne Pfadanteile und ohne Zeichen, die unter Windows, macOS oder Linux Probleme machen.
pub fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && !name.ends_with('.')
        && !name.ends_with(' ')
        && !name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
}

/// Schreibt den Export nach `base/folder` (bei Kollision `folder-2`, `folder-3`, …) und gibt den Ordner zurück.
///
/// JSON wird für **alle** nicht gelöschten Dokumente geschrieben (Dateiname aus `files`, sonst die ID)
/// und für alle Personen außerhalb des Papierkorbs (`json/personen/<id>.json`);
/// Markdown genau für die übergebenen Dateien; `personen.vcf`, wenn `vcard` gesetzt ist.
pub fn write_export(
    store: &Store,
    base: &Path,
    folder: &str,
    files: &[ExportFile],
    vcard: Option<&str>,
) -> Result<PathBuf> {
    if !is_safe_name(folder) {
        return Err(Error::Invalid(tr!(
            "Ordnername {folder:?}",
            "Folder name {folder:?}"
        )));
    }
    let mut seen = HashSet::new();
    for f in files {
        if !is_safe_name(&f.name) {
            return Err(Error::Invalid(tr!(
                "Dateiname {:?}",
                "File name {:?}",
                f.name
            )));
        }
        if !seen.insert(f.name.to_lowercase()) {
            return Err(Error::Invalid(tr!(
                "Dateiname doppelt: {:?}",
                "Duplicate file name: {:?}",
                f.name
            )));
        }
    }
    let names: HashMap<&str, &str> = files
        .iter()
        .map(|f| (f.id.as_str(), f.name.as_str()))
        .collect();

    fs::create_dir_all(base)?;
    let mut dir = base.join(folder);
    let mut n = 2;
    while dir.exists() {
        dir = base.join(format!("{folder}-{n}"));
        n += 1;
    }
    fs::create_dir_all(dir.join("json"))?;
    fs::create_dir_all(dir.join("markdown"))?;

    // Anhänge: alles, worauf das JSON (auch frühere Fassungen) oder das Markdown verweist.
    let mut hashes = BTreeSet::new();
    for meta in store.list_documents(None, None, None)? {
        let name = names
            .get(meta.id.as_str())
            .copied()
            .unwrap_or(meta.id.as_str());
        let doc = store.export_document(&meta.id)?;
        let json = serde_json::to_string_pretty(&doc)?;
        attachment_hashes(&json, &mut hashes);
        fs::write(dir.join("json").join(format!("{name}.json")), json)?;
    }
    for f in files {
        attachment_hashes(&f.markdown, &mut hashes);
    }
    let copied = copy_attachments(store, &dir, &hashes)?;
    for f in files {
        fs::write(
            dir.join("markdown").join(format!("{}.md", f.name)),
            link_attachments(&f.markdown, &copied),
        )?;
    }
    let people = store.list_people(None, None)?;
    if !people.is_empty() {
        let pdir = dir.join("json").join("personen");
        fs::create_dir_all(&pdir)?;
        for p in people {
            fs::write(
                pdir.join(format!("{}.json", p.id)),
                serde_json::to_vec_pretty(&store.export_person(&p.id)?)?,
            )?;
        }
    }
    if let Some(v) = vcard.filter(|v| !v.is_empty()) {
        fs::write(dir.join("personen.vcf"), v)?;
    }
    Ok(dir)
}

/// Schreibt eine einzelne Textdatei nach `base/name`; bei Kollision `name-2.ext`, … .
/// Gibt den Pfad zurück.
pub fn write_file(base: &Path, name: &str, text: &str) -> Result<PathBuf> {
    if !is_safe_name(name) {
        return Err(Error::Invalid(tr!(
            "Dateiname {name:?}",
            "File name {name:?}"
        )));
    }
    fs::create_dir_all(base)?;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let mut path = base.join(name);
    let mut n = 2;
    while path.exists() {
        path = base.join(format!("{stem}-{n}{ext}"));
        n += 1;
    }
    fs::write(&path, text)?;
    Ok(path)
}
