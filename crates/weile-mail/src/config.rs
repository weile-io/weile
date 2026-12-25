//! Einstellungen des Mail-Eingangs (ohne Passwort, das liegt im Schlüsselbund des Systems).

use serde::{Deserialize, Serialize};
use weile_core::{tr, Store};

/// Schlüssel in `settings`: die Einstellungen ([`MailConfig`]).
pub const SETTING: &str = "mailInbox";
/// Schlüssel in `settings`: Ergebnis des letzten Abrufs ([`MailStatus`]).
pub const STATUS_SETTING: &str = "mailInboxStatus";
/// IMAP über TLS (implizit, RFC 8314). STARTTLS auf 143 wird nicht angeboten.
pub const DEFAULT_PORT: u16 = 993;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct MailConfig {
    /// Wird abgerufen? Aus, solange nichts eingerichtet ist.
    pub enabled: bool,
    /// IMAP-Server, z. B. `imap.example.org` (ohne Schema und Port).
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Nur Mails von diesen Adressen werden Notizen (Kleinbuchstaben, ohne Dubletten).
    pub allowed_senders: Vec<String>,
}

impl Default for MailConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: DEFAULT_PORT,
            username: String::new(),
            allowed_senders: Vec::new(),
        }
    }
}

/// Ergebnis des letzten Abrufs, für die Einstellungen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct MailStatus {
    /// Letzter Abruf (ms UTC), ob erfolgreich oder nicht.
    pub checked_at: Option<i64>,
    /// Fehler des letzten Abrufs; leer, wenn er geklappt hat.
    pub error: String,
    /// Beim letzten Abruf angelegte Notizen.
    pub last_imported: i64,
    /// Beim letzten Abruf nicht importierte Mails (Absender und Grund), höchstens [`MAX_REJECTED`].
    pub last_rejected: Vec<Rejected>,
}

/// Höchstens so viele abgelehnte Mails stehen im Status.
pub const MAX_REJECTED: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "MailRejected"))]
#[serde(rename_all = "camelCase")]
pub struct Rejected {
    /// Absender laut `From` (kann gefälscht sein).
    pub sender: String,
    pub reason: String,
}

/// Adresse vereinfachen: Leerraum weg, Kleinbuchstaben, `<…>` entfernen.
pub fn normalize_address(s: &str) -> String {
    s.trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim()
        .to_lowercase()
}

/// Grobe Prüfung `lokal@domain.tld` (keine volle RFC 5322, es geht um Tippfehler).
pub fn looks_like_address(s: &str) -> bool {
    let Some((local, domain)) = s.rsplit_once('@') else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !s.chars().any(|c| c.is_whitespace() || c == ',' || c == ';')
}

impl MailConfig {
    /// Prüft und vereinfacht die Eingaben. Fehler sind für Menschen geschrieben.
    pub fn normalized(mut self) -> Result<Self, String> {
        let host = self.host.trim().to_lowercase();
        let host = host
            .strip_prefix("imaps://")
            .or_else(|| host.strip_prefix("imap://"))
            .unwrap_or(&host)
            .trim_end_matches('/')
            .to_string();
        // `host:port` zusammen eingegeben?
        let (host, port) = match host.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') && p.chars().all(|c| c.is_ascii_digit()) => {
                (h.to_string(), p.parse::<u16>().ok())
            }
            _ => (host, None),
        };
        if let Some(p) = port {
            self.port = p;
        }
        self.host = host;
        self.username = self.username.trim().to_string();
        let mut senders: Vec<String> = Vec::new();
        for s in &self.allowed_senders {
            for part in s.split([',', ';', '\n', ' ']) {
                let a = normalize_address(part);
                if a.is_empty() {
                    continue;
                }
                if !looks_like_address(&a) {
                    return Err(tr!(
                        "„{a}“ ist keine gültige Mail-Adresse",
                        "“{a}” is not a valid email address"
                    ));
                }
                if !senders.contains(&a) {
                    senders.push(a);
                }
            }
        }
        self.allowed_senders = senders;
        if self.port == 0 {
            self.port = DEFAULT_PORT;
        }
        if self.enabled {
            self.check_complete()?;
        }
        Ok(self)
    }

    /// Alles da, was ein Abruf braucht?
    pub fn check_complete(&self) -> Result<(), String> {
        if self.host.is_empty()
            || self.host.contains(char::is_whitespace)
            || self.host.contains('/')
            || self.host.contains('@')
        {
            return Err(tr!(
                "Bitte den IMAP-Server angeben, z. B. imap.example.org",
                "Please enter the IMAP server, e.g. imap.example.org"
            ));
        }
        if self.username.is_empty() {
            return Err(tr!("Benutzername fehlt", "Username missing"));
        }
        if self.allowed_senders.is_empty() {
            return Err(tr!(
                "Mindestens eine erlaubte Absender-Adresse angeben – sonst würde jede Mail eine Notiz",
                "Enter at least one allowed sender address – otherwise every mail would become a note"
            ));
        }
        Ok(())
    }

    /// Ist die Adresse erlaubt?
    pub fn allows(&self, address: &str) -> bool {
        let a = normalize_address(address);
        self.allowed_senders.contains(&a)
    }

    /// Schlüssel für das Passwort im Schlüsselbund: an Konto und Server gebunden.
    pub fn credential_user(&self) -> String {
        format!("{}@{}:{}", self.username, self.host, self.port)
    }
}

