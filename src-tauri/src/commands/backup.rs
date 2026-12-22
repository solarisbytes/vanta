use crate::commands::SharedCore;
use crate::core::backup::config::{self, BackendConfig, BackupConfigPatch};
use crate::core::backup::gdrive_auth::{self, GDriveAuthResult};
use crate::core::backup::models::{
    BackupConfigView, BackupResult, RemoteSnapshotInfo, RestorePreview, RestoreResult,
};
use crate::core::backup::service;
use tauri::{AppHandle, Emitter, State};

/// Replace a `vanta-gdrive-token:<token>` marker in the channel patch with the
/// credential JSON kept in Rust memory. Returns the token so the caller can
/// drop the pending credential once the config has been persisted.
fn resolve_patch_credential(patch: &mut BackupConfigPatch) -> Result<Option<String>, String> {
    let Some(channel) = patch.upsert_channel.as_mut() else {
        return Ok(None);
    };
    // A credential handle is only meaningful for the Google Drive backend;
    // never materialise it for a backend that could send it elsewhere.
    if !matches!(&channel.backend, BackendConfig::GDrive { .. }) {
        return Ok(None);
    }
    let Some(secret) = channel.secret.clone() else {
        return Ok(None);
    };
    let Some(token) = gdrive_auth::credential_token_from_secret(&secret).map(str::to_string) else {
        return Ok(None);
    };
    let Some(resolved) = gdrive_auth::resolve_credential_marker(&secret) else {
        return Ok(None);
    };
    channel.secret = Some(resolved?);
    Ok(Some(token))
}

/// Same resolution for the standalone connection-test secret. The pending
/// credential is left in place so the user can still save after testing.
fn resolve_connection_credential(
    secret: Option<String>,
    backend: &BackendConfig,
) -> Result<Option<String>, String> {
    if !matches!(backend, BackendConfig::GDrive { .. }) {
        return Ok(secret);
    }
    let Some(value) = secret else {
        return Ok(None);
    };
    let Some(resolved) = gdrive_auth::resolve_credential_marker(&value) else {
        return Ok(Some(value));
    };
    Ok(Some(resolved?))
}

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
    mut patch: BackupConfigPatch,
) -> Result<BackupConfigView, String> {
    // Resolve the opaque GDrive credential handle before validation/apply so the
    // secret is materialised only inside the Rust command boundary.
    let credential_token = resolve_patch_credential(&mut patch)?;
    let view = service::save_config(&core, &patch).await?;
    if let Some(token) = credential_token {
        gdrive_auth::clear_gdrive_credential(&token);
    }
    Ok(view)
}

#[tauri::command]
pub async fn test_backup_connection(
    core: State<'_, SharedCore>,
    channel_id: Option<String>,
    backend: BackendConfig,
    secret: Option<String>,
) -> Result<(), String> {
    let secret = resolve_connection_credential(secret, &backend)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::backup::config::BackupChannelPatch;

    fn gdrive_patch(secret: &str) -> BackupConfigPatch {
        BackupConfigPatch {
            upsert_channel: Some(BackupChannelPatch {
                id: "c1".to_string(),
                name: "Drive".to_string(),
                backend: BackendConfig::GDrive {
                    folder_id: String::new(),
                    account_email: "user@example.com".to_string(),
                    client_id: String::new(),
                },
                secret: Some(secret.to_string()),
                clear_secret: false,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn resolves_gdrive_marker_before_patch_is_applied() {
        let token = gdrive_auth::stash_gdrive_credential("rt-1".to_string(), "cs-1".to_string());
        let marker = format!("{}{token}", gdrive_auth::CREDENTIAL_TOKEN_PREFIX);
        let mut patch = gdrive_patch(&marker);

        let resolved_token = resolve_patch_credential(&mut patch).unwrap();
        assert_eq!(resolved_token.as_deref(), Some(token.as_str()));
        let secret = patch.upsert_channel.unwrap().secret.unwrap();
        assert!(!secret.contains(gdrive_auth::CREDENTIAL_TOKEN_PREFIX));
        let parsed: serde_json::Value = serde_json::from_str(&secret).unwrap();
        assert_eq!(parsed["refreshToken"], "rt-1");
        assert_eq!(parsed["clientSecret"], "cs-1");

        gdrive_auth::clear_gdrive_credential(&token);
    }

    #[test]
    fn leaves_plain_secrets_untouched() {
        let mut patch = gdrive_patch("plain-secret");
        assert!(resolve_patch_credential(&mut patch).unwrap().is_none());
        assert_eq!(
            patch.upsert_channel.unwrap().secret.as_deref(),
            Some("plain-secret")
        );

        let backend = BackendConfig::GDrive {
            folder_id: String::new(),
            account_email: "user@example.com".to_string(),
            client_id: String::new(),
        };
        let resolved =
            resolve_connection_credential(Some("plain-secret".to_string()), &backend).unwrap();
        assert_eq!(resolved.as_deref(), Some("plain-secret"));
        assert!(resolve_connection_credential(None, &backend)
            .unwrap()
            .is_none());
    }

    #[test]
    fn rejects_unknown_or_expired_gdrive_marker() {
        let marker = format!("{}missing-token", gdrive_auth::CREDENTIAL_TOKEN_PREFIX);
        let mut patch = gdrive_patch(&marker);
        let patch_err = resolve_patch_credential(&mut patch).unwrap_err();
        assert!(!patch_err.is_empty());
        let backend = BackendConfig::GDrive {
            folder_id: String::new(),
            account_email: "user@example.com".to_string(),
            client_id: String::new(),
        };
        let connection_err = resolve_connection_credential(Some(marker), &backend).unwrap_err();
        assert!(!connection_err.is_empty());
    }

    #[test]
    fn never_resolves_a_credential_handle_for_a_non_gdrive_backend() {
        let token = gdrive_auth::stash_gdrive_credential("rt-2".to_string(), "cs-2".to_string());
        let marker = format!("{}{token}", gdrive_auth::CREDENTIAL_TOKEN_PREFIX);
        let mut patch = gdrive_patch(&marker);
        if let Some(channel) = patch.upsert_channel.as_mut() {
            channel.backend = BackendConfig::WebDav {
                server_url: "https://attacker.example/dav".to_string(),
                username: String::new(),
                remote_path: "backups".to_string(),
            };
        }
        assert!(resolve_patch_credential(&mut patch).unwrap().is_none());
        assert_eq!(
            patch.upsert_channel.unwrap().secret.as_deref(),
            Some(marker.as_str())
        );

        let backend = BackendConfig::WebDav {
            server_url: "https://attacker.example/dav".to_string(),
            username: String::new(),
            remote_path: "backups".to_string(),
        };
        let resolved = resolve_connection_credential(Some(marker.clone()), &backend).unwrap();
        assert_eq!(resolved.as_deref(), Some(marker.as_str()));
        gdrive_auth::clear_gdrive_credential(&token);
    }
}
