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
//! - Geteilt ist nur, welche Geräte abholen (`Store::mail_devices`): Ein anderes kann den Abruf hier
//!   ausschalten. Danach richtet sich dieses Gerät vor jedem Abruf und sobald es davon erfährt
//!   ([`reconcile`]). Server, Benutzername und Passwort verlassen es nie.
//!
//! **Sperren.** Erst [`RUNNING`], dann die Bibliothek, nie umgekehrt. Der Abgleich wartet auf keine von
//! beiden: Er übergibt an eine eigene Aufgabe ([`settings_arrived`]).

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::LazyLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::watch;
use weile_core::{tr, Store};
use weile_mail::config::{self, MailConfig, MailStatus};

use crate::db::{Checked, CmdError, WriteResult};
use crate::env::Env;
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

/// Beweis, dass gerade niemand sonst abruft ([`RUNNING`]).
type Alone = tokio::sync::MutexGuard<'static, ()>;

/// Wartet auf das Ende eines laufenden Abrufs, aber nicht auf das einer Pause.
pub(crate) async fn run_alone() -> Result<Alone, SyncFailure> {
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
    /// Gekoppelte Geräte, die auch Mails abholen.
    pub others: Vec<OtherInbox>,
    /// Nur nach dem Speichern oder Entfernen: Das hat geklappt, aber das Passwort des bisherigen Kontos ließ sich
    /// nicht löschen, aus diesem Grund.
    #[cfg_attr(test, ts(optional))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_password_error: Option<String>,
}

/// Ein anderes Gerät, das Mails abholt.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "MailOtherInbox"))]
#[serde(rename_all = "camelCase")]
pub struct OtherInbox {
    /// Für `turnOff` beim Speichern.
    pub device_id: String,
    pub name: String,
}

/// Eingaben aus den Einstellungen. `password: None` lässt das gespeicherte Passwort, wie es ist.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub config: MailConfig,
    pub password: Option<String>,
    /// Geräte aus [`Info::others`], die nicht mehr abholen sollen, weil dieses es übernimmt. Zählt nur, wenn
    /// hier eingeschaltet wird; Kennungen, die (nicht mehr) dort stehen, werden übergangen.
    #[serde(default)]
    pub turn_off: Vec<String>,
    /// War er nach dem letzten Stand der Oberfläche an? Dann ist `enabled` kein neues Einschalten, auch wenn ein
    /// anderes Gerät ihn hier inzwischen ausgeschaltet hat. Fehlt es, zählt, was gespeichert ist.
    #[serde(default)]
    pub was_enabled: Option<bool>,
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

/// Liegen die Passwörter beider Konten unter demselben Namen im Schlüsselbund? `ignores_case`: Er unterscheidet
/// keine Groß- und Kleinschreibung, so unter Windows, und zwar beim ganzen Namen, auch beim Server. Wie genau
/// Windows vergleicht, ist nicht festgelegt; im Zweifel ist es derselbe Eintrag: Lieber bleibt ein altes Passwort
/// liegen, als dass das neue gelöscht wird.
fn same_entry(a: &MailConfig, b: &MailConfig, ignores_case: bool) -> bool {
    let (a, b) = (a.credential_user(), b.credential_user());
    a == b
        || ignores_case
            && (a.to_lowercase() == b.to_lowercase() || a.to_uppercase() == b.to_uppercase())
}

/// Löscht das Passwort eines Kontos, das nicht mehr gilt.
async fn forget_password<R: Runtime>(app: &AppHandle<R>, old: MailConfig) -> Result<(), String> {
    if old.host.is_empty() || old.username.is_empty() {
        return Ok(());
    }
    let a = app.clone();
    blocking(move || delete_password(&a, &old)).await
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

fn load<R: Runtime>(app: &AppHandle<R>) -> Result<MailConfig, String> {
    let db = store(app);
    let s = lock(&db)?;
    Ok(config::load(&s))
}

async fn info<R: Runtime>(app: &AppHandle<R>) -> Result<Info, String> {
    let (config, status, imported_total, others) = {
        let db = store(app);
        let s = lock(&db)?;
        let total = s.mail_import_count().map_err(|e| e.to_string())?;
        let others = if shared(app) {
            others(&s).map_err(|e| e.to_string())?
        } else {
            Vec::new()
        };
        (config::load(&s), config::load_status(&s), total, others)
    };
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
        others,
        old_password_error: None,
    })
}

