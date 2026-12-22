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
    /// Raw `GLOBAL` selector, kept out of `groups` for the existing group-list
    /// contract but exposed so the frontend's single route resolver can include
    /// it for global mode. `None` when Mihomo did not expose a GLOBAL group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_group: Option<ProxyGroupView>,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyProviderSubscriptionInfoView {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    pub expire: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyProviderSummaryView {
    pub name: String,
    #[serde(rename = "type")]
    pub provider_type: String,
    pub vehicle_type: String,
    pub proxy_count: usize,
    pub updated_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subscription_info: Option<ProxyProviderSubscriptionInfoView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DnsQueryAnswerView {
    pub name: String,
    #[serde(rename = "type")]
    pub record_type: u32,
    pub ttl: u32,
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DnsQueryResponseView {
    pub name: String,
    pub record_type: String,
    pub status: u32,
    pub is_fake_ip: bool,
    pub answers: Vec<DnsQueryAnswerView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticDnsStage {
    pub skipped: bool,
    pub query_name: String,
    pub record_type: String,
    pub status: Option<u32>,
    pub is_fake_ip: bool,
    pub elapsed_ms: Option<u64>,
    pub answers: Vec<DnsQueryAnswerView>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticConnectivityStage {
    pub node_name: String,
    pub target_url: String,
    pub delay_ms: Option<i64>,
    pub reachable: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticEgressIpStage {
    pub ip: Option<String>,
    pub asn: Option<u32>,
    pub asn_org: Option<String>,
    pub asn_db_available: bool,
    pub endpoint: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NetworkDiagnosticsReport {
    pub target: String,
    pub normalized_host: String,
    /// `"domain"` or `"ip"`.
    pub kind: String,
    pub core_running: bool,
    pub mode: String,
    /// Explicit probe leaf supplied by the caller (the frontend owns policy-chain
    /// expansion), or empty when no probe node was provided. Never contains an
    /// expanded or synthetic `GLOBAL` chain.
    pub route_chain: Vec<String>,
    pub dns: Option<DiagnosticDnsStage>,
    pub rule_match: Option<super::RuleTestResult>,
    pub connectivity: Option<DiagnosticConnectivityStage>,
}
