//! Mail-Eingang (F11): Mails aus einem eigenen Postfach per IMAP abholen und als Notizen anlegen.
//!
//! - Nur Mails von erlaubten Absendern werden Notizen ([`config::MailConfig::allowed_senders`]);
//!   meldet der Server des Postfachs `dmarc=fail`, gilt der Absender als gefälscht.
//! - Betreff → Titel, Text → Blöcke (Markdown wie bei Agenten, ohne Verweise), Anhänge → Blöcke,
//!   am Ende ein Absatz „Per Mail von …“ mit `#mail`. Zeitpunkt: `Date` der Mail.
//! - Danach wird die Mail auf dem Server verschoben (importiert bzw. abgelehnt), nie gelöscht.
//!   `mail_imports` verhindert Dubletten, falls das Verschieben scheitert.
//!
//! Die App ruft [`check`] im Hintergrund und auf Knopfdruck auf; das Passwort kommt aus dem
//! Schlüsselbund des Systems und wird hier nur durchgereicht.

pub mod config;
pub mod imap;
pub mod note;
pub mod parse;
pub mod process;

use std::sync::Mutex;

use weile_core::Store;

pub use config::{MailConfig, MailStatus, Rejected};
pub use process::Report;

/// Ein Abruf: verbinden, Posteingang abarbeiten, abmelden.
pub async fn check(
    config: &MailConfig,
    password: &str,
    store: &Mutex<Store>,
    tz: &str,
    now: impl Fn() -> i64,
) -> Result<Report, (Report, String)> {
    config
        .check_complete()
        .map_err(|e| (Report::default(), e))?;
    let account = imap::Account {
        host: &config.host,
        port: config.port,
        username: &config.username,
        password,
    };
    let mut inbox = imap::connect(&account)
        .await
        .map_err(|e| (Report::default(), e))?;
    let result = process::run(&mut inbox, store, config, tz, now).await;
    inbox.logout().await;
    result
}

/// Nur Verbindung und Anmeldung prüfen (Knopf „Verbindung testen“). Gibt die Zahl der Mails im
/// Posteingang zurück.
pub async fn test_connection(config: &MailConfig, password: &str) -> Result<u32, String> {
    let account = imap::Account {
        host: &config.host,
        port: config.port,
        username: &config.username,
        password,
    };
    let inbox = imap::connect(&account).await?;
    let n = inbox.exists();
    inbox.logout().await;
    Ok(n)
}
