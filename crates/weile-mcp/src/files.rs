//! Anhänge für Agenten: lesen (`read_attachment`) und an Dokumente hängen (`attach_file`).
//!
//! **Lesen** (Freigabe `allow_files_read`): nur Anhänge, auf die ein für Agenten sichtbares
//! Dokument (nicht privat, nicht im Papierkorb) im aktuellen Stand verweist, und nur bis
//! [`MAX_READ`]. Bilder, die Sprachmodelle verstehen, gehen als Bild hinaus, Textdateien als
//! Text, alles andere (z. B. PDF) als eingebettete Ressource; was der Client daraus macht, liegt
//! bei ihm.
//!
//! **Anhängen** (Freigabe `allow_files`): Ein Agent kann den Inhalt einer großen Datei nicht als
//! Text erzeugen (Base64, Zeichen für Zeichen). Darum zwei Wege: kleiner Inhalt direkt (bis
//! [`MAX_INLINE`]) oder ein Pfad, aber **nur innerhalb des Ordners, den der Nutzer dafür
//! freigegeben hat**. Der Pfad wird aufgelöst (`canonicalize`, also auch symbolische Links) und
//! muss danach noch im Ordner liegen; sonst könnte ein Agent jede Datei des Nutzers (z. B.
//! SSH-Schlüssel) in die Notizen und damit zu sich holen.

use std::path::{Path, PathBuf};

use base64::Engine;
use rmcp::model::{CallToolResult, ContentBlock as Content, ResourceContents};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};
use weile_core::attachments::{self, block_kind, guess_mime, PreparedFile, URL_PREFIX};
use weile_core::{Block, Store};

use crate::edit::{path_of, siblings, text_editable};
use crate::tools::{err, title, visible_meta};

