use crate::commands::SharedCore;
use crate::core::backup::config::{self, BackendConfig, BackupConfigPatch};
use crate::core::backup::gdrive_auth::{self, GDriveAuthResult};
use crate::core::backup::models::{
    BackupConfigView, BackupResult, RemoteSnapshotInfo, RestorePreview, RestoreResult,
};
use crate::core::backup::service;
use tauri::{AppHandle, Emitter, State};

#[tauri::command]
pub async fn get_backup_config(core: State<'_, SharedCore>) -> Result<BackupConfigView, String> {
    let config = core.backup.lock().await;
    Ok(config::to_view(&config))
}

#[tauri::command]
pub async fn backup_gdrive_sign_in(
    client_id: Option<String>,
    client_secret: Option<String>,
) -> Result<GDriveAuthResult, String> {
    gdrive_auth::sign_in(client_id, client_secret).await
}

#[tauri::command]
pub async fn save_backup_config(
    core: State<'_, SharedCore>,
    patch: BackupConfigPatch,
) -> Result<BackupConfigView, String> {
    service::save_config(&core, &patch).await
}

#[tauri::command]
pub async fn test_backup_connection(
    core: State<'_, SharedCore>,
    channel_id: Option<String>,
    backend: BackendConfig,
    secret: Option<String>,
) -> Result<(), String> {
    service::test_connection(&core, channel_id, backend, secret).await
}

#[tauri::command]
pub async fn backup_now(
    app: AppHandle,
    core: State<'_, SharedCore>,
    channel_id: Option<String>,
    passphrase: Option<String>,
) -> Result<BackupResult, String> {
    let result = service::backup_now(&core, channel_id, passphrase).await;
    let view = {
        let guard = core.backup.lock().await;
        config::to_view(&guard)
    };
    let _ = app.emit("backup-status-changed", &view);
    result
}

#[tauri::command]
pub async fn backup_list_snapshots(
    core: State<'_, SharedCore>,
    channel_id: String,
) -> Result<Vec<RemoteSnapshotInfo>, String> {
    service::list_snapshots(&core, channel_id).await
}

#[tauri::command]
pub async fn backup_preview_restore(
    core: State<'_, SharedCore>,
    channel_id: String,
    file_name: String,
    overwrite_existing: bool,
    passphrase: Option<String>,
) -> Result<RestorePreview, String> {
    service::preview_restore(&core, channel_id, file_name, overwrite_existing, passphrase).await
}

#[tauri::command]
pub async fn backup_restore(
    app: AppHandle,
    core: State<'_, SharedCore>,
    channel_id: String,
    file_name: String,
    overwrite_existing: bool,
    passphrase: Option<String>,
) -> Result<RestoreResult, String> {
    let result = service::restore_snapshot(
        &core,
        &app,
        channel_id,
        file_name,
        overwrite_existing,
        passphrase,
    )
    .await;
    let view = {
        let guard = core.backup.lock().await;
        config::to_view(&guard)
    };
    let _ = app.emit("backup-status-changed", &view);
    result
}
