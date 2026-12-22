use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub core_running: bool,
    /// Epoch milliseconds when the current core process started, `None` when stopped.
    pub core_started_at: Option<i64>,
    pub core_version: String,
    pub binary_found: bool,
    pub binary_path: Option<String>,
    /// Observed mode from Mihomo `/configs` when running, otherwise desired mode.
    pub observed_mode: String,
    /// User-desired proxy mode persisted in `settings.json`.
    pub desired_mode: String,
    /// Observed OS system proxy state (true only when OS proxy is enabled and points to Vanta).
    pub system_proxy: bool,
    /// User-desired system proxy intent persisted in `settings.json`.
    pub desired_system_proxy: bool,
    pub tun_enabled: bool,
    /// 自动防泄露保护开关是否开启。
    pub leak_protection_enabled: bool,
    pub service_installed: bool,
    pub service_running: bool,
    /// Reported version of the installed macOS helper service, if reachable.
    pub service_version: Option<String>,
    /// True when no service is installed or its version matches this app.
    pub service_compatible: bool,
    /// True when the installed service core differs from the app-managed core,
    /// so TUN mode needs a service reinstall to sync the Mihomo binary.
    pub service_core_outdated: bool,
    /// Whether TUN/service mode is implemented on the current platform.
    pub tun_supported: bool,
    pub mixed_port: u16,
    pub controller_addr: String,
    /// Internal only: never serialized to the webview.
    #[serde(skip)]
    pub controller_secret: String,
    pub last_error: Option<String>,
    /// Non-empty when a persisted config file was recovered from `.bak` or quarantined due to corruption.
    pub storage_warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeodataFileStatus {
    pub name: String,
    /// Short label for the UI ("GeoIP" / "GeoSite" / "ASN").
    pub label: String,
    pub present: bool,
    /// Optional databases are downloaded on demand when a profile references them.
    #[serde(default)]
    pub optional: bool,
    pub size_bytes: u64,
    /// Last modification time, epoch ms (0 when the file is missing).
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeodataStatus {
    pub files: Vec<GeodataFileStatus>,
    pub auto_update: bool,
    pub update_interval_hours: u32,
    /// Download base URL currently in use (honours `GEODATA_BASE_URL`).
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalGeodataImportResult {
    pub file_name: String,
    pub status: GeodataStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreUpdateStatus {
    /// Version tag of the binary currently in use (from `mihomo -v`), if executable.
    pub current_version: Option<String>,
    /// Latest version tag seen in the last successful release check.
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub auto_update: bool,
    pub update_interval_hours: u32,
    /// Epoch ms of the last successful release check (0 when never checked).
    pub last_checked_at: i64,
    /// True when the active binary is the self-updated copy under the app data dir.
    pub managed: bool,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateStatus {
    /// Version of the running desktop application.
    pub current_version: String,
    /// Latest version seen in the last successful update check.
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub auto_check: bool,
    pub update_interval_hours: u32,
    /// Epoch ms of the last successful update check (0 when never checked).
    pub last_checked_at: i64,
    pub release_notes: Option<String>,
    /// Release publication time, epoch seconds.
    pub release_date: Option<i64>,
    /// True after a verified update has been installed and the app must restart.
    pub restart_required: bool,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateProgress {
    /// "downloading" | "installing"
    pub stage: String,
    pub version: String,
    pub downloaded: u64,
    pub total: Option<u64>,
}
