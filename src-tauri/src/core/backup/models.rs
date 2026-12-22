use super::config::BackendConfig;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformHints {
    pub icloud_drive_available: bool,
    pub icloud_drive_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupChannelView {
    pub id: String,
    pub name: String,
    pub backend: BackendConfig,
    pub has_secret: bool,
    /// True when the channel secret is persisted in `backup.json` because the
    /// OS keyring was unavailable rather than in the OS credential store.
    pub secret_in_plaintext: bool,
    pub last_backup_at: i64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupConfigView {
    pub channels: Vec<BackupChannelView>,
    pub auto_backup: bool,
    pub interval_hours: u32,
    pub keep_snapshots: u32,
    pub device_id: String,
    pub last_backup_at: i64,
    pub last_error: Option<String>,
    pub last_restore_at: i64,
    pub last_restore_snapshot_at: i64,
    pub last_restore_channel_id: String,
    pub platform_hints: PlatformHints,
    /// Whether this build has a built-in Google Drive OAuth client baked in.
    pub gdrive_builtin_client: bool,
    #[serde(default)]
    pub encryption_enabled: bool,
    #[serde(default)]
    pub allow_plaintext_restore: bool,
    #[serde(default)]
    pub has_encryption_passphrase: bool,
    #[serde(default)]
    pub passphrase_changed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSnapshotInfo {
    pub file_name: String,
    pub device_id: String,
    pub created_at: i64,
    pub revision: String,
    pub is_current_device: bool,
    #[serde(default)]
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreProfilePreview {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub profile_type: String,
    /// "add" | "overwrite" | "skip"
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePreview {
    pub file_name: String,
    pub device_id: String,
    pub created_at: i64,
    pub app_version: String,
    pub overwrite_existing: bool,
    pub profiles: Vec<RestoreProfilePreview>,
    /// Localized diagnostics for the overrides that would become active after restore.
    #[serde(default)]
    pub diagnostics: Vec<crate::core::models::LocalizedDiagnostic>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub applied: usize,
    pub skipped: usize,
    pub reloaded: bool,
    pub validated_with_mihomo: bool,
    pub safety_backup_file: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupChannelFailure {
    pub channel_id: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupResult {
    pub file_name: String,
    pub created_at: i64,
    pub size_bytes: u64,
    pub profile_count: usize,
    pub pruned: usize,
    #[serde(default)]
    pub succeeded_channel_ids: Vec<String>,
    #[serde(default)]
    pub failed_channels: Vec<BackupChannelFailure>,
}
