//! Begrüßung und Versionsprüfung.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use weile_core::tr;

use crate::{Result, SyncError};

/// Protokollversion (Rahmen und Nachrichten).
pub(crate) const PROTOCOL_VERSION: u32 = 1;
/// Höchstlänge einer Gerätekennung (ASCII).
pub(crate) const MAX_DEVICE_ID: usize = 128;
/// Ab dieser Abweichung der Uhren (ms) gibt es einen Hinweis.
pub(crate) const CLOCK_SKEW_WARN_MS: i64 = 300_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Hello {
    pub protocol: u32,
    pub schema_version: i64,
    pub app_version: String,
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
            return Err(SyncError::Rejected(tr!(
                "Das Gerät gehört zu einer anderen Bibliothek.",
                "The device belongs to a different library."
            )));
        }
    }
    if own.protocol != peer.protocol || own.schema_version != peer.schema_version {
        let (name, theirs, mine) = (&peer.name, &peer.app_version, &own.app_version);
        return Ok(HelloOutcome::Paused(tr!(
            "Sync pausiert: {name} hat Weile {theirs}, dieses Gerät {mine}. Bitte aktualisieren.",
            "Sync paused: {name} runs Weile {theirs}, this device {mine}. Please update."
        )));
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
        assert!(matches!(r, Err(SyncError::Rejected(_))));
        // Unbekannte Bibliothek (Beitritt) ist kein Widerspruch.
        let r = check_hello(&hello("1", 18, Some("a"), 0), &hello("1", 18, None, 0));
        assert!(matches!(r, Ok(HelloOutcome::Ok { .. })));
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
