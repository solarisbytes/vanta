use super::{InspectedSource, RuntimeStatus, SyntheticGroup};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const OVERRIDES_VERSION_V2: u32 = 2;

pub const BUILTIN_RULE_TARGETS: &[&str] = &[
    "DIRECT",
    "REJECT",
    "REJECT-DROP",
    "PASS",
    "COMPATIBLE",
    "GLOBAL",
];

// ---------- Persisted v2 Policy Model ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OverrideFileV2 {
    pub version: u32,
    #[serde(default)]
    pub policies: Vec<Policy>,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

impl Default for OverrideFileV2 {
    fn default() -> Self {
        Self {
            version: OVERRIDES_VERSION_V2,
            policies: Vec::new(),
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionRuleBinding {
    pub condition: String,
    #[serde(default)]
    pub modifiers: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PolicyWire {
    id: String,
    name: String,
    enabled: bool,
    egress: Egress,
    scheduler: Scheduler,
    #[serde(default)]
    merged_groups: Vec<SubscriptionGroupRef>,
    #[serde(default)]
    matched_rules: Vec<SubscriptionRuleBinding>,
    #[serde(default)]
    placements: Vec<Placement>,
    // Legacy v2 single-select fields accepted on read for seamless upgrade.
    #[serde(default)]
    alias: Option<SubscriptionGroupRef>,
    #[serde(default)]
    placement: Option<Placement>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", from = "PolicyWire")]
pub struct Policy {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub egress: Egress,
    pub scheduler: Scheduler,
    #[serde(default)]
    pub merged_groups: Vec<SubscriptionGroupRef>,
    #[serde(default)]
    pub matched_rules: Vec<SubscriptionRuleBinding>,
    #[serde(default)]
    pub placements: Vec<Placement>,
}

impl From<PolicyWire> for Policy {
    fn from(wire: PolicyWire) -> Self {
        let mut merged_groups = wire.merged_groups;
        if merged_groups.is_empty() {
            if let Some(alias) = wire.alias {
                merged_groups.push(alias);
            }
        }
        let mut placements = wire.placements;
        if placements.is_empty() {
            if let Some(placement) = wire.placement {
                placements.push(placement);
            }
        }
        Self {
            id: wire.id,
            name: wire.name,
            enabled: wire.enabled,
            egress: wire.egress,
            scheduler: wire.scheduler,
            merged_groups,
            matched_rules: wire.matched_rules,
            placements,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Egress {
    Filter {
        #[serde(default)]
        include: Vec<String>,
        #[serde(default)]
        exclude: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        custom_filter: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        custom_exclude: Option<String>,
    },
    Manual {
        #[serde(default)]
        nodes: Vec<NodeRef>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum NodeRef {
    Node { name: String },
    Policy { id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Scheduler {
    Select,
    UrlTest {
        interval: u32,
        tolerance: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    Fallback {
        interval: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    LoadBalance {
        interval: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlacementPosition {
    First,
    Last,
    Index { index: usize },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub parent: GroupTargetRef,
    pub position: PlacementPosition,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub condition: String,
    pub target: TargetRef,
    #[serde(default)]
    pub modifiers: Vec<String>,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SubscriptionGroupRef {
    MainGroup,
    ProfileDefault { profile_id: String },
    ProfileGroup { profile_id: String, group: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum GroupTargetRef {
    Policy { id: String },
    MainGroup,
    ProfileDefault { profile_id: String },
    ProfileGroup { profile_id: String, group: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TargetRef {
    Policy { id: String },
    MainGroup,
    ProfileDefault { profile_id: String },
    ProfileGroup { profile_id: String, group: String },
    Builtin { name: String },
}

impl From<SubscriptionGroupRef> for GroupTargetRef {
    fn from(value: SubscriptionGroupRef) -> Self {
        match value {
            SubscriptionGroupRef::MainGroup => GroupTargetRef::MainGroup,
            SubscriptionGroupRef::ProfileDefault { profile_id } => {
                GroupTargetRef::ProfileDefault { profile_id }
            }
            SubscriptionGroupRef::ProfileGroup { profile_id, group } => {
                GroupTargetRef::ProfileGroup { profile_id, group }
            }
        }
    }
}

impl From<GroupTargetRef> for TargetRef {
    fn from(value: GroupTargetRef) -> Self {
        match value {
            GroupTargetRef::Policy { id } => TargetRef::Policy { id },
            GroupTargetRef::MainGroup => TargetRef::MainGroup,
            GroupTargetRef::ProfileDefault { profile_id } => {
                TargetRef::ProfileDefault { profile_id }
            }
            GroupTargetRef::ProfileGroup { profile_id, group } => {
                TargetRef::ProfileGroup { profile_id, group }
            }
        }
    }
}

// ---------- Structured Diagnostics & Workspace IPC Payloads ----------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DiagnosticSeverity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticOwner {
    /// `"policy"` | `"rule"` | `"runtime"`
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub owner: DiagnosticOwner,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalizedDiagnostic {
    pub code: String,
    pub severity: DiagnosticSeverity,
    pub owner: DiagnosticOwner,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionRuleEntry {
    pub condition: String,
    #[serde(default)]
    pub modifiers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PolicyTopology {
    pub main_group: String,
    pub sources: Vec<InspectedSource>,
    pub synthetic_groups: Vec<SyntheticGroup>,
    pub group_names: Vec<String>,
    pub valid_targets: Vec<String>,
    pub static_nodes: Vec<String>,
    pub has_proxy_providers: bool,
    pub proxy_provider_keys: Vec<String>,
    pub group_members: BTreeMap<String, Vec<String>>,
    pub subscription_rules_by_target: BTreeMap<String, Vec<SubscriptionRuleEntry>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShadowedBinding {
    /// `"mergedGroup"` | `"matchedRule"` | `"customRule"`
    pub kind: String,
    pub label: String,
    pub shadowed_by_policy_id: String,
    pub shadowed_by_policy_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CompiledPolicySummary {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub matched_static_nodes: Vec<String>,
    pub matched_static_count: usize,
    pub rule_count: usize,
    pub matched_rule_count: usize,
    pub inherited_rule_count: usize,
    #[serde(default)]
    pub merged_group_targets: Vec<String>,
    #[serde(default)]
    pub placement_parents: Vec<String>,
    #[serde(default)]
    pub referenced_by_policies: Vec<String>,
    #[serde(default)]
    pub shadowed_bindings: Vec<ShadowedBinding>,
    pub fully_shadowed: bool,
    pub unused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PolicyWorkspace {
    pub topology: PolicyTopology,
    pub diagnostics: Vec<LocalizedDiagnostic>,
    pub summaries: Vec<CompiledPolicySummary>,
    /// Resolved subscription group names currently claimed by enabled policies' `mergedGroups`.
    #[serde(default)]
    pub claimed_groups: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration_report: Option<Vec<LocalizedDiagnostic>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApplyRuntimeError {
    /// `"runtime-config-invalid"` | `"overrides-write-failed"` | `"reload-failed"`
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyOverridesResult {
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<RuntimeStatus>,
    pub diagnostics: Vec<LocalizedDiagnostic>,
    pub summaries: Vec<CompiledPolicySummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_error: Option<ApplyRuntimeError>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverridesUpdatedEvent {
    pub overrides: OverrideFileV2,
    pub revision: u64,
    pub source: String,
}

// ---------- Legacy v1 Schema (Migration & Old Snapshot Reading Only) ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LegacyRuleTargetV1 {
    Builtin { target: String },
    MainGroup,
    ProfileDefault { profile_id: String },
    ProfileGroup { profile_id: String, group: String },
    CustomGroup { group_id: String },
    Literal { name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LegacyGroupRefV1 {
    MainGroup,
    ProfileDefault { profile_id: String },
    ProfileGroup { profile_id: String, group: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LegacyCustomGroupOverrideV1 {
    pub id: String,
    pub name: String,
    pub group_type: String,
    pub include_all: bool,
    #[serde(default)]
    pub filter: Option<String>,
    #[serde(default)]
    pub exclude_filter: Option<String>,
    #[serde(default)]
    pub proxies: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub interval: Option<u32>,
    #[serde(default)]
    pub tolerance: Option<u32>,
    #[serde(default)]
    pub attach_target: Option<LegacyRuleTargetV1>,
    #[serde(default)]
    pub replaces: Vec<LegacyGroupRefV1>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LegacyCustomRuleOverrideV1 {
    pub id: String,
    pub condition: String,
    pub target: LegacyRuleTargetV1,
    #[serde(default)]
    pub modifiers: Vec<String>,
    pub enabled: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LegacyOverrideConfigV1 {
    #[serde(default)]
    pub groups: Vec<LegacyCustomGroupOverrideV1>,
    #[serde(default)]
    pub rules: Vec<LegacyCustomRuleOverrideV1>,
}

#[cfg(test)]
mod serde_contract_tests {
    use super::*;

    #[test]
    fn v2_tagged_enums_match_typescript_contract() {
        let schedulers = [
            (Scheduler::Select, serde_json::json!({ "kind": "select" })),
            (
                Scheduler::UrlTest {
                    interval: 600,
                    tolerance: 150,
                    url: Some("https://example.com/204".into()),
                },
                serde_json::json!({
                    "kind": "url-test",
                    "interval": 600,
                    "tolerance": 150,
                    "url": "https://example.com/204"
                }),
            ),
            (
                Scheduler::Fallback {
                    interval: 300,
                    url: None,
                },
                serde_json::json!({ "kind": "fallback", "interval": 300 }),
            ),
            (
                Scheduler::LoadBalance {
                    interval: 600,
                    url: None,
                },
                serde_json::json!({ "kind": "load-balance", "interval": 600 }),
            ),
        ];
        for (value, expected) in schedulers {
            let encoded = serde_json::to_value(&value).unwrap();
            assert_eq!(encoded, expected);
            let decoded: Scheduler = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded, value);
        }

        let targets = [
            (
                TargetRef::Policy {
                    id: "pol-12345678".into(),
                },
                serde_json::json!({ "kind": "policy", "id": "pol-12345678" }),
            ),
            (
                TargetRef::MainGroup,
                serde_json::json!({ "kind": "mainGroup" }),
            ),
            (
                TargetRef::ProfileDefault {
                    profile_id: "p1".into(),
                },
                serde_json::json!({ "kind": "profileDefault", "profileId": "p1" }),
            ),
            (
                TargetRef::ProfileGroup {
                    profile_id: "p1".into(),
                    group: "流媒体".into(),
                },
                serde_json::json!({ "kind": "profileGroup", "profileId": "p1", "group": "流媒体" }),
            ),
            (
                TargetRef::Builtin {
                    name: "DIRECT".into(),
                },
                serde_json::json!({ "kind": "builtin", "name": "DIRECT" }),
            ),
        ];
        for (value, expected) in targets {
            let encoded = serde_json::to_value(&value).unwrap();
            assert_eq!(encoded, expected);
            let decoded: TargetRef = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded, value);
        }

        let positions = [
            (
                PlacementPosition::First,
                serde_json::json!({ "kind": "first" }),
            ),
            (
                PlacementPosition::Last,
                serde_json::json!({ "kind": "last" }),
            ),
            (
                PlacementPosition::Index { index: 2 },
                serde_json::json!({ "kind": "index", "index": 2 }),
            ),
        ];
        for (value, expected) in positions {
            let encoded = serde_json::to_value(&value).unwrap();
            assert_eq!(encoded, expected);
            let decoded: PlacementPosition = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded, value);
        }

        let egresses = [
            (
                Egress::Filter {
                    include: vec!["HK".into()],
                    exclude: vec!["剩余".into()],
                    custom_filter: Some("JP.*".into()),
                    custom_exclude: None,
                },
                serde_json::json!({
                    "kind": "filter",
                    "include": ["HK"],
                    "exclude": ["剩余"],
                    "customFilter": "JP.*"
                }),
            ),
            (
                Egress::Manual {
                    nodes: vec![
                        NodeRef::Node {
                            name: "HK 01".into(),
                        },
                        NodeRef::Policy {
                            id: "pol-abcdefgh".into(),
                        },
                    ],
                },
                serde_json::json!({
                    "kind": "manual",
                    "nodes": [
                        { "kind": "node", "name": "HK 01" },
                        { "kind": "policy", "id": "pol-abcdefgh" }
                    ]
                }),
            ),
        ];
        for (value, expected) in egresses {
            let encoded = serde_json::to_value(&value).unwrap();
            assert_eq!(encoded, expected);
            let decoded: Egress = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded, value);
        }
    }
}
