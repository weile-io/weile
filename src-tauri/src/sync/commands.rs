//! Befehle der Ansicht „Sync“. Sie scheitern mit [`SyncFailure`]: Die Art steht in `kind`, der Text ist
//! nur zum Anzeigen da. Aufrufen darf sie nur das Hauptfenster, außer denen zu Konflikten, Löschfragen
//! und fehlenden Anhängen: Die stehen auch in Notizfenstern an.

use tauri::{AppHandle, Manager as _};
use weile_core::{tr, AdoptedOver, PurgeQuestion, ReplacedVersion, SyncConflict, SyncObject};

use super::{
    review, ConnectMode, State, SyncCheckReport, SyncConflictView, SyncConnected, SyncFailure,
    SyncQuestionView, SyncStatus, Target,
};
use crate::db::{Db, WriteDb, WriteResult};

type Done<T> = Result<T, SyncFailure>;

fn manager(window: &tauri::Window) -> Done<State> {
    if window.label() != "main" {
        return Err(tr!(
            "Nur im Hauptfenster möglich",
            "Only possible in the main window"
        )
        .into());
    }
    let state = window.try_state::<State>();
    let state = state.ok_or_else(|| tr!("Datenbank gesperrt", "Database locked"))?;
    Ok(state.inner().clone())
}

/// Zustand nach einer Änderung. Er wartet kurz auf die Bibliothek.
async fn status(manager: State) -> Done<SyncStatus> {
    let read = tauri::async_runtime::spawn_blocking(move || manager.status());
    Ok(read.await.map_err(|e| e.to_string())?)
}

#[tauri::command]
pub async fn sync_status(window: tauri::Window) -> Done<SyncStatus> {
    status(manager(&window)?).await
}

/// Einschalten.
#[tauri::command]
pub async fn sync_enable(window: tauri::Window) -> Done<SyncStatus> {
    let m = manager(&window)?;
    m.enable().await?;
    status(m).await
}

/// „Erneut versuchen“, wenn der Abgleich eingeschaltet ist und nicht läuft (`SyncStatus.problem`). Ob es
/// gelungen ist, sagt der Zustand.
#[tauri::command]
pub async fn sync_retry(window: tauri::Window) -> Done<SyncStatus> {
    let m = manager(&window)?;
    m.retry().await?;
    status(m).await
}

/// Neuer Schlüssel, siehe `Manager::new_key`: alle Gegenstellen vergessen, danach neu koppeln. „Wieder
/// verbinden“ macht das bei Bedarf selbst; diesen Befehl braucht es, wenn das andere Gerät die
/// Kopplung beginnen soll.
#[tauri::command]
pub async fn sync_new_key(window: tauri::Window) -> Done<SyncStatus> {
    let m = manager(&window)?;
    m.new_key().await?;
    status(m).await
}

#[tauri::command]
pub async fn sync_set_paused(window: tauri::Window, paused: bool) -> Done<SyncStatus> {
    let m = manager(&window)?;
    m.set_paused(paused).await?;
    status(m).await
}

#[tauri::command]
pub async fn sync_set_port(window: tauri::Window, port: u16) -> Done<SyncStatus> {
    let m = manager(&window)?;
    m.set_port(port).await?;
    status(m).await
}

#[tauri::command]
pub async fn sync_set_name(window: tauri::Window, name: String) -> Done<SyncStatus> {
    let m = manager(&window)?;
    m.set_name(&name).await?;
    status(m).await
}

/// „Gerät hinzufügen“: 5 min lang Kopplungen annehmen (`on`) oder sofort keine mehr.
#[tauri::command]
pub async fn sync_allow_pairing(window: tauri::Window, on: bool) -> Done<SyncStatus> {
    let m = manager(&window)?;
    m.allow_pairing(on).await?;
    status(m).await
}

/// Beitreten oder wieder verbinden; `confirmed`: so viele Notizen darf der Beitritt ersetzen. Kommt erst am Ende zurück; bis dahin gibt es die Ereignisse
/// `sync-pairing` und `sync-join-progress`. Nach einem Beitritt lädt die Oberfläche neu.
#[tauri::command]
pub async fn sync_connect(
    app: AppHandle,
    window: tauri::Window,
    target: Target,
    mode: ConnectMode,
    confirmed: Option<usize>,
) -> Done<SyncConnected> {
    let connected = manager(&window)?
        .connect_new(target, mode, confirmed)
        .await?;
    if let Some(warning) = &connected.warning {
        // Übersteht das Neuladen.
        let reason = warning.with_hint();
        crate::backups::add_warning(
            &app,
            tr!(
                "Beigetreten, aber die Verbindung zum anderen Gerät ist danach gescheitert. Bitte „Wieder verbinden“. {reason}",
                "Joined, but the connection to the other device failed afterwards. Please choose “Reconnect”. {reason}"
            ),
        );
    }
    Ok(connected)
}

#[tauri::command]
pub async fn sync_answer_pairing(window: tauri::Window, ok: bool) -> Done<()> {
    manager(&window)?.answer_pairing(ok);
    Ok(())
}

/// Bricht `sync_connect` ab; das endet danach mit `cancelled`. `too_late`: Es läuft weiter.
#[tauri::command]
pub async fn sync_cancel_connect(window: tauri::Window) -> Done<()> {
    manager(&window)?.cancel_connect()
}

