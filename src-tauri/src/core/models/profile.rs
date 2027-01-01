use super::policy::{GroupTargetRef, LocalizedDiagnostic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CompositionSourceMode {
    Full,
    NodesOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CompositionSource {
    pub profile_id: String,
    pub mode: CompositionSourceMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialer_proxy: Option<GroupTargetRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileComposition {
    /// Enabled profile sources in priority order (index 0 = highest).
    #[serde(default)]
    pub sources: Vec<CompositionSource>,
}

impl ProfileComposition {
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn contains(&self, profile_id: &str) -> bool {
        self.sources.iter().any(|s| s.profile_id == profile_id)
    }

    pub fn primary_profile_id(&self) -> Option<&str> {
        self.sources.first().map(|s| s.profile_id.as_str())
    }

    pub fn deduped(mut self) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.sources.retain(|source| {
            let trimmed = source.profile_id.trim();
            !trimmed.is_empty() && seen.insert(trimmed.to_string())
        });
        for source in &mut self.sources {
            let trimmed = source.profile_id.trim();
            if trimmed.len() != source.profile_id.len() {
                source.profile_id = trimmed.to_string();
            }
        }
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComposeRename {
    /// One of `"proxy"`, `"group"`, `"proxy-provider"`, `"rule-provider"`.
    pub kind: String,
    pub source_profile_id: String,
    pub source_label: String,
    pub original: String,
    pub renamed: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComposeDiagnostics {
    pub source_count: usize,
    pub proxy_count: usize,
    pub group_count: usize,
    pub rule_count: usize,
    #[serde(default)]
    pub renames: Vec<ComposeRename>,
    #[serde(default)]
    pub multi_full_warning: bool,
    /// Groups that exist only because the composer synthesized them.
    #[serde(default)]
    pub synthetic_groups: Vec<SyntheticGroup>,
    /// Non-blocking warnings produced while compiling source-level directives (e.g. `dialer-proxy`).
    #[serde(default)]
    pub warnings: Vec<LocalizedDiagnostic>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProfileFetchMode {
    Direct,
    Proxy,
    #[default]
    Auto,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ImportKind {
    RemoteUrl,
    ClashYaml,
    NodeList,
    Invalid,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub kind: ImportKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaml_content: Option<String>,
    /// Opaque one-shot token referencing raw node-list input kept in Rust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_token: Option<String>,
    pub node_count: usize,
    pub group_count: usize,
    pub rule_count: usize,
    #[serde(default)]
    pub protocol_counts: BTreeMap<String, usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingDeepLink {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub source_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileMeta {
    pub id: String,
    pub name: String,
    pub url: Option<String>,
    /// Optional custom HTTP headers for remote profile requests.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Network fetch strategy for remote profiles (`direct` / `proxy` / `auto`).
    #[serde(default)]
    pub fetch_mode: ProfileFetchMode,
    #[serde(rename = "type")]
    pub profile_type: String, // "remote" | "local"
    pub updated_at: i64, // epoch ms
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub expire_at: Option<i64>, // epoch ms
    pub node_count: usize,
    pub rule_count: usize,
    /// Runtime-derived indicator for `<id>.yaml.bak` existence (enables one-click rollback).
    #[serde(default)]
    pub has_previous_version: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProfileDiffSummary {
    pub profile_id: String,
    pub profile_name: String,
    pub added_nodes: Vec<String>,
    pub removed_nodes: Vec<String>,
    pub added_groups: Vec<String>,
    pub removed_groups: Vec<String>,
    pub previous_node_count: usize,
    pub current_node_count: usize,
    pub rule_count_delta: i64,
    pub node_drop_warning: bool,
}

impl ProfileDiffSummary {
    pub fn has_changes(&self) -> bool {
        !self.added_nodes.is_empty()
            || !self.removed_nodes.is_empty()
            || !self.added_groups.is_empty()
            || !self.removed_groups.is_empty()
            || self.rule_count_delta != 0
    }
}

/// A group that exists only because the composer synthesized it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyntheticGroup {
    pub name: String,
    /// `primary` (composed top-level entry) or `dedicated` (per-source bucket).
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A source-relative group name and the final composed name it resolved to.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InspectedGroup {
    pub original: String,
    pub resolved: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InspectedSource {
    pub profile_id: String,
    pub label: String,
    pub mode: CompositionSourceMode,
    pub exit_group: Option<String>,
    pub groups: Vec<InspectedGroup>,
    pub proxies: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RuleSource {
    Custom,
    Remote,
    Profile,
    Implicit,
    /// Leak-protection guard rules injected ahead of custom and profile rules.
    Guard,
}

/// A rule as it is expected to appear in the compiled configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlannedRule {
    /// Stable within the compiled plan; never derived from runtime observation.
    pub id: String,
    pub line: String,
    pub source: RuleSource,
    /// Originating profile id when compiled from profile rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_profile_id: Option<String>,
    /// Originating profile display name when compiled from multi-source rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_profile_name: Option<String>,
    /// Original target name when a profile rule was taken over by a custom group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewritten_from: Option<String>,
}

/// Configuration-side facts for the Rules page. Runtime rules are observed separately.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleWorkspace {
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub profile_updated_at: i64,
    /// Rules from the raw profile, kept separate from user overrides.
    pub profile_rules: Vec<PlannedRule>,
    /// Non-empty when any enabled profile YAML could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_rules_error: Option<String>,
    /// Final top-level rule sequence after incorporating enabled custom rules.
    pub expected_rules: Vec<PlannedRule>,
    /// Non-empty when composition failed, leaving `expected_rules` unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_rules_error: Option<String>,
}

/// Outcome of probing the data plane after a rule was applied.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RuleVerifyStatus {
    /// A new connection was observed and it matched the applied rule.
    Verified,
    /// A new connection was observed but it matched a different rule.
    Mismatched,
    /// The rule is loaded in the core's runtime table but no new connection was observed.
    NotObserved,
    /// The rule is absent from the core's runtime rule table.
    NotLoaded,
    /// The rule is loaded; no probe was attempted (types that cannot be probed).
    Loaded,
    /// The core is not running or its controller could not be reached.
    Unavailable,
}

/// Evidence collected from the core after applying a rule.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleVerifyReport {
    pub status: RuleVerifyStatus,
    /// 1-based position of the applied rule in the core's runtime rule table.
    pub rule_position: Option<usize>,
    /// Number of pre-existing connections for the probe host closed before probing.
    pub closed_connections: usize,
    /// Rule type / payload / target matched by the observed probe connection.
    pub matched_type: Option<String>,
    pub matched_payload: Option<String>,
    pub matched_target: Option<String>,
    pub chains: Vec<String>,
    /// Milliseconds from probe start until the connection appeared in `/connections`.
    pub probe_ms: Option<u64>,
    pub probe_host: Option<String>,
}

/// Result of a local best-effort rule match test for a domain or IP.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleTestResult {
    pub input: String,
    /// `domain` or `ip`.
    pub kind: String,
    pub matched: Option<RuleTestMatch>,
    /// Rules skipped because they cannot be evaluated locally (GEOIP/GEOSITE/RULE-SET/...).
    pub skipped_unsupported: usize,
    /// True when an earlier unsupported rule may have matched first.
    pub approximate: bool,
}

/// Two local evaluations of the same input: the candidate rule on its own and
/// the candidate rule inside the full draft rule list.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleTestPair {
    pub own: RuleTestResult,
    pub full: RuleTestResult,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleTestMatch {
    /// 1-based position in the final rule sequence.
    pub position: usize,
    pub rule_id: String,
    pub line: String,
    pub source: RuleSource,
    pub rule_type: String,
    pub payload: String,
    pub target: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRecord {
    pub timestamp: String,
    pub level: String,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogExport {
    pub filename: String,
    pub content: String,
    pub count: usize,
}
