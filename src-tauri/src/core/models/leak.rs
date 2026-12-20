use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LeakCheckStatus {
    Pass,
    Warn,
    Fail,
    Info,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeakCheckItem {
    /// Stable check id: tunMode / systemDns / upstreamDns / ipv4Exit / ipv6Leak.
    pub id: String,
    pub status: LeakCheckStatus,
    /// Technical values (IPs, regions, resolver hosts) for display, not localized prose.
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeakCheckReport {
    pub checked_at: i64,
    pub tun_enabled: bool,
    pub items: Vec<LeakCheckItem>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LeakProtectionState {
    Off,
    Active,
    Degraded,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LeakProtectionCheck {
    /// Stable check id: core / tun / dns / rules.
    pub id: String,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LeakProtectionStatus {
    pub enabled: bool,
    pub state: LeakProtectionState,
    /// Local evidence from the synthesized runtime config and running core.
    /// Browser-side DoH/WebRTC policy is outside the client's automatic scope.
    pub checks: Vec<LeakProtectionCheck>,
}
