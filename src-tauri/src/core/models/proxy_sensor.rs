use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemProxyObservedView {
    pub available: bool,
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub matches_vanta: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TunSensorStatus {
    pub configured: bool,
    pub core_running: bool,
    pub runtime_enabled: bool,
    pub interface_found: bool,
    pub interface_name: Option<String>,
    pub interface_address: Option<String>,
    pub supported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalEnvStatus {
    pub shell: String,
    pub rc_path: Option<String>,
    pub rc_exists: bool,
    pub has_proxy_exports: bool,
    pub managed_block: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CliProxyState {
    Off,
    Synced,
    External,
    Unsupported,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CliProxyStatus {
    pub id: String,
    pub state: CliProxyState,
    pub supported: bool,
    pub managed: bool,
    pub config_path: Option<String>,
    pub http_proxy: Option<String>,
    pub https_proxy: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NetworkSensorStatus {
    pub mixed_port: u16,
    pub system_proxy: SystemProxyObservedView,
    pub tun: TunSensorStatus,
    pub terminal: TerminalEnvStatus,
    pub tools: Vec<CliProxyStatus>,
    pub ownership_error: Option<String>,
    pub captured_at: i64,
}
