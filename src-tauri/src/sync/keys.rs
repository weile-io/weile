//! Privater Schlüssel dieses Geräts im Schlüsselbund des Systems, je Bibliothek einer.
//!
//! Er steht nirgends sonst: nicht in Datenbank, Datei, Sicherung, Protokoll oder Fehlertext.
//!
//! **Zwei Einträge.** Gewöhnlich steht der Schlüssel unter der Kennung der Bibliothek. Ein neuer, der
//! zusammen mit einer neuen Gerätekennung gelten soll (`Manager::new_key`), kommt zuerst unter
//! Bibliothek und Gerätekennung ([`prepare_identity`]). Er zählt damit erst, wenn die Bibliothek
//! diese Kennung hat, egal wo es dazwischen abbricht; [`load_identity`] bringt ihn dann an den
//! gewöhnlichen Platz.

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

/// Schlüsselbund des Systems (siehe `mail`); Benutzer ist die Kennung der Bibliothek, bei einem
/// vorbereiteten Schlüssel dazu die des Geräts.
pub struct SystemKeys {
    /// `{identifier}.sync`, also je Umgebung getrennt.
    pub service: String,
}

impl SystemKeys {
    fn entry(&self, library_id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, library_id).map_err(message)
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

/// Warum es keinen Schlüssel gibt.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyError {
    /// Der Schlüsselbund antwortet nicht; ob es einen Schlüssel gibt, ist offen.
    Unavailable(String),
    /// Der Eintrag ist da, aber kein Schlüssel.
    Unusable,
}

/// Platz eines vorbereiteten Schlüssels, siehe Moduldoku.
fn prepared(library_id: &str, device_id: &str) -> String {
    format!("{library_id}/{device_id}")
}

fn read(keys: &dyn KeyStore, account: &str) -> Result<Option<Identity>, KeyError> {
    let der = keys.load(account).map_err(KeyError::Unavailable)?;
    der.map(|der| Identity::from_pkcs8(&der))
        .transpose()
        .map_err(|_| KeyError::Unusable)
}

/// Schlüssel der Bibliothek, die unter `device_id` läuft. Fehlt er sicher, entsteht mit `create` ein
/// neuer. Ein Fehler oder ein unbrauchbarer Eintrag führt nie dazu: Der alte wäre überschrieben, und
/// die gekoppelten Geräte wiesen dieses ab.
pub fn load_identity(
    keys: &dyn KeyStore,
    library_id: &str,
    device_id: &str,
    create: bool,
) -> Result<Option<Identity>, KeyError> {
    let own = prepared(library_id, device_id);
    if let Some(identity) = read(keys, &own)? {
        // Gelingt das nicht, bleibt er vorerst, wo er ist.
        if keys.save(library_id, &identity.to_pkcs8()).is_ok() {
            let _ = keys.delete(&own);
        }
        return Ok(Some(identity));
    }
    if let Some(identity) = read(keys, library_id)? {
        return Ok(Some(identity));
    }
    if !create {
        return Ok(None);
    }
    let identity = generate()?;
    keys.save(library_id, &identity.to_pkcs8())
        .map_err(KeyError::Unavailable)?;
    Ok(Some(identity))
}

/// Legt einen neuen Schlüssel ab, der gilt, sobald die Bibliothek unter `device_id` läuft. Der bisherige
/// bleibt bis dahin. `abandoned`: Niemand wartet mehr darauf; dann bleibt nichts zurück.
pub fn prepare_identity(
    keys: &dyn KeyStore,
    library_id: &str,
    device_id: &str,
    abandoned: &dyn Fn() -> bool,
) -> Result<Identity, KeyError> {
    let identity = generate()?;
    keys.save(&prepared(library_id, device_id), &identity.to_pkcs8())
        .map_err(KeyError::Unavailable)?;
    if abandoned() {
        discard_prepared(keys, library_id, device_id);
    }
    Ok(identity)
}

