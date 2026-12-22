//! Anhänge (ARCHITECTURE.md 6.11, F23).
//!
//! - Dateien liegen unveränderlich unter `<attachments>/<ab>/<sha256>.<endung>`; Doppeltes liegt
//!   nur einmal da. Erst die Datei schreiben (über eine Temporärdatei in [`PART_DIR`] und
//!   Umbenennen), dann den Datenbankeintrag. Hashen und Schreiben brauchen den `Store` nicht
//!   ([`PreparedFile`]).
//! - Blöcke verweisen mit `url = "attachment:<sha256>"`. Alte Fassungen verweisen dauerhaft auf
//!   den richtigen Inhalt.
//! - Eine Datei wird erst gelöscht, wenn kein Block und keine Fassung mehr auf sie verweist
//!   (nach dem endgültigen Löschen von Dokumenten, siehe [`crate::Store::gc_attachments`]; im
//!   Verbund erst nach vollständigem Abgleich, siehe [`crate::Store::gc_attachments_synced`]).

use crate::tr;
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::in_use::InUse;
use crate::sync::log::ChangeKind;
use crate::sync::sets;
use crate::{Error, Result};

/// Präfix der Block-URL für Anhänge.
pub const URL_PREFIX: &str = "attachment:";
/// Größter Anhang (die Datei geht als Ganzes durch den Speicher).
pub const MAX_SIZE: usize = 512 * 1024 * 1024;
/// Unterordner der Anhänge für alles, was noch nicht fertig abgelegt ist. Kommt nie in Sicherungen und Kopien.
pub const PART_DIR: &str = ".part";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub hash: String,
    pub name: String,
    pub mime: String,
    pub size: i64,
    pub created_at: i64,
}

/// Ergebnis von [`crate::Store::add_attachment`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "AddedAttachment"))]
#[serde(rename_all = "camelCase")]
pub struct Added {
    pub attachment: Attachment,
    /// `attachment:<hash>`, für die `url` des Blocks.
    pub url: String,
    /// Aufnahmezeit aus EXIF, z. B. `2024-07-14T18:22:05` (Ortszeit der Kamera) oder mit
    /// Versatz `2024-07-14T18:22:05+02:00`, falls die Kamera ihn mitschreibt.
    pub taken_at: Option<String>,
}

/// Ist `s` ein SHA-256 in Hex (Kleinbuchstaben)? Schützt Pfade vor fremden Namen.
pub fn is_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Hash aus einer Block-URL `attachment:<hash>`.
pub fn hash_of_url(url: &str) -> Option<&str> {
    url.strip_prefix(URL_PREFIX).filter(|h| is_hash(h))
}

/// Endung aus dem Dateinamen: Kleinbuchstaben und Ziffern, höchstens 10 Zeichen, sonst `bin`.
pub fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| !e.is_empty() && e.len() <= 10 && e.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or_else(|| "bin".into())
}

/// MIME-Typ aus der Endung, falls der Browser keinen geliefert hat.
pub fn guess_mime(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "flac" => "audio/flac",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "txt" | "log" => "text/plain",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "ts" | "tsx" | "rs" | "py" | "java" | "kt" | "go" | "c" | "h" | "cpp" | "sh" | "sql"
        | "yaml" | "yml" | "toml" | "ini" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Welcher Block eine Datei zeigt; dieselben Regeln wie `fileKind` in `src/lib/attachments.ts`.
pub fn block_kind(mime: &str, name: &str) -> &'static str {
    let ext = extension(name);
    let e = ext.as_str();
    const TEXT: &[&str] = &[
        "txt", "log", "md", "markdown", "csv", "tsv", "json", "xml", "yaml", "yml", "toml", "ini",
        "html", "htm", "css", "js", "mjs", "ts", "tsx", "jsx", "rs", "py", "java", "kt", "go", "c",
        "h", "cpp", "hpp", "sh", "sql", "swift", "rb", "php",
    ];
    const IMAGE: &[&str] = &[
        "png", "jpg", "jpeg", "gif", "webp", "svg", "heic", "heif", "avif", "bmp",
    ];
    if mime.starts_with("image/") || IMAGE.contains(&e) {
        "image"
    } else if mime.starts_with("video/") || ["mp4", "m4v", "mov", "webm"].contains(&e) {
        "video"
    } else if mime.starts_with("audio/")
        || ["mp3", "m4a", "wav", "ogg", "oga", "flac", "aac"].contains(&e)
    {
        "audio"
    } else if mime == "application/pdf" || e == "pdf" {
        "pdf"
    } else if mime.starts_with("text/")
        || mime == "application/json"
        || mime == "application/xml"
        || TEXT.contains(&e)
    {
        "textFile"
    } else {
        "file"
    }
}