/// Größter Anhang, den ein Agent lesen kann.
pub const MAX_READ: i64 = 10 * 1024 * 1024;
/// Größter Inhalt, den ein Agent direkt mitschicken kann (Base64 oder Text).
pub const MAX_INLINE: usize = 10 * 1024 * 1024;
/// Längster Text einer Textdatei in der Ausgabe.
const MAX_TEXT_CHARS: usize = 100_000;
/// Bildformate, die Sprachmodelle verstehen (die anderen gehen als Ressource hinaus).
const IMAGES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct ReadAttachmentArgs {
    /// ID of the attachment: the part after `attachment:` in `read_note`, e.g. in
    /// `[Image: photo.jpg](attachment:ID)`.
    pub id: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
pub struct AttachFileArgs {
    /// ID of the note or topic the file is added to.
    pub document_id: String,
    /// File name with extension, e.g. `report.csv`. Required with `content_base64` and `text`;
    /// with `path`, the file's own name is used unless given.
    pub name: Option<String>,
    /// The file's content, Base64-encoded (at most 10 MB). Give exactly one of
    /// `content_base64`, `text` and `path`.
    pub content_base64: Option<String>,
    /// The content of a text file (CSV, Markdown, SVG …), at most 10 MB.
    pub text: Option<String>,
    /// Path of a file in the folder the user has shared with agents in Weile (absolute, or
    /// relative to that folder). Files outside it are refused.
    pub path: Option<String>,
    /// Optional caption shown under the file.
    pub caption: Option<String>,
    /// Insert the file after this block (ID from `read_note` with `block_ids: true`); without
    /// it, at the end of the document.
    pub after_block_id: Option<String>,
}

/// Eine Datei, die ein Agent anhängen will, schon gelesen (außerhalb der Datenbanksperre).
pub struct Source {
    pub name: String,
    pub bytes: Vec<u8>,
}

fn hash_arg(id: &str) -> &str {
    let id = id.trim();
    id.strip_prefix(URL_PREFIX).unwrap_or(id)
}

fn size_text(n: i64) -> String {
    if n < 1024 {
        format!("{n} bytes")
    } else if n < 1024 * 1024 {
        format!("{:.0} KB", n as f64 / 1024.0)
    } else {
        format!("{:.1} MB", n as f64 / 1024.0 / 1024.0)
    }
}

/// Liest einen Anhang für einen Agenten. Erster Inhalt: Beschreibung (mit Dokument-IDs fürs
/// Protokoll), zweiter: die Datei.
pub fn read_attachment(store: &Store, a: ReadAttachmentArgs) -> Result<CallToolResult, String> {
    let hash = hash_arg(&a.id);
    let not_found = || format!("Not found: attachment {hash}");
    // Nur über ein sichtbares Dokument: Anhänge privater Notizen bleiben verborgen.
    let docs: Vec<_> = store
        .documents_with_attachment(hash)
        .map_err(err)?
        .into_iter()
        .filter_map(|id| visible_meta(store, &id).ok())
        .collect();
    if docs.is_empty() {
        return Err(not_found());
    }
    let (att, path) = store.attachment_path(hash).map_err(|_| not_found())?;
    if att.size > MAX_READ {
        return Err(format!(
            "“{}” is too large for agents ({}, at most {}).",
            att.name,
            size_text(att.size),
            size_text(MAX_READ)
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("Could not read “{}”: {e}", att.name))?;
    let in_docs: Vec<String> = docs
        .iter()
        .map(|m| format!("**{}** (`{}`)", title(m), m.id))
        .collect();
    let mut header = format!(
        "**{}** · {} · {} · attachment: `{hash}`\nIn: {}",
        att.name,
        att.mime,
        size_text(att.size),
        in_docs.join(", ")
    );
    let kind = block_kind(&att.mime, &att.name);
    let body = if IMAGES.contains(&att.mime.as_str()) {
        Content::image(B64.encode(&bytes), att.mime.clone())
    } else if kind == "textFile" && att.mime != "image/svg+xml" {
        match String::from_utf8(bytes) {
            Ok(mut text) => {
                if text.chars().count() > MAX_TEXT_CHARS {
                    text = weile_core::blocks::truncate(&text, MAX_TEXT_CHARS);
                    header.push_str(&format!(
                        "\n(Text truncated to {MAX_TEXT_CHARS} characters.)"
                    ));
                }
                Content::text(text)
            }
            Err(e) => blob(hash, &att.mime, &e.into_bytes()),
        }
    } else {
        blob(hash, &att.mime, &bytes)
    };
    Ok(CallToolResult::success(vec![Content::text(header), body]))
}

fn blob(hash: &str, mime: &str, bytes: &[u8]) -> Content {
    Content::resource(
        ResourceContents::blob(B64.encode(bytes), format!("{URL_PREFIX}{hash}"))
            .with_mime_type(mime),
    )
}

/// Liest, was ein Agent anhängen will, und prüft Größe und Ordner. Ohne Datenbank, damit das
/// Lesen großer Dateien die App nicht aufhält.
pub fn load_source(a: &AttachFileArgs, import_dir: Option<&Path>) -> Result<Source, String> {
    let given = [
        a.content_base64.is_some(),
        a.text.is_some(),
        a.path.is_some(),
    ];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err("Give exactly one of `content_base64`, `text` and `path`.".into());
    }
    let name = a
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(String::from);
    if let Some(path) = &a.path {
        let file = shared_file(path, import_dir)?;
        let meta = std::fs::metadata(&file).map_err(|e| format!("Could not read the file: {e}"))?;
        if meta.len() as usize > attachments::MAX_SIZE {
            return Err(format!(
                "The file is too large (at most {} MB).",
                attachments::MAX_SIZE / 1024 / 1024
            ));
        }
        let bytes = std::fs::read(&file).map_err(|e| format!("Could not read the file: {e}"))?;
        let name = name.unwrap_or_else(|| {
            file.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".into())
        });
        return Ok(Source { name, bytes });
    }
    let name = name.ok_or("Give a file `name` with an extension, e.g. `report.csv`.")?;
    let bytes = if let Some(b64) = &a.content_base64 {
        // Base64 ist etwa 4/3 so lang wie der Inhalt.
        if b64.len() > MAX_INLINE / 3 * 4 + 4 {
            return Err(too_large_inline());
        }
        let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        B64.decode(clean.as_bytes())
            .map_err(|e| format!("`content_base64` is not valid Base64: {e}"))?
    } else {
        a.text.clone().unwrap_or_default().into_bytes()
    };
    if bytes.len() > MAX_INLINE {
        return Err(too_large_inline());
    }
    if bytes.is_empty() {
        return Err("The file is empty.".into());
    }
    Ok(Source { name, bytes })
}

fn too_large_inline() -> String {
    format!(
        "Content given directly can be at most {} MB. For larger files, use `path` with a file \
         in the folder the user has shared with agents.",
        MAX_INLINE / 1024 / 1024
    )
}

/// Pfad einer Datei im freigegebenen Ordner, nach Auflösen symbolischer Links.
fn shared_file(path: &str, import_dir: Option<&Path>) -> Result<PathBuf, String> {
    let dir = import_dir.ok_or(
        "No folder is shared with agents in Weile (Settings → Access for AI agents), so files \
         cannot be added by path. Ask the user to share one, or give small files as \
         `content_base64` or `text`.",
    )?;
    let dir = dir
        .canonicalize()
        .map_err(|_| "The folder shared with agents does not exist any more.".to_string())?;
    let given = Path::new(path.trim());
    let joined = if given.is_absolute() {
        given.to_path_buf()
    } else {
        dir.join(given)
    };
    let outside = || {
        format!(
            "Only files in the folder shared with agents can be added: {}",
            dir.display()
        )
    };
    let file = joined.canonicalize().map_err(|_| {
        if joined.starts_with(&dir) {
            format!("Not found: {}", joined.display())
        } else {
            outside()
        }
    })?;
    if !file.starts_with(&dir) {
        return Err(outside());
    }
    if !file.is_file() {
        return Err(format!("Not a file: {}", file.display()));
    }
    Ok(file)
}

/// Hasht die Datei und schreibt sie in den Ordner der Anhänge `dir`, wie [`load_source`] ohne
/// Datenbank.
pub fn write_file(dir: &Path, src: &Source) -> Result<PreparedFile, String> {
    let mime = guess_mime(&attachments::extension(&src.name));
    PreparedFile::write(dir, &src.name, mime, &src.bytes).map_err(err)
}

/// Nimmt die geschriebene Datei ([`write_file`]) auf und hängt sie als Block namens `name` an das
/// Dokument.
pub fn attach_file(
    store: &mut Store,
    a: AttachFileArgs,
    name: &str,
    file: PreparedFile,
    is_open: &dyn Fn(&str) -> bool,
    now: i64,
) -> Result<(String, String), String> {
    let meta = text_editable(store, &a.document_id, is_open)?;
    let mut blocks = store.get_document(&a.document_id).map_err(err)?.blocks;
    let at = match a.after_block_id.as_deref() {
        Some(id) => Some(path_of(&blocks, id).ok_or_else(|| {
            format!(
                "No block `{id}` in this document. Read it again with `read_note` and \
                 `block_ids: true`."
            )
        })?),
        None => None,
    };
    let added = store.add_prepared(file, now).map_err(err)?;
    let kind = block_kind(&added.attachment.mime, name);
    let block = Block {
        id: uuid::Uuid::now_v7().to_string(),
        kind: kind.into(),
        props: serde_json::json!({
            "url": added.url,
            "name": name,
            "caption": a.caption.as_deref().map(str::trim).unwrap_or(""),
        }),
        content: None,
        children: Vec::new(),
    };
    match at {
        Some(path) => {
            let i = *path.last().expect("Pfad");
            siblings(&mut blocks, &path).insert(i + 1, block);
        }
        None => blocks.push(block),
    }
    store
        .as_agent(|s| s.save_document(&a.document_id, &blocks, now))
        .map_err(err)?;
    let hash = &added.attachment.hash;
    Ok((
        format!(
            "Attached **{}** ({}, {}) to **{}** · id: `{}` · attachment: `{hash}`. The previous \
             state stays in the history.",
            name,
            added.attachment.mime,
            size_text(added.attachment.size),
            title(&meta),
            meta.id
        ),
        a.document_id,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T0: i64 = 1_796_823_000_000;

    /// Leerer Ordner im Temp-Verzeichnis, wird beim Ende gelöscht.
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("weile-mcp-{name}-{}", uuid::Uuid::now_v7()));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn closed(_: &str) -> bool {
        false
    }

    fn para(id: &str, text: &str) -> Block {
        Block {
            id: id.into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(json!([{ "type": "text", "text": text, "styles": {} }])),
            children: vec![],
        }
    }

    /// Store mit Anhangsordner und einer Notiz „Planung“ (Block `a`).
    fn store(files: &Dir) -> (Store, String) {
        let mut s = Store::open_in_memory()
            .unwrap()
            .with_attachments_dir(files.0.join("attachments"));
        let m = s.create_document(T0, "Europe/Berlin", Some(T0)).unwrap();
        s.set_title(&m.id, "Planung", T0).unwrap();
        s.save_document(&m.id, &[para("a", "Erstens")], T0).unwrap();
        (s, m.id)
    }

    fn args(doc: &str, v: serde_json::Value) -> AttachFileArgs {
        let mut v = v;
        v["document_id"] = json!(doc);
        serde_json::from_value(v).unwrap()
    }

    fn attach(s: &mut Store, a: AttachFileArgs, dir: Option<&Path>) -> Result<String, String> {
        let src = load_source(&a, dir)?;
        let file = write_file(s.attachments_dir().unwrap(), &src)?;
        attach_file(s, a, &src.name, file, &closed, T0 + 1).map(|(out, _)| out)
    }

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 1, 2, 3];

    #[test]
    fn attach_inline_content_and_read_it_back() {
        let tmp = Dir::new("inline");
        let (mut s, doc) = store(&tmp);
        let out = attach(
            &mut s,
            args(&doc, json!({ "name": "bild.png", "content_base64": B64.encode(PNG), "caption": "Plan", "after_block_id": "a" })),
            None,
        )
        .unwrap();
        assert!(
            out.starts_with("Attached **bild.png** (image/png, 11 bytes) to **Planung**"),
            "{out}"
        );
        attach(
            &mut s,
            args(&doc, json!({ "name": "liste.csv", "text": "a;b\n1;2" })),
            None,
        )
        .unwrap();
        let d = s.get_document(&doc).unwrap();
        let kinds: Vec<&str> = d.blocks.iter().map(|b| b.kind.as_str()).collect();
        assert_eq!(kinds, ["paragraph", "image", "textFile"]);
        assert_eq!(d.blocks[1].props["caption"], "Plan");
        assert_eq!(d.meta.agent_changed_at, Some(T0 + 1));
        let url = d.blocks[1].props["url"].as_str().unwrap().to_string();
        let hash = attachments::hash_of_url(&url).unwrap().to_string();

        // Bild zurück als Bild, mit dem Dokument in der Beschreibung (fürs Protokoll).
        let r = read_attachment(&s, ReadAttachmentArgs { id: url.clone() }).unwrap();
        let v = serde_json::to_value(&r).unwrap();
        let header = v["content"][0]["text"].as_str().unwrap();
        assert!(
            header.contains("**bild.png** · image/png") && header.contains(&doc),
            "{header}"
        );
        assert_eq!(v["content"][1]["type"], "image");
        assert_eq!(v["content"][1]["data"], B64.encode(PNG));
        // Text als Text.
        let csv = attachments::hash_of_url(d.blocks[2].props["url"].as_str().unwrap()).unwrap();
        let v = serde_json::to_value(
            read_attachment(&s, ReadAttachmentArgs { id: csv.into() }).unwrap(),
        )
        .unwrap();
        assert_eq!(v["content"][1]["text"], "a;b\n1;2");
        // Unbekannt oder nicht verwendet: nicht gefunden.
        assert!(read_attachment(&s, ReadAttachmentArgs { id: "0".repeat(64) }).is_err());
        assert!(read_attachment(&s, ReadAttachmentArgs { id: "../x".into() }).is_err());
        let _ = hash;
    }

    #[test]
    fn pdf_goes_out_as_resource_and_private_documents_hide_their_files() {
        let tmp = Dir::new("pdf");
        let (mut s, doc) = store(&tmp);
        attach(
            &mut s,
            args(
                &doc,
                json!({ "name": "brief.pdf", "content_base64": B64.encode(b"%PDF-1.4 x") }),
            ),
            None,
        )
        .unwrap();
        let url = s.get_document(&doc).unwrap().blocks[1].props["url"]
            .as_str()
            .unwrap()
            .to_string();
        let v = serde_json::to_value(
            read_attachment(&s, ReadAttachmentArgs { id: url.clone() }).unwrap(),
        )
        .unwrap();
        assert_eq!(v["content"][1]["type"], "resource");
        assert_eq!(v["content"][1]["resource"]["mimeType"], "application/pdf");
        assert_eq!(
            v["content"][1]["resource"]["blob"],
            B64.encode(b"%PDF-1.4 x")
        );

        // Mit #privat ist das Dokument und damit die Datei verborgen.
        let mut blocks = s.get_document(&doc).unwrap().blocks;
        blocks.push(Block {
            id: "p".into(),
            kind: "paragraph".into(),
            props: json!({}),
            content: Some(json!([{ "type": "tag", "props": { "name": "privat" } }])),
            children: vec![],
        });
        s.save_document(&doc, &blocks, T0 + 2).unwrap();
        let e = read_attachment(&s, ReadAttachmentArgs { id: url }).unwrap_err();
        assert!(e.starts_with("Not found: attachment"), "{e}");
    }

    #[test]
    fn paths_only_from_the_shared_folder() {
        let tmp = Dir::new("paths");
        let (mut s, doc) = store(&tmp);
        let shared = tmp.0.join("freigegeben");
        std::fs::create_dir_all(shared.join("unter")).unwrap();
        std::fs::write(shared.join("unter/foto.png"), PNG).unwrap();
        let secret = tmp.0.join("geheim.txt");
        std::fs::write(&secret, "id_rsa").unwrap();

        // Ohne freigegebenen Ordner kein Pfad.
        let e = attach(
            &mut s,
            args(&doc, json!({ "path": shared.join("unter/foto.png") })),
            None,
        )
        .unwrap_err();
        assert!(e.starts_with("No folder is shared"), "{e}");
        // Relativ und absolut im Ordner: geht, Name aus der Datei.
        let out = attach(
            &mut s,
            args(&doc, json!({ "path": "unter/foto.png" })),
            Some(&shared),
        )
        .unwrap();
        assert!(out.starts_with("Attached **foto.png**"), "{out}");
        attach(
            &mut s,
            args(
                &doc,
                json!({ "path": shared.join("unter/foto.png"), "name": "plan.png" }),
            ),
            Some(&shared),
        )
        .unwrap();
        // Außerhalb: absolut, mit .. und über einen symbolischen Link.
        for p in [
            secret.to_string_lossy().into_owned(),
            "../geheim.txt".into(),
            "unter/../../geheim.txt".into(),
        ] {
            let e = attach(&mut s, args(&doc, json!({ "path": p })), Some(&shared)).unwrap_err();
            assert!(
                e.starts_with("Only files in the folder shared with agents"),
                "{p}: {e}"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&secret, shared.join("link.txt")).unwrap();
            let e = attach(
                &mut s,
                args(&doc, json!({ "path": "link.txt" })),
                Some(&shared),
            )
            .unwrap_err();
            assert!(
                e.starts_with("Only files in the folder shared with agents"),
                "{e}"
            );
        }
        let e = attach(
            &mut s,
            args(&doc, json!({ "path": "unter" })),
            Some(&shared),
        )
        .unwrap_err();
        assert!(e.starts_with("Not a file"), "{e}");
        let e = attach(
            &mut s,
            args(&doc, json!({ "path": "fehlt.png" })),
            Some(&shared),
        )
        .unwrap_err();
        assert!(e.starts_with("Not found"), "{e}");
        // Nur die beiden erlaubten Dateien hängen am Dokument.
        assert_eq!(s.get_document(&doc).unwrap().blocks.len(), 3);
    }

    #[test]
    fn refuses_bad_requests() {
        let tmp = Dir::new("bad");
        let (mut s, doc) = store(&tmp);
        for (v, want) in [
            (json!({ "name": "a.txt" }), "Give exactly one of"),
            (
                json!({ "name": "a.txt", "text": "x", "content_base64": "eA==" }),
                "Give exactly one of",
            ),
            (json!({ "text": "x" }), "Give a file `name`"),
            (
                json!({ "name": "a.bin", "content_base64": "%%%" }),
                "`content_base64` is not valid",
            ),
            (json!({ "name": "a.txt", "text": "" }), "The file is empty"),
            (
                json!({ "name": "a.txt", "text": "x", "after_block_id": "fehlt" }),
                "No block `fehlt`",
            ),
        ] {
            let e = attach(&mut s, args(&doc, v.clone()), None).unwrap_err();
            assert!(e.starts_with(want), "{v}: {e}");
        }
        let big = "x".repeat(MAX_INLINE + 1);
        let e = attach(
            &mut s,
            args(&doc, json!({ "name": "a.txt", "text": big })),
            None,
        )
        .unwrap_err();
        assert!(
            e.starts_with("Content given directly can be at most 10 MB"),
            "{e}"
        );
        let a = args(&doc, json!({ "name": "a.txt", "text": "x" }));
        let src = load_source(&a, None).unwrap();
        let file = write_file(s.attachments_dir().unwrap(), &src).unwrap();
        let open = |id: &str| id == doc;
        assert_eq!(
            attach_file(&mut s, a, &src.name, file, &open, T0).unwrap_err(),
            crate::edit::OPEN_IN_APP
        );
        assert_eq!(s.get_document(&doc).unwrap().blocks.len(), 1);
    }
}
