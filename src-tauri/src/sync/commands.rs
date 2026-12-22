//! Befehle der Ansicht „Sync“. Sie scheitern mit [`SyncFailure`]: Die Art steht in `kind`, der Text ist
//! nur zum Anzeigen da. Aufrufen darf sie nur das Hauptfenster.

use tauri::{AppHandle, Manager as _};
use weile_core::tr;

use super::{ConnectMode, State, SyncCheckReport, SyncConnected, SyncFailure, SyncStatus, Target};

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
