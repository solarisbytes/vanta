use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum IssueSeverity {
    Info,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub id: String,
    pub severity: IssueSeverity,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub actions: Vec<String>,
    pub since: i64,
}

impl Issue {
    pub fn new(id: &str, severity: IssueSeverity, since: i64) -> Self {
        Self {
            id: id.to_string(),
            severity,
            params: BTreeMap::new(),
            actions: Vec::new(),
            since,
        }
    }

    pub fn with_param(mut self, key: &str, value: impl Into<String>) -> Self {
        self.params.insert(key.to_string(), value.into());
        self
    }

    pub fn with_action(mut self, action: &str) -> Self {
        if !self.actions.iter().any(|existing| existing == action) {
            self.actions.push(action.to_string());
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SystemHealth {
    pub checked_at: i64,
    pub safe_mode: bool,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NodeHealthSource {
    Scheduled,
    Group,
    Manual,
}

impl NodeHealthSource {
    pub fn as_db_str(self) -> &'static str {
        match self {
            NodeHealthSource::Scheduled => "scheduled",
            NodeHealthSource::Group => "group",
            NodeHealthSource::Manual => "manual",
        }
    }

    pub fn from_db_str(value: &str) -> Self {
        match value {
            "group" => NodeHealthSource::Group,
            "manual" => NodeHealthSource::Manual,
            _ => NodeHealthSource::Scheduled,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NodeHealthSummary {
    pub node: String,
    pub group: String,
    pub sample_count: u32,
    pub success_rate: f64,
    pub last_delay_ms: Option<u32>,
    pub p95_delay_ms: Option<u32>,
    pub jitter_ms: Option<u32>,
    pub last_ok_at: Option<i64>,
    pub consecutive_failures: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NodeHealthGroupShare {
    pub group: String,
    pub sample_count: u32,
    pub success_rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NodeHealthNode {
    pub node: String,
    pub sample_count: u32,
    pub success_rate: f64,
    pub last_delay_ms: Option<u32>,
    pub p95_delay_ms: Option<u32>,
    pub jitter_ms: Option<u32>,
    pub last_ok_at: Option<i64>,
    pub consecutive_failures: u32,
    pub groups: Vec<NodeHealthGroupShare>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NodeHealthReport {
    pub generated_at: i64,
    pub window_hours: u32,
    pub nodes: Vec<NodeHealthNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NodeHealthSample {
    pub ts: i64,
    pub delay_ms: Option<u32>,
    pub ok: bool,
    pub source: NodeHealthSource,
    pub group: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NodeHealthSeries {
    pub node: String,
    pub window_hours: u32,
    pub total: u32,
    pub samples: Vec<NodeHealthSample>,
    pub failures: Vec<NodeHealthSample>,
}