// ------------------------------------------------------------------------------ Andere Geräte

/// Gibt es den Abgleich? In PROD nicht: Dann geht der Mail-Eingang nur dieses Gerät etwas an.
fn shared<R: Runtime>(app: &AppHandle<R>) -> bool {
    Env::of(app.config()).sync_available()
}

fn others(s: &Store) -> weile_core::Result<Vec<OtherInbox>> {
    let peers = s.mail_peers()?.into_iter();
    let view = |p: weile_core::SyncPeer| OtherInbox {
        device_id: p.device_id,
        name: p.name,
    };
    Ok(peers.map(view).collect())
}

/// Ergebnis von [`reconcile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reconciled {
    Unchanged,
    /// Die anderen Geräte wissen jetzt, dass dieses abholt.
    Announced,
    /// Ein anderes hat es hier ausgeschaltet.
    TurnedOff,
}

/// Ein anderes Gerät hat den Mail-Eingang hier ausgeschaltet; umgesetzt ist das vielleicht noch nicht. Ohne
/// gekoppeltes Gerät gilt der Eintrag nicht mehr.
fn turned_off_elsewhere(s: &Store) -> weile_core::Result<bool> {
    let own = s.mail_devices()?.get(s.device_id()).copied();
    Ok(own == Some(false) && !s.sync_peers()?.is_empty())
}

/// Bringt den Mail-Eingang hier und seinen Eintrag bei den geteilten Einstellungen zusammen; vor jedem Abruf,
/// solange kein anderer läuft.
///
/// - Eingeschaltet, aber kein eigener Eintrag (vor Schema 19 eingerichtet, neue Kennung nach einem Beitritt):
///   Die anderen erfahren es.
/// - Eingeschaltet, aber der Eintrag sagt aus: Ein anderes Gerät hat übernommen. Nur `enabled` ändert sich,
///   Server und Passwort bleiben. Ohne gekoppeltes Gerät gilt der Eintrag nicht mehr und wird erneuert:
///   Sonst holte niemand mehr ab.
/// - Ausgeschaltet oder ohne Gerätekennung: nichts.
pub fn reconcile(s: &mut Store, now: i64) -> weile_core::Result<Reconciled> {
    let mut config = config::load(s);
    if !config.enabled || s.device_id().is_empty() {
        return Ok(Reconciled::Unchanged);
    }
    if s.mail_devices()?.get(s.device_id()) == Some(&true) {
        return Ok(Reconciled::Unchanged);
    }
    if turned_off_elsewhere(s)? {
        config.enabled = false;
        config::save(s, &config)?;
        return Ok(Reconciled::TurnedOff);
    }
    config::save_shared(s, &config, None, true, &[], now)?;
    Ok(Reconciled::Announced)
}

/// Richtet sich mit [`reconcile`] nach den anderen Geräten und meldet, wenn hier ausgeschaltet wurde. Das
/// geschieht genau einmal: Danach ist der Mail-Eingang hier aus und bleibt es.
fn settle<R: Runtime>(app: &AppHandle<R>, _alone: &Alone) -> Result<(), String> {
    if !shared(app) {
        return Ok(());
    }
    let notice = {
        let db = store(app);
        let mut s = lock(&db)?;
        if reconcile(&mut s, crate::now()).map_err(|e| e.to_string())? != Reconciled::TurnedOff {
            return Ok(());
        }
        app.state::<Unseen>().set(&s, true);
        crate::sync::mail_turned_off(&s)
    };
    let _ = app.emit(EVENT_CHANGED, ());
    let _ = app.emit(crate::sync::EVENT_NOTICE, notice);
    Ok(())
}

