//! Anhänge in der Desktop-App (F23).
//!
//! - Annehmen: Der Dateiinhalt kommt als Rohdaten über `invoke`, Name und Typ als Kopfzeilen.
//!   Das Frontend bekommt damit keinen Dateizugriff und kann keine Pfade vorgeben.
//! - Anzeigen: eigenes Protokoll `weile-file://localhost/<sha256>` (unter Windows
//!   `http://weile-file.localhost/<sha256>`). Es liefert nur bekannte Anhänge, mit
//!   Teilbereichen (`Range`), damit Audio und Video spulen können.
//! - Öffnen im zugehörigen Programm: über eine Kopie im Temp-Ordner, damit ein fremdes Programm
//!   die unveränderliche Ablage nicht verändert.

use std::io::{Read, Seek, SeekFrom};
use weile_core::tr;

use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, Runtime};
use weile_core::attachments::{Added, PreparedFile};

use crate::db::{Db, WriteDb, WriteResult};

/// Ein offener Bereich (`bytes=100-`) wird in Stücken dieser Größe geliefert.
const CHUNK: u64 = 8 * 1024 * 1024;

/// `%XX`-Kodierung (encodeURIComponent) zurückwandeln.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Nimmt eine Datei als Anhang auf. Die Bibliothek ist nur zum Eintragen gesperrt, nicht beim
/// Hashen und Schreiben.
pub fn add(db: &WriteDb, name: &str, mime: &str, bytes: &[u8], now: i64) -> WriteResult<Added> {
    let dir = db
        .lock()?
        .attachments_dir()
        .map_err(|e| e.to_string())?
        .to_path_buf();
    let file = PreparedFile::write(&dir, name, mime, bytes).map_err(|e| e.to_string())?;
    let added = db.lock()?.add_prepared(file, now);
    Ok(added.map_err(|e| e.to_string())?)
}

/// `bytes=a-b`, `bytes=a-` oder `bytes=-n` → (Anfang, Ende inklusive); `None` bei Unsinn.
pub fn parse_range(h: &str, len: u64) -> Option<(u64, u64)> {
    let spec = h.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => {
            let n: u64 = n.parse().ok()?;
            (len.saturating_sub(n), len - 1)
        }
        (a, "") => {
            let a: u64 = a.parse().ok()?;
            (a, (a + CHUNK - 1).min(len - 1))
        }
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(len - 1)),
    };
    (start <= end && start < len).then_some((start, end))
}

fn empty(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Vec::new())
        .expect("Antwort")
}

/// Woher eine Datei kommen kann, die hier fehlt. Ob die anderen Geräte sie haben, weiß hier niemand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "AttachmentSource"))]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// Gerade von keinem anderen Gerät.
    Nowhere,
    /// Von einem verbundenen Gerät werden gerade Dateien geladen, vielleicht auch diese.
    Loading,
    /// Vielleicht von einem Gerät, das gerade nicht verbunden ist.
    Away,
}

/// Ist die Datei eines Anhangs hier?
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "AttachmentState"))]
#[serde(rename_all = "camelCase")]
pub struct Presence {
    pub present: bool,
    /// Nur wenn sie fehlt; `null`: Kein anderes Gerät ist gekoppelt, oder es gibt hier keinen Abgleich.
    pub source: Option<Source>,
    /// Name des anderen Geräts, wenn es nur eines gibt und es einen hat.
    pub device: Option<String>,
}

/// Für [`crate::sync::attachment_state`]. Der Abgleich wird nur gefragt, wenn die Datei fehlt.
pub fn state(db: &Db, sync: &crate::sync::Manager, hash: &str) -> Result<Presence, String> {
    let s = db.lock()?;
    let present = match s.attachment_path(hash) {
        Ok(_) => true,
        Err(weile_core::Error::NotFound(_)) => false,
        Err(e) => return Err(e.to_string()),
    };
    let from = if present { None } else { sync.file_source(&s) };
    let (source, device) = from.map_or((None, None), |(source, device)| (Some(source), device));
    Ok(Presence {
        present,
        source,
        device,
    })
}

