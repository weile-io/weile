//! Fehler der Sync-Befehle: Art für die Oberfläche und Text für den Nutzer.

use serde::Serialize;
use weile_core::tr;
use weile_sync::{RejectCode, SyncError};

/// Was die Oberfläche bekommt, wenn ein Sync-Befehl scheitert.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SyncFailure {
    pub kind: SyncFailureKind,
    /// Fertiger Text für den Nutzer.
    pub message: String,
    /// Name des Geräts, auf dem dieses noch in der Liste steht und von Hand zu entfernen ist.
    pub still_paired: Option<String>,
    /// Kennung des gekoppelten Geräts, das abgewiesen hat, falls sein Schlüssel es verriet.
    pub peer: Option<String>,
}

/// Art eines [`SyncFailure`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum SyncFailureKind {
    /// Sync gibt es in dieser Umgebung nicht.
    NotAvailable,
    /// Hier läuft gerade ein Beitritt, ein Bibliothekswechsel oder etwas anderes, das allein laufen muss.
    Busy,
    /// Vom Nutzer abgebrochen.
    Cancelled,
    /// Zum Abbrechen ist es zu spät: Die Bibliothek wird schon ersetzt oder die Geräte sind gekoppelt.
    TooLate,
    /// Ein anderer Ablauf oder das Beenden der App kam dazwischen.
    Interrupted,
    /// Die eingegebene Adresse ist keine.
    BadAddress,
    /// Das gewählte Gerät meldet sich nicht mehr im Netz.
    NotFound,
    Unreachable,
    /// Das andere Gerät hat eine andere Bibliothek: Statt „Wieder verbinden“ hilft nur Beitreten.
    OtherLibrary,
    /// Auf dem anderen Gerät ist „Gerät hinzufügen“ nicht (mehr) offen.
    PairingClosed,
    /// Auf dem anderen Gerät läuft schon eine Kopplung oder ein Beitritt.
    PeerBusy,
    /// Der Code wurde auf einem der Geräte abgelehnt.
    Declined,
    /// Auf den Code hat niemand rechtzeitig geantwortet.
    PairingTimedOut,
    /// Das andere Gerät hat dieses entfernt. Es braucht einen neuen Schlüssel (`sync_new_key`), und der
    /// löst alle seine Kopplungen, auch die mit weiteren Geräten; deshalb vorher fragen.
    Removed,
    /// Dieses Gerät hat das andere entfernt: Das andere braucht einen neuen Schlüssel.
    PeerRemoved,
    /// Ein Gerät steht beim anderen noch unter einem früheren Schlüssel und ist dort zu entfernen.
    KeyConflict,
    /// Das andere Gerät hat dieses nicht (mehr) gekoppelt.
    NotPaired,
    /// Verschiedene Weile-Versionen.
    VersionMismatch,
    /// Eine Seite ist hinter ihrem eigenen Stand (alte Kopie der Bibliothek).
    BehindOwnHistory,
    /// Die Datenbank ist beschädigt.
    Damaged,
    /// Gerade wird noch geschrieben; gleich noch einmal prüfen.
    StillEditing,
    /// Der Abgleich ist aus oder pausiert.
    NotRunning,
    /// Zu diesem Gerät besteht keine Verbindung.
    NotConnected,
    /// Für dieses Gerät gibt es noch keinen Prüfbericht.
    NoReport,
    KeychainUnavailable,
    KeyMissing,
    KeyUnusable,
    PortInUse,
    NoDeviceId,
    NoLibraryId,
    /// Der Ordner für die Sicherung vor dem Beitritt ist nicht erreichbar.
    BackupUnavailable,
    /// Beim Beitritt: Hier gibt es inzwischen mehr Notizen, als der Nutzer zum Ersetzen freigab.
    MoreNotes,
    /// Die Bibliothek wurde ersetzt, seit das Fenster geladen hat; es muss neu laden.
    LibraryReplaced,
    /// Es ist keine Bibliothek mehr offen; die App meldet das selbst und beendet sich.
    LibraryUnavailable,
    /// Eine Antwort auf einen Konflikt oder eine Löschfrage kam zu spät: Darüber ist schon entschieden, oder es sieht
    /// inzwischen anders aus als das Gezeigte. Neu laden.
    Settled,
    /// Nur `message` hilft weiter.
    Other,
}

use SyncFailureKind as Kind;

impl SyncFailure {
    pub fn new(kind: SyncFailureKind, message: String) -> Self {
        Self {
            kind,
            message,
            still_paired: None,
            peer: None,
        }
    }

    /// Text mit dem Hinweis, was auf dem anderen Gerät zu tun ist. Die Oberfläche zeigt ihn selbst.
    pub fn with_hint(&self) -> String {
        let text = &self.message;
        let Some(name) = &self.still_paired else {
            return text.clone();
        };
        let hint = tr!(
            "Auf „{name}“ steht dieses Gerät noch in der Liste. Bitte es dort entfernen.",
            "This device is still listed on “{name}”. Please remove it there."
        );
        format!("{text} {hint}")
    }