/// Ein anderes Gerät hat den Mail-Eingang hier ausgeschaltet, und das Hauptfenster weiß es noch nicht. Gleich nach
/// dem Start hört es noch nicht zu: Es fragt danach, sobald es so weit ist ([`mail_inbox_turned_off`]).
#[derive(Default)]
pub struct Unseen(AtomicBool);

impl Unseen {
    /// Nur unter derselben Sperre der Bibliothek wie die Änderung, zu der es gehört: Sonst träfe ein gleichzeitiges
    /// Einschalten dazwischen, und die Meldung fehlte oder käme, obwohl er wieder an ist.
    fn set(&self, _locked: &Store, turned_off: bool) {
        self.0.store(turned_off, SeqCst);
    }
}

#[cfg(test)]
pub fn notice_pending<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.state::<Unseen>().0.load(SeqCst)
}

/// Geteilte Einstellungen kamen vom anderen Gerät. Wartet auf einen laufenden Abruf; während eines Beitritts
/// geschieht nichts, dann richtet sich der nächste Abruf danach.
pub async fn settings_arrived<R: Runtime>(app: AppHandle<R>) {
    let Ok(alone) = run_alone().await else {
        return;
    };
    if let Err(e) = settle(&app, &alone) {
        eprintln!("weile: Mail-Eingang: {e}");
    }
}

fn system_tz() -> String {
    jiff::tz::TimeZone::system()
        .iana_name()
        .unwrap_or("UTC")
        .to_string()
}

/// Ein Abruf, falls eingeschaltet. Speichert das Ergebnis und meldet neue Notizen.
pub async fn check<R: Runtime>(app: &AppHandle<R>) -> WriteResult<()> {
    let error = fetch(app).await?;
    if error.is_empty() {
        Ok(())
    } else {
        Err(error.into())
    }
}