/// Pfad einer Anhangsdatei.
pub fn file_path(dir: &Path, hash: &str, ext: &str) -> PathBuf {
    dir.join(&hash[..2]).join(format!("{hash}.{ext}"))
}

/// Aufnahmezeit aus EXIF (`DateTimeOriginal`, sonst `DateTime`), mit `OffsetTimeOriginal`.
pub fn exif_taken_at(bytes: &[u8]) -> Option<String> {
    use exif::{In, Tag, Value};
    let data = exif::Reader::new()
        .read_from_container(&mut std::io::Cursor::new(bytes))
        .ok()?;
    let ascii = |tag| match data.get_field(tag, In::PRIMARY).map(|f| &f.value) {
        Some(Value::Ascii(v)) => v
            .first()
            .map(|s| String::from_utf8_lossy(s).trim().to_string()),
        _ => None,
    };
    let raw = ascii(Tag::DateTimeOriginal).or_else(|| ascii(Tag::DateTime))?;
    // „2024:07:14 18:22:05“ → „2024-07-14T18:22:05“
    let b = raw.as_bytes();
    if b.len() < 19 || b[4] != b':' || b[7] != b':' || b[10] != b' ' || raw.starts_with("0000") {
        return None;
    }
    let iso = format!(
        "{}-{}-{}T{}",
        &raw[0..4],
        &raw[5..7],
        &raw[8..10],
        &raw[11..19]
    );
    let offset = ascii(Tag::OffsetTimeOriginal).filter(|o| {
        o.len() == 6 && (o.starts_with('+') || o.starts_with('-')) && o.as_bytes()[3] == b':'
    });
    Some(match offset {
        Some(o) => format!("{iso}{o}"),
        None => iso,
    })
}

