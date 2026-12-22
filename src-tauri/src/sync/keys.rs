//! Privater Schlüssel im Schlüsselbund des Systems.
//!
//! Er steht nirgends sonst: nicht in Datenbank, Datei, Sicherung, Protokoll oder Fehlertext.
//!
//! **Je Bibliothek und Gerätekennung einer** ([`account`]), nie einer für beide Kopien einer
//! Bibliothek: Jede läuft unter ihrer eigenen Kennung (`weile_core::sync::device`), und was die eine
//! mit ihrem Schlüssel macht, darf die Kopplungen der anderen nicht berühren. Bekommt eine Bibliothek
//! eine neue Kennung, hat sie damit auch keinen Schlüssel mehr, so wie sie keine Gegenstellen mehr hat.

use weile_core::tr;
use weile_sync::Identity;

/// Platz des Schlüssels im Schlüsselbund.
pub fn account(library_id: &str, device_id: &str) -> String {
    format!("{library_id}/{device_id}")
}

/// Aufbewahrung der Schlüssel (PKCS#8, DER) unter ihrem [`account`]. Alle Aufrufe können lange blockieren (Dialoge des
/// Systems).
pub trait KeyStore: Send + Sync {
    /// `Ok(None)`: Es gibt sicher keinen. Lässt sich das nicht sagen (gesperrt, kein Zugriff), ist es
    /// ein Fehler.
    fn load(&self, account: &str) -> Result<Option<Vec<u8>>, String>;
    fn save(&self, account: &str, pkcs8: &[u8]) -> Result<(), String>;
    /// Gibt es keinen, ist das kein Fehler.
    fn delete(&self, account: &str) -> Result<(), String>;
}

/// Schlüsselbund des Systems (siehe `mail`); Benutzer ist der Platz des Schlüssels.
pub struct SystemKeys {
    /// `{identifier}.sync`, also je Umgebung getrennt.
    pub service: String,
}

impl SystemKeys {
    fn entry(&self, account: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, account).map_err(message)
    }
}

/// Text zu einem Fehler des Schlüsselbunds.
fn message(e: keyring::Error) -> String {
    match e {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => {
            let text = tr!(
                "Weile kommt nicht an den Sync-Schlüssel im Schlüsselbund. Bitte den Schlüsselbund entsperren, dann erneut versuchen. ({e})",
                "Weile cannot access the sync key in the keychain. Please unlock the keychain, then try again. ({e})"
            );
            if cfg!(target_os = "linux") {
                let hint = tr!(
                    "Weile braucht dafür einen Secret-Service-Dienst wie GNOME Keyring oder KWallet.",
                    "Weile needs a Secret Service provider such as GNOME Keyring or KWallet for this."
                );
                format!("{text} {hint}")
            } else {
                text
            }
        }
        // Der eigene Text dieses Fehlers listet ganze Einträge auf.
        keyring::Error::Ambiguous(_) => tr!(
            "Im Schlüsselbund gibt es mehrere Einträge für den Sync-Schlüssel. Bitte die überzähligen löschen, dann erneut versuchen.",
            "There are several entries for the sync key in the keychain. Please delete the surplus ones, then try again."
        ),
        e => tr!(
            "Der Schlüsselbund hat den Zugriff auf den Sync-Schlüssel abgelehnt. Bitte erneut versuchen. ({e})",
            "The keychain refused access to the sync key. Please try again. ({e})"
        ),
    }
}

impl KeyStore for SystemKeys {
    fn load(&self, account: &str) -> Result<Option<Vec<u8>>, String> {
        match self.entry(account)?.get_secret() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(message(e)),
        }
    }

    fn save(&self, account: &str, pkcs8: &[u8]) -> Result<(), String> {
        self.entry(account)?.set_secret(pkcs8).map_err(message)
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(message(e)),
        }
    }
}

/// Warum es keinen Schlüssel gibt.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyError {
    /// Der Schlüsselbund antwortet nicht; ob es einen Schlüssel gibt, ist offen.
    Unavailable(String),
    /// Der Eintrag ist da, aber kein Schlüssel.
    Unusable,
}