/// Antwort des Protokolls `weile-file`.
pub fn serve<R: Runtime>(app: &AppHandle<R>, req: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let hash = req.uri().path().trim_start_matches('/');
    let found = {
        let db = app.state::<crate::SharedStore>();
        let Ok(store) = db.lock() else {
            return empty(StatusCode::SERVICE_UNAVAILABLE);
        };
        store.attachment_path(hash)
    };
    let Ok((att, path)) = found else {
        return empty(StatusCode::NOT_FOUND);
    };
    let Ok(mut file) = std::fs::File::open(&path) else {
        return empty(StatusCode::NOT_FOUND);
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    // HTML nie als Seite ausliefern; SVG nur ohne Skripte.
    let mime = match att.mime.as_str() {
        "text/html" | "application/xhtml+xml" => "text/plain; charset=utf-8".to_string(),
        m if m.starts_with("text/") => format!("{m}; charset=utf-8"),
        m => m.to_string(),
    };
    let range = req
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|h| parse_range(h, len));
    let (status, start, end) = match range {
        None => (StatusCode::OK, 0, len.saturating_sub(1)),
        Some(Some((s, e))) => (StatusCode::PARTIAL_CONTENT, s, e),
        Some(None) => {
            let mut r = empty(StatusCode::RANGE_NOT_SATISFIABLE);
            r.headers_mut().insert(
                header::CONTENT_RANGE,
                format!("bytes */{len}").parse().expect("Kopfzeile"),
            );
            return r;
        }
    };
    let mut body = Vec::new();
    if len > 0 {
        let n = end - start + 1;
        if file.seek(SeekFrom::Start(start)).is_err()
            || file.take(n).read_to_end(&mut body).is_err()
        {
            return empty(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    let mut b = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(
            header::CACHE_CONTROL,
            "private, max-age=31536000, immutable",
        )
        .header(header::CONTENT_LENGTH, body.len().to_string());
    if let Some(csp) = content_security_policy(&att.mime) {
        b = b.header(header::CONTENT_SECURITY_POLICY, csp);
    }
    if status == StatusCode::PARTIAL_CONTENT {
        b = b.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    b.body(body).expect("Antwort")
}

/// CSP der Antwort. Formate, die Skripte enthalten können (SVG, HTML, XML …), laufen in einer
/// Sandbox. PDF nicht: WebKit zeigt PDFs über ein eingebautes Plugin, und Plugins sind in einer
/// Sandbox verboten – die Vorschau bliebe leer. Bilder, Audio, Video brauchen keine CSP.
pub fn content_security_policy(mime: &str) -> Option<&'static str> {
    let passive = mime == "application/pdf"
        || (mime.starts_with("image/") && mime != "image/svg+xml")
        || mime.starts_with("audio/")
        || mime.starts_with("video/");
    (!passive).then_some("default-src 'none'; img-src data:; style-src 'unsafe-inline'; sandbox")
}

/// Dateiname, der sich gefahrlos in einen Ordner legen lässt.
pub fn safe_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter_map(|c| {
            // Steuerzeichen und Pfad-/Problemzeichen zu `_`; Bidi- und unsichtbare Formatzeichen
            // (Cf, von `is_control` nicht erfasst) ganz weg, damit kein Name eine harmlose Endung
            // vortäuscht (z. B. „Rechnung\u{202e}fdp.exe“).
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                Some('_')
            } else if matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
            {
                None
            } else {
                Some(c)
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    if cleaned.is_empty() {
        "Datei".into()
    } else {
        cleaned.chars().take(150).collect()
    }
}

/// Kopie im Temp-Ordner anlegen und im zugehörigen Programm öffnen.
#[cfg(desktop)]
pub fn open_with_system<R: Runtime>(app: &AppHandle<R>, hash: &str) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let (att, src) = {
        let db = app.state::<crate::SharedStore>();
        let store = db
            .lock()
            .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))?;
        store.attachment_path(hash).map_err(|e| e.to_string())?
    };
    let dir = std::env::temp_dir().join("weile-dateien").join(&hash[..12]);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dst = dir.join(safe_file_name(&att.name));
    if !dst.is_file() {
        std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
    }
    app.opener()
        .open_path(dst.display().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wer die Bibliothek gesperrt hält, sieht trotzdem Dateien entstehen: Geschrieben wird ohne
    /// die Sperre. Aufgenommen wird so lange, bis das einmal zu sehen war.
    #[test]
    fn files_are_written_without_the_library() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};
        let dir = std::env::temp_dir().join(format!("weile-app-att-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let parts = dir.join(weile_core::attachments::PART_DIR);
        std::fs::create_dir_all(&parts).unwrap();
        let store = weile_core::Store::open_in_memory()
            .unwrap()
            .with_attachments_dir(dir.clone());
        let generation = store.generation();
        let app = tauri::test::mock_app();
        app.manage(std::sync::Arc::new(std::sync::Mutex::new(store)));
        let shared = app.state::<crate::SharedStore>();
        let (db, seen) = (
            WriteDb::new(shared.clone(), Some(generation)),
            AtomicBool::new(false),
        );
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let start = Instant::now();
                while !seen.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(20) {
                    let guard = shared.lock().unwrap();
                    for _ in 0..20 {
                        if std::fs::read_dir(&parts).unwrap().next().is_some() {
                            seen.store(true, Ordering::SeqCst);
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    drop(guard);
                    std::thread::sleep(Duration::from_millis(1));
                }
                // Auch bei einem Fehlschlag hört das Aufnehmen auf.
                let ok = seen.swap(true, Ordering::SeqCst);
                assert!(ok, "nur unter der Sperre geschrieben");
            });
            for n in 0u64.. {
                let bytes = n.to_le_bytes();
                let added = add(&db, "a.bin", "", &bytes, 1).unwrap();
                assert_eq!(added.attachment.size, 8);
                if seen.load(Ordering::SeqCst) {
                    break;
                }
            }
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=0-5000", 1000), Some((0, 999)));
        assert_eq!(
            parse_range("bytes=0-", 20 * 1024 * 1024),
            Some((0, CHUNK - 1))
        );
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("bytes=5-1", 1000), None);
        assert_eq!(parse_range("bytes=0-1,5-6", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
    }

    #[test]
    fn pdf_is_not_sandboxed_but_scriptable_formats_are() {
        assert_eq!(content_security_policy("application/pdf"), None);
        assert_eq!(content_security_policy("image/jpeg"), None);
        assert_eq!(content_security_policy("video/mp4"), None);
        for m in [
            "image/svg+xml",
            "text/html",
            "text/plain",
            "application/xml",
            "application/octet-stream",
        ] {
            assert!(
                content_security_policy(m).unwrap().contains("sandbox"),
                "{m}"
            );
        }
    }

    #[test]
    fn names() {
        assert_eq!(
            percent_decode("Rechnung%20M%C3%A4rz.pdf"),
            "Rechnung März.pdf"
        );
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(safe_file_name("../../etc/passwd"), "_.._etc_passwd");
        // Rechts-nach-links-Zeichen fällt weg, die Endung bleibt sichtbar.
        assert_eq!(safe_file_name("Rechnung\u{202e}fdp.exe"), "Rechnungfdp.exe");
        assert_eq!(safe_file_name("  "), "Datei");
        assert_eq!(safe_file_name("a:b?.txt"), "a_b_.txt");
    }
}