pub fn load(store: &Store) -> MailConfig {
    store
        .get_setting(SETTING)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

pub fn save(store: &mut Store, config: &MailConfig) -> weile_core::Result<()> {
    store.set_setting(SETTING, &serde_json::to_value(config)?)
}

/// Speichert die Einstellungen (und `status`) zusammen mit dem, was die anderen Geräte davon wissen: ob
/// dieses abholt, und dass es die in `turn_off` nicht mehr tun. `shared`: Es gibt den Abgleich. Alles oder
/// nichts, siehe [`Store::save_mail_inbox`].
pub fn save_shared(
    store: &mut Store,
    config: &MailConfig,
    status: Option<&MailStatus>,
    shared: bool,
    turn_off: &[String],
    now: i64,
) -> weile_core::Result<()> {
    let mut settings = vec![(SETTING, serde_json::to_value(config)?)];
    if let Some(status) = status {
        settings.push((STATUS_SETTING, serde_json::to_value(status)?));
    }
    store.save_mail_inbox(&settings, shared.then_some(config.enabled), turn_off, now)
}

pub fn load_status(store: &Store) -> MailStatus {
    store
        .get_setting(STATUS_SETTING)
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

pub fn save_status(store: &mut Store, status: &MailStatus) -> weile_core::Result<()> {
    store.set_setting(STATUS_SETTING, &serde_json::to_value(status)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> MailConfig {
        MailConfig {
            enabled: true,
            host: " IMAPS://Mail.Example.org:1993/ ".into(),
            port: 993,
            username: " me ".into(),
            allowed_senders: vec![
                "Me@Example.org, <other@example.net>".into(),
                "me@example.org".into(),
            ],
        }
    }

    #[test]
    fn normalizes_host_port_and_senders() {
        let c = cfg().normalized().unwrap();
        assert_eq!(c.host, "mail.example.org");
        assert_eq!(c.port, 1993);
        assert_eq!(c.username, "me");
        assert_eq!(c.allowed_senders, ["me@example.org", "other@example.net"]);
        assert!(c.allows("ME@example.org"));
        assert!(!c.allows("me@example.org.evil"));
    }

    #[test]
    fn refuses_bad_input() {
        let mut c = cfg();
        c.allowed_senders = vec!["kein-at".into()];
        assert!(c.normalized().unwrap_err().contains("kein-at"));
        let mut c = cfg();
        c.allowed_senders.clear();
        assert!(c.normalized().is_err(), "ohne Absender nicht einschalten");
        let mut c = cfg();
        c.host = "user@imap.example.org".into();
        assert!(c.normalized().is_err());
    }

    #[test]
    fn incomplete_config_can_be_saved_while_off() {
        let c = MailConfig {
            enabled: false,
            ..Default::default()
        };
        assert!(c.normalized().is_ok());
    }

    #[test]
    fn roundtrip_in_settings() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(load(&s), MailConfig::default());
        let c = cfg().normalized().unwrap();
        save(&mut s, &c).unwrap();
        assert_eq!(load(&s), c);
        let st = MailStatus {
            checked_at: Some(5),
            error: "x".into(),
            last_imported: 2,
            last_rejected: vec![Rejected {
                sender: "a@b.c".into(),
                reason: "r".into(),
            }],
        };
        save_status(&mut s, &st).unwrap();
        assert_eq!(load_status(&s), st);
    }
}