/// Die Bibliothek bekam `device_id` doch nicht. Ein Rest im Schlüsselbund schadet nicht.
pub fn discard_prepared(keys: &dyn KeyStore, library_id: &str, device_id: &str) {
    let _ = keys.delete(&prepared(library_id, device_id));
}

fn generate() -> Result<Identity, KeyError> {
    Identity::generate().map_err(|e| KeyError::Unavailable(e.to_string()))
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
    fn load(&self, library_id: &str) -> Result<Option<Vec<u8>>, String> {
        use std::sync::atomic::Ordering::SeqCst;
        // Je Zugriff werden beide Plätze gelesen; gezählt wird der Zugriff.
        if library_id.contains('/') {
            self.loads.fetch_add(1, SeqCst);
        }
        while self.hold.load(SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if let Some(e) = self.error.lock().unwrap().clone() {
            return Err(e);
        }
        Ok(self.keys.lock().unwrap().get(library_id).cloned())
    }

    fn save(&self, library_id: &str, pkcs8: &[u8]) -> Result<(), String> {
        if let Some(e) = self.save_error.lock().unwrap().clone() {
            return Err(e);
        }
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

    fn load(keys: &MemoryKeys, library: &str, create: bool) -> Result<Option<Identity>, KeyError> {
        load_identity(keys, library, "dev", create)
    }

    #[test]
    fn a_key_is_created_only_when_there_is_none() {
        let keys = MemoryKeys::default();
        assert!(load(&keys, "l", false).unwrap().is_none());
        assert_eq!(keys.saves.load(SeqCst), 0);
        let first = load(&keys, "l", true).unwrap().unwrap();
        let again = load(&keys, "l", true).unwrap().unwrap();
        assert_eq!(first.fingerprint(), again.fingerprint());
        let other = load(&keys, "m", true).unwrap().unwrap();
        assert_ne!(first.fingerprint(), other.fingerprint());
        assert_eq!(keys.saves.load(SeqCst), 2);
        // Kein Zugriff und ein unbrauchbarer Eintrag: Der alte bleibt stehen.
        *keys.error.lock().unwrap() = Some("gesperrt".into());
        let e = load(&keys, "l", true).unwrap_err();
        assert_eq!(e, KeyError::Unavailable("gesperrt".into()));
        *keys.error.lock().unwrap() = None;
        keys.save("l", b"GEHEIM").unwrap();
        assert_eq!(load(&keys, "l", true).unwrap_err(), KeyError::Unusable);
        assert_eq!(keys.keys.lock().unwrap()["l"], b"GEHEIM");
        keys.delete("l").unwrap();
        assert!(load(&keys, "l", false).unwrap().is_none());
    }

    /// Ein vorbereiteter Schlüssel gilt nur unter seiner Gerätekennung und wandert dann an den
    /// gewöhnlichen Platz.
    #[test]
    fn a_prepared_key_waits_for_its_device_id() {
        let keys = MemoryKeys::default();
        let old = load(&keys, "l", true).unwrap().unwrap();
        let new = prepare_identity(&keys, "l", "neu", &|| false).unwrap();
        let now = load(&keys, "l", false).unwrap().unwrap();
        assert_eq!(now.fingerprint(), old.fingerprint());
        for failing in [true, false] {
            *keys.save_error.lock().unwrap() = failing.then(|| "voll".into());
            let now = load_identity(&keys, "l", "neu", false).unwrap().unwrap();
            assert_eq!(now.fingerprint(), new.fingerprint());
            let entries = if failing { 2 } else { 1 };
            assert_eq!(keys.keys.lock().unwrap().len(), entries);
        }
        let now = load(&keys, "l", false).unwrap().unwrap();
        assert_eq!(now.fingerprint(), new.fingerprint());
        // Aufgegeben: Es bleibt nichts zurück.
        prepare_identity(&keys, "l", "nie", &|| true).unwrap();
        assert_eq!(keys.keys.lock().unwrap().len(), 1);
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
