//! Begrüßung und Versionsprüfung.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use weile_core::tr;

use crate::{RejectCode, Result, SyncError};

/// Protokollversion (Rahmen und Nachrichten).
pub(crate) const PROTOCOL_VERSION: u32 = 1;
/// Höchstlänge einer Gerätekennung (ASCII).
pub(crate) const MAX_DEVICE_ID: usize = 128;
/// Höchstlängen (Zeichen) für ungeprüfte Texte der Gegenstelle.
const MAX_NAME: usize = 64;
const MAX_VERSION: usize = 32;
/// Ab dieser Abweichung der Uhren (ms) gibt es einen Hinweis.
pub(crate) const CLOCK_SKEW_WARN_MS: i64 = 300_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Hello {
    pub protocol: u32,
    pub schema_version: i64,
    pub app_version: String,
    /// In der Sitzung die Bibliothekskennung selbst; in der Kopplung, wo die Gegenstelle noch
    /// nicht geprüft ist, nur ein an die Verbindung gebundener Hash (siehe `pairing`).
    pub library_id: Option<String>,
    pub device_id: String,
    pub name: String,
    pub wall_ms: i64,
    pub vector: BTreeMap<String, i64>,
    /// Beitritt: Dieses Gerät will die Bibliothek der Gegenstelle übernehmen (`library_id` ist
    /// dann `None`). In einer Sitzung heißt das: nur `SnapshotReq`, kein Abgleich.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joining: bool,
}

/// Gerätekennung aus einer Begrüßung brauchbar? Nicht leer, höchstens [`MAX_DEVICE_ID`]
/// sichtbare ASCII-Zeichen. Gilt für Kopplung und Sitzung gleich.
pub(crate) fn valid_device_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_DEVICE_ID && id.bytes().all(|b| b.is_ascii_graphic())
}

/// Name eines Geräts, wie ihn die Gegenstelle meldet: ohne Steuer- und Bidi-Zeichen, höchstens
/// 64 Zeichen, nie leer („?“).
pub(crate) fn clean_name(s: &str) -> String {
    or_unknown(clean(s, MAX_NAME))
}

/// Weile-Version, wie sie die Gegenstelle meldet; bereinigt wie [`clean_name`].
pub(crate) fn clean_version(s: &str) -> String {
    or_unknown(clean(s, MAX_VERSION))
}

fn or_unknown(s: String) -> String {
    if s.trim().is_empty() {
        "?".into()
    } else {
        s
    }
}

/// Höchstens `max` Zeichen ohne Steuerzeichen und ohne unsichtbare Zeichen, die die Anzeige
/// umordnen oder zwei Namen gleich aussehen lassen (Bidi, Breite null).
pub(crate) fn clean(s: &str, max: usize) -> String {
    let bad = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
    };
    s.chars().filter(|c| !bad(*c)).take(max).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HelloOutcome {
    /// Gleiche Versionen; `clock_skew_ms` ist der Betrag des Uhrenunterschieds
    /// (Hinweis ab `CLOCK_SKEW_WARN_MS`).
    Ok { clock_skew_ms: i64 },
    /// Versionen verschieden: nichts übertragen, Text für die Statusanzeige.
    Paused(String),
}

