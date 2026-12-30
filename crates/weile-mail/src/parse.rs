//! Mails auswerten: Kopf (für die Entscheidung, ob importiert wird) und ganze Mail (für die Notiz).

use mail_parser::{Message, MessageParser, MimeHeaders};
use sha2::{Digest, Sha256};

/// Was der Kopf einer Mail verrät; reicht, um über den Import zu entscheiden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    /// Alle Adressen aus `From`, vereinfacht (Kleinbuchstaben).
    pub from: Vec<String>,
    /// Anzeige des Absenders: `Name <adresse>` oder nur die Adresse.
    pub from_display: String,
    /// Schlüssel für `mail_imports`: SHA-256 der Message-ID, ohne sie des ganzen Kopfs.
    pub key: String,
    /// `Date` in ms UTC, falls lesbar.
    pub date: Option<i64>,
    /// Ein `Authentication-Results`-Kopf meldet `dmarc=fail`.
    pub dmarc_fail: bool,
}

/// Eine Datei aus der Mail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

/// Inhalt einer Mail, wie er in die Notiz geht.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    pub head: Head,
    pub subject: String,
    /// Text der Mail (aus HTML umgewandelt, falls es keinen Text gibt), ohne Signatur.
    pub text: String,
    pub files: Vec<Part>,
}

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn head_of(msg: &Message<'_>, header_bytes: &[u8]) -> Head {
    let mut from = Vec::new();
    let mut from_display = String::new();
    if let Some(addr) = msg.from() {
        for a in addr.iter() {
            if let Some(address) = a.address() {
                let address = crate::config::normalize_address(address);
                if from_display.is_empty() {
                    from_display = match a.name().map(str::trim).filter(|n| !n.is_empty()) {
                        Some(n) => format!("{n} <{address}>"),
                        None => address.clone(),
                    };
                }
                from.push(address);
            }
        }
    }
    let key = match msg.message_id().map(str::trim).filter(|m| !m.is_empty()) {
        Some(id) => sha256_hex(format!("mid:{id}").as_bytes()),
        None => sha256_hex(&[b"hdr:".as_slice(), header_bytes].concat()),
    };
    let date = msg.date().map(|d| d.to_timestamp() * 1000);
    let dmarc_fail = msg.headers_raw().any(|(name, value)| {
        name.eq_ignore_ascii_case("Authentication-Results") && dmarc_failed(value)
    });
    Head {
        from,
        from_display,
        key,
        date,
        dmarc_fail,
    }
}

/// `dmarc=fail` in einem `Authentication-Results`-Kopf (RFC 8601), Groß-/Kleinschreibung egal.
fn dmarc_failed(value: &str) -> bool {
    let v = value.to_ascii_lowercase();
    v.split(|c: char| c == ';' || c.is_whitespace())
        .any(|t| t == "dmarc=fail")
}

/// Wertet nur den Kopf aus (`BODY.PEEK[HEADER]`).
pub fn head(header_bytes: &[u8]) -> Option<Head> {
    // Ohne abschließende Leerzeile liest der Parser die letzte Kopfzeile nicht.
    let mut bytes = header_bytes.to_vec();
    if !bytes.ends_with(b"\n\n") && !bytes.ends_with(b"\r\n\r\n") {
        bytes.extend_from_slice(if bytes.ends_with(b"\n") {
            b"\r\n"
        } else {
            b"\r\n\r\n"
        });
    }
    let msg = MessageParser::default().parse_headers(&bytes)?;
    Some(head_of(&msg, header_header_part(header_bytes)))
}

/// Der Kopf endet an der ersten Leerzeile.
fn header_header_part(raw: &[u8]) -> &[u8] {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|p| p + 4)
        .or_else(|| raw.windows(2).position(|w| w == b"\n\n").map(|p| p + 2))
        .unwrap_or(raw.len());
    &raw[..end]
}

