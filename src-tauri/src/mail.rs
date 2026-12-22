//! Mail-Eingang (F11): Abruf im Hintergrund, Passwort im Schlüsselbund, Befehle für die
//! Einstellungen. Abholen und Anlegen der Notizen macht `weile-mail`.
//!
//! - Einstellungen in `settings` (`mailInbox`, ohne Passwort), Ergebnis des letzten Abrufs in
//!   `mailInboxStatus`.
//! - Das Passwort liegt im Schlüsselbund des Systems (macOS-Schlüsselbund, Windows-
//!   Anmeldeinformationsverwaltung, Secret Service unter Linux), unter dem Identifier der App
//!   (DEV/TEST getrennt) und `benutzer@server:port`. Nie in der Datenbank, nie im Backup.
//! - Abgerufen wird beim Start, alle [`INTERVAL`] und mit „Jetzt abrufen“. Ein Abruf zur Zeit
//!   ([`RUNNING`]): Zwei gleichzeitige könnten dieselbe Mail doppelt anlegen.

use std::sync::LazyLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::watch;
use weile_core::tr;
use weile_mail::config::{self, MailConfig, MailStatus};

use crate::db::{Checked, CmdError, WriteResult};
use crate::sync::{SyncFailure, SyncFailureKind};

pub const EVENT_CHANGED: &str = "mail-inbox-changed";
pub const INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Ein Abruf zur Zeit (Hintergrund und Knopf).
static RUNNING: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

/// Es wird gerade ein Beitritt vorbereitet oder er läuft.
static PAUSED: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::channel(false).0);

/// Solange es das gibt, wird nichts abgerufen.
pub struct Pause {
    _running: Option<tokio::sync::MutexGuard<'static, ()>>,
}

impl Drop for Pause {
    fn drop(&mut self) {
        PAUSED.send_replace(false);
    }
}

/// So lange darf ein laufender Abruf eine Pause aufhalten.
const PAUSE_WAIT: Duration = Duration::from_secs(20);

/// Hält den Abruf an, wartet dazu auf das Ende eines laufenden. Wer sonst darauf wartet, bekommt
/// „beschäftigt“. Blockiert; nicht aus `async`.
pub fn pause_blocking() -> Result<Pause, String> {
    PAUSED.send_replace(true);
    // Hebt die Pause auch bei einem Fehler wieder auf.
    let mut pause = Pause { _running: None };
    let wait = async { tokio::time::timeout(PAUSE_WAIT, RUNNING.lock()).await };
    let running = tauri::async_runtime::block_on(wait).map_err(|_| {
        tr!(
            "Weile ruft gerade Mail ab. Bitte gleich noch einmal versuchen.",
            "Weile is fetching mail right now. Please try again in a moment."
        )
    })?;
    pause._running = Some(running);
    Ok(pause)
}

/// Die Pause gilt im ganzen Prozess: Tests, die sie brauchen, laufen nacheinander.
#[cfg(test)]
pub static ONE_TEST: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

#[cfg(test)]
pub fn paused() -> bool {
    *PAUSED.borrow()
}

/// Wartet auf das Ende eines laufenden Abrufs, aber nicht auf das einer Pause.
async fn run_alone() -> Result<tokio::sync::MutexGuard<'static, ()>, SyncFailure> {
    let mut paused = PAUSED.subscribe();
    tokio::select! {
        biased;
        _ = paused.wait_for(|p| *p) => Err(SyncFailure::busy()),
        guard = RUNNING.lock() => Ok(guard),
    }
}

/// Was die Einstellungen anzeigen.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MailInboxInfo"))]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub config: MailConfig,
    pub status: MailStatus,
    /// Liegt für dieses Konto ein Passwort im Schlüsselbund?
    pub has_password: bool,
    /// Fehler beim Zugriff auf den Schlüsselbund, falls einer auftrat.
    pub keyring_error: Option<String>,
    /// Bisher importierte Mails (alle Abrufe).
    pub imported_total: i64,
    pub imported_folder: &'static str,
    pub rejected_folder: &'static str,
}

/// Eingaben aus den Einstellungen. `password: None` lässt das gespeicherte Passwort, wie es ist.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub config: MailConfig,
    pub password: Option<String>,
}

// ------------------------------------------------------------------------------ Schlüsselbund

fn service<R: Runtime>(app: &AppHandle<R>) -> String {
    format!("{}.mail-inbox", app.config().identifier)
}