/// Prüft die Begrüßung der Gegenstelle. Verschiedene Bibliotheken (beide gesetzt) → `Rejected`.
pub(crate) fn check_hello(own: &Hello, peer: &Hello) -> Result<HelloOutcome> {
    if let (Some(a), Some(b)) = (&own.library_id, &peer.library_id) {
        if a != b {
            return Err(SyncError::rejected_as(
                RejectCode::OtherLibrary,
                tr!(
                    "Das Gerät gehört zu einer anderen Bibliothek.",
                    "The device belongs to a different library."
                ),
            ));
        }
    }
    if own.protocol != peer.protocol || own.schema_version != peer.schema_version {
        let (name, theirs, mine) = (&peer.name, &peer.app_version, &own.app_version);
        let age = |h: &Hello| (h.protocol, h.schema_version);
        // Dieselbe Nummer auf beiden, etwa zwei selbst gebaute Stände: Die Zahlen allein erklären dann nichts.
        let same = theirs == mine;
        return Ok(HelloOutcome::Paused(match (age(peer) < age(own), same) {
            (true, false) => tr!(
                "{name} hat Weile {theirs}, dieses Gerät {mine}. Bitte Weile auf {name} aktualisieren.",
                "{name} runs Weile {theirs}, this device {mine}. Please update Weile on {name}."
            ),
            (false, false) => tr!(
                "{name} hat Weile {theirs}, dieses Gerät {mine}. Bitte Weile auf diesem Gerät aktualisieren.",
                "{name} runs Weile {theirs}, this device {mine}. Please update Weile on this device."
            ),
            (true, true) => tr!(
                "{name} hat auch Weile {theirs}, aber einen älteren Stand. Bitte Weile auf {name} aktualisieren.",
                "{name} also runs Weile {theirs}, but an older build. Please update Weile on {name}."
            ),
            (false, true) => tr!(
                "{name} hat auch Weile {theirs}, aber einen neueren Stand. Bitte Weile auf diesem Gerät aktualisieren.",
                "{name} also runs Weile {theirs}, but a newer build. Please update Weile on this device."
            ),
        }));
    }
    Ok(HelloOutcome::Ok {
        clock_skew_ms: (own.wall_ms - peer.wall_ms).abs(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello(app: &str, schema: i64, lib: Option<&str>, wall: i64) -> Hello {
        Hello {
            protocol: PROTOCOL_VERSION,
            schema_version: schema,
            app_version: app.into(),
            library_id: lib.map(String::from),
            device_id: "d".into(),
            name: "Laptop".into(),
            wall_ms: wall,
            vector: BTreeMap::new(),
            joining: false,
        }
    }

    #[test]
    fn schema_mismatch_pauses() {
        let r = check_hello(&hello("0.2.0", 18, None, 0), &hello("0.3.1", 19, None, 0)).unwrap();
        let HelloOutcome::Paused(t) = r else {
            panic!("{r:?}")
        };
        assert!(
            t.contains("0.2.0") && t.contains("0.3.1") && t.contains("Laptop"),
            "{t}"
        );
        // Aktualisieren muss das ältere.
        assert!(t.contains("auf diesem Gerät aktualisieren"), "{t}");
        let r = check_hello(&hello("0.3.1", 19, None, 0), &hello("0.2.0", 18, None, 0)).unwrap();
        let HelloOutcome::Paused(t) = r else {
            panic!("{r:?}")
        };
        assert!(t.contains("auf Laptop aktualisieren"), "{t}");
    }

    /// Zwei Stände mit derselben Versionsnummer, etwa zwei selbst gebaute: Nur zweimal dieselbe Zahl erklärt nichts.
    #[test]
    fn same_version_number_says_which_is_older() {
        // Je Seite Protokoll und Schema.
        let text = |own: (u32, i64), peer: (u32, i64)| {
            let side = |(protocol, schema)| Hello {
                protocol,
                ..hello("0.2.0", schema, None, 0)
            };
            let HelloOutcome::Paused(t) = check_hello(&side(own), &side(peer)).unwrap() else {
                panic!("nicht angehalten")
            };
            t
        };
        let older = "Laptop hat auch Weile 0.2.0, aber einen älteren Stand. Bitte Weile auf Laptop aktualisieren.";
        let newer = "Laptop hat auch Weile 0.2.0, aber einen neueren Stand. Bitte Weile auf diesem Gerät aktualisieren.";
        assert_eq!(text((1, 19), (1, 18)), older);
        assert_eq!(text((1, 18), (1, 19)), newer);
        // Nur das Protokoll verschieden, und beides gegenläufig: Das Protokoll entscheidet.
        assert_eq!(text((2, 19), (1, 19)), older);
        assert_eq!(text((1, 19), (2, 19)), newer);
        assert_eq!(text((2, 18), (1, 19)), older);
        assert_eq!(text((1, 19), (2, 18)), newer);
    }

    #[test]
    fn protocol_mismatch_pauses() {
        let mut p = hello("1", 18, None, 0);
        p.protocol = 2;
        assert!(matches!(
            check_hello(&hello("1", 18, None, 0), &p),
            Ok(HelloOutcome::Paused(_))
        ));
    }

    #[test]
    fn library_mismatch_rejected() {
        let r = check_hello(&hello("1", 18, Some("a"), 0), &hello("1", 18, Some("b"), 0));
        assert!(matches!(r, Err(SyncError::Rejected { .. })));
        // Unbekannte Bibliothek (Beitritt) ist kein Widerspruch.
        let r = check_hello(&hello("1", 18, Some("a"), 0), &hello("1", 18, None, 0));
        assert!(matches!(r, Ok(HelloOutcome::Ok { .. })));
    }

    /// Der Text bei verschiedenen Versionen hat auch ohne brauchbare Angabe keine Lücke.
    #[test]
    fn empty_version_is_a_question_mark() {
        assert_eq!(clean_version(" 0.2.0\r".trim()), "0.2.0");
        for empty in ["", "\u{200B}\n", "  "] {
            assert_eq!(clean_version(empty), "?");
        }
        assert_eq!(clean_version(&"9".repeat(50)).len(), 32);
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("a\u{202E}b\n"), "ab");
        for c in [
            '\0', '\u{1F}', '\u{7F}', '\u{9F}', '\u{200B}', '\u{200F}', '\u{202A}', '\u{202E}',
            '\u{2060}', '\u{2069}', '\u{FEFF}',
        ] {
            assert_eq!(clean_name(&format!("Kü{c}che")), "Küche", "{c:?}");
        }
        for kept in ["Büro\u{2010}Mac", "机 🖥", "\u{200A}x"] {
            assert_eq!(clean_name(kept), kept);
        }
        // Erst bereinigen, dann kürzen.
        let long = format!("{}{}", "\u{200B}".repeat(70), "ä".repeat(70));
        assert_eq!(clean_name(&long), "ä".repeat(64));
        for empty in ["", "\u{202E}\n", "  "] {
            assert_eq!(clean_name(empty), "?");
        }
    }

    #[test]
    fn clock_skew_reported() {
        let six_min = 6 * 60 * 1000;
        for (a, b) in [(0, six_min), (six_min, 0)] {
            let r = check_hello(&hello("1", 18, None, a), &hello("1", 18, None, b)).unwrap();
            let HelloOutcome::Ok { clock_skew_ms } = r else {
                panic!()
            };
            assert_eq!(clock_skew_ms, six_min);
            assert!(clock_skew_ms >= CLOCK_SKEW_WARN_MS);
        }
    }
}