/// Wertet die ganze Mail aus.
pub fn incoming(raw: &[u8]) -> Option<Incoming> {
    let msg = MessageParser::default().parse(raw)?;
    let head = head_of(&msg, header_header_part(raw));
    let subject = msg.subject().unwrap_or("").trim().to_string();
    let mut texts = Vec::new();
    for i in 0..msg.text_body_count() {
        if let Some(t) = msg.body_text(i) {
            texts.push(t.into_owned());
        }
    }
    let text = clean_text(&texts.join("\n\n"));
    let mut files = Vec::new();
    for (i, part) in msg.attachments().enumerate() {
        let mime = match part.content_type() {
            Some(ct) => match ct.subtype() {
                Some(sub) => format!("{}/{}", ct.ctype(), sub).to_lowercase(),
                None => ct.ctype().to_lowercase(),
            },
            None => "application/octet-stream".into(),
        };
        let bytes = part.contents().to_vec();
        if bytes.is_empty() {
            continue;
        }
        let name = part
            .attachment_name()
            .map(clean_file_name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| fallback_name(i + 1, &mime));
        files.push(Part { name, mime, bytes });
    }
    Some(Incoming {
        head,
        subject,
        text,
        files,
    })
}

/// Dateiname eines Anhangs: ohne Pfadanteile und ohne unsichtbare Zeichen, die die Anzeige
/// umordnen (Rechts-nach-links, Breite null) und so eine harmlose Endung vortäuschen könnten
/// (z. B. „Rechnung\u{202e}fdp.exe“). `is_control` deckt nur die Steuerzeichen (Cc) ab, die
/// Bidi- und Formatzeichen (Cf) nicht.
pub(crate) fn clean_file_name(name: &str) -> String {
    name.chars()
        .map(|c| if c == '/' || c == '\\' { '_' } else { c })
        .filter(|c| {
            !(c.is_control()
                || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'..='\u{2069}' | '\u{FEFF}'))
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Name für Anhänge ohne Namen, mit passender Endung.
fn fallback_name(n: usize, mime: &str) -> String {
    let ext = match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/heic" => "heic",
        "application/pdf" => "pdf",
        "audio/mpeg" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/m4a" => "m4a",
        "audio/ogg" => "ogg",
        "audio/wav" | "audio/x-wav" => "wav",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "text/plain" => "txt",
        "message/rfc822" => "eml",
        _ => "bin",
    };
    format!("{}-{n}.{ext}", weile_core::tr!("Anhang", "Attachment"))
}

/// Zeilenenden vereinheitlichen, Signatur (`-- `) und Zusätze wie „Von meinem iPhone gesendet“ am
/// Ende entfernen, Leerraum an den Rändern weg.
pub fn clean_text(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<&str> = text.lines().collect();
    if let Some(sig) = lines.iter().rposition(|l| *l == "-- ") {
        lines.truncate(sig);
    }
    while let Some(last) = lines.last() {
        let l = last.trim();
        if l.is_empty() || is_device_footer(l) {
            lines.pop();
        } else {
            break;
        }
    }
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    lines.join("\n")
}

/// Übliche Zusätze von Mail-Apps auf dem Handy.
fn is_device_footer(line: &str) -> bool {
    let l = line.to_lowercase();
    (l.starts_with("von meinem ") && l.ends_with(" gesendet"))
        || l.starts_with("gesendet von meinem ")
        || l.starts_with("gesendet mit ")
        || l.starts_with("sent from my ")
        || l.starts_with("get outlook for ")
        || l.starts_with("diese nachricht wurde von meinem ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE: &str = "From: Philipp <Me@Example.org>\r\n\
To: inbox@example.org\r\n\
Subject: Einkauf\r\n\
Date: Sat, 19 Dec 2026 10:15:00 +0100\r\n\
Message-ID: <abc@example.org>\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
- [ ] Milch #einkauf\r\n\
Brot\r\n\
\r\n\
Von meinem iPhone gesendet\r\n";

    #[test]
    fn reads_head_and_text() {
        let m = incoming(SIMPLE.as_bytes()).unwrap();
        assert_eq!(m.head.from, ["me@example.org"]);
        assert_eq!(m.head.from_display, "Philipp <me@example.org>");
        assert_eq!(m.head.date, Some(1_797_671_700_000));
        assert!(!m.head.dmarc_fail);
        assert_eq!(m.subject, "Einkauf");
        assert_eq!(m.text, "- [ ] Milch #einkauf\nBrot");
        assert!(m.files.is_empty());
        // Nur der Kopf ergibt denselben Schlüssel.
        let h = head(SIMPLE.as_bytes()).unwrap();
        assert_eq!(h, m.head);
    }

    #[test]
    fn key_without_message_id_comes_from_the_header() {
        let a = SIMPLE.replace("Message-ID: <abc@example.org>\r\n", "");
        let b = a.replace("Subject: Einkauf", "Subject: Anders");
        let ka = head(a.as_bytes()).unwrap().key;
        assert_eq!(ka, incoming(a.as_bytes()).unwrap().head.key);
        assert_ne!(ka, head(b.as_bytes()).unwrap().key);
        assert_ne!(ka, head(SIMPLE.as_bytes()).unwrap().key);
    }

    #[test]
    fn head_without_blank_line_reads_the_last_field() {
        let h = head(b"From: me@example.org\r\nMessage-ID: <z@y>").unwrap();
        assert_eq!(
            h.key,
            head(b"From: me@example.org\r\nMessage-ID: <z@y>\r\n\r\n")
                .unwrap()
                .key
        );
        assert_eq!(h.from, ["me@example.org"]);
    }

    #[test]
    fn detects_dmarc_fail() {
        let raw = SIMPLE.replace(
            "To:",
            "Authentication-Results: mx.example.org;\r\n dkim=none; spf=softfail; DMARC=Fail (p=none)\r\nTo:",
        );
        assert!(head(raw.as_bytes()).unwrap().dmarc_fail);
        let ok = SIMPLE.replace(
            "To:",
            "Authentication-Results: mx.example.org; dmarc=pass header.from=example.org\r\nTo:",
        );
        assert!(!head(ok.as_bytes()).unwrap().dmarc_fail);
    }

    #[test]
    fn html_only_and_attachments() {
        let raw = "From: me@example.org\r\n\
Subject: Foto\r\n\
Date: Sat, 19 Dec 2026 10:15:00 +0000\r\n\
MIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=\"b1\"\r\n\
\r\n\
--b1\r\n\
Content-Type: text/html; charset=utf-8\r\n\
\r\n\
<p>Hallo <b>Welt</b></p>\r\n\
--b1\r\n\
Content-Type: image/png\r\n\
Content-Disposition: attachment; filename=\"bild.png\"\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
iVBORw0KGgo=\r\n\
--b1\r\n\
Content-Type: audio/mp4\r\n\
Content-Transfer-Encoding: base64\r\n\
\r\n\
AAAA\r\n\
--b1--\r\n";
        let m = incoming(raw.as_bytes()).unwrap();
        assert!(m.text.contains("Hallo"), "{:?}", m.text);
        assert!(m.text.contains("Welt"), "{:?}", m.text);
        assert_eq!(m.files.len(), 2, "{:?}", m.files);
        assert_eq!(m.files[0].name, "bild.png");
        assert_eq!(m.files[0].mime, "image/png");
        assert_eq!(m.files[0].bytes, b"\x89PNG\r\n\x1a\n");
        assert_eq!(m.files[1].mime, "audio/mp4");
        assert!(m.files[1].name.ends_with("-2.m4a"), "{}", m.files[1].name);
    }

    #[test]
    fn cleans_signature_and_footers() {
        assert_eq!(
            clean_text("\n\nHallo\r\n\r\n-- \r\nMax\r\nTel. 123"),
            "Hallo"
        );
        assert_eq!(clean_text("A\nSent from my Pixel\n"), "A");
        assert_eq!(
            clean_text("A\n--\nB"),
            "A\n--\nB",
            "nur „-- “ mit Leerzeichen"
        );
    }
}
