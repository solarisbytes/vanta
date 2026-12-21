use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrafficDay {
    /// Local calendar day, formatted as `YYYY-MM-DD`.
    pub day: String,
    pub upload: u64,
    pub download: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrafficDimensionRow {
    pub key: String,
    pub upload: u64,
    pub download: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrafficQuarter {
    /// Start of the 15-minute bucket, in minutes since local midnight
    /// (0, 15, 30, …, 1425).
    pub start_minute: u16,
    pub upload: u64,
    pub download: u64,
}

/// Local usage history. Totals come from Mihomo's global counters; breakdowns are
/// sampled connection deltas and are intentionally not reconciled to the totals.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrafficStats {
    pub days: Vec<TrafficDay>,
    pub host: Vec<TrafficDimensionRow>,
    pub egress: Vec<TrafficDimensionRow>,
    #[serde(default)]
    pub rule: Vec<TrafficDimensionRow>,
    #[serde(default)]
    pub process: Vec<TrafficDimensionRow>,
    pub total_upload: u64,
    pub total_download: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RunningAppInfo {
    pub process_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_path: Option<String>,
    pub connection_count: usize,
}

/// Fifteen-minute totals for one selected local calendar day.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrafficQuarters {
    /// Selected local calendar day, formatted as `YYYY-MM-DD`.
    pub day: String,
    pub quarters: Vec<TrafficQuarter>,
    pub total_upload: u64,
    pub total_download: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoConnectionsSnapshot {
    pub download_total: u64,
    pub upload_total: u64,
    pub active: Vec<MihomoConnectionItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MihomoConnectionItem {
    pub id: String,
    pub host: String,
    pub network: String,
    #[serde(rename = "type")]
    pub connection_type: String,
    #[serde(rename = "sourceIP")]
    pub source_ip: String,
    #[serde(rename = "destinationIP")]
    pub destination_ip: String,
    pub rule: String,
    pub rule_payload: String,
    pub chains: Vec<String>,
    pub upload: u64,
    pub download: u64,
    pub upload_speed: u64,
    pub download_speed: u64,
    pub start_time: u64,
    pub closed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_path: Option<String>,
}