fn entry<R: Runtime>(app: &AppHandle<R>, config: &MailConfig) -> Result<keyring::Entry, String> {
    keyring::Entry::new(&service(app), &config.credential_user()).map_err(keyring_message)
}

fn keyring_message(e: keyring::Error) -> String {
    match e {
        keyring::Error::NoStorageAccess(_) | keyring::Error::PlatformFailure(_) => tr!(
            "Kein Zugriff auf den Schlüsselbund des Systems ({e}). Unter Linux braucht Weile einen Secret-Service-Dienst wie GNOME Keyring oder KWallet.",
            "No access to the system keychain ({e}). On Linux, Weile needs a Secret Service provider such as GNOME Keyring or KWallet."
        ),
        e => tr!("Schlüsselbund: {e}", "Keychain: {e}"),
    }
}

/// Passwort aus dem Schlüsselbund; `Ok(None)`, wenn keins gespeichert ist.
fn password<R: Runtime>(app: &AppHandle<R>, config: &MailConfig) -> Result<Option<String>, String> {
    match entry(app, config)?.get_password() {
        Ok(p) => Ok(Some(p)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(keyring_message(e)),
    }
}

fn set_password<R: Runtime>(
    app: &AppHandle<R>,
    config: &MailConfig,
    pw: &str,
) -> Result<(), String> {
    entry(app, config)?
        .set_password(pw)
        .map_err(keyring_message)
}

fn delete_password<R: Runtime>(app: &AppHandle<R>, config: &MailConfig) -> Result<(), String> {
    match entry(app, config)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(keyring_message(e)),
    }
}

/// Schlüsselbund-Zugriffe blockieren (D-Bus, Dialoge des Systems): nicht im UI-Thread.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

// ------------------------------------------------------------------------------ Abruf

fn store<R: Runtime>(app: &AppHandle<R>) -> crate::SharedStore {
    app.state::<crate::SharedStore>().inner().clone()
}

fn lock(db: &crate::SharedStore) -> Result<std::sync::MutexGuard<'_, weile_core::Store>, String> {
    db.lock()
        .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))
}

fn load<R: Runtime>(app: &AppHandle<R>) -> Result<(MailConfig, MailStatus, i64), String> {
    let db = store(app);
    let s = lock(&db)?;
    let total = s.mail_import_count().map_err(|e| e.to_string())?;
    Ok((config::load(&s), config::load_status(&s), total))
}

async fn info<R: Runtime>(app: &AppHandle<R>) -> Result<Info, String> {
    let (config, status, imported_total) = load(app)?;
    let (has_password, keyring_error) = if config.host.is_empty() || config.username.is_empty() {
        (false, None)
    } else {
        let (a, c) = (app.clone(), config.clone());
        match blocking(move || password(&a, &c)).await {
            Ok(p) => (p.is_some(), None),
            Err(e) => (false, Some(e)),
        }
    };
    Ok(Info {
        config,
        status,
        has_password,
        keyring_error,
        imported_total,
        imported_folder: weile_mail::imap::IMPORTED_FOLDER,
        rejected_folder: weile_mail::imap::REJECTED_FOLDER,
    })
}

fn system_tz() -> String {
    jiff::tz::TimeZone::system()
        .iana_name()
        .unwrap_or("UTC")
        .to_string()
}

/// Ein Abruf, falls eingeschaltet. Speichert das Ergebnis und meldet neue Notizen.
pub async fn check<R: Runtime>(app: &AppHandle<R>) -> WriteResult<()> {
    let _guard = run_alone().await?;
    let (config, _, _) = load(app)?;
    if !config.enabled {
        return Ok(());
    }
    let pw = {
        let (a, c) = (app.clone(), config.clone());
        blocking(move || password(&a, &c)).await
    };
    let result = match pw {
        Ok(Some(pw)) => {
            let db = store(app);
            weile_mail::check(&config, &pw, &db, &system_tz(), crate::now).await
        }
        Ok(None) => Err((
            weile_mail::Report::default(),
            tr!(
                "Kein Passwort gespeichert – bitte in den Einstellungen eingeben",
                "No password saved – please enter it in Settings"
            ),
        )),
        Err(e) => Err((weile_mail::Report::default(), e)),
    };
    let (report, error) = match result {
        Ok(r) => (r, String::new()),
        Err((r, e)) => (r, e),
    };
    let status = MailStatus {
        checked_at: Some(crate::now()),
        error: error.clone(),
        last_imported: report.imported.len() as i64,
        last_rejected: report.rejected.clone(),
    };
    {
        let db = store(app);
        let mut s = lock(&db)?;
        config::save_status(&mut s, &status).map_err(|e| e.to_string())?;
    }
    for id in &report.imported {
        let _ = app.emit(crate::agent::EVENT_CHANGED, id.clone());
    }
    let _ = app.emit(EVENT_CHANGED, ());
    if error.is_empty() {
        Ok(())
    } else {
        Err(error.into())
    }
}