    pub fn busy() -> Self {
        Self::new(
            Kind::Busy,
            tr!(
                "Weile wechselt gerade die Bibliothek oder verbindet Geräte. Bitte warten, bis das fertig ist.",
                "Weile is switching the library or connecting devices right now. Please wait until that has finished."
            ),
        )
    }

    pub fn cancelled() -> Self {
        Self::new(Kind::Cancelled, tr!("Abgebrochen", "Cancelled"))
    }

    pub fn interrupted() -> Self {
        Self::new(
            Kind::Interrupted,
            tr!(
                "Das wurde unterbrochen. Bitte noch einmal versuchen.",
                "This was interrupted. Please try again."
            ),
        )
    }

    pub fn unreachable() -> Self {
        Self::new(
            Kind::Unreachable,
            tr!(
                "Das andere Gerät antwortet nicht. Bitte prüfen, ob beide im selben Netz sind, Sync dort läuft und die Firewall Weile durchlässt.",
                "The other device does not answer. Please check that both are on the same network, that sync is running there and that the firewall lets Weile through."
            ),
        )
    }
}

impl std::fmt::Display for SyncFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<String> for SyncFailure {
    fn from(message: String) -> Self {
        Self::new(Kind::Other, message)
    }
}

impl From<SyncFailure> for String {
    fn from(e: SyncFailure) -> Self {
        e.message
    }
}

impl From<weile_core::Error> for SyncFailure {
    fn from(e: weile_core::Error) -> Self {
        let kind = match e {
            weile_core::Error::Settled(_) => Kind::Settled,
            _ => Kind::Other,
        };
        Self::new(kind, e.to_string())
    }
}

impl From<&SyncError> for SyncFailure {
    fn from(e: &SyncError) -> Self {
        use std::io::ErrorKind as K;
        let kind = match e {
            // Auch Dateifehler sind `Io`; hierher gehören nur die der Verbindung.
            SyncError::Io(e) => match e.kind() {
                K::ConnectionRefused
                | K::ConnectionReset
                | K::ConnectionAborted
                | K::NotConnected
                | K::BrokenPipe
                | K::TimedOut
                | K::UnexpectedEof
                | K::HostUnreachable
                | K::NetworkUnreachable
                | K::NetworkDown
                | K::AddrNotAvailable => Kind::Unreachable,
                _ => Kind::Other,
            },
            SyncError::Rejected { code, message } => {
                let kind = match code {
                    Some(RejectCode::NotPaired | RejectCode::UnknownThere) => Kind::NotPaired,
                    Some(RejectCode::Removed) => Kind::Removed,
                    Some(RejectCode::PeerRemoved) => Kind::PeerRemoved,
                    Some(RejectCode::OtherLibrary) => Kind::OtherLibrary,
                    Some(RejectCode::KeyConflict | RejectCode::DeviceIdChanged) => {
                        Kind::KeyConflict
                    }
                    Some(RejectCode::PairingClosed) => Kind::PairingClosed,
                    Some(RejectCode::Busy) => Kind::PeerBusy,
                    Some(RejectCode::Declined) => Kind::Declined,
                    Some(RejectCode::TimedOut) => Kind::PairingTimedOut,
                    None => Kind::Other,
                };
                return Self::new(kind, message.clone());
            }
            SyncError::Paused(_) => Kind::VersionMismatch,
            SyncError::BehindOwnHistory { .. } => Kind::BehindOwnHistory,
            SyncError::Damaged(_) => Kind::Damaged,
            SyncError::StillEditing => Kind::StillEditing,
            SyncError::Cancelled => return Self::cancelled(),
            SyncError::Unavailable(_) => Kind::LibraryUnavailable,
            SyncError::Tls(_) | SyncError::Protocol(_) | SyncError::Core(_) => Kind::Other,
        };
        Self::new(kind, e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_has_kind_and_text() {
        let e = SyncError::Rejected {
            code: Some(RejectCode::OtherLibrary),
            message: "anders".into(),
        };
        let v = serde_json::to_value(SyncFailure::from(&e)).unwrap();
        let expected = serde_json::json!({
            "kind": "other_library", "message": "anders", "stillPaired": null, "peer": null
        });
        assert_eq!(v, expected);
        let kind = |e: SyncError| SyncFailure::from(&e).kind;
        assert_eq!(kind(SyncError::StillEditing), Kind::StillEditing);
        assert_eq!(
            kind(SyncError::Io(std::io::ErrorKind::ConnectionRefused.into())),
            Kind::Unreachable
        );
        // Eine volle Platte ist kein Netzproblem.
        let full = std::io::ErrorKind::StorageFull.into();
        assert_eq!(kind(SyncError::Io(full)), Kind::Other);
    }
}