/// Der Schlüssel unter `account`. Fehlt er sicher, entsteht mit `create` ein neuer. Ein Fehler oder ein
/// unbrauchbarer Eintrag führt nie dazu: Der alte wäre überschrieben, und die gekoppelten Geräte
/// wiesen dieses ab.
pub fn load_identity(
    keys: &dyn KeyStore,
    account: &str,
    create: bool,
) -> Result<Option<Identity>, KeyError> {
    match keys.load(account).map_err(KeyError::Unavailable)? {
        Some(der) => match Identity::from_pkcs8(&der) {
            Ok(identity) => Ok(Some(identity)),
            Err(_) => Err(KeyError::Unusable),
        },
        None if create => create_identity(keys, account).map(Some),
        None => Ok(None),
    }
}

/// Legt unter `account` einen neuen Schlüssel ab; was dort stand, ist danach weg.
pub fn create_identity(keys: &dyn KeyStore, account: &str) -> Result<Identity, KeyError> {
    let identity = Identity::generate().map_err(|e| KeyError::Unavailable(e.to_string()))?;
    keys.save(account, &identity.to_pkcs8())
        .map_err(KeyError::Unavailable)?;
    Ok(identity)
}

/// Schlüsselbund für Tests, mit Zählern und Störungen.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryKeys {
    pub keys: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
    /// Antwort des Systems statt eines Schlüssels.
    pub error: std::sync::Mutex<Option<String>>,
    /// Fehler beim Speichern.
    pub save_error: std::sync::Mutex<Option<String>>,
    pub loads: std::sync::atomic::AtomicUsize,
    pub saves: std::sync::atomic::AtomicUsize,
    /// Solange gesetzt, wartet jedes `load` (Dialog des Systems offen).
    pub hold: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
impl KeyStore for MemoryKeys {
    fn load(&self, account: &str) -> Result<Option<Vec<u8>>, String> {
        use std::sync::atomic::Ordering::SeqCst;
        self.loads.fetch_add(1, SeqCst);
        while self.hold.load(SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if let Some(e) = self.error.lock().unwrap().clone() {
            return Err(e);
        }
        Ok(self.keys.lock().unwrap().get(account).cloned())
    }

    fn save(&self, account: &str, pkcs8: &[u8]) -> Result<(), String> {
        if let Some(e) = self.save_error.lock().unwrap().clone() {
            return Err(e);
        }
        self.saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut keys = self.keys.lock().unwrap();
        keys.insert(account.into(), pkcs8.into());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), String> {
        self.keys.lock().unwrap().remove(account);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering::SeqCst;

    #[test]
    fn a_key_is_created_only_when_there_is_none() {
        let keys = MemoryKeys::default();
        assert!(load_identity(&keys, "l", false).unwrap().is_none());
        assert_eq!(keys.saves.load(SeqCst), 0);
        let first = load_identity(&keys, "l", true).unwrap().unwrap();
        let again = load_identity(&keys, "l", true).unwrap().unwrap();
        assert_eq!(first.fingerprint(), again.fingerprint());
        let other = load_identity(&keys, "m", true).unwrap().unwrap();
        assert_ne!(first.fingerprint(), other.fingerprint());
        assert_eq!(keys.saves.load(SeqCst), 2);
        // Kein Zugriff und ein unbrauchbarer Eintrag: Der alte bleibt stehen.
        *keys.error.lock().unwrap() = Some("gesperrt".into());
        let e = load_identity(&keys, "l", true).unwrap_err();
        assert_eq!(e, KeyError::Unavailable("gesperrt".into()));
        *keys.error.lock().unwrap() = None;
        keys.save("l", b"GEHEIM").unwrap();
        assert_eq!(
            load_identity(&keys, "l", true).unwrap_err(),
            KeyError::Unusable
        );
        assert_eq!(keys.keys.lock().unwrap()["l"], b"GEHEIM");
        keys.delete("l").unwrap();
        assert!(load_identity(&keys, "l", false).unwrap().is_none());
    }

    /// Zuordnung der Fehler; der Schlüsselbund selbst ist hier nicht im Spiel.
    #[test]
    fn keychain_errors_say_what_to_do_and_hide_the_entries() {
        let secret = keyring::Error::BadEncoding(b"GEHEIM".to_vec());
        for e in [secret, keyring::Error::Ambiguous(Vec::new())] {
            let text = message(e);
            assert!(!text.contains("GEHEIM") && !text.contains("71"), "{text}");
            assert!(text.contains("erneut versuchen") || text.contains("try again"));
        }
        let denied = message(keyring::Error::NoStorageAccess("Dialog abgelehnt".into()));
        assert!(denied.contains("Dialog abgelehnt"));
        assert!(denied.contains("entsperren") || denied.contains("unlock"));
        assert_eq!(denied.contains("KWallet"), cfg!(target_os = "linux"));
    }
}