/// Wartet bis zum nächsten Abruf: `every`; kam dem letzten eine Pause dazwischen, nur bis zu deren Ende.
async fn next_check(last: &WriteResult<()>, every: Duration) {
    match last {
        Err(CmdError::Typed(e)) if e.kind == SyncFailureKind::Busy => {
            let _ = PAUSED.subscribe().wait_for(|p| !*p).await;
        }
        _ => tokio::time::sleep(every).await,
    }
}

/// Hintergrund-Abruf: kurz nach dem Start, dann alle [`INTERVAL`].
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    std::thread::spawn(move || {
        // Erst die Oberfläche starten lassen; der Schlüsselbund fragt evtl. nach.
        std::thread::sleep(Duration::from_secs(10));
        loop {
            tauri::async_runtime::block_on(async {
                let done = check(&app).await;
                if let Err(e) = &done {
                    eprintln!("weile: Mail-Eingang: {e:?}");
                }
                next_check(&done, INTERVAL).await;
            });
        }
    });
}

// ------------------------------------------------------------------------------ Commands

#[tauri::command]
pub async fn mail_inbox_info(app: AppHandle) -> Result<Info, String> {
    info(&app).await
}

/// Speichert die Einstellungen (und ein neues Passwort). Eingeschaltet wird nur mit vollständigen
/// Angaben und einem Passwort; danach folgt sofort ein Abruf im Hintergrund.
#[tauri::command]
pub async fn mail_inbox_save(_current: Checked, app: AppHandle, input: Input) -> WriteResult<Info> {
    let config = input.config.normalized()?;
    let (old, _, _) = load(&app)?;
    let new_pw = input.password.filter(|p| !p.is_empty());
    {
        let (a, c, o, pw) = (app.clone(), config.clone(), old.clone(), new_pw.clone());
        blocking(move || {
            if let Some(pw) = pw {
                set_password(&a, &c, &pw)?;
            }
            // Anderes Konto oder anderer Server: das alte Passwort nicht liegen lassen.
            if !o.host.is_empty() && o.credential_user() != c.credential_user() {
                delete_password(&a, &o)?;
            }
            if c.enabled && password(&a, &c)?.is_none() {
                return Err(tr!(
                    "Bitte das Passwort eingeben",
                    "Please enter the password"
                ));
            }
            Ok(())
        })
        .await?;
    }
    {
        let db = store(&app);
        let mut s = lock(&db)?;
        config::save(&mut s, &config).map_err(|e| e.to_string())?;
    }
    let _ = app.emit(EVENT_CHANGED, ());
    if config.enabled {
        let a = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = check(&a).await {
                eprintln!("weile: Mail-Eingang: {e:?}");
            }
        });
    }
    Ok(info(&app).await?)
}

/// Prüft Server, Anmeldung und Posteingang, ohne etwas zu importieren. Gibt die Zahl der Mails
/// im Posteingang zurück. Ohne `password` gilt das gespeicherte.
#[tauri::command]
pub async fn mail_inbox_test(app: AppHandle, input: Input) -> Result<u32, String> {
    let mut config = input.config.normalized()?;
    config.enabled = false; // nur für die Prüfung; Absender sind dafür nicht nötig
    if config.host.is_empty() || config.username.is_empty() {
        return Err(tr!(
            "Bitte Server und Benutzername angeben",
            "Please enter server and username"
        ));
    }
    let pw = match input.password.filter(|p| !p.is_empty()) {
        Some(p) => p,
        None => {
            let (a, c) = (app.clone(), config.clone());
            blocking(move || password(&a, &c))
                .await?
                .ok_or_else(|| tr!("Bitte das Passwort eingeben", "Please enter the password"))?
        }
    };
    weile_mail::test_connection(&config, &pw).await
}