#[tauri::command]
pub async fn sync_remove_peer(window: tauri::Window, device_id: String) -> Done<SyncStatus> {
    let m = manager(&window)?;
    m.remove(&device_id).await?;
    status(m).await
}

/// Namen der Geräte, auf denen dieses noch von Hand zu entfernen ist.
#[tauri::command]
pub async fn sync_leave(window: tauri::Window) -> Done<Vec<String>> {
    manager(&window)?.leave().await
}

#[tauri::command]
pub async fn sync_check(window: tauri::Window, device_id: String) -> Done<SyncCheckReport> {
    manager(&window)?.check(&device_id).await
}

#[tauri::command]
pub async fn sync_resync(window: tauri::Window, device_id: String) -> Done<SyncCheckReport> {
    manager(&window)?.resync(&device_id).await
}

/// Schreibt den letzten Prüfbericht zu diesem Gerät in den Zielordner für Exporte; liefert den Pfad. Der
/// Dateiname enthält nichts, was vom anderen Gerät kommt.
#[tauri::command]
pub async fn sync_save_diagnostic(
    app: AppHandle,
    window: tauri::Window,
    device_id: String,
) -> Done<String> {
    let text = manager(&window)?.diagnostic(&device_id)?;
    let write = move || {
        let base = crate::export_base(&app, app.state::<crate::SharedStore>().inner())?;
        let name = format!("weile-sync-{}.json", crate::now());
        weile_core::export::write_file(&base, &name, &text)
            .map(|p| p.display().to_string())
            .map_err(|e| e.to_string())
    };
    let written = tauri::async_runtime::spawn_blocking(write).await;
    Ok(written.map_err(|e| e.to_string())??)
}

/// Offene Konflikte, alle oder nur die einer Notiz bzw. Person. Ohne Abgleich (`Env::sync_available`) keine.
#[tauri::command(async)]
pub fn sync_conflicts(
    db: Db,
    manager: tauri::State<State>,
    object_id: Option<String>,
) -> Done<Vec<SyncConflictView>> {
    if manager.available().is_err() {
        return Ok(Vec::new());
    }
    let s = db.lock()?;
    Ok(review::conflicts(&s, object_id.as_deref())?)
}

/// Welche Fassungen dieser Notiz eine andere ersetzt hat. Leer, wo `sync_conflicts` sie zur Wahl stellt.
#[tauri::command(async)]
pub fn sync_replaced(
    db: Db,
    manager: tauri::State<State>,
    id: String,
) -> Done<Vec<ReplacedVersion>> {
    if manager.available().is_ok() {
        return Ok(Vec::new());
    }
    Ok(db.lock()?.replaced_versions(&id)?)
}

/// Nimmt die Fassung `uid`, wenn der Konflikt noch so ist, wie `sync_conflicts` ihn mit `seen` lieferte.
#[tauri::command(async)]
pub fn sync_resolve_conflict(
    db: WriteDb,
    manager: tauri::State<State>,
    conflict: SyncConflict,
    seen: String,
    uid: String,
) -> WriteResult<()> {
    manager.available()?;
    let object = match conflict.object_kind.as_str() {
        "person" => SyncObject::Person(conflict.object_id.clone()),
        _ => SyncObject::Document(conflict.object_id.clone()),
    };
    // Die Sperre endet mit der Zeile; danach erst zum Knoten.
    let done = db
        .lock()?
        .resolve_shown_conflict(&conflict, &seen, &uid, crate::now());
    done.map_err(SyncFailure::from)?;
    manager.decided(object);
    Ok(())
}

/// Offene Löschfragen. Ohne Abgleich (`Env::sync_available`) keine.
#[tauri::command(async)]
pub fn sync_questions(db: Db, manager: tauri::State<State>) -> Done<Vec<SyncQuestionView>> {
    if manager.available().is_err() {
        return Ok(Vec::new());
    }
    let s = db.lock()?;
    Ok(review::questions(&s)?)
}

/// `keep`: behalten; sonst überall löschen, was `sync_questions` mit `seen` nannte.
#[tauri::command(async)]
pub fn sync_answer_question(
    db: WriteDb,
    manager: tauri::State<State>,
    question: PurgeQuestion,
    seen: String,
    keep: bool,
) -> WriteResult<()> {
    manager.available()?;
    let done = db
        .lock()?
        .answer_shown_question(&question, &seen, keep, crate::now());
    done.map_err(SyncFailure::from)?;
    manager.decided(question.target);
    Ok(())
}

/// Woher kam, was ein Fenster eben übernommen hat? `over`: die Marken davor. `null`: aus einem anderen Fenster dieses
/// Geräts. Geht auch ohne Abgleich.
#[tauri::command(async)]
pub fn sync_adopted_from(db: Db, object: SyncObject, over: AdoptedOver) -> Done<Option<String>> {
    let s = db.lock()?;
    Ok(review::adopted_from(&s, &object, &over)?)
}

/// Ist die Datei eines Anhangs hier, und wenn nicht, woher kann sie kommen?
#[tauri::command(async)]
pub fn attachment_state(
    db: Db,
    manager: tauri::State<State>,
    hash: String,
) -> Result<crate::attachments::Presence, String> {
    crate::attachments::state(&db, &manager, &hash)
}
