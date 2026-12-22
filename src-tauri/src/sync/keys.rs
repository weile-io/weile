//! Privater Schlüssel dieses Geräts im Schlüsselbund des Systems, je Bibliothek einer.
//!
//! Er steht nirgends sonst: nicht in Datenbank, Datei, Sicherung, Protokoll oder Fehlertext.

use weile_core::tr;
use weile_sync::Identity;

/// Aufbewahrung der Schlüssel (PKCS#8, DER). Alle Aufrufe können lange blockieren (Dialoge des
/// Systems).
pub trait KeyStore: Send + Sync {
    /// `Ok(None)`: Es gibt sicher keinen. Lässt sich das nicht sagen (gesperrt, kein Zugriff), ist es
    /// ein Fehler.
    fn load(&self, library_id: &str) -> Result<Option<Vec<u8>>, String>;
    fn save(&self, library_id: &str, pkcs8: &[u8]) -> Result<(), String>;
    fn delete(&self, library_id: &str) -> Result<(), String>;
}

/// Schlüsselbund des Systems (siehe `mail`); Benutzer ist die Kennung der Bibliothek.
pub struct SystemKeys {
    /// `{identifier}.sync`, also je Umgebung getrennt.
    pub service: String,
}

impl SystemKeys {
    fn entry(&self, library_id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, library_id).map_err(message)
    }
}

/// Text zu einem Fehler des Schlüsselbunds. `Ambiguous` listet in seinem eigenen Text ganze
/// Einträge auf.
fn message(e: keyring::Error) -> String {
    match e {
        keyring::Error::Ambiguous(_) => tr!(
            "Schlüsselbund: Für den Sync-Schlüssel gibt es mehrere Einträge",
            "Keychain: there are several entries for the sync key"
        ),
        e => crate::mail::keyring_message(e),
    }
}

impl KeyStore for SystemKeys {
    fn load(&self, library_id: &str) -> Result<Option<Vec<u8>>, String> {
        match self.entry(library_id)?.get_secret() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(message(e)),
        }
    }

    fn save(&self, library_id: &str, pkcs8: &[u8]) -> Result<(), String> {
        self.entry(library_id)?.set_secret(pkcs8).map_err(message)
    }

    fn delete(&self, library_id: &str) -> Result<(), String> {
        match self.entry(library_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(message(e)),
        }
    }
}

/// Schlüssel der Bibliothek. Fehlt er sicher (`Ok(None)`), entsteht mit `create` ein neuer. Ein
/// Fehler oder ein unbrauchbarer Eintrag führt nie dazu: Der alte wäre überschrieben, und die
/// gekoppelten Geräte wiesen dieses ab.
pub fn load_identity(
    keys: &dyn KeyStore,
    library_id: &str,
    create: bool,
) -> Result<Option<Identity>, String> {
    if let Some(der) = keys.load(library_id)? {
        let identity = Identity::from_pkcs8(&der).map_err(|_| {
            tr!(
                "Der Sync-Schlüssel im Schlüsselbund ist unbrauchbar",
                "The sync key in the keychain is unusable"
            )
        })?;
        return Ok(Some(identity));
    }
    if !create {
        return Ok(None);
    }
    let identity = Identity::generate().map_err(|e| e.to_string())?;
    keys.save(library_id, &identity.to_pkcs8())?;
    Ok(Some(identity))
}

/// Schlüsselbund für Tests, mit Zählern und Störungen.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryKeys {
    pub keys: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
    /// Antwort des Systems statt eines Schlüssels.
    pub error: std::sync::Mutex<Option<String>>,
    pub loads: std::sync::atomic::AtomicUsize,
    pub saves: std::sync::atomic::AtomicUsize,
    /// Solange gesetzt, wartet jedes `load` (Dialog des Systems offen).
    pub hold: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
impl KeyStore for MemoryKeys {
    fn load(&self, library_id: &str) -> Result<Option<Vec<u8>>, String> {
        use std::sync::atomic::Ordering::SeqCst;
        self.loads.fetch_add(1, SeqCst);
        while self.hold.load(SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if let Some(e) = self.error.lock().unwrap().clone() {
            return Err(e);
        }
        Ok(self.keys.lock().unwrap().get(library_id).cloned())
    }

    fn save(&self, library_id: &str, pkcs8: &[u8]) -> Result<(), String> {
        self.saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut keys = self.keys.lock().unwrap();
        keys.insert(library_id.into(), pkcs8.into());
        Ok(())
    }

    fn delete(&self, library_id: &str) -> Result<(), String> {
        self.keys.lock().unwrap().remove(library_id);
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
        assert_eq!(load_identity(&keys, "l", true).unwrap_err(), "gesperrt");
        *keys.error.lock().unwrap() = None;
        keys.save("l", b"GEHEIM").unwrap();
        let e = load_identity(&keys, "l", true).unwrap_err();
        assert!(!e.contains("GEHEIM") && !e.contains("71"), "{e}");
        assert_eq!(keys.keys.lock().unwrap()["l"], b"GEHEIM");
        keys.delete("l").unwrap();
        assert!(load_identity(&keys, "l", false).unwrap().is_none());
    }

    /// Zuordnung der Fehler; der Schlüsselbund selbst ist hier nicht im Spiel.
    #[test]
    fn keychain_errors_are_readable_and_hide_the_entries() {
        let secret = keyring::Error::BadEncoding(b"GEHEIM".to_vec());
        for e in [secret, keyring::Error::Ambiguous(Vec::new())] {
            let text = message(e);
            assert!(!text.contains("GEHEIM") && !text.contains("71"), "{text}");
            assert!(text.starts_with("Schlüsselbund") || text.starts_with("Keychain"));
        }
        let denied = keyring::Error::NoStorageAccess("Dialog abgelehnt".into());
        assert!(message(denied).contains("Dialog abgelehnt"));
    }
}
