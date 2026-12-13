//! Export in einen Ordner: `json/` (verlustfrei, mit Historie; Personen unter `json/personen/`),
//! `markdown/` (lesbar) und `personen.vcf` (vCard, vom Frontend erzeugt).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::ExportFile;
use crate::{Error, Result, Store};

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
        return Err(Error::Invalid(format!("Ordnername {folder:?}")));
    }
    let mut seen = HashSet::new();
    for f in files {
        if !is_safe_name(&f.name) {
            return Err(Error::Invalid(format!("Dateiname {:?}", f.name)));
        }
        if !seen.insert(f.name.to_lowercase()) {
            return Err(Error::Invalid(format!("Dateiname doppelt: {:?}", f.name)));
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

    for meta in store.list_documents(None, None, None)? {
        let name = names
            .get(meta.id.as_str())
            .copied()
            .unwrap_or(meta.id.as_str());
        let doc = store.export_document(&meta.id)?;
        fs::write(
            dir.join("json").join(format!("{name}.json")),
            serde_json::to_vec_pretty(&doc)?,
        )?;
    }
    for f in files {
        fs::write(
            dir.join("markdown").join(format!("{}.md", f.name)),
            &f.markdown,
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
        return Err(Error::Invalid(format!("Dateiname {name:?}")));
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