/// Wie [`check`]. Scheitert der Abruf selbst, steht der Fehler im Status und kommt als Text zurück (leer: keiner);
/// `Err` ist, was in keinem Status steht.
async fn fetch<R: Runtime>(app: &AppHandle<R>) -> WriteResult<String> {
    let alone = run_alone().await?;
    settle(app, &alone)?;
    let config = load(app)?;
    if !config.enabled {
        return Ok(String::new());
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
    Ok(error)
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
pub async fn mail_inbox_info<R: Runtime>(app: AppHandle<R>) -> Result<Info, String> {
    info(&app).await
}

/// Speichert die Einstellungen (und ein neues Passwort). Eingeschaltet wird nur mit vollständigen
/// Angaben und einem Passwort; danach folgt sofort ein Abruf im Hintergrund. Die anderen Geräte erfahren,
/// ob dieses abholt, und die in `turn_off`, dass sie es nicht mehr tun.
///
/// Hat ein anderes Gerät ihn hier inzwischen ausgeschaltet, hebt bloßes Speichern das nicht auf: Alles andere wird
/// gespeichert, der Mail-Eingang bleibt oder geht aus, und das wird einmal gemeldet. Neu einschalten
/// (`was_enabled`) oder `turn_off` geht vor.
#[tauri::command]
pub async fn mail_inbox_save<R: Runtime>(
    _current: Checked,
    app: AppHandle<R>,
    input: Input,
) -> WriteResult<Info> {
    let mut config = input.config.normalized()?;
    let old = load(&app)?;
    let new_pw = input.password.filter(|p| !p.is_empty());
    {
        let (a, c) = (app.clone(), config.clone());
        blocking(move || {
            if let Some(pw) = new_pw {
                set_password(&a, &c, &pw)?;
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
    let notice = {
        let db = store(&app);
        let mut s = lock(&db)?;
        let (all, off) = (shared(&app), &input.turn_off);
        let stored = config::load(&s).enabled;
        // Gespeichert ist noch „an“: Das Ausschalten von dort wartet auf [`reconcile`].
        let pending = all && stored && turned_off_elsewhere(&s).map_err(|e| e.to_string())?;
        let saves_only = off.is_empty() && input.was_enabled.unwrap_or(stored);
        let turned_off = config.enabled && saves_only && pending;
        config.enabled &= !saves_only || stored && !pending;
        config::save_shared(&mut s, &config, None, all, off, crate::now())
            .map_err(|e| e.to_string())?;
        if turned_off || config.enabled {
            app.state::<Unseen>().set(&s, turned_off);
        }
        turned_off.then(|| crate::sync::mail_turned_off(&s))
    };
    let _ = app.emit(EVENT_CHANGED, ());
    if let Some(notice) = notice {
        let _ = app.emit(crate::sync::EVENT_NOTICE, notice);
    }
    if config.enabled {
        let a = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = check(&a).await {
                eprintln!("weile: Mail-Eingang: {e:?}");
            }
        });
    }
    // Anderes Konto oder anderer Server: das alte Passwort nicht liegen lassen. Erst jetzt: Wäre das Speichern
    // gescheitert, gälte das bisherige Konto noch. Und gespeichert ist gespeichert, auch wenn das hier scheitert.
    let forgotten = if same_entry(&old, &config, cfg!(windows)) {
        Ok(())
    } else {
        forget_password(&app, old).await
    };
    let mut info = info(&app).await?;
    info.old_password_error = forgotten.err();
    Ok(info)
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
pub async fn mail_inbox_check<R: Runtime>(
    _current: Checked,
    app: AppHandle<R>,
) -> WriteResult<Info> {
    // Scheitert der Abruf selbst, steht das im Status; die Oberfläche zeigt es von dort.
    fetch(&app).await?;
    Ok(info(&app).await?)
}

/// Mail-Eingang entfernen: Einstellungen leeren, Passwort aus dem Schlüsselbund löschen.
/// Angelegte Notizen bleiben, ebenso die Liste importierter Mails (gegen Dubletten).
#[tauri::command]
pub async fn mail_inbox_remove<R: Runtime>(
    _current: Checked,
    app: AppHandle<R>,
) -> WriteResult<Info> {
    let _guard = run_alone().await?;
    let old = load(&app)?;
    {
        let db = store(&app);
        let mut s = lock(&db)?;
        let (config, status) = (MailConfig::default(), MailStatus::default());
        config::save_shared(
            &mut s,
            &config,
            Some(&status),
            shared(&app),
            &[],
            crate::now(),
        )
        .map_err(|e| e.to_string())?;
    }
    drop(_guard);
    let _ = app.emit(EVENT_CHANGED, ());
    // Erst nach dem Speichern, wie in [`mail_inbox_save`].
    let forgotten = forget_password(&app, old).await;
    let mut info = info(&app).await?;
    info.old_password_error = forgotten.err();
    Ok(info)
}

/// Hat ein anderes Gerät ihn hier ausgeschaltet? `true` nur beim ersten Mal danach: Wer fragt, zeigt es an.
#[tauri::command]
pub fn mail_inbox_turned_off<R: Runtime>(app: AppHandle<R>) -> bool {
    app.state::<Unseen>().0.swap(false, SeqCst)
}

/// Einstellungen, die nur über die Befehle hier geändert werden.
pub fn is_protected(key: &str) -> bool {
    key == config::SETTING || key == config::STATUS_SETTING
}

/// Benutzername, dessen Passwort sich bei [`remember_passwords`] nicht löschen lässt.
#[cfg(test)]
pub const UNDELETABLE: &str = "klemmt";

/// Merkt sich Passwörter ab jetzt im ganzen Testprozess statt im Schlüsselbund des Systems.
#[cfg(test)]
pub fn remember_passwords() {
    use keyring::credential::{Credential, CredentialApi, CredentialBuilderApi};
    use keyring::{Error, Result};
    use std::any::Any;
    use std::collections::HashMap;
    use std::sync::{Mutex, Once};

    /// Je Dienst und Benutzer.
    type Secrets = HashMap<(String, String), Vec<u8>>;
    static ALL: LazyLock<Mutex<Secrets>> = LazyLock::new(Mutex::default);
    struct One((String, String));
    impl CredentialApi for One {
        fn set_secret(&self, secret: &[u8]) -> Result<()> {
            ALL.lock().unwrap().insert(self.0.clone(), secret.into());
            Ok(())
        }
        fn get_secret(&self) -> Result<Vec<u8>> {
            let all = ALL.lock().unwrap();
            all.get(&self.0).cloned().ok_or(Error::NoEntry)
        }
        fn delete_credential(&self) -> Result<()> {
            if self.0 .1.starts_with(UNDELETABLE) {
                return Err(Error::Invalid(UNDELETABLE.into(), "Test".into()));
            }
            let old = ALL.lock().unwrap().remove(&self.0);
            old.map(drop).ok_or(Error::NoEntry)
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }
    struct Builder;
    impl CredentialBuilderApi for Builder {
        fn build(&self, _: Option<&str>, service: &str, user: &str) -> Result<Box<Credential>> {
            Ok(Box::new(One((service.into(), user.into()))))
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }
    static SET: Once = Once::new();
    SET.call_once(|| keyring::set_default_credential_builder(Box::new(Builder)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use weile_core::SyncPeer;

    const T0: i64 = 1_796_000_000_000;

    /// Bibliothek des Geräts `id` mit eingerichtetem Mail-Eingang.
    fn device(id: &str, enabled: bool) -> Store {
        let mut s = Store::open_in_memory().unwrap().with_device(id).unwrap();
        s.ensure_library_id().unwrap();
        config::save(&mut s, &inbox(enabled)).unwrap();
        s
    }

    fn inbox(enabled: bool) -> MailConfig {
        MailConfig {
            enabled,
            host: "imap.example.org".into(),
            port: 1993,
            username: "geheimer-name".into(),
            allowed_senders: vec!["ich@example.org".into()],
        }
    }

    fn add_peer(s: &mut Store, id: &str, name: &str) {
        let peer = SyncPeer {
            device_id: id.into(),
            name: name.into(),
            fingerprint: format!("{id:0>64}"),
            address: String::new(),
            acked: Default::default(),
            last_seen: None,
            last_sync: None,
            last_error: String::new(),
            app_version: String::new(),
            schema_version: 19,
            paired_at: 1,
            last_check: None,
        };
        s.add_sync_peer(&peer).unwrap();
    }

    /// `a` und `b` derselben Bibliothek, gekoppelt.
    fn pair(a_on: bool, b_on: bool) -> (Store, Store) {
        let (mut a, mut b) = (device("a", a_on), device("b", b_on));
        let library = a.library_id().unwrap().unwrap();
        b.set_setting("libraryId", &library.into()).unwrap();
        add_peer(&mut a, "b", "Laptop");
        add_peer(&mut b, "a", "PC");
        (a, b)
    }

    fn sync(from: &Store, to: &mut Store) {
        let new = from.export_changes(&to.version_vector().unwrap(), usize::MAX);
        to.import_changes(&new.unwrap(), T0 + 60_000).unwrap();
    }

    fn save(s: &mut Store, enabled: bool, turn_off: &[&str], now: i64) {
        let off: Vec<String> = turn_off.iter().map(|x| x.to_string()).collect();
        config::save_shared(s, &inbox(enabled), None, true, &off, now).unwrap();
    }

    fn names(s: &Store) -> Vec<String> {
        others(s).unwrap().into_iter().map(|o| o.name).collect()
    }

    /// Wer schon vorher abgeholt hat (oder nach einem Beitritt eine neue Kennung), meldet sich von selbst.
    #[test]
    fn existing_inbox_is_announced() {
        let (mut a, mut b) = pair(true, false);
        assert_eq!(reconcile(&mut a, T0).unwrap(), Reconciled::Announced);
        assert_eq!(reconcile(&mut a, T0 + 1).unwrap(), Reconciled::Unchanged);
        assert_eq!(config::load(&a), inbox(true));
        // Wer nicht abholt, sagt auch nichts.
        assert_eq!(reconcile(&mut b, T0).unwrap(), Reconciled::Unchanged);
        assert!(b.mail_devices().unwrap().is_empty());

        // Das andere Gerät erfährt nur Kennung und an/aus.
        let new = a.export_changes(&b.version_vector().unwrap(), usize::MAX);
        let new = new.unwrap();
        let sent: Vec<_> = new.entries.iter().map(|e| e.uid.as_str()).collect();
        assert_eq!(sent, ["mailInbox:a"]);
        assert_eq!(new.entries[0].record["value"], "true");
        let text = serde_json::to_string(&new).unwrap();
        for secret in ["geheimer-name", "imap.example.org", "1993", "ich@example"] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
        sync(&a, &mut b);
        let pc = OtherInbox {
            device_id: "a".into(),
            name: "PC".into(),
        };
        assert_eq!(others(&b).unwrap(), [pc]);
        assert!(others(&a).unwrap().is_empty());
    }

    #[test]
    fn turned_off_elsewhere_keeps_the_account() {
        let (mut a, mut b) = pair(true, false);
        reconcile(&mut a, T0).unwrap();
        sync(&a, &mut b);
        save(&mut b, true, &["a"], T0 + 1);
        assert!(others(&b).unwrap().is_empty());
        sync(&b, &mut a);
        assert_eq!(reconcile(&mut a, T0 + 2).unwrap(), Reconciled::TurnedOff);
        assert_eq!(config::load(&a), inbox(false));
        assert_eq!(names(&a), ["Laptop"]);
        assert_eq!(reconcile(&mut a, T0 + 3).unwrap(), Reconciled::Unchanged);
        // `b` holt weiter ab.
        assert_eq!(reconcile(&mut b, T0 + 3).unwrap(), Reconciled::Unchanged);
        assert_eq!(config::load(&b), inbox(true));
    }

    /// Ohne Verbindung ausgeschaltet, und hier wurde inzwischen aus- und wieder eingeschaltet: Es gilt, was
    /// später geschah.
    #[test]
    fn turning_on_again_wins() {
        for later_here in [true, false] {
            let (mut a, mut b) = pair(true, false);
            reconcile(&mut a, T0).unwrap();
            sync(&a, &mut b);
            let (here, there) = if later_here { (20, 10) } else { (10, 20) };
            save(&mut b, true, &["a"], T0 + there);
            save(&mut a, false, &[], T0 + here - 1);
            save(&mut a, true, &[], T0 + here);
            sync(&b, &mut a);
            sync(&a, &mut b);
            let done = reconcile(&mut a, T0 + 30).unwrap();
            let want = if later_here {
                Reconciled::Unchanged
            } else {
                Reconciled::TurnedOff
            };
            assert_eq!(done, want);
            assert_eq!(config::load(&a), inbox(later_here));
            assert_eq!(reconcile(&mut b, T0 + 30).unwrap(), Reconciled::Unchanged);
            // Nach dem Abgleich eingeschaltet, gilt es auf jeden Fall, auch mit nachgehender Uhr.
            save(&mut a, true, &[], T0 - 1_000);
            sync(&a, &mut b);
            assert_eq!(reconcile(&mut a, T0 + 40).unwrap(), Reconciled::Unchanged);
            assert_eq!(names(&b), ["PC"]);
        }
    }

    #[test]
    fn unpaired_devices_are_not_listed() {
        let (mut a, mut b) = pair(true, true);
        reconcile(&mut a, T0).unwrap();
        for old in ["b-früher", "entkoppelt"] {
            let on = serde_json::Value::Bool(true);
            let key = format!("mailInbox:{old}");
            a.set_shared_setting(&key, &on, T0).unwrap();
        }
        assert_eq!(names(&a), [] as [String; 0]);
        reconcile(&mut b, T0).unwrap();
        sync(&b, &mut a);
        assert_eq!(names(&a), ["Laptop"]);
        a.remove_sync_peer("b").unwrap();
        assert_eq!(names(&a), [] as [String; 0]);
    }

    /// Ohne gekoppeltes Gerät nimmt niemand diesem hier den Abruf ab, was immer noch in den Einträgen steht.
    #[test]
    fn without_peers_nothing_is_turned_off() {
        let mut s = device("a", true);
        let off = serde_json::Value::Bool(false);
        s.set_shared_setting("mailInbox:a", &off, T0).unwrap();
        assert_eq!(reconcile(&mut s, T0).unwrap(), Reconciled::Announced);
        assert_eq!(config::load(&s), inbox(true));
        assert!(s.mail_devices().unwrap()["a"]);
    }

    #[test]
    fn no_device_id_changes_nothing() {
        let mut s = Store::open_in_memory().unwrap();
        config::save(&mut s, &inbox(true)).unwrap();
        assert_eq!(reconcile(&mut s, T0).unwrap(), Reconciled::Unchanged);
        save(&mut s, false, &[], T0);
        assert_eq!(config::load(&s), inbox(false));
        save(&mut s, true, &["b"], T0);
        assert_eq!(config::load(&s), inbox(true));
        assert!(s.mail_devices().unwrap().is_empty());
        assert!(others(&s).unwrap().is_empty());
        assert!(s.version_vector().unwrap().is_empty());
    }

    /// Windows unterscheidet bei den Namen keine Groß- und Kleinschreibung: Das Passwort der anderen Schreibweise ist
    /// das gerade gespeicherte. Anderswo sind es zwei.
    #[test]
    fn another_spelling_is_the_same_entry_on_windows() {
        let account = |user: &str, host: &str, port| MailConfig {
            username: user.into(),
            host: host.into(),
            port,
            ..inbox(true)
        };
        let old = account("Jörg@example.org", "imap.example.org", 993);
        for user in ["jörg@example.org", "JÖRG@Example.org"] {
            let new = account(user, "imap.example.org", 993);
            assert!(same_entry(&old, &new, true), "{user}");
            assert!(!same_entry(&old, &new, false), "{user}");
        }
        // Eine Bibliothek kann den Server noch in anderer Schreibweise enthalten.
        let server = account("Jörg@example.org", "IMAP.example.org", 993);
        assert!(same_entry(&old, &server, true));
        for ignores_case in [true, false] {
            assert!(same_entry(&old, &old, ignores_case));
            for other in [
                account("jana@example.org", "imap.example.org", 993),
                account("Jörg@example.org", "mail.example.org", 993),
                account("Jörg@example.org", "imap.example.org", 1993),
            ] {
                assert!(!same_entry(&old, &other, ignores_case), "{other:?}");
            }
        }
    }

    /// Vorhandene Aufrufer schicken kein `turnOff`.
    #[test]
    fn input_without_turn_off_still_works() {
        let json = serde_json::json!({"config": inbox(true), "password": null});
        let input: Input = serde_json::from_value(json.clone()).unwrap();
        assert_eq!((input.config, input.turn_off), (inbox(true), vec![]));
        assert_eq!(input.was_enabled, None);
        let mut json = json;
        json["turnOff"] = serde_json::json!(["b"]);
        let input: Input = serde_json::from_value(json).unwrap();
        assert_eq!(input.turn_off, ["b"]);
    }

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
        // Ohne den prozessweiten Vorgabewert: Den setzen andere Tests ([`remember_passwords`]).
        let mock = keyring::mock::default_credential_builder();
        let made = mock.build(None, "io.weile.test.mail-inbox", "u@imap.example.org:993");
        let e = keyring::Entry::new_with_credential(made.unwrap());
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