/// SHA-256 einer Datei in Hex, gelesen in Stücken; schreibt die Bytes nebenbei nach `copy`. Ist
/// `stopped` gesetzt, endet es nach dem laufenden Stück mit `Error::Io` (`Interrupted`).
fn sha256_file(
    path: &Path,
    mut copy: Option<&mut std::fs::File>,
    stopped: &AtomicBool,
) -> Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        if stopped.load(Ordering::SeqCst) {
            return Err(std::io::Error::from(std::io::ErrorKind::Interrupted).into());
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        if let Some(out) = copy.as_mut() {
            out.write_all(&buf[..n])?;
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Empfangene Datei, deren SHA-256 geprüft ist, bereit zum Ablegen mit
/// [`crate::Store::place_attachment_file`]. Prüfen dauert bei großen Dateien und braucht den
/// `Store` nicht; das Ablegen ist nur noch ein Umbenennen.
///
/// Die Datei liegt so lange unter einem eigenen Namen in [`PART_DIR`]: Wer den alten Namen
/// beschreibt oder löscht, ändert die geprüfte nicht mehr. Wird sie nicht abgelegt, kommt sie beim
/// Fallenlassen dorthin zurück, wo sie herkam.
#[derive(Debug)]
pub struct CheckedFile {
    hash: String,
    file: PathBuf,
    origin: PathBuf,
    /// `file` ist eine Kopie (anderes Dateisystem): `origin` bleibt bis zum Ablegen.
    copied: bool,
    /// Der Anhang liegt am Ziel; `file` wird nicht mehr gebraucht.
    placed: bool,
}

impl CheckedFile {
    /// Prüft `src`; passt ihr SHA-256 nicht zu `hash`, kommt `Error::Invalid`, und `src` bleibt.
    /// `dir` ist der Ordner der Anhänge. Wird `stopped` gesetzt, endet die Prüfung bald mit
    /// `Error::Io` (`Interrupted`); auch dann bleibt `src`.
    pub fn check(dir: &Path, hash: &str, src: &Path, stopped: &AtomicBool) -> Result<CheckedFile> {
        Self::check_by(dir, hash, src, true, stopped)
    }

    /// `try_rename = false` tut so, als läge `src` auf einem anderen Dateisystem: Dann wird
    /// kopiert und die Kopie geprüft.
    fn check_by(
        dir: &Path,
        hash: &str,
        src: &Path,
        try_rename: bool,
        stopped: &AtomicBool,
    ) -> Result<CheckedFile> {
        if !is_hash(hash) {
            return Err(not_an_attachment(hash));
        }
        let parts = dir.join(PART_DIR);
        std::fs::create_dir_all(&parts)?;
        let mut checked = CheckedFile {
            hash: hash.to_string(),
            file: parts.join(temp_name(hash)),
            origin: src.to_path_buf(),
            copied: false,
            placed: false,
        };
        checked.copied = !try_rename || std::fs::rename(src, &checked.file).is_err();
        let got = if !checked.copied {
            sha256_file(&checked.file, None, stopped)?
        } else {
            let mut out = std::fs::File::create(&checked.file)?;
            let got = sha256_file(src, Some(&mut out), stopped)?;
            out.sync_all()?;
            got
        };
        if got != hash {
            return Err(Error::Invalid(tr!(
                "Die Datei passt nicht zum Anhang {hash}",
                "The file does not match attachment {hash}"
            )));
        }
        Ok(checked)
    }
}

impl Drop for CheckedFile {
    fn drop(&mut self) {
        // Liegt am alten Platz etwas, gilt das.
        if self.placed
            || self.copied
            || self.origin.exists()
            || std::fs::rename(&self.file, &self.origin).is_err()
        {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

/// Name in [`PART_DIR`] für eine Datei mit dem Inhalt `hash` in Arbeit.
fn temp_name(hash: &str) -> String {
    format!("{hash}.{}.tmp", uuid::Uuid::now_v7())
}

/// Neuer Anhang: schon gehasht und in den Ordner der Anhänge geschrieben ([`PART_DIR`]), bereit
/// für [`crate::Store::add_prepared`]. Beides dauert bei großen Dateien und braucht den `Store`
/// nicht. Wird er nicht aufgenommen, verschwindet die Datei beim Fallenlassen.
#[derive(Debug)]
pub struct PreparedFile {
    hash: String,
    name: String,
    mime: String,
    ext: String,
    size: i64,
    taken_at: Option<String>,
    file: PathBuf,
    /// Das Aufräumen beim Öffnen und beim Start des Abgleichs verschont die Datei.
    _in_use: InUse,
}

impl PreparedFile {
    /// `dir` ist der Ordner der Anhänge ([`crate::Store::attachments_dir`]).
    pub fn write(dir: &Path, name: &str, mime: &str, bytes: &[u8]) -> Result<PreparedFile> {
        if bytes.len() > MAX_SIZE {
            return Err(Error::Invalid(tr!(
                "„{name}“ ist zu groß (höchstens {} MB)",
                "“{name}” is too large (at most {} MB)",
                MAX_SIZE / 1024 / 1024
            )));
        }
        let hash = sha256_hex(bytes);
        let name = name.trim();
        let name = if name.is_empty() { "Datei" } else { name };
        let ext = extension(name);
        let mime = match mime.trim() {
            "" | "application/octet-stream" => guess_mime(&ext).to_string(),
            m => m.to_string(),
        };
        let parts = dir.join(PART_DIR);
        std::fs::create_dir_all(&parts)?;
        let file = parts.join(temp_name(&hash));
        let prepared = PreparedFile {
            _in_use: InUse::new(file.clone()),
            hash,
            name: name.to_string(),
            mime,
            ext,
            size: bytes.len() as i64,
            taken_at: exif_taken_at(bytes),
            file,
        };
        let mut f = std::fs::File::create(&prepared.file)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(prepared)
    }
}

impl Drop for PreparedFile {
    fn drop(&mut self) {
        // Aufgenommen ist sie nicht mehr hier.
        let _ = std::fs::remove_file(&self.file);
    }
}

fn not_an_attachment(hash: &str) -> Error {
    Error::Invalid(tr!("Kein Anhang: {hash}", "Not an attachment: {hash}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Siehe [`crate::Store::referenced_attachments`].
pub(crate) fn references_in(conn: &Connection) -> Result<BTreeSet<String>> {
    references_except(conn, &BTreeSet::new())
}

/// Wie [`references_in`], ohne die Verweise aus den Dokumenten `skip`.
pub(crate) fn references_except(
    conn: &Connection,
    skip: &BTreeSet<&str>,
) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    let mut stmt = conn.prepare(
        "SELECT document_id, props FROM blocks WHERE props LIKE '%attachment:%' \
         UNION ALL \
         SELECT document_id, props FROM block_versions WHERE props LIKE '%attachment:%'",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (document, props) = row?;
        if skip.contains(document.as_str()) {
            continue;
        }
        let mut rest = props.as_str();
        while let Some(i) = rest.find(URL_PREFIX) {
            rest = &rest[i + URL_PREFIX.len()..];
            if let Some(h) = rest.get(..64).filter(|h| is_hash(h)) {
                out.insert(h.to_string());
            }
        }
    }
    Ok(out)
}

/// Siehe [`crate::Store::missing_attachments`]; `dir` ist der Ordner der Anhänge.
pub(crate) fn missing_in(conn: &Connection, dir: Option<&Path>) -> Result<Vec<String>> {
    let Some(dir) = dir else {
        return Ok(Vec::new());
    };
    let mut stmt = conn.prepare(
        "SELECT u.url, a.ext FROM \
           (SELECT json_extract(props, '$.url') AS url FROM blocks \
              WHERE props LIKE '%attachment:%' \
            UNION SELECT json_extract(props, '$.url') FROM block_versions \
              WHERE props LIKE '%attachment:%') u \
         LEFT JOIN attachments a ON a.hash = substr(u.url, 12) \
         WHERE u.url LIKE 'attachment:%' ORDER BY u.url",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (url, ext) = row?;
        let Some(hash) = hash_of_url(&url) else {
            continue;
        };
        let present = ext.is_some_and(|ext| file_path(dir, hash, &ext).is_file());
        if !present {
            out.push(hash.to_string());
        }
    }
    Ok(out)
}

impl crate::Store {
    /// Ordner der Anhänge setzen (neben der Datenbank). Ohne ihn gibt es keine Anhänge.
    pub fn with_attachments_dir(mut self, dir: PathBuf) -> Self {
        self.attachments_dir = Some(dir);
        self
    }

    pub fn attachments_dir(&self) -> Result<&Path> {
        self.attachments_dir.as_deref().ok_or_else(|| {
            Error::Invalid(tr!(
                "Kein Ordner für Anhänge eingerichtet",
                "No folder for attachments set up"
            ))
        })
    }

    /// Speichert eine Datei als Anhang (oder findet die vorhandene mit gleichem Inhalt). Hasht und
    /// schreibt sie dabei: Wer einen gemeinsamen `Store` gesperrt hält, nimmt für Dateien des
    /// Nutzers [`PreparedFile::write`] vor der Sperre und darunter [`Self::add_prepared`].
    pub fn add_attachment(
        &mut self,
        name: &str,
        mime: &str,
        bytes: &[u8],
        now: i64,
    ) -> Result<Added> {
        let file = PreparedFile::write(self.attachments_dir()?, name, mime, bytes)?;
        self.add_prepared(file, now)
    }

    /// Nimmt eine geschriebene Datei als Anhang auf (oder findet den vorhandenen mit gleichem
    /// Inhalt): nur noch Umbenennen und Eintragen.
    pub fn add_prepared(&mut self, file: PreparedFile, now: i64) -> Result<Added> {
        let hash = file.hash.as_str();
        let existing = self.attachment(hash).ok();
        let ext = match &existing {
            Some(_) => self.attachment_ext(hash)?,
            None => file.ext.clone(),
        };
        let path = file_path(self.attachments_dir()?, hash, &ext);
        if !path.is_file() {
            // Erst die Datei, dann der Eintrag; Umbenennen lässt sie nur vollständig erscheinen.
            std::fs::create_dir_all(path.parent().expect("Unterordner"))?;
            std::fs::rename(&file.file, &path)?;
        }
        if existing.is_none() {
            let tx = self.conn.transaction()?;
            let rec = serde_json::json!({
                "hash": hash, "name": file.name, "mime": file.mime, "ext": ext,
                "size": file.size, "created_at": now,
            });
            sets::insert_local(&tx, &mut self.stamper, ChangeKind::Attachment, rec, now)?;
            tx.commit()?;
        }
        Ok(Added {
            url: format!("{URL_PREFIX}{hash}"),
            taken_at: file.taken_at.clone(),
            attachment: self.attachment(hash)?,
        })
    }

    pub fn attachment(&self, hash: &str) -> Result<Attachment> {
        if !is_hash(hash) {
            return Err(not_an_attachment(hash));
        }
        self.conn
            .query_row(
                "SELECT hash, name, mime, size, created_at FROM attachments WHERE hash = ?1",
                [hash],
                |r| {
                    Ok(Attachment {
                        hash: r.get(0)?,
                        name: r.get(1)?,
                        mime: r.get(2)?,
                        size: r.get(3)?,
                        created_at: r.get(4)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(tr!("Anhang {hash}", "Attachment {hash}")))
    }

    fn attachment_ext(&self, hash: &str) -> Result<String> {
        Ok(self
            .conn
            .query_row("SELECT ext FROM attachments WHERE hash = ?1", [hash], |r| {
                r.get(0)
            })?)
    }

    /// Dokumente, deren aktueller Stand (nicht die Historie) auf den Anhang verweist.
    pub fn documents_with_attachment(&self, hash: &str) -> Result<Vec<String>> {
        if !is_hash(hash) {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT DISTINCT document_id FROM blocks WHERE props LIKE ?1")?;
        let rows = stmt.query_map([format!("%{URL_PREFIX}{hash}%")], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Pfad der Datei eines Anhangs; Fehler, wenn sie fehlt.
    pub fn attachment_path(&self, hash: &str) -> Result<(Attachment, PathBuf)> {
        let a = self.attachment(hash)?;
        let path = file_path(self.attachments_dir()?, hash, &self.attachment_ext(hash)?);
        if !path.is_file() {
            return Err(Error::NotFound(tr!(
                "Datei zu „{}“",
                "File for “{}”",
                a.name
            )));
        }
        Ok((a, path))
    }

    /// Löscht Anhänge, auf die weder ein Block noch eine frühere Fassung verweist (auch nicht im
    /// Papierkorb). Gibt die gelöschten Hashes zurück.
    pub fn gc_attachments(&mut self) -> Result<Vec<String>> {
        let Some(dir) = self.attachments_dir.clone() else {
            return Ok(Vec::new());
        };
        let all: Vec<(String, String)> = {
            let mut stmt = self.conn.prepare("SELECT hash, ext FROM attachments")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut removed = Vec::new();
        for (hash, ext) in all {
            let needle = format!("%{URL_PREFIX}{hash}%");
            let used: bool = self.conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM blocks WHERE props LIKE ?1) \
                 OR EXISTS (SELECT 1 FROM block_versions WHERE props LIKE ?1)",
                [&needle],
                |r| r.get(0),
            )?;
            if used {
                continue;
            }
            // Erst die Einträge (mit allen Datensätzen und Protokolleinträgen, in einer
            // Transaktion), dann die Datei; umgekehrt wie beim Anlegen. Scheitert das Löschen der
            // Datei, bleibt nur eine harmlose verwaiste Datei. Im Verbund nur über
            // `gc_attachments_synced`.
            let tx = self.conn.transaction()?;
            sets::forget(&tx, ChangeKind::Attachment, &format!("att:{hash}"))?;
            tx.commit()?;
            match std::fs::remove_file(file_path(&dir, &hash, &ext)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            removed.push(hash);
        }
        Ok(removed)
    }

    /// Hashes, auf die ein Block oder eine Blockversion irgendwo in `props` verweist (dieselbe
    /// Regel wie [`Self::gc_attachments`]: `attachment:<hash>` kommt im Text vor). Ein Anhang ohne
    /// Verweis ist verwaist; ob er hier schon aufgeräumt ist, hängt nur vom Zeitpunkt ab (U7).
    #[doc(hidden)]
    pub fn referenced_attachments(&self) -> Result<BTreeSet<String>> {
        references_in(&self.conn)
    }

    /// Hashes, auf die ein Block oder eine Blockversion verweist und deren Datei hier fehlt
    /// (auch ohne Metadaten), sortiert. Diese Dateien holt der Abgleich bei den Gegenstellen.
    /// Ohne Anhangordner leer.
    pub fn missing_attachments(&self) -> Result<Vec<String>> {
        missing_in(&self.conn, self.attachments_dir.as_deref())
    }

    /// Löscht, was von einem Absturz beim Anhängen in [`PART_DIR`] liegen blieb (`*.tmp`, je bis 512 MB).
    /// Aufzurufen, wenn die App eine Bibliothek öffnet. Es bleibt, was dieses Programm gerade benutzt
    /// ([`crate::in_use`]), und was zu einer hier fehlenden Datei gehört: Damit setzt der Abgleich eine
    /// Übertragung fort. Liefert die Zahl der gelöschten.
    pub fn sweep_unfinished_attachments(&self) -> Result<usize> {
        let Ok(entries) = std::fs::read_dir(self.attachments_dir()?.join(PART_DIR)) else {
            return Ok(0);
        };
        let left: Vec<(PathBuf, String)> = entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .map(|e| (e.path(), e.file_name().to_string_lossy().into_owned()))
            .filter(|(_, name)| name.ends_with(".tmp"))
            .collect();
        if left.is_empty() {
            return Ok(0);
        }
        let missing = self.missing_attachments()?;
        let busy = crate::in_use::busy();
        let mut removed = 0;
        for (path, name) in left {
            let hash = name.split('.').next().unwrap_or_default();
            let used = busy.contains(&path) || busy.contains(&path.with_file_name(hash));
            if !used && !missing.iter().any(|h| h == hash) {
                std::fs::remove_file(&path)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Prüft eine empfangene Datei und legt sie als Anhang `hash` ab ([`CheckedFile::check`],
    /// dann [`Self::place_attachment_file`]). Scheitert eines davon, bleibt `src` liegen, sonst
    /// ist sie danach weg.
    pub fn store_attachment_file(&mut self, hash: &str, src: &Path) -> Result<()> {
        self.attachment(hash)?;
        let dir = self.attachments_dir()?.to_path_buf();
        self.place_attachment_file(CheckedFile::check(
            &dir,
            hash,
            src,
            &AtomicBool::new(false),
        )?)
    }

    /// Legt eine geprüfte Datei ab. Die Metadaten müssen da sein (sonst `Error::NotFound`). Am
    /// Zielpfad erscheint die Datei nur vollständig (Umbenennen); liegt der Anhang schon dort,
    /// bleibt er. Liegt er am Ziel, ist es gelungen: Lassen sich Reste danach nicht löschen,
    /// räumt sie der nächste Start des Abgleichs weg.
    pub fn place_attachment_file(&mut self, mut checked: CheckedFile) -> Result<()> {
        self.attachment(&checked.hash)?;
        let ext = self.attachment_ext(&checked.hash)?;
        let path = file_path(self.attachments_dir()?, &checked.hash, &ext);
        if !path.is_file() {
            std::fs::create_dir_all(path.parent().expect("Unterordner"))?;
            std::fs::rename(&checked.file, &path)?;
        }
        if checked.copied {
            let _ = std::fs::remove_file(&checked.origin);
        }
        // Die geprüfte Datei löscht `CheckedFile`, falls sie noch da ist.
        checked.placed = true;
        Ok(())
    }

    /// Aufräumen im Verbund (Spec 4.8): Ohne gekoppelte Geräte wie [`Self::gc_attachments`].
    /// Mit gekoppelten Geräten nur direkt nach einem vollständigen Abgleich mit allen
    /// (`all_peers_in_sync`), und auch dann nicht, solange hier etwas unvollständig empfangen
    /// ist ([`Self::missing_attachments`] oder [`Self::objects_to_request`] nicht leer): Eine noch
    /// fehlende Version könnte auf einen scheinbar verwaisten Anhang verweisen.
    ///
    /// Im Verbund wird nur gesucht, wenn seit dem Öffnen oder seit dem letzten Aufräumen ein
    /// Aufruf ohne vollständigen Abgleich kam (jedes endgültige Löschen ruft mit `false` auf):
    /// Sonst liefe die Suche nach jedem Abgleich, also nach jeder Bearbeitung.
    pub fn gc_attachments_synced(&mut self, all_peers_in_sync: bool) -> Result<Vec<String>> {
        let federated: bool =
            self.conn
                .query_row("SELECT EXISTS(SELECT 1 FROM sync_peers)", [], |r| r.get(0))?;
        if !federated {
            return self.gc_attachments();
        }
        if !all_peers_in_sync {
            self.gc_pending = true;
            return Ok(Vec::new());
        }
        if !self.gc_pending
            || !self.missing_attachments()?.is_empty()
            || !self.objects_to_request()?.is_empty()
        {
            return Ok(Vec::new());
        }
        let removed = self.gc_attachments()?;
        self.gc_pending = false;
        Ok(removed)
    }

    /// Nach dem Einspielen kann die sichtbare Endung eines Anhangs gewechselt haben (ein anderes
    /// Gerät hat denselben Inhalt früher unter anderem Namen gespeichert): die vorhandene Datei
    /// auf die neue Endung umbenennen.
    pub(crate) fn align_attachment_file(&self, hash: &str) -> Result<()> {
        let (Some(dir), true) = (self.attachments_dir.as_deref(), is_hash(hash)) else {
            return Ok(());
        };
        let Some(ext) = self
            .conn
            .query_row("SELECT ext FROM attachments WHERE hash = ?1", [hash], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
        else {
            return Ok(());
        };
        let want = file_path(dir, hash, &ext);
        if want.is_file() {
            return Ok(());
        }
        let Ok(entries) = std::fs::read_dir(dir.join(&hash[..2])) else {
            return Ok(());
        };
        let prefix = format!("{hash}.");
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some(old) = name.strip_prefix(&prefix) else {
                continue;
            };
            if extension(&format!("x.{old}")) == old {
                std::fs::rename(entry.path(), &want)?;
                break;
            }
        }
        Ok(())
    }

    /// Alle Anhänge mit Dateipfad (für die Sicherung).
    pub(crate) fn attachment_files(&self) -> Result<Vec<(String, PathBuf)>> {
        let Some(dir) = self.attachments_dir.as_deref() else {
            return Ok(Vec::new());
        };
        let mut stmt = self.conn.prepare("SELECT hash, ext FROM attachments")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (hash, ext) = row?;
            let rel = PathBuf::from(&hash[..2]).join(format!("{hash}.{ext}"));
            out.push((rel.display().to_string(), dir.join(&rel)));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine Datei, die hier noch fehlt, holt der Abgleich weiter; ihr Rest bleibt, bis er sie hat.
    #[test]
    fn sweep_spares_what_the_transfer_still_needs() {
        let dir = std::env::temp_dir().join(format!("weile-sweep-{}", uuid::Uuid::now_v7()));
        let parts = dir.join(PART_DIR);
        let mut s = crate::Store::open_in_memory()
            .unwrap()
            .with_attachments_dir(dir.clone());
        assert_eq!(s.sweep_unfinished_attachments().unwrap(), 0);
        let added = s.add_attachment("a.bin", "", b"inhalt", 1).unwrap();
        let id = s.create_document(1, "Europe/Berlin", None).unwrap().id;
        let file = crate::Block {
            id: "f".into(),
            kind: "file".into(),
            props: serde_json::json!({"url": added.url}),
            content: None,
            children: vec![],
        };
        s.save_document(&id, &[file], 2).unwrap();
        let hash = &added.attachment.hash;
        std::fs::remove_file(s.attachment_path(hash).unwrap().1).unwrap();
        let (needed, left) = (
            parts.join(temp_name(hash)),
            parts.join(temp_name(&"1".repeat(64))),
        );
        for f in [&needed, &left] {
            std::fs::write(f, b"halb").unwrap();
        }
        assert_eq!(s.sweep_unfinished_attachments().unwrap(), 1);
        assert!(needed.exists() && !left.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn names_and_types() {
        assert_eq!(extension("Rechnung.PDF"), "pdf");
        assert_eq!(extension("ohne"), "bin");
        assert_eq!(extension("x.tar.gz"), "gz");
        assert_eq!(extension("böse.p/df"), "bin");
        assert_eq!(guess_mime("heic"), "image/heic");
        assert!(is_hash(&"a".repeat(64)));
        assert!(!is_hash("../etc/passwd"));
        assert!(!is_hash(&"A".repeat(64)));
        assert_eq!(
            hash_of_url(&format!("attachment:{}", "b".repeat(64))),
            Some("b".repeat(64).as_str())
        );
        assert_eq!(hash_of_url("https://x"), None);
    }

    /// Niemand hält an.
    static RUN: AtomicBool = AtomicBool::new(false);

    fn files(dir: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(dir).unwrap();
        entries
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// `try_rename = false`: Die Quelle liegt auf einem anderen Dateisystem.
    #[test]
    fn check_leaves_the_source_or_nothing() {
        let dir = std::env::temp_dir().join(format!("weile-place-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let (hash, att, src) = (sha256_hex(b"inhalt"), dir.join("att"), dir.join("quelle"));
        let parts = att.join(PART_DIR);
        for try_rename in [true, false] {
            std::fs::write(&src, b"anders").unwrap();
            let wrong = CheckedFile::check_by(&att, &hash, &src, try_rename, &RUN).unwrap_err();
            assert!(matches!(wrong, Error::Invalid(_)));
            assert_eq!(std::fs::read(&src).unwrap(), b"anders");
            assert_eq!(files(&parts), Vec::<String>::new());

            std::fs::write(&src, b"inhalt").unwrap();
            let checked = CheckedFile::check_by(&att, &hash, &src, try_rename, &RUN).unwrap();
            // Nicht abgelegt: zurück.
            drop(checked);
            assert_eq!(std::fs::read(&src).unwrap(), b"inhalt");
            assert_eq!(files(&parts), Vec::<String>::new());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Liegt die Datei am Ziel, ist der Anhang da: Was sich danach nicht aufräumen lässt, macht
    /// daraus keinen Fehler.
    #[test]
    fn clean_up_errors_after_placing_are_ignored() {
        let dir = std::env::temp_dir().join(format!("weile-clean-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let (att, src) = (dir.join("att"), dir.join("quelle"));
        let mut s = crate::Store::open_in_memory()
            .unwrap()
            .with_attachments_dir(att.clone());
        let added = s.add_attachment("a.txt", "", b"inhalt", 1).unwrap();
        let hash = added.attachment.hash;
        let target = s.attachment_path(&hash).unwrap().1;
        for present in [false, true] {
            if !present {
                std::fs::remove_file(&target).unwrap();
            }
            std::fs::write(&src, b"inhalt").unwrap();
            let checked = CheckedFile::check_by(&att, &hash, &src, false, &RUN).unwrap();
            // Beides lässt sich danach nicht mehr löschen: Es ist schon weg.
            std::fs::remove_file(&src).unwrap();
            if present {
                std::fs::remove_file(&checked.file).unwrap();
            }
            s.place_attachment_file(checked).unwrap();
            assert_eq!(std::fs::read(&target).unwrap(), b"inhalt");
            assert_eq!(files(&att.join(PART_DIR)), Vec::<String>::new());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Eine geschriebene Datei gilt bis zur Aufnahme als benutzt und verschwindet, wenn sie nicht
    /// aufgenommen wird.
    #[test]
    fn prepared_files_are_in_use_until_added() {
        let dir = std::env::temp_dir().join(format!("weile-prep-{}", uuid::Uuid::now_v7()));
        let mut s = crate::Store::open_in_memory()
            .unwrap()
            .with_attachments_dir(dir.clone());
        let write = || PreparedFile::write(&dir, " a.TXT", "", b"inhalt").unwrap();
        let dropped = write();
        let file = dropped.file.clone();
        assert!(file.is_file() && crate::in_use::busy().contains(&file));
        drop(dropped);
        assert!(!file.exists() && !crate::in_use::busy().contains(&file));
        let first = s.add_prepared(write(), 1).unwrap();
        assert_eq!(first.attachment.name, "a.TXT");
        assert_eq!(first.attachment.mime, "text/plain");
        // Der gleiche Inhalt noch einmal: Der vorhandene bleibt.
        assert_eq!(s.add_prepared(write(), 2).unwrap(), first);
        let path = s.attachment_path(&first.attachment.hash).unwrap().1;
        assert_eq!(std::fs::read(path).unwrap(), b"inhalt");
        assert_eq!(files(&dir.join(PART_DIR)), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Angehalten: Die Prüfung endet, die Quelle bleibt.
    #[test]
    fn check_stops_between_two_reads() {
        let dir = std::env::temp_dir().join(format!("weile-stop-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        let (hash, att, src) = (sha256_hex(b"inhalt"), dir.join("att"), dir.join("quelle"));
        std::fs::write(&src, b"inhalt").unwrap();
        for try_rename in [true, false] {
            let stopped = AtomicBool::new(true);
            let e = CheckedFile::check_by(&att, &hash, &src, try_rename, &stopped).unwrap_err();
            assert!(matches!(e, Error::Io(e) if e.kind() == std::io::ErrorKind::Interrupted));
            assert_eq!(std::fs::read(&src).unwrap(), b"inhalt");
            assert_eq!(files(&att.join(PART_DIR)), Vec::<String>::new());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exif_without_data_is_none() {
        assert_eq!(exif_taken_at(b"kein Bild"), None);
    }
}