/// Ruft sofort ab (auch wenn der Hintergrund-Abruf gerade wartet).
#[tauri::command]
pub async fn mail_inbox_check(_current: Checked, app: AppHandle) -> WriteResult<Info> {
    // Ein Fehler steht danach im Status; die Oberfläche zeigt ihn von dort.
    // Andere Fehler stehen im Ergebnis des letzten Abrufs.
    if let Err(e @ CmdError::Typed(_)) = check(&app).await {
        return Err(e);
    }
    Ok(info(&app).await?)
}

/// Mail-Eingang entfernen: Einstellungen leeren, Passwort aus dem Schlüsselbund löschen.
/// Angelegte Notizen bleiben, ebenso die Liste importierter Mails (gegen Dubletten).
#[tauri::command]
pub async fn mail_inbox_remove(_current: Checked, app: AppHandle) -> WriteResult<Info> {
    let _guard = run_alone().await?;
    let (old, _, _) = load(&app)?;
    if !old.host.is_empty() && !old.username.is_empty() {
        let a = app.clone();
        blocking(move || delete_password(&a, &old)).await?;
    }
    {
        let db = store(&app);
        let mut s = lock(&db)?;
        config::save(&mut s, &MailConfig::default()).map_err(|e| e.to_string())?;
        config::save_status(&mut s, &MailStatus::default()).map_err(|e| e.to_string())?;
    }
    drop(_guard);
    let _ = app.emit(EVENT_CHANGED, ());
    Ok(info(&app).await?)
}

/// Einstellungen, die nur über die Befehle hier geändert werden.
pub fn is_protected(key: &str) -> bool {
    key == config::SETTING || key == config::STATUS_SETTING
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Aus einem Blocking-Thread der Laufzeit, wie beim Beitritt. Wer während der Pause abrufen will,
    /// wartet nicht, auch wenn er schon vorher anstand.
    #[test]
    fn pause_keeps_others_out() {
        tauri::async_runtime::block_on(async {
            let _one = ONE_TEST.lock().await;
            let running = run_alone().await.unwrap();
            let waiting = tauri::async_runtime::spawn(run_alone());
            let pausing = tauri::async_runtime::spawn_blocking(pause_blocking);
            assert!(waiting.await.unwrap().is_err(), "wartet auf die Pause");
            drop(running);
            let pause = pausing.await.unwrap().unwrap();
            assert!(run_alone().await.is_err());
            drop(pause);
            drop(run_alone().await.unwrap());
        });
    }

    /// Kam ein Beitritt dazwischen, geht es gleich danach weiter, nicht erst nach [`INTERVAL`].
    #[test]
    fn a_pause_delays_only_until_it_ends() {
        tauri::async_runtime::block_on(async {
            let _one = ONE_TEST.lock().await;
            let pausing = tauri::async_runtime::spawn_blocking(pause_blocking);
            let pause = pausing.await.unwrap().unwrap();
            let busy: WriteResult<()> = run_alone().await.map(drop).map_err(Into::into);
            let hour = Duration::from_secs(3600);
            let next = tauri::async_runtime::spawn(async move { next_check(&busy, hour).await });
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(!next.inner().is_finished(), "wartet das Ende der Pause ab");
            drop(pause);
            let ended = tokio::time::timeout(Duration::from_secs(5), next).await;
            ended.expect("nicht erst nach dem Abstand").unwrap();
            // Sonst gilt der Abstand.
            for other in [Ok(()), Err("Server weg".to_string().into())] {
                let next = next_check(&other, hour);
                let early = tokio::time::timeout(Duration::from_millis(50), next).await;
                assert!(early.is_err());
            }
        });
    }

    #[test]
    fn protects_its_settings() {
        assert!(is_protected("mailInbox"));
        assert!(is_protected("mailInboxStatus"));
        assert!(!is_protected("exportDir"));
    }

    #[test]
    fn keyring_roundtrip_with_mock() {
        keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
        let e = keyring::Entry::new("io.weile.test.mail-inbox", "u@imap.example.org:993").unwrap();
        // Der Mock speichert je Entry; hier geht es um die Fehlerzuordnung.
        assert!(matches!(e.get_password(), Err(keyring::Error::NoEntry)));
        e.set_password("geheim").unwrap();
        assert_eq!(e.get_password().unwrap(), "geheim");
        e.delete_credential().unwrap();
        assert!(matches!(
            e.delete_credential(),
            Err(keyring::Error::NoEntry)
        ));
    }
}
