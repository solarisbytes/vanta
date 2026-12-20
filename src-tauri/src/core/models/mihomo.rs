use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyNodeView {
    pub name: String,
    #[serde(rename = "type")]
    pub node_type: String,
    pub udp: bool,
    /// Last delay from Mihomo's proxy history; `None` when never tested.
    pub delay: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyGroupView {
    pub name: String,
    #[serde(rename = "type")]
    pub group_type: String,
    pub now: String,
    pub all: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub fixed: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MihomoProxiesView {
    pub groups: Vec<ProxyGroupView>,
    pub nodes: BTreeMap<String, ProxyNodeView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RuleHitExtraView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub miss_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub miss_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleItemView {
    pub id: usize,
    #[serde(rename = "type")]
    pub rule_type: String,
    pub payload: String,
    pub proxy: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<RuleHitExtraView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleProviderSummaryView {
    pub name: String,
    pub behavior: String,
    pub format: String,
    pub rule_count: u64,
    #[serde(rename = "type")]
    pub provider_type: String,
    pub vehicle_type: String,
    pub updated_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<Vec<String>>,
}

/// Real-time traffic rates forwarded from Mihomo's `/traffic` WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoTrafficRate {
    pub upload: u64,
    pub download: u64,
}

/// Real-time memory usage forwarded from Mihomo's `/memory` WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoMemoryUsage {
    pub inuse: u64,
}
